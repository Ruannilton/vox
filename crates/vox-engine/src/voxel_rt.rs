use std::mem::size_of;
use std::path::Path;

use ash::vk;
use glam::Mat4;

use crate::config::{Config, GiQuality, RenderFeatureSettings};
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_gpu_pipelines::{create_compute_pipeline, load_shader_module};
use crate::voxel_types::{CHUNK_SIZE, GiReservoir, RtGlobals};
use crate::vulkan::{GpuBuffer, GpuContext, submit_one_time_graphics};

pub const RT_HDR_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
pub const RT_CAMERA_CUT_DISTANCE_SQUARED: f32 = 16.0 * 16.0;

const RT_ACCUMULATION_ALPHA: f32 = 0.08;
const RT_SECONDARY_T_MAX: f32 = 48.0;
const RT_FLAG_GI_ENABLED: u32 = 1 << 0;
const RT_FLAG_DEBUG_VIEW_SHIFT: u32 = 1;
const RT_FLAG_HISTORY_VALID: u32 = 1 << 3;
const RT_FLAG_HISTORY_INDEX: u32 = 1 << 4;
const RT_FLAG_GI_REDUCED: u32 = 1 << 5;

pub struct VoxelRt {
    pub rt_shader_module: vk::ShaderModule,
    pub wf_shader_module: vk::ShaderModule,
    pub wf_raygen_pipeline: vk::Pipeline,
    pub wf_finalize_ray_pipeline: vk::Pipeline,
    pub wf_intersect_pipeline: vk::Pipeline,
    pub wf_finalize_hit_pipeline: vk::Pipeline,
    pub wf_hit_shade_pipeline: vk::Pipeline,
    pub wf_finalize_shadow_pipeline: vk::Pipeline,
    pub wf_shadow_traverse_pipeline: vk::Pipeline,
    pub gi_restir_temporal_pipeline: vk::Pipeline,
    pub gi_restir_spatial_pipeline: vk::Pipeline,
    pub wf_finalize_spatial_pipeline: vk::Pipeline,
    pub gi_spatial_visibility_pipeline: vk::Pipeline,
    pub denoise_pipelines: [vk::Pipeline; 3],
    pub sun_shadow_pipeline: vk::Pipeline,
    pub gi_reservoirs_a: Option<GpuBuffer>,
    pub gi_reservoirs_b: Option<GpuBuffer>,
    pub gi_debug_view: u32,
    pub history_valid: bool,
    pub history_index: u32,
    pub previous_view_projection: Mat4,
    pub previous_inv_view_projection: Mat4,
    pub previous_camera_position: [f32; 3],
}

pub fn select_compact_hdr_format(gpu: &GpuContext) -> vk::Format {
    let properties = unsafe {
        gpu.instance.get_physical_device_format_properties(
            gpu.physical_device,
            vk::Format::B10G11R11_UFLOAT_PACK32,
        )
    };
    if properties
        .optimal_tiling_features
        .contains(vk::FormatFeatureFlags::STORAGE_IMAGE)
    {
        vk::Format::B10G11R11_UFLOAT_PACK32
    } else {
        RT_HDR_FORMAT
    }
}

impl VoxelRt {
    pub fn create(
        gpu: &GpuContext,
        shader_dir: &Path,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
        allocate_gi_buffers: bool,
    ) -> ash::prelude::VkResult<Self> {
        let rt_shader_module = load_shader_module(&gpu.device, &shader_dir.join("rt.spv"))?;
        let wf_shader_module =
            load_shader_module(&gpu.device, &shader_dir.join("wavefront_pt.spv"))?;

        let wf_raygen_pipeline = create_compute_pipeline(gpu, wf_shader_module, c"wf_raygen")?;
        let wf_finalize_ray_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"wf_finalize_ray_queue")?;
        let wf_intersect_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"wf_intersect")?;
        let wf_finalize_hit_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"wf_finalize_hit_queue")?;
        let wf_hit_shade_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"wf_hit_shade")?;
        let wf_finalize_shadow_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"wf_finalize_shadow_queue")?;
        let wf_shadow_traverse_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"wf_shadow_traverse")?;
        let gi_restir_temporal_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"gi_restir_temporal")?;
        let gi_restir_spatial_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"gi_restir_spatial")?;
        let wf_finalize_spatial_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"wf_finalize_spatial_queue")?;
        let gi_spatial_visibility_pipeline =
            create_compute_pipeline(gpu, wf_shader_module, c"gi_spatial_visibility")?;

        let denoise_pipelines = [
            create_compute_pipeline(gpu, rt_shader_module, c"rt_denoise_0")?,
            create_compute_pipeline(gpu, rt_shader_module, c"rt_denoise_1")?,
            create_compute_pipeline(gpu, rt_shader_module, c"rt_denoise_2")?,
        ];
        let sun_shadow_pipeline =
            create_compute_pipeline(gpu, rt_shader_module, c"sun_shadow_trace")?;

        let (gi_reservoirs_a, gi_reservoirs_b) = if allocate_gi_buffers {
            let (a, b) = create_gi_reservoir_buffers(gpu, one_time_cmd, extent)?;
            (Some(a), Some(b))
        } else {
            (None, None)
        };

        Ok(Self {
            rt_shader_module,
            wf_shader_module,
            wf_raygen_pipeline,
            wf_finalize_ray_pipeline,
            wf_intersect_pipeline,
            wf_finalize_hit_pipeline,
            wf_hit_shade_pipeline,
            wf_finalize_shadow_pipeline,
            wf_shadow_traverse_pipeline,
            gi_restir_temporal_pipeline,
            gi_restir_spatial_pipeline,
            wf_finalize_spatial_pipeline,
            gi_spatial_visibility_pipeline,
            denoise_pipelines,
            sun_shadow_pipeline,
            gi_reservoirs_a,
            gi_reservoirs_b,
            gi_debug_view: 0,
            history_valid: false,
            history_index: 0,
            previous_view_projection: Mat4::IDENTITY,
            previous_inv_view_projection: Mat4::IDENTITY,
            previous_camera_position: [0.0; 3],
        })
    }

    pub fn ensure_gi_buffers(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
        enabled: bool,
    ) -> ash::prelude::VkResult<()> {
        let currently_allocated = self.gi_reservoirs_a.is_some() && self.gi_reservoirs_b.is_some();
        if enabled && !currently_allocated {
            let (a, b) = create_gi_reservoir_buffers(gpu, one_time_cmd, extent)?;
            self.gi_reservoirs_a = Some(a);
            self.gi_reservoirs_b = Some(b);
            self.history_valid = false;
        } else if !enabled && currently_allocated {
            if let Some(mut b) = self.gi_reservoirs_b.take() {
                b.destroy(gpu);
            }
            if let Some(mut a) = self.gi_reservoirs_a.take() {
                a.destroy(gpu);
            }
            self.history_valid = false;
        }
        Ok(())
    }

    pub fn recreate_history(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<()> {
        if self.gi_reservoirs_a.is_none() || self.gi_reservoirs_b.is_none() {
            self.history_valid = false;
            return Ok(());
        }
        if let Some(mut b) = self.gi_reservoirs_b.take() {
            b.destroy(gpu);
        }
        if let Some(mut a) = self.gi_reservoirs_a.take() {
            a.destroy(gpu);
        }
        let (a, b) = create_gi_reservoir_buffers(gpu, one_time_cmd, extent)?;
        self.gi_reservoirs_a = Some(a);
        self.gi_reservoirs_b = Some(b);
        self.history_valid = false;
        Ok(())
    }

    pub fn invalidate_history(&mut self) {
        self.history_valid = false;
    }

    pub fn check_camera_cut(&mut self, camera_position: [f32; 3]) {
        if !self.history_valid {
            return;
        }
        let dx = camera_position[0] - self.previous_camera_position[0];
        let dy = camera_position[1] - self.previous_camera_position[1];
        let dz = camera_position[2] - self.previous_camera_position[2];
        if dx * dx + dy * dy + dz * dz > RT_CAMERA_CUT_DISTANCE_SQUARED {
            self.history_valid = false;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_globals(
        &self,
        gpu: &GpuContext,
        voxel_gpu: &VoxelGpu,
        config: &Config,
        frame_slot: u32,
        extent: vk::Extent2D,
        tick: u64,
        inv_view_projection: Mat4,
        light_addresses: [u64; 8],
        wf_addresses: [u64; 4],
        gi_reservoirs_temp_address: u64,
        surface_cache_globals_address: u64,
        sky_exposure_address: u64,
        di_tile_activity_address: u64,
    ) {
        let mut flags = gi_feature_flags(&config.render_features);
        flags |= (self.gi_debug_view & 3) << RT_FLAG_DEBUG_VIEW_SHIFT;
        if self.history_valid {
            flags |= RT_FLAG_HISTORY_VALID;
        }
        if self.history_index != 0 {
            flags |= RT_FLAG_HISTORY_INDEX;
        }
        let history_invalid = if self.history_valid { 0.0 } else { 1.0 };
        let path_tracing_max_distance =
            (config.render_features.effective_path_tracing_radius(config) * (CHUNK_SIZE as u32))
                as f32;
        let albedo_mip_level = voxel_gpu.albedo_mip_levels.saturating_sub(1);

        let globals = RtGlobals {
            previous_view_projection_matrix: self.previous_view_projection.to_cols_array_2d(),
            viewport_and_flags: [
                extent.width.max(1) as f32,
                extent.height.max(1) as f32,
                ((tick as u32) % (1 << 24)) as f32,
                flags as f32,
            ],
            gi_parameters: [
                RT_ACCUMULATION_ALPHA,
                RT_SECONDARY_T_MAX,
                history_invalid,
                path_tracing_max_distance,
            ],
            previous_camera_position: [
                self.previous_camera_position[0],
                self.previous_camera_position[1],
                self.previous_camera_position[2],
                0.0,
            ],
            albedo_mip_level,
            mob_shadow_disc_count: 0,
            surface_cache_globals_address,
            light_state_address: light_addresses[0],
            light_instances_address: light_addresses[1],
            dynamic_entity_lights_address: light_addresses[2],
            light_id_table_address: light_addresses[3],
            light_grid_headers_address: light_addresses[4],
            light_grid_indices_address: light_addresses[5],
            di_reservoirs_a_address: light_addresses[6],
            di_reservoirs_b_address: light_addresses[7],
            inv_view_projection_matrix: inv_view_projection.to_cols_array_2d(),
            prev_inv_view_projection_matrix: self.previous_inv_view_projection.to_cols_array_2d(),
            wf_ray_queue_address: wf_addresses[0],
            wf_hit_queue_address: wf_addresses[1],
            wf_shadow_queue_address: wf_addresses[2],
            wf_counters_address: wf_addresses[3],
            gi_reservoirs_a_address: self
                .gi_reservoirs_a
                .as_ref()
                .map_or(0, |buffer| buffer.device_address(gpu)),
            gi_reservoirs_b_address: self
                .gi_reservoirs_b
                .as_ref()
                .map_or(0, |buffer| buffer.device_address(gpu)),
            gi_reservoirs_temp_address,
            mob_shadow_discs_address: 0,
            fluid_globals_address: 0,
            sky_exposure_address,
            subvoxel_globals_address: 0,
            di_tile_activity_address,
        };
        unsafe {
            let dst = voxel_gpu
                .rt_globals_ubo
                .mapped_ptr
                .add((frame_slot as usize) * (voxel_gpu.rt_globals_alignment as usize))
                as *mut RtGlobals;
            *dst = globals;
        }
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        if let Some(mut b) = self.gi_reservoirs_b.take() {
            b.destroy(gpu);
        }
        if let Some(mut a) = self.gi_reservoirs_a.take() {
            a.destroy(gpu);
        }
        unsafe {
            for pipeline in &mut self.denoise_pipelines {
                if *pipeline != vk::Pipeline::null() {
                    gpu.device.destroy_pipeline(*pipeline, None);
                    *pipeline = vk::Pipeline::null();
                }
            }
            if self.sun_shadow_pipeline != vk::Pipeline::null() {
                gpu.device.destroy_pipeline(self.sun_shadow_pipeline, None);
                self.sun_shadow_pipeline = vk::Pipeline::null();
            }
            let wf_pipelines = [
                &mut self.gi_spatial_visibility_pipeline,
                &mut self.wf_finalize_spatial_pipeline,
                &mut self.gi_restir_spatial_pipeline,
                &mut self.gi_restir_temporal_pipeline,
                &mut self.wf_shadow_traverse_pipeline,
                &mut self.wf_finalize_shadow_pipeline,
                &mut self.wf_hit_shade_pipeline,
                &mut self.wf_finalize_hit_pipeline,
                &mut self.wf_intersect_pipeline,
                &mut self.wf_finalize_ray_pipeline,
                &mut self.wf_raygen_pipeline,
            ];
            for pipeline in wf_pipelines {
                if *pipeline != vk::Pipeline::null() {
                    gpu.device.destroy_pipeline(*pipeline, None);
                    *pipeline = vk::Pipeline::null();
                }
            }
            if self.wf_shader_module != vk::ShaderModule::null() {
                gpu.device.destroy_shader_module(self.wf_shader_module, None);
                self.wf_shader_module = vk::ShaderModule::null();
            }
            if self.rt_shader_module != vk::ShaderModule::null() {
                gpu.device.destroy_shader_module(self.rt_shader_module, None);
                self.rt_shader_module = vk::ShaderModule::null();
            }
        }
    }
}

fn gi_feature_flags(features: &RenderFeatureSettings) -> u32 {
    let mut flags = 0u32;
    if features.gi_active() {
        flags |= RT_FLAG_GI_ENABLED;
    }
    if features.gi_wavefront_restir_active() && features.gi_quality == GiQuality::Reduced {
        flags |= RT_FLAG_GI_REDUCED;
    }
    flags
}

fn create_gi_reservoir_buffers(
    gpu: &GpuContext,
    one_time_cmd: vk::CommandBuffer,
    extent: vk::Extent2D,
) -> ash::prelude::VkResult<(GpuBuffer, GpuBuffer)> {
    let half_width = extent.width.max(1).div_ceil(2) as u64;
    let height = extent.height.max(1) as u64;
    let byte_size = (half_width * height * (size_of::<GiReservoir>() as u64)).max(64);
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
        | vk::BufferUsageFlags::TRANSFER_DST;
    let reservoirs_a = GpuBuffer::create_screen(gpu, byte_size, usage)?;
    let reservoirs_b = GpuBuffer::create_screen(gpu, byte_size, usage)?;
    submit_one_time_graphics(gpu, one_time_cmd, |device, cmd| unsafe {
        device.cmd_fill_buffer(cmd, reservoirs_a.handle, 0, byte_size, 0);
        device.cmd_fill_buffer(cmd, reservoirs_b.handle, 0, byte_size, 0);
    })?;
    Ok((reservoirs_a, reservoirs_b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_gi_bit_follows_wavefront_quality() {
        let mut features = RenderFeatureSettings::default();
        assert_eq!(gi_feature_flags(&features), RT_FLAG_GI_ENABLED);
        features.gi_quality = GiQuality::Reduced;
        assert_eq!(
            gi_feature_flags(&features),
            RT_FLAG_GI_ENABLED | RT_FLAG_GI_REDUCED
        );
        features.gi_mode = crate::config::GiMode::SurfaceCacheGi;
        assert_eq!(gi_feature_flags(&features), RT_FLAG_GI_ENABLED);
        let other_bits = RT_FLAG_GI_ENABLED
            | (3 << RT_FLAG_DEBUG_VIEW_SHIFT)
            | RT_FLAG_HISTORY_VALID
            | RT_FLAG_HISTORY_INDEX;
        assert_eq!(RT_FLAG_GI_REDUCED & other_bits, 0);
    }
}
