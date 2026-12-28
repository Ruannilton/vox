use std::collections::{HashMap, VecDeque};
use std::mem::size_of;

use ash::vk;
use bevy_ecs::prelude::Resource;

use crate::config::Config;
use crate::subvoxel_grid::{SubvoxelGridHeader, SubvoxelSlotGpu};
use crate::voxel_types::{
    SUBVOXEL_HASH_CAPACITY, SUBVOXEL_INDIRECT_COMMAND_WORDS, SUBVOXEL_MAX_UPLOADS_PER_FRAME,
    SubvoxelGlobals, SubvoxelHashEntry, SubvoxelRenderInstance,
};
use crate::vulkan::{GpuBuffer, GpuContext};

pub const SUBVOXEL_SLOT_INVALID: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SubvoxelShapeId {
    pub slot: u32,
    pub generation: u32,
}

impl SubvoxelShapeId {
    pub const INVALID: Self = Self {
        slot: SUBVOXEL_SLOT_INVALID,
        generation: 0,
    };

    pub fn is_valid(self) -> bool {
        self.slot != SUBVOXEL_SLOT_INVALID && self.generation != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SubvoxelCacheKey {
    pub generator_hash: u64,
    pub seed_bucket: u32,
    pub params_hash: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotState {
    Free,
    Resident,
    Retiring { retire_timeline: u64 },
}

struct SlotEntry {
    state: SlotState,
    generation: u32,
    refcount: u32,
    cache_key: Option<SubvoxelCacheKey>,
    last_used_frame: u64,
    dirty_upload: bool,
    grid: Option<Box<SubvoxelSlotGpu>>,
}

#[derive(Resource)]
pub struct SubvoxelShapePool {
    capacity: u32,
    slots: Vec<SlotEntry>,
    free_slots: Vec<u32>,
    key_to_slot: HashMap<SubvoxelCacheKey, u32>,
    lru_unreferenced: VecDeque<u32>,
    retiring_slots: VecDeque<(u32, u64)>,
    dirty_queue: VecDeque<u32>,
    completed_timeline: u64,
}

impl SubvoxelShapePool {
    pub fn new(capacity: u32) -> Self {
        let mut slots = Vec::with_capacity(capacity as usize);
        let mut free_slots = Vec::with_capacity(capacity as usize);
        for index in 0..capacity {
            slots.push(SlotEntry {
                state: SlotState::Free,
                generation: 0,
                refcount: 0,
                cache_key: None,
                last_used_frame: 0,
                dirty_upload: false,
                grid: None,
            });
            free_slots.push(capacity - 1 - index);
        }
        Self {
            capacity,
            slots,
            free_slots,
            key_to_slot: HashMap::new(),
            lru_unreferenced: VecDeque::new(),
            retiring_slots: VecDeque::new(),
            dirty_queue: VecDeque::new(),
            completed_timeline: 0,
        }
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    pub fn active_shape_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|entry| entry.state == SlotState::Resident)
            .count()
    }

    pub fn acquire_cached(&mut self, key: SubvoxelCacheKey) -> Option<SubvoxelShapeId> {
        let &slot = self.key_to_slot.get(&key)?;
        let entry = self.slots.get_mut(slot as usize)?;
        if entry.state != SlotState::Resident {
            return None;
        }
        if entry.refcount == 0 {
            self.remove_from_lru(slot);
        }
        let entry = &mut self.slots[slot as usize];
        entry.refcount = entry.refcount.saturating_add(1);
        Some(SubvoxelShapeId {
            slot,
            generation: entry.generation,
        })
    }

    pub fn insert_or_acquire(
        &mut self,
        key: Option<SubvoxelCacheKey>,
        grid: Box<SubvoxelSlotGpu>,
        next_graphics_timeline: u64,
    ) -> Option<SubvoxelShapeId> {
        if let Some(cache_key) = key
            && let Some(existing) = self.acquire_cached(cache_key)
        {
            self.touch_used(existing, next_graphics_timeline);
            return Some(existing);
        }

        let slot = self.allocate_safe_slot()?;
        let entry = &mut self.slots[slot as usize];
        if let Some(old_key) = entry.cache_key.take() {
            self.key_to_slot.remove(&old_key);
        }
        entry.generation = entry.generation.wrapping_add(1).max(1);
        entry.state = SlotState::Resident;
        entry.refcount = 1;
        entry.cache_key = key;
        entry.last_used_frame = next_graphics_timeline;
        entry.grid = Some(grid);
        if !entry.dirty_upload {
            entry.dirty_upload = true;
            self.dirty_queue.push_back(slot);
        }
        if let Some(cache_key) = key {
            self.key_to_slot.insert(cache_key, slot);
        }
        Some(SubvoxelShapeId {
            slot,
            generation: entry.generation,
        })
    }

    pub fn update_unique_slot(
        &mut self,
        shape_id: SubvoxelShapeId,
        grid: Box<SubvoxelSlotGpu>,
        next_graphics_timeline: u64,
    ) -> Option<SubvoxelShapeId> {
        if !self.is_valid_resident(shape_id) {
            return None;
        }
        let slot_index = shape_id.slot as usize;
        let can_update_in_place = self.slots[slot_index].refcount == 1
            && self.slots[slot_index].cache_key.is_none()
            && self.slots[slot_index].last_used_frame <= self.completed_timeline;
        if can_update_in_place {
            let entry = &mut self.slots[slot_index];
            entry.grid = Some(grid);
            entry.last_used_frame = next_graphics_timeline;
            if !entry.dirty_upload {
                entry.dirty_upload = true;
                self.dirty_queue.push_back(shape_id.slot);
            }
            return Some(shape_id);
        }
        let replacement = self.insert_or_acquire(None, grid, next_graphics_timeline)?;
        self.release(shape_id, next_graphics_timeline);
        Some(replacement)
    }

    pub fn release(&mut self, shape_id: SubvoxelShapeId, current_graphics_timeline: u64) {
        if !self.is_valid_resident(shape_id) {
            return;
        }
        let entry = &mut self.slots[shape_id.slot as usize];
        if entry.refcount == 0 {
            return;
        }
        entry.refcount -= 1;
        entry.last_used_frame = entry.last_used_frame.max(current_graphics_timeline);
        if entry.refcount == 0 {
            if entry.cache_key.is_some() {
                self.lru_unreferenced.push_back(shape_id.slot);
            } else {
                let retire_timeline = entry.last_used_frame;
                entry.state = SlotState::Retiring { retire_timeline };
                self.retiring_slots
                    .push_back((shape_id.slot, retire_timeline));
            }
        }
    }

    pub fn touch_used(&mut self, shape_id: SubvoxelShapeId, graphics_timeline: u64) {
        if !self.is_valid_resident(shape_id) {
            return;
        }
        let entry = &mut self.slots[shape_id.slot as usize];
        entry.last_used_frame = entry.last_used_frame.max(graphics_timeline);
    }

    pub fn collect_completed(&mut self, completed_graphics_timeline: u64) {
        self.completed_timeline = self.completed_timeline.max(completed_graphics_timeline);
        let pending_count = self.retiring_slots.len();
        for _ in 0..pending_count {
            let Some((slot, retire_timeline)) = self.retiring_slots.pop_front() else {
                break;
            };
            if retire_timeline <= self.completed_timeline {
                let entry = &mut self.slots[slot as usize];
                if let SlotState::Retiring { .. } = entry.state {
                    if let Some(old_key) = entry.cache_key.take() {
                        self.key_to_slot.remove(&old_key);
                    }
                    entry.grid = None;
                    entry.state = SlotState::Free;
                    entry.refcount = 0;
                    entry.dirty_upload = false;
                    self.free_slots.push(slot);
                }
            } else {
                self.retiring_slots.push_back((slot, retire_timeline));
            }
        }
    }

    pub fn drain_dirty_uploads(&mut self, max_count: usize) -> Vec<u32> {
        let mut output = Vec::new();
        while output.len() < max_count {
            let Some(slot) = self.dirty_queue.pop_front() else {
                break;
            };
            let entry = &mut self.slots[slot as usize];
            entry.dirty_upload = false;
            if entry.state == SlotState::Resident && entry.grid.is_some() {
                output.push(slot);
            }
        }
        output
    }

    pub fn get_grid(&self, shape_id: SubvoxelShapeId) -> Option<&SubvoxelSlotGpu> {
        if !self.is_valid_resident(shape_id) {
            return None;
        }
        self.slots[shape_id.slot as usize].grid.as_deref()
    }

    pub fn get_slot_grid_raw(&self, slot: u32) -> Option<&SubvoxelSlotGpu> {
        let entry = self.slots.get(slot as usize)?;
        if entry.state != SlotState::Resident {
            return None;
        }
        entry.grid.as_deref()
    }

    pub fn get_header(&self, shape_id: SubvoxelShapeId) -> Option<SubvoxelGridHeader> {
        self.get_grid(shape_id).map(|grid| grid.header)
    }

    fn is_valid_resident(&self, shape_id: SubvoxelShapeId) -> bool {
        if !shape_id.is_valid() {
            return false;
        }
        let Some(entry) = self.slots.get(shape_id.slot as usize) else {
            return false;
        };
        entry.state == SlotState::Resident && entry.generation == shape_id.generation
    }

    fn remove_from_lru(&mut self, slot: u32) {
        self.lru_unreferenced.retain(|&candidate| candidate != slot);
    }

    fn allocate_safe_slot(&mut self) -> Option<u32> {
        if let Some(slot) = self.free_slots.pop() {
            return Some(slot);
        }
        let lru_count = self.lru_unreferenced.len();
        for _ in 0..lru_count {
            let Some(slot) = self.lru_unreferenced.pop_front() else {
                break;
            };
            let entry = &mut self.slots[slot as usize];
            if entry.state != SlotState::Resident || entry.refcount > 0 {
                continue;
            }
            if entry.last_used_frame <= self.completed_timeline {
                return Some(slot);
            }
            let retire_timeline = entry.last_used_frame;
            entry.state = SlotState::Retiring { retire_timeline };
            if let Some(old_key) = entry.cache_key.take() {
                self.key_to_slot.remove(&old_key);
            }
            self.retiring_slots.push_back((slot, retire_timeline));
        }
        None
    }
}

pub struct SubvoxelGpu {
    pub shape_slots_buffer: GpuBuffer,
    pub upload_staging_ring: GpuBuffer,
    pub instances_ring: GpuBuffer,
    pub opaque_outside_items: GpuBuffer,
    pub opaque_inside_items: GpuBuffer,
    pub translucent_items: GpuBuffer,
    pub indirect_cmds: GpuBuffer,
    pub hash_table: GpuBuffer,
    pub globals_ring: GpuBuffer,
    pub max_shapes: u32,
    pub max_instances: u32,
    pub frames_in_flight: u32,
}

impl SubvoxelGpu {
    pub fn create(gpu: &GpuContext, config: &Config) -> ash::prelude::VkResult<Self> {
        let max_shapes = config.subvoxel_max_shapes.max(1);
        let max_instances = config.subvoxel_max_instances.max(1);
        let frames_in_flight = config.frames_in_flight.max(1);
        let slot_bytes = size_of::<SubvoxelSlotGpu>() as vk::DeviceSize;
        let instance_bytes = size_of::<SubvoxelRenderInstance>() as vk::DeviceSize;
        let globals_bytes = size_of::<SubvoxelGlobals>() as vk::DeviceSize;

        let shape_slots_buffer = GpuBuffer::create(
            gpu,
            (max_shapes as vk::DeviceSize) * slot_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let upload_staging_ring = GpuBuffer::create_host_sequential(
            gpu,
            (frames_in_flight as vk::DeviceSize)
                * (SUBVOXEL_MAX_UPLOADS_PER_FRAME as vk::DeviceSize)
                * slot_bytes,
            vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let instances_ring = GpuBuffer::create_host_sequential(
            gpu,
            (frames_in_flight as vk::DeviceSize) * (max_instances as vk::DeviceSize) * instance_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let item_buffer_bytes = (max_instances as vk::DeviceSize) * (size_of::<u32>() as vk::DeviceSize);
        let opaque_outside_items = GpuBuffer::create(
            gpu,
            item_buffer_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let opaque_inside_items = GpuBuffer::create(
            gpu,
            item_buffer_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let translucent_items = GpuBuffer::create(
            gpu,
            item_buffer_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let indirect_cmds = GpuBuffer::create(
            gpu,
            (SUBVOXEL_INDIRECT_COMMAND_WORDS * size_of::<u32>()) as vk::DeviceSize,
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let hash_table = GpuBuffer::create(
            gpu,
            (SUBVOXEL_HASH_CAPACITY * size_of::<SubvoxelHashEntry>()) as vk::DeviceSize,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let globals_ring = GpuBuffer::create_host_sequential(
            gpu,
            (frames_in_flight as vk::DeviceSize) * globals_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;

        Ok(Self {
            shape_slots_buffer,
            upload_staging_ring,
            instances_ring,
            opaque_outside_items,
            opaque_inside_items,
            translucent_items,
            indirect_cmds,
            hash_table,
            globals_ring,
            max_shapes,
            max_instances,
            frames_in_flight,
        })
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        self.globals_ring.destroy(gpu);
        self.hash_table.destroy(gpu);
        self.indirect_cmds.destroy(gpu);
        self.translucent_items.destroy(gpu);
        self.opaque_inside_items.destroy(gpu);
        self.opaque_outside_items.destroy(gpu);
        self.instances_ring.destroy(gpu);
        self.upload_staging_ring.destroy(gpu);
        self.shape_slots_buffer.destroy(gpu);
    }

    pub fn globals_address_for_frame(&self, gpu: &GpuContext, frame_index: u32) -> u64 {
        let frame_slot = (frame_index % self.frames_in_flight) as u64;
        buffer_device_address(gpu, self.globals_ring.handle)
            + frame_slot * (size_of::<SubvoxelGlobals>() as u64)
    }

    pub fn record_pending_uploads(
        &self,
        gpu: &GpuContext,
        command_buffer: vk::CommandBuffer,
        frame_index: u32,
        pool: &mut SubvoxelShapePool,
    ) -> u32 {
        let dirty_slots = pool.drain_dirty_uploads(SUBVOXEL_MAX_UPLOADS_PER_FRAME);
        if dirty_slots.is_empty() {
            return 0;
        }
        let slot_bytes = size_of::<SubvoxelSlotGpu>();
        let frame_slot = (frame_index % self.frames_in_flight) as usize;
        let staging_base_offset = frame_slot * SUBVOXEL_MAX_UPLOADS_PER_FRAME * slot_bytes;
        let mut copies: Vec<vk::BufferCopy> = Vec::with_capacity(dirty_slots.len());

        for (upload_index, &shape_slot) in dirty_slots.iter().enumerate() {
            if shape_slot >= self.max_shapes {
                continue;
            }
            let Some(grid) = pool.get_slot_grid_raw(shape_slot) else {
                continue;
            };
            let src_offset = staging_base_offset + upload_index * slot_bytes;
            let dst_offset = (shape_slot as usize) * slot_bytes;
            unsafe {
                std::ptr::copy_nonoverlapping(
                    grid as *const SubvoxelSlotGpu as *const u8,
                    self.upload_staging_ring.mapped_ptr.add(src_offset),
                    slot_bytes,
                );
            }
            let copy_region = vk::BufferCopy {
                src_offset: src_offset as vk::DeviceSize,
                dst_offset: dst_offset as vk::DeviceSize,
                size: slot_bytes as vk::DeviceSize,
            };
            if let Some(existing) = copies
                .iter_mut()
                .find(|region| region.dst_offset == copy_region.dst_offset)
            {
                existing.src_offset = copy_region.src_offset;
            } else {
                copies.push(copy_region);
            }
        }

        if copies.is_empty() {
            return 0;
        }

        unsafe {
            gpu.device.cmd_copy_buffer(
                command_buffer,
                self.upload_staging_ring.handle,
                self.shape_slots_buffer.handle,
                &copies,
            );
            let barrier = vk::BufferMemoryBarrier2::default()
                .buffer(self.shape_slots_buffer.handle)
                .offset(0)
                .size(vk::WHOLE_SIZE)
                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(
                    vk::PipelineStageFlags2::COMPUTE_SHADER
                        | vk::PipelineStageFlags2::MESH_SHADER_EXT
                        | vk::PipelineStageFlags2::FRAGMENT_SHADER,
                )
                .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ);
            let barriers = [barrier];
            let dependency = vk::DependencyInfo::default().buffer_memory_barriers(&barriers);
            gpu.device
                .cmd_pipeline_barrier2(command_buffer, &dependency);
        }

        copies.len() as u32
    }

    pub fn write_frame_instances(
        &self,
        gpu: &GpuContext,
        frame_index: u32,
        instances: &[SubvoxelRenderInstance],
        render_radius_chunks: u32,
    ) -> u32 {
        let frame_slot = (frame_index % self.frames_in_flight) as usize;
        let instance_count = instances.len().min(self.max_instances as usize);
        let instance_stride = (self.max_instances as usize) * size_of::<SubvoxelRenderInstance>();
        let instance_byte_offset = frame_slot * instance_stride;
        if instance_count > 0 {
            unsafe {
                std::ptr::copy_nonoverlapping(
                    instances.as_ptr(),
                    self.instances_ring.mapped_ptr.add(instance_byte_offset)
                        as *mut SubvoxelRenderInstance,
                    instance_count,
                );
            }
        }

        let radius_world = (render_radius_chunks as f32) * 32.0;
        let globals = SubvoxelGlobals {
            shape_slots_address: buffer_device_address(gpu, self.shape_slots_buffer.handle),
            instances_address: buffer_device_address(gpu, self.instances_ring.handle)
                + (instance_byte_offset as u64),
            opaque_outside_items_address: buffer_device_address(
                gpu,
                self.opaque_outside_items.handle,
            ),
            opaque_inside_items_address: buffer_device_address(
                gpu,
                self.opaque_inside_items.handle,
            ),
            translucent_items_address: buffer_device_address(
                gpu,
                self.translucent_items.handle,
            ),
            indirect_cmds_address: buffer_device_address(gpu, self.indirect_cmds.handle),
            hash_table_address: buffer_device_address(gpu, self.hash_table.handle),
            instance_count: instance_count as u32,
            max_instances: self.max_instances,
            hash_mask: (SUBVOXEL_HASH_CAPACITY - 1) as u32,
            render_distance_sq: radius_world * radius_world,
            flags: 0,
            padding: [0; 5],
        };
        let globals_offset = frame_slot * size_of::<SubvoxelGlobals>();
        unsafe {
            *(self.globals_ring.mapped_ptr.add(globals_offset) as *mut SubvoxelGlobals) = globals;
        }
        instance_count as u32
    }
}

fn buffer_device_address(gpu: &GpuContext, buffer: vk::Buffer) -> u64 {
    let info = vk::BufferDeviceAddressInfo::default().buffer(buffer);
    unsafe { gpu.device.get_buffer_device_address(&info) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key(seed: u32) -> SubvoxelCacheKey {
        SubvoxelCacheKey {
            generator_hash: 0x1234,
            seed_bucket: seed,
            params_hash: 0x5678,
        }
    }

    #[test]
    fn test_dedup_and_refcount() {
        let mut pool = SubvoxelShapePool::new(4);
        let key = test_key(1);
        let first = pool
            .insert_or_acquire(Some(key), SubvoxelSlotGpu::new_boxed(), 1)
            .unwrap();
        let second = pool
            .insert_or_acquire(Some(key), SubvoxelSlotGpu::new_boxed(), 2)
            .unwrap();
        assert_eq!(first, second);
        assert_eq!(pool.active_shape_count(), 1);
        pool.release(first, 2);
        assert_eq!(pool.active_shape_count(), 1);
        assert!(pool.get_grid(second).is_some());
        pool.release(second, 3);
        assert_eq!(pool.active_shape_count(), 1);
        assert!(pool.acquire_cached(key).is_some());
    }

    #[test]
    fn test_lru_reuse_and_eviction() {
        let mut pool = SubvoxelShapePool::new(2);
        let a = pool
            .insert_or_acquire(Some(test_key(1)), SubvoxelSlotGpu::new_boxed(), 5)
            .unwrap();
        let _b = pool
            .insert_or_acquire(Some(test_key(2)), SubvoxelSlotGpu::new_boxed(), 5)
            .unwrap();
        pool.release(a, 5);
        assert!(
            pool.insert_or_acquire(Some(test_key(3)), SubvoxelSlotGpu::new_boxed(), 6)
                .is_none()
        );
        pool.collect_completed(5);
        let c = pool
            .insert_or_acquire(Some(test_key(3)), SubvoxelSlotGpu::new_boxed(), 6)
            .unwrap();
        assert_eq!(c.slot, a.slot);
        assert_ne!(c.generation, a.generation);
    }

    #[test]
    fn test_anti_aba_protection() {
        let mut pool = SubvoxelShapePool::new(1);
        let first = pool
            .insert_or_acquire(None, SubvoxelSlotGpu::new_boxed(), 1)
            .unwrap();
        pool.release(first, 2);
        pool.collect_completed(2);
        let second = pool
            .insert_or_acquire(None, SubvoxelSlotGpu::new_boxed(), 3)
            .unwrap();
        assert_eq!(first.slot, second.slot);
        assert_ne!(first.generation, second.generation);
        assert!(pool.get_grid(first).is_none());
        assert!(pool.get_grid(second).is_some());
        pool.release(first, 4);
        assert!(pool.get_grid(second).is_some());
    }

    #[test]
    fn test_dirty_upload_drain() {
        let mut pool = SubvoxelShapePool::new(4);
        let _a = pool
            .insert_or_acquire(None, SubvoxelSlotGpu::new_boxed(), 1)
            .unwrap();
        let _b = pool
            .insert_or_acquire(None, SubvoxelSlotGpu::new_boxed(), 1)
            .unwrap();
        let _c = pool
            .insert_or_acquire(None, SubvoxelSlotGpu::new_boxed(), 1)
            .unwrap();
        let drained = pool.drain_dirty_uploads(2);
        assert_eq!(drained.len(), 2);
        let rest = pool.drain_dirty_uploads(4);
        assert_eq!(rest.len(), 1);
        assert!(pool.drain_dirty_uploads(4).is_empty());
    }
}
