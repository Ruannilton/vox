use std::path::Path;

use ash::vk;

use crate::voxel_gpu_pipelines::{create_compute_pipeline, load_shader_module};
use crate::vulkan::{GpuBuffer, GpuContext, submit_one_time_graphics};

pub(crate) const SKY_EXPOSURE_GROUPS_X: u32 = 32;
pub(crate) const SKY_EXPOSURE_GROUPS_Z: u32 = 32;

const SKY_EXPOSURE_LAYERS: u32 = 16;
const SKY_EXPOSURE_GROUP_SIZE: i32 = 8;
const SKY_EXPOSURE_SETTLE_SWEEPS: u32 = 16;
const SKY_EXPOSURE_IDLE_INTERVAL_FRAMES: u32 = 8;
const SKY_EXPOSURE_RESTART_GROUP_DISTANCE: i32 = 4;
// bits 0..8 = camada a partir do topo | bit 8 = ignora vizinhos laterais
const SKY_EXPOSURE_DISCARD_SIDES: u32 = 1 << 8;
const _: () = assert!(vox_config::SKY_EXPOSURE_BYTES == 256 * 128 * 256 / 2);

pub struct VoxelSkyExposure {
    shader_module: vk::ShaderModule,
    pub(crate) update_pipeline: vk::Pipeline,
    pub(crate) volume: Option<GpuBuffer>,
    schedule: SkyExposureSchedule,
}

#[derive(Default)]
struct SkyExposureSchedule {
    layer: u32,
    pending_layers: u32,
    restart_layers: u32,
    idle_frames: u32,
    observed: Option<(u64, [i32; 3])>,
}

impl VoxelSkyExposure {
    pub fn create(
        gpu: &GpuContext,
        shader_dir: &Path,
        one_time_cmd: vk::CommandBuffer,
        allocate_volume: bool,
    ) -> ash::prelude::VkResult<Self> {
        let shader_module =
            load_shader_module(&gpu.device, &shader_dir.join("sky_exposure.spv"))?;
        let update_pipeline = create_compute_pipeline(gpu, shader_module, c"main")?;
        let mut sky_exposure = Self {
            shader_module,
            update_pipeline,
            volume: None,
            schedule: SkyExposureSchedule::default(),
        };
        sky_exposure.ensure_volume(gpu, one_time_cmd, allocate_volume)?;
        Ok(sky_exposure)
    }

    pub fn ensure_volume(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        enabled: bool,
    ) -> ash::prelude::VkResult<()> {
        if enabled && self.volume.is_none() {
            self.volume = Some(create_volume(gpu, one_time_cmd)?);
            self.schedule = SkyExposureSchedule::default();
        } else if !enabled && let Some(mut volume) = self.volume.take() {
            volume.destroy(gpu);
        }
        Ok(())
    }

    pub fn reset(&mut self) {
        self.schedule = SkyExposureSchedule::default();
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        if let Some(mut volume) = self.volume.take() {
            volume.destroy(gpu);
        }
        unsafe {
            gpu.device.destroy_pipeline(self.update_pipeline, None);
            gpu.device.destroy_shader_module(self.shader_module, None);
        }
        self.update_pipeline = vk::Pipeline::null();
        self.shader_module = vk::ShaderModule::null();
    }

    pub(crate) fn volume_address(&self, gpu: &GpuContext) -> u64 {
        self.volume
            .as_ref()
            .map_or(0, |volume| volume.device_address(gpu))
    }

    pub(crate) fn next_layer(
        &mut self,
        world_revision: u64,
        edited: bool,
        camera_position: [f32; 3],
    ) -> Option<u32> {
        self.schedule.next_layer(
            world_revision,
            edited,
            camera_position.map(|axis| (axis.floor() as i32).div_euclid(SKY_EXPOSURE_GROUP_SIZE)),
        )
    }
}

impl SkyExposureSchedule {
    fn next_layer(
        &mut self,
        world_revision: u64,
        edited: bool,
        camera_group: [i32; 3],
    ) -> Option<u32> {
        let current = (world_revision, camera_group);
        let restart = self.observed.is_none_or(|(_, previous_group)| {
            (0..3).any(|axis| {
                (camera_group[axis] - previous_group[axis]).abs()
                    >= SKY_EXPOSURE_RESTART_GROUP_DISTANCE
            })
        });
        if restart {
            self.layer = 0;
            self.restart_layers = SKY_EXPOSURE_LAYERS;
        }
        if edited || self.observed != Some(current) {
            self.pending_layers = SKY_EXPOSURE_SETTLE_SWEEPS * SKY_EXPOSURE_LAYERS;
        }
        self.observed = Some(current);

        if self.pending_layers == 0 {
            self.idle_frames += 1;
            if self.idle_frames < SKY_EXPOSURE_IDLE_INTERVAL_FRAMES {
                return None;
            }
        }
        self.idle_frames = 0;
        self.pending_layers = self.pending_layers.saturating_sub(1);

        let mut packed_layer = self.layer;
        if self.restart_layers > 0 {
            self.restart_layers -= 1;
            packed_layer |= SKY_EXPOSURE_DISCARD_SIDES;
        }
        self.layer = (self.layer + 1) % SKY_EXPOSURE_LAYERS;
        Some(packed_layer)
    }
}

fn create_volume(
    gpu: &GpuContext,
    one_time_cmd: vk::CommandBuffer,
) -> ash::prelude::VkResult<GpuBuffer> {
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
        | vk::BufferUsageFlags::TRANSFER_DST;
    let volume = GpuBuffer::create(gpu, vox_config::SKY_EXPOSURE_BYTES, usage)?;
    submit_one_time_graphics(gpu, one_time_cmd, |device, cmd| unsafe {
        device.cmd_fill_buffer(cmd, volume.handle, 0, vox_config::SKY_EXPOSURE_BYTES, u32::MAX);
    })?;
    #[cfg(debug_assertions)]
    crate::debug::journal::vram_capture::name_buffer(&volume, "sky_exposure_volume", None);
    Ok(volume)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLE_LAYERS: u32 = SKY_EXPOSURE_SETTLE_SWEEPS * SKY_EXPOSURE_LAYERS;

    fn settled_schedule() -> SkyExposureSchedule {
        let mut schedule = SkyExposureSchedule::default();
        for _ in 0..SETTLE_LAYERS {
            assert!(schedule.next_layer(1, false, [0; 3]).is_some());
        }
        schedule
    }

    #[test]
    fn first_sweep_restarts_from_top_and_ignores_sides() {
        let mut schedule = SkyExposureSchedule::default();
        for layer in 0..SKY_EXPOSURE_LAYERS {
            assert_eq!(
                schedule.next_layer(1, false, [0; 3]),
                Some(layer | SKY_EXPOSURE_DISCARD_SIDES)
            );
        }
        assert_eq!(schedule.next_layer(1, false, [0; 3]), Some(0));
    }

    #[test]
    fn still_world_updates_one_layer_every_idle_interval() {
        let mut schedule = settled_schedule();
        let updates = (0..SKY_EXPOSURE_IDLE_INTERVAL_FRAMES * 4)
            .filter(|_| schedule.next_layer(1, false, [0; 3]).is_some())
            .count();
        assert_eq!(updates, 4);
    }

    #[test]
    fn world_edit_and_camera_changes_resume_every_frame() {
        for (revision, edited, group) in [(2, false, [0; 3]), (1, true, [0; 3]), (1, false, [1, 0, 0])] {
            let mut schedule = settled_schedule();
            assert_eq!(schedule.next_layer(revision, edited, group), Some(0));
            assert_eq!(schedule.next_layer(revision, false, group), Some(1));
        }
    }

    #[test]
    fn distant_teleport_restarts_the_volume() {
        let mut schedule = settled_schedule();
        let _ = schedule.next_layer(2, false, [1, 0, 0]);
        assert_eq!(
            schedule.next_layer(2, false, [1, SKY_EXPOSURE_RESTART_GROUP_DISTANCE, 0]),
            Some(SKY_EXPOSURE_DISCARD_SIDES)
        );
    }
}
