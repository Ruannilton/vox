use std::collections::HashMap;

use ash::vk;

use crate::types::{
    AliasedMemoryBlock, FrameGraph, INVALID_BLOCK, PhysicalResource, ResourceKind,
    TransientPoolConfig, TransientResourcePool,
};

struct ResourceSortEntry {
    physical_index: usize,
    estimated_size: vk::DeviceSize,
}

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
}

pub fn plan_aliasing_cpu(frame_graph: &mut FrameGraph) -> (Vec<AliasedMemoryBlock>, u64, u64) {
    let mut blocks: Vec<AliasedMemoryBlock> = Vec::new();
    let mut unaliased_bytes: u64 = 0;

    let mut active_entries = Vec::new();
    for (physical_index, physical_resource) in frame_graph.physical_resources.iter().enumerate() {
        if !is_active_transient_resource(physical_resource) {
            continue;
        }
        unaliased_bytes += physical_resource.estimated_size;
        active_entries.push(ResourceSortEntry {
            physical_index,
            estimated_size: physical_resource.estimated_size,
        });
    }

    active_entries.sort_by(|left, right| {
        right
            .estimated_size
            .cmp(&left.estimated_size)
            .then_with(|| left.physical_index.cmp(&right.physical_index))
    });

    for entry in active_entries {
        let physical = &frame_graph.physical_resources[entry.physical_index];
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

        frame_graph.physical_resources[entry.physical_index].backing_block_index = chosen_block;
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
