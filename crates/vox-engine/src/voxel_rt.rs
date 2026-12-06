use std::path::Path;

use ash::vk;
use glam::Mat4;

use crate::config::Config;
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_gpu_pipelines::{create_compute_pipeline, load_shader_module};
use crate::voxel_types::{CHUNK_SIZE, RtGlobals};
use crate::vulkan::{GpuContext, GpuImage, submit_one_time_graphics};

pub const RT_HDR_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
pub const RT_CAMERA_CUT_DISTANCE_SQUARED: f32 = 16.0 * 16.0;
const RT_ACCUMULATION_ALPHA: f32 = 0.08;
const RT_SECONDARY_T_MAX: f32 = 48.0;
const RT_FLAG_GI_ENABLED: u32 = 1 << 0;
const RT_FLAG_DEBUG_VIEW_SHIFT: u32 = 1;
const RT_FLAG_HISTORY_VALID: u32 = 1 << 3;

pub struct VoxelRt {
    pub shader_module: vk::ShaderModule,
    pub rt_trace_pipeline: vk::Pipeline,
    pub accumulate_pipelines: [vk::Pipeline; 2],
    pub denoise_pipelines: [vk::Pipeline; 6],
    pub history_a: GpuImage,
    pub history_b: GpuImage,
    pub gi_enabled: bool,
    pub gi_debug_view: u32,
    pub history_valid: bool,
    pub history_index: u32,
    pub previous_view_projection: Mat4,
    pub previous_camera_position: [f32; 3],
}

impl VoxelRt {
    pub fn create(
        gpu: &GpuContext,
        shader_dir: &Path,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<Self> {
        let shader_module = load_shader_module(&gpu.device, &shader_dir.join("rt.spv"))?;
        let rt_trace_pipeline = create_compute_pipeline(gpu, shader_module, c"rt_trace")?;
        let accumulate_pipelines = [
            create_compute_pipeline(gpu, shader_module, c"rt_accumulate_a")?,
            create_compute_pipeline(gpu, shader_module, c"rt_accumulate_b")?,
        ];
        let denoise_pipelines = [
            create_compute_pipeline(gpu, shader_module, c"rt_denoise_b1")?,
            create_compute_pipeline(gpu, shader_module, c"rt_denoise_b2")?,
            create_compute_pipeline(gpu, shader_module, c"rt_denoise_b3")?,
            create_compute_pipeline(gpu, shader_module, c"rt_denoise_a1")?,
            create_compute_pipeline(gpu, shader_module, c"rt_denoise_a2")?,
            create_compute_pipeline(gpu, shader_module, c"rt_denoise_a3")?,
        ];

        let (history_a, history_b) = create_history_images(gpu, one_time_cmd, extent)?;

        Ok(Self {
            shader_module,
            rt_trace_pipeline,
            accumulate_pipelines,
            denoise_pipelines,
            history_a,
            history_b,
            gi_enabled: true,
            gi_debug_view: 0,
            history_valid: false,
            history_index: 0,
            previous_view_projection: Mat4::IDENTITY,
            previous_camera_position: [0.0; 3],
        })
    }

    pub fn recreate_history(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<()> {
        self.history_b.destroy(gpu);
        self.history_a.destroy(gpu);
        let (a, b) = create_history_images(gpu, one_time_cmd, extent)?;
        self.history_a = a;
        self.history_b = b;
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

    pub fn update_globals(
        &self,
        voxel_gpu: &VoxelGpu,
        config: &Config,
        frame_slot: u32,
        extent: vk::Extent2D,
        tick: u64,
        light_addresses: [u64; 8],
    ) {
        let mut flags = 0u32;
        if self.gi_enabled {
            flags |= RT_FLAG_GI_ENABLED;
        }
        flags |= (self.gi_debug_view & 3) << RT_FLAG_DEBUG_VIEW_SHIFT;
        if self.history_valid {
            flags |= RT_FLAG_HISTORY_VALID;
        }
        let history_invalid = if self.history_valid { 0.0 } else { 1.0 };
        let path_tracing_max_distance = (config.path_tracing_radius * (CHUNK_SIZE as u32)) as f32;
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
            padding_0: 0,
            padding_1: 0,
            padding_2: 0,
            light_state_address: light_addresses[0],
            light_instances_address: light_addresses[1],
            dynamic_entity_lights_address: light_addresses[2],
            light_id_table_address: light_addresses[3],
            light_grid_headers_address: light_addresses[4],
            light_grid_indices_address: light_addresses[5],
            di_reservoirs_a_address: light_addresses[6],
            di_reservoirs_b_address: light_addresses[7],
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
        self.history_b.destroy(gpu);
        self.history_a.destroy(gpu);
        unsafe {
            for pipeline in &mut self.denoise_pipelines {
                if *pipeline != vk::Pipeline::null() {
                    gpu.device.destroy_pipeline(*pipeline, None);
                    *pipeline = vk::Pipeline::null();
                }
            }
            for pipeline in &mut self.accumulate_pipelines {
                if *pipeline != vk::Pipeline::null() {
                    gpu.device.destroy_pipeline(*pipeline, None);
                    *pipeline = vk::Pipeline::null();
                }
            }
            if self.rt_trace_pipeline != vk::Pipeline::null() {
                gpu.device.destroy_pipeline(self.rt_trace_pipeline, None);
                self.rt_trace_pipeline = vk::Pipeline::null();
            }
            if self.shader_module != vk::ShaderModule::null() {
                gpu.device.destroy_shader_module(self.shader_module, None);
                self.shader_module = vk::ShaderModule::null();
            }
        }
    }
}

fn create_history_images(
    gpu: &GpuContext,
    one_time_cmd: vk::CommandBuffer,
    extent: vk::Extent2D,
) -> ash::prelude::VkResult<(GpuImage, GpuImage)> {
    let width = extent.width.max(1);
    let height = extent.height.max(1);
    let usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_DST;
    let history_a = GpuImage::create_2d(
        gpu,
        width,
        height,
        RT_HDR_FORMAT,
        usage,
        vk::ImageAspectFlags::COLOR,
    )?;
    let history_b = GpuImage::create_2d(
        gpu,
        width,
        height,
        RT_HDR_FORMAT,
        usage,
        vk::ImageAspectFlags::COLOR,
    )?;

    let range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .base_mip_level(0)
        .level_count(1)
        .base_array_layer(0)
        .layer_count(1);
    submit_one_time_graphics(gpu, one_time_cmd, |device, cmd| {
        let to_clear = [
            vk::ImageMemoryBarrier2::default()
                .image(history_a.image)
                .subresource_range(range)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE),
            vk::ImageMemoryBarrier2::default()
                .image(history_b.image)
                .subresource_range(range)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE),
        ];
        let dep_in = vk::DependencyInfo::default().image_memory_barriers(&to_clear);
        let zero = vk::ClearColorValue {
            float32: [0.0, 0.0, 0.0, 0.0],
        };
        let to_general = [
            vk::ImageMemoryBarrier2::default()
                .image(history_a.image)
                .subresource_range(range)
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(
                    vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                ),
            vk::ImageMemoryBarrier2::default()
                .image(history_b.image)
                .subresource_range(range)
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(
                    vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                ),
        ];
        let dep_out = vk::DependencyInfo::default().image_memory_barriers(&to_general);
        unsafe {
            device.cmd_pipeline_barrier2(cmd, &dep_in);
            device.cmd_clear_color_image(
                cmd,
                history_a.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &zero,
                &[range],
            );
            device.cmd_clear_color_image(
                cmd,
                history_b.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &zero,
                &[range],
            );
            device.cmd_pipeline_barrier2(cmd, &dep_out);
        }
    })?;
    Ok((history_a, history_b))
}
