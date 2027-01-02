use std::sync::atomic::{AtomicBool, Ordering};

use ash::vk;
use tracing::warn;

use crate::voxel_types::{
    WORK_QUEUE_APPEND_COUNT_WORD, WORK_QUEUE_OVERFLOW_WORD, WORK_QUEUE_STATE_WORDS,
};
use crate::vulkan::{GpuBuffer, GpuContext};

const DRAW_QUEUE_COUNT: usize = 12;
const QUEUE_STATE_BYTES: usize = WORK_QUEUE_STATE_WORDS * size_of::<u32>();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DrawQueue {
    Full,
    Coarse,
    Heavy,
    TerrainFaces,
    CoarseFaces,
    HeavyTriangles,
    MobTriangles,
    TranslucentFaces,
    TranslucentTriangles,
    FluidFaces,
    MacroWaterQuads,
    RiverFallQuads,
}

pub struct QueueUsageReadback {
    pub(crate) buffer: GpuBuffer,
    overflow_reported: [AtomicBool; DRAW_QUEUE_COUNT],
}

impl DrawQueue {
    const ALL: [Self; DRAW_QUEUE_COUNT] = [
        Self::Full,
        Self::Coarse,
        Self::Heavy,
        Self::TerrainFaces,
        Self::CoarseFaces,
        Self::HeavyTriangles,
        Self::MobTriangles,
        Self::TranslucentFaces,
        Self::TranslucentTriangles,
        Self::FluidFaces,
        Self::MacroWaterQuads,
        Self::RiverFallQuads,
    ];

    pub(crate) fn plot_name(self) -> &'static str {
        match self {
            Self::Full => "work_items_full",
            Self::Coarse => "work_items_coarse",
            Self::Heavy => "work_items_heavy",
            Self::TerrainFaces => "terrain_faces",
            Self::CoarseFaces => "coarse_faces",
            Self::HeavyTriangles => "heavy_triangles",
            Self::MobTriangles => "mob_triangles",
            Self::TranslucentFaces => "translucent_faces",
            Self::TranslucentTriangles => "translucent_triangles",
            Self::FluidFaces => "fluid_faces",
            Self::MacroWaterQuads => "macro_water_quads",
            Self::RiverFallQuads => "river_fall_quads",
        }
    }
}

impl QueueUsageReadback {
    pub(crate) fn create(gpu: &GpuContext, frames_in_flight: u32) -> ash::prelude::VkResult<Self> {
        let byte_count = state_offset(frames_in_flight, DrawQueue::Full);
        let buffer = GpuBuffer::create_host_random(
            gpu,
            byte_count as vk::DeviceSize,
            vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        // SAFETY: o buffer acabou de ser criado com `byte_count` bytes mapeados e a GPU ainda não o usa.
        unsafe { std::ptr::write_bytes(buffer.mapped_ptr, 0, byte_count) };
        Ok(Self {
            buffer,
            overflow_reported: Default::default(),
        })
    }

    pub(crate) fn destroy(&mut self, gpu: &GpuContext) {
        self.buffer.destroy(gpu);
    }

    pub(crate) fn record_copy(
        &self,
        device: &ash::Device,
        command_buffer: vk::CommandBuffer,
        frame_slot: u32,
        queue: DrawQueue,
        source: vk::Buffer,
        source_offset: vk::DeviceSize,
    ) {
        let region = [vk::BufferCopy::default()
            .src_offset(source_offset)
            .dst_offset(state_offset(frame_slot, queue) as vk::DeviceSize)
            .size(QUEUE_STATE_BYTES as vk::DeviceSize)];
        unsafe { device.cmd_copy_buffer(command_buffer, source, self.buffer.handle, &region) };
    }

    pub(crate) fn record_geometry_lists(
        &self,
        device: &ash::Device,
        command_buffer: vk::CommandBuffer,
        frame_slot: u32,
        lists: &[(DrawQueue, vk::Buffer)],
    ) {
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)];
        let dependency = vk::DependencyInfo::default().memory_barriers(&barrier);
        // SAFETY: gravado fora de renderização, depois do último despacho que escreve nas listas.
        unsafe { device.cmd_pipeline_barrier2(command_buffer, &dependency) };
        for &(queue, list) in lists {
            self.record_copy(device, command_buffer, frame_slot, queue, list, 0);
        }
        self.record_host_barrier(device, command_buffer);
    }

    pub(crate) fn record_host_barrier(
        &self,
        device: &ash::Device,
        command_buffer: vk::CommandBuffer,
    ) {
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST | vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        let dependency = vk::DependencyInfo::default().memory_barriers(&barrier);
        unsafe { device.cmd_pipeline_barrier2(command_buffer, &dependency) };
    }

    pub fn collect(&self, gpu: &GpuContext, frame_slot: u32) {
        let _zone = vox_tracy::zone_span("queue_usage_collect");
        if self.buffer.invalidate_allocation(gpu).is_err() {
            return;
        }
        for queue in DrawQueue::ALL {
            // SAFETY: a fence do quadro já foi esperada e o deslocamento fica dentro do buffer criado para todos os quadros.
            let state = unsafe {
                self.buffer
                    .mapped_ptr
                    .add(state_offset(frame_slot, queue))
                    .cast::<[u32; WORK_QUEUE_STATE_WORDS]>()
                    .read_volatile()
            };
            let item_count = state[WORK_QUEUE_APPEND_COUNT_WORD];
            vox_tracy::plot_f64(queue.plot_name(), f64::from(item_count));
            let has_overflowed = state[WORK_QUEUE_OVERFLOW_WORD] != 0;
            if has_overflowed
                && !self.overflow_reported[queue as usize].swap(true, Ordering::Relaxed)
            {
                warn!(
                    "Fila de desenho {} passou do teto com {} itens: parte da geometria some neste quadro",
                    queue.plot_name(),
                    item_count
                );
            }
        }
    }
}

fn state_offset(frame_slot: u32, queue: DrawQueue) -> usize {
    (frame_slot as usize * DRAW_QUEUE_COUNT + queue as usize) * QUEUE_STATE_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_usage_states_never_overlap() {
        let offsets: Vec<usize> = (0..3)
            .flat_map(|frame_slot| DrawQueue::ALL.map(|queue| state_offset(frame_slot, queue)))
            .collect();
        let expected: Vec<usize> = (0..offsets.len())
            .map(|index| index * QUEUE_STATE_BYTES)
            .collect();
        assert_eq!(offsets, expected);
        assert_eq!(
            state_offset(3, DrawQueue::Full),
            offsets.len() * QUEUE_STATE_BYTES
        );
    }
}
