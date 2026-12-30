use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use ash::vk;
use vk_mem::Alloc;

use crate::types::{
    AliasedMemoryBlock, CachedTransientResource, FrameGraph, INVALID_BLOCK, PhysicalResource,
    ResourceKind, TransientMemoryReport, TransientPoolConfig, TransientResourceEntry,
    TransientResourcePool,
};

const DEFAULT_MEMORY_PRIORITY: f32 = 0.5;

impl TransientResourcePool {
    pub fn new(config: TransientPoolConfig) -> Self {
        Self {
            config,
            memory_blocks: Vec::new(),
            cached_resources: HashMap::new(),
            cached_extent: vk::Extent2D::default(),
            unaliased_bytes: 0,
            aliased_bytes: 0,
            generation: 0,
            initialized: true,
            scratch_active_entries: Vec::new(),
            scratch_uncached_entries: Vec::new(),
        }
    }

    pub fn invalidate(&mut self, new_extent: vk::Extent2D) {
        if !self.initialized {
            return;
        }
        self.memory_blocks.clear();
        self.cached_resources.clear();
        self.cached_extent = new_extent;
        self.generation += 1;
    }

    pub fn materialize_vulkan(
        &mut self,
        device: &ash::Device,
        allocator: &vk_mem::Allocator,
        frame_graph: &mut FrameGraph,
    ) -> ash::prelude::VkResult<()> {
        if !self.initialized {
            return Ok(());
        }

        for block in &mut self.memory_blocks {
            block.occupied_ranges.clear();
        }

        let mut active_entries = std::mem::take(&mut self.scratch_active_entries);
        active_entries.clear();
        for (physical_index, physical_resource) in frame_graph.physical_resources.iter().enumerate()
        {
            if !is_active_transient_resource(physical_resource) {
                continue;
            }
            active_entries.push((physical_index, physical_resource.estimated_size));
        }

        active_entries.sort_by(|left, right| {
            right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0))
        });

        let mut uncached_entries = std::mem::take(&mut self.scratch_uncached_entries);
        uncached_entries.clear();
        for &(physical_index, _estimated_size) in &active_entries {
            let physical = &frame_graph.physical_resources[physical_index];
            let lifetime = [physical.first_pass, physical.last_pass];
            let key_hash = compute_transient_resource_key(physical);

            if let Some(cached) = self.cached_resources.get(&key_hash) {
                let block_index = cached.block_index;
                frame_graph.physical_resources[physical_index].vk_buffer = cached.vk_buffer;
                frame_graph.physical_resources[physical_index].vk_image = cached.vk_image;
                frame_graph.physical_resources[physical_index].vk_image_view = cached.vk_image_view;
                frame_graph.physical_resources[physical_index].backing_block_index =
                    block_index as isize;
                if block_index < self.memory_blocks.len() {
                    self.memory_blocks[block_index]
                        .occupied_ranges
                        .push(lifetime);
                }
            } else {
                uncached_entries.push((physical_index, key_hash, lifetime));
            }
        }
        self.scratch_active_entries = active_entries;

        for &(physical_index, key_hash, lifetime) in &uncached_entries {
            let physical = &frame_graph.physical_resources[physical_index];

            let kind = physical.kind;
            let is_depth = kind == ResourceKind::Image
                && physical
                    .image_desc
                    .aspect
                    .contains(vk::ImageAspectFlags::DEPTH);

            let (vk_buffer, vk_image, memory_requirements) = match kind {
                ResourceKind::Image => {
                    let desc = physical.image_desc;
                    let image_info = vk::ImageCreateInfo::default()
                        .flags(vk::ImageCreateFlags::ALIAS)
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(desc.format)
                        .extent(vk::Extent3D {
                            width: desc.extent.width.max(1),
                            height: desc.extent.height.max(1),
                            depth: 1,
                        })
                        .mip_levels(desc.mip_levels.max(1))
                        .array_layers(desc.array_layers.max(1))
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(desc.usage)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE)
                        .initial_layout(vk::ImageLayout::UNDEFINED);
                    let image = unsafe { device.create_image(&image_info, None)? };
                    let requirements = unsafe { device.get_image_memory_requirements(image) };
                    (vk::Buffer::null(), image, requirements)
                }
                ResourceKind::Buffer => {
                    let desc = physical.buffer_desc;
                    let mut usage = desc.usage;
                    if self.config.enable_buffer_device_address
                        && usage.contains(vk::BufferUsageFlags::STORAGE_BUFFER)
                    {
                        usage |= vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
                    }
                    let buffer_info = vk::BufferCreateInfo::default()
                        .size(desc.size.max(16))
                        .usage(usage)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE);
                    let buffer = unsafe { device.create_buffer(&buffer_info, None)? };
                    let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };
                    (buffer, vk::Image::null(), requirements)
                }
            };

            let mut chosen_block = find_compatible_block(
                &self.memory_blocks,
                kind,
                is_depth,
                memory_requirements.size,
                memory_requirements.alignment,
                memory_requirements.memory_type_bits,
                lifetime,
            );

            if chosen_block == INVALID_BLOCK {
                let flags = match self.config.memory_priority {
                    Some(_) => vk_mem::AllocationCreateFlags::DEDICATED_MEMORY,
                    None => vk_mem::AllocationCreateFlags::empty(),
                };
                let alloc_info = vk_mem::AllocationCreateInfo {
                    usage: vk_mem::MemoryUsage::Unknown,
                    required_flags: vk::MemoryPropertyFlags::DEVICE_LOCAL,
                    flags,
                    priority: self
                        .config
                        .memory_priority
                        .unwrap_or(DEFAULT_MEMORY_PRIORITY),
                    ..Default::default()
                };
                let allocation =
                    unsafe { allocator.allocate_memory(&memory_requirements, &alloc_info)? };
                let info = allocator.get_allocation_info(&allocation);
                if let Some(callback) = self.config.on_vram_alloc {
                    callback(allocation_tracking_key(&allocation), info.size);
                }
                let actual_memory_type_bits = if info.memory_type < 32 {
                    1u32 << info.memory_type
                } else {
                    memory_requirements.memory_type_bits
                };
                let effective_alignment = if info.offset == 0 {
                    1u64 << 30
                } else {
                    info.offset & info.offset.wrapping_neg()
                };
                let mut block = AliasedMemoryBlock::new_cpu_block(
                    kind,
                    is_depth,
                    info.size,
                    effective_alignment,
                    actual_memory_type_bits,
                );
                block.allocation = Some(allocation);
                self.memory_blocks.push(block);
                chosen_block = (self.memory_blocks.len() - 1) as isize;
            }

            let block_index = chosen_block as usize;
            let block_allocation = self.memory_blocks[block_index]
                .allocation
                .as_ref()
                .expect("bloco VMA alocado");

            let vk_image_view = match kind {
                ResourceKind::Image => {
                    unsafe { allocator.bind_image_memory(block_allocation, vk_image)? };
                    let desc = physical.image_desc;
                    let view_info = vk::ImageViewCreateInfo::default()
                        .image(vk_image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(desc.format)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(desc.aspect)
                                .base_mip_level(0)
                                .level_count(desc.mip_levels.max(1))
                                .base_array_layer(0)
                                .layer_count(desc.array_layers.max(1)),
                        );
                    unsafe { device.create_image_view(&view_info, None)? }
                }
                ResourceKind::Buffer => {
                    unsafe { allocator.bind_buffer_memory(block_allocation, vk_buffer)? };
                    vk::ImageView::null()
                }
            };

            self.memory_blocks[block_index]
                .occupied_ranges
                .push(lifetime);
            self.cached_resources.insert(
                key_hash,
                CachedTransientResource {
                    key_hash,
                    kind,
                    block_index,
                    vk_buffer,
                    vk_image,
                    vk_image_view,
                    size: memory_requirements.size,
                },
            );
            self.unaliased_bytes += memory_requirements.size;
            self.aliased_bytes = self.memory_blocks.iter().map(|block| block.size).sum();

            frame_graph.physical_resources[physical_index].vk_buffer = vk_buffer;
            frame_graph.physical_resources[physical_index].vk_image = vk_image;
            frame_graph.physical_resources[physical_index].vk_image_view = vk_image_view;
            frame_graph.physical_resources[physical_index].backing_block_index = chosen_block;
        }
        self.scratch_uncached_entries = uncached_entries;

        Ok(())
    }

    pub fn memory_report(&self, frame_graph: &FrameGraph) -> TransientMemoryReport {
        build_transient_memory_report(
            frame_graph,
            self.aliased_bytes,
            self.memory_blocks.len(),
        )
    }

    pub fn destroy_vulkan(&mut self, device: &ash::Device, allocator: &vk_mem::Allocator) {
        for (_, resource) in self.cached_resources.drain() {
            unsafe {
                if resource.vk_image_view != vk::ImageView::null() {
                    device.destroy_image_view(resource.vk_image_view, None);
                }
                if resource.vk_image != vk::Image::null() {
                    device.destroy_image(resource.vk_image, None);
                }
                if resource.vk_buffer != vk::Buffer::null() {
                    device.destroy_buffer(resource.vk_buffer, None);
                }
            }
        }
        for mut block in self.memory_blocks.drain(..) {
            if let Some(mut allocation) = block.allocation.take() {
                if let Some(callback) = self.config.on_vram_free {
                    callback(allocation_tracking_key(&allocation));
                }
                unsafe {
                    allocator.free_memory(&mut allocation);
                }
            }
        }
        self.unaliased_bytes = 0;
        self.aliased_bytes = 0;
        self.generation += 1;
    }
}

pub fn build_transient_memory_report(
    frame_graph: &FrameGraph,
    allocated_bytes: u64,
    block_count: usize,
) -> TransientMemoryReport {
    let mut resources = Vec::new();
    let mut total_logical_bytes = 0u64;
    let pass_count = frame_graph.passes.len();
    let mut live_by_pass = vec![0u64; pass_count];

    for physical in &frame_graph.physical_resources {
        if !is_active_transient_resource(physical) {
            continue;
        }
        let first_pass = physical.first_pass as usize;
        let last_pass = physical.last_pass as usize;
        let size_bytes = physical.estimated_size;
        total_logical_bytes = total_logical_bytes.saturating_add(size_bytes);
        if first_pass < pass_count {
            let clamped_last = last_pass.min(pass_count.saturating_sub(1));
            for slot in &mut live_by_pass[first_pass..=clamped_last] {
                *slot = slot.saturating_add(size_bytes);
            }
        }
        let first_pass_name = frame_graph
            .passes
            .get(first_pass)
            .map(|pass| pass.name.to_string())
            .unwrap_or_default();
        let last_pass_name = frame_graph
            .passes
            .get(last_pass)
            .map(|pass| pass.name.to_string())
            .unwrap_or_default();
        resources.push(TransientResourceEntry {
            name: physical.name.to_string(),
            kind: physical.kind,
            size_bytes,
            first_pass,
            last_pass,
            first_pass_name,
            last_pass_name,
            backing_block_index: physical.backing_block_index,
        });
    }
    resources.sort_by(|left, right| right.size_bytes.cmp(&left.size_bytes));

    let mut peak_pass_index = None;
    let mut peak_live_bytes = 0u64;
    for (pass_index, &live_bytes) in live_by_pass.iter().enumerate() {
        if live_bytes > peak_live_bytes {
            peak_live_bytes = live_bytes;
            peak_pass_index = Some(pass_index);
        }
    }
    let peak_pass_name = peak_pass_index
        .and_then(|index| frame_graph.passes.get(index))
        .map(|pass| pass.name.to_string())
        .unwrap_or_default();
    let total_allocated_bytes = if allocated_bytes > 0 {
        allocated_bytes
    } else {
        peak_live_bytes
    };
    let aliased_saved_bytes = total_logical_bytes.saturating_sub(total_allocated_bytes);

    TransientMemoryReport {
        total_logical_bytes,
        total_allocated_bytes,
        aliased_saved_bytes,
        block_count,
        peak_pass_index,
        peak_pass_name,
        peak_live_bytes,
        resources,
    }
}

pub fn plan_aliasing_cpu(frame_graph: &mut FrameGraph) -> (Vec<AliasedMemoryBlock>, u64, u64) {
    let mut blocks: Vec<AliasedMemoryBlock> = Vec::new();
    let mut unaliased_bytes: u64 = 0;

    let mut active_entries: Vec<(usize, u64)> = Vec::new();
    for (physical_index, physical_resource) in frame_graph.physical_resources.iter().enumerate() {
        if !is_active_transient_resource(physical_resource) {
            continue;
        }
        unaliased_bytes += physical_resource.estimated_size;
        active_entries.push((physical_index, physical_resource.estimated_size));
    }

    active_entries.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));

    for (physical_index, _) in active_entries {
        let physical = &frame_graph.physical_resources[physical_index];
        let lifetime = [physical.first_pass, physical.last_pass];
        let is_depth = physical.kind == ResourceKind::Image
            && physical
                .image_desc
                .aspect
                .contains(vk::ImageAspectFlags::DEPTH);

        let mut chosen_block = find_compatible_block(
            &blocks,
            physical.kind,
            is_depth,
            physical.estimated_size,
            1,
            physical.memory_type_bits,
            lifetime,
        );

        if chosen_block == INVALID_BLOCK {
            blocks.push(AliasedMemoryBlock::new_cpu_block(
                physical.kind,
                is_depth,
                physical.estimated_size,
                1,
                physical.memory_type_bits,
            ));
            chosen_block = (blocks.len() - 1) as isize;
        }

        frame_graph.physical_resources[physical_index].backing_block_index = chosen_block;
        blocks[chosen_block as usize].occupied_ranges.push(lifetime);
    }

    let aliased_bytes: u64 = blocks.iter().map(|block| block.size).sum();
    (blocks, unaliased_bytes, aliased_bytes)
}

pub fn find_compatible_block(
    blocks: &[AliasedMemoryBlock],
    kind: ResourceKind,
    is_depth: bool,
    required_size: vk::DeviceSize,
    required_alignment: vk::DeviceSize,
    memory_type_bits: u32,
    lifetime: [isize; 2],
) -> isize {
    for (block_index, block) in blocks.iter().enumerate() {
        if block.kind != kind || block.is_depth != is_depth {
            continue;
        }
        if block.size < required_size {
            continue;
        }
        if required_alignment > 1 && block.alignment > 0 && block.alignment < required_alignment {
            continue;
        }
        if memory_type_bits != 0
            && block.memory_type_bits != 0
            && (block.memory_type_bits & memory_type_bits) == 0
        {
            continue;
        }
        let overlaps = block
            .occupied_ranges
            .iter()
            .any(|range| ranges_overlap(*range, lifetime));
        if !overlaps {
            return block_index as isize;
        }
    }
    INVALID_BLOCK
}

fn is_active_transient_resource(resource: &PhysicalResource) -> bool {
    !resource.is_external && resource.last_pass >= resource.first_pass && resource.first_pass >= 0
}

fn ranges_overlap(left: [isize; 2], right: [isize; 2]) -> bool {
    left[0] <= right[1] && right[0] <= left[1]
}

fn compute_transient_resource_key(resource: &PhysicalResource) -> u64 {
    let mut hasher = DefaultHasher::new();
    resource.name.hash(&mut hasher);
    (resource.kind as u8).hash(&mut hasher);
    match resource.kind {
        ResourceKind::Image => {
            let desc = resource.image_desc;
            desc.extent.width.hash(&mut hasher);
            desc.extent.height.hash(&mut hasher);
            desc.extent.depth.hash(&mut hasher);
            desc.format.as_raw().hash(&mut hasher);
            desc.usage.as_raw().hash(&mut hasher);
            desc.aspect.as_raw().hash(&mut hasher);
            desc.mip_levels.hash(&mut hasher);
            desc.array_layers.hash(&mut hasher);
        }
        ResourceKind::Buffer => {
            resource.buffer_desc.size.hash(&mut hasher);
            resource.buffer_desc.usage.as_raw().hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn allocation_tracking_key(allocation: &vk_mem::Allocation) -> usize {
    let raw_ptr: *const vk_mem::Allocation = allocation;
    unsafe { *(raw_ptr as *const usize) }
}
