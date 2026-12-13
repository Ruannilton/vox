use std::mem::size_of;

use ash::vk;
use glam::Mat4;
use tracing::error;
use vox_framegraph::{
    CompileError, ExecutorHooks, FrameGraph, QueueType, ResourceUsage, push_descriptors,
};

use crate::config::Config;
use crate::voxel_engine::WorldSnapshotMeta;
use crate::voxel_entity_light::VoxelEntityLight;
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_gpu_pipelines::{RT_GBUFFER0_FORMAT, RT_GBUFFER1_FORMAT, RT_GBUFFER2_FORMAT};
use crate::voxel_hiz::VoxelHiZ;
use crate::voxel_light::update_light_globals;
use crate::voxel_rt::{RT_CAMERA_CUT_DISTANCE_SQUARED, RT_HDR_FORMAT, VoxelRt};
use crate::voxel_types::{
    COARSE_WORK_QUEUE_STATE_WORDS, ENTITY_LIGHT_GRID_CELL_COUNT,
    FRAME_PUSH_BINDING_DIRECT_FILTERED, FRAME_PUSH_BINDING_DIRECT_RADIANCE,
    FRAME_PUSH_BINDING_FILTERED_OUT, FRAME_PUSH_BINDING_GBUFFER0, FRAME_PUSH_BINDING_GBUFFER1,
    FRAME_PUSH_BINDING_GBUFFER2, FRAME_PUSH_BINDING_HISTORY_A, FRAME_PUSH_BINDING_HISTORY_B,
    FRAME_PUSH_BINDING_HIZ_GLOBALS, FRAME_PUSH_BINDING_HIZ_PYRAMID,
    FRAME_PUSH_BINDING_PREV_GBUFFER0, FRAME_PUSH_BINDING_PREV_GBUFFER1,
    FRAME_PUSH_BINDING_RADIANCE, FRAME_PUSH_BINDING_RT_GLOBALS, HIZ_P2_INDIRECT_X_WORD, HIZ_REJECTED_STATE_WORDS, HiZGlobals,
    LIGHT_ID_TABLE_CAPACITY, LIGHT_STATE_WORDS_PER_FRAME, MAX_EDIT_JOBS_PER_FLUSH, RtGlobals,
    VoxelPushConstants, WORK_QUEUE_INDIRECT_X_WORD, WORK_QUEUE_STATE_WORDS,
};
use crate::vulkan::{GpuContext, GpuImage, submit_one_time_graphics};

const HIZ_REJECTED_INDIRECT_X_WORD: usize = 1;

pub const TELEMETRY_TAG_NONE: u32 = 0;
pub const TELEMETRY_TAG_APPLY_EDITS: u32 = 1;
pub const TELEMETRY_TAG_BUILD_WORK_QUEUE: u32 = 2;
pub const TELEMETRY_TAG_FINALIZE_WORK_QUEUE: u32 = 3;
pub const TELEMETRY_TAG_DRAW_MESH_P1: u32 = 4;
pub const TELEMETRY_TAG_DRAW_MESH_P2: u32 = 5;
pub const TELEMETRY_TAG_LOD_WQ_BEGIN: u32 = 7;
pub const TELEMETRY_TAG_LOD_WQ_END: u32 = 8;
pub const TELEMETRY_TAG_HEAVY_WQ_BEGIN: u32 = 9;
pub const TELEMETRY_TAG_HEAVY_WQ_END: u32 = 10;
pub const TELEMETRY_TAG_HIZ_BUILD_P1: u32 = 11;
pub const TELEMETRY_TAG_HIZ_BUILD_P2: u32 = 12;
pub const TELEMETRY_TAG_ENTITY_LIGHT_CLEAR: u32 = 13;
pub const TELEMETRY_TAG_LIGHT_COLLECT_EMITTERS: u32 = 14;
pub const TELEMETRY_TAG_LIGHT_GRID_COUNT: u32 = 15;
pub const TELEMETRY_TAG_LIGHT_GRID_ALLOCATE: u32 = 16;
pub const TELEMETRY_TAG_LIGHT_GRID_SCATTER: u32 = 17;
pub const TELEMETRY_TAG_DIRECT_INITIAL_TEMPORAL: u32 = 18;
pub const TELEMETRY_TAG_DIRECT_SPATIAL: u32 = 19;
pub const TELEMETRY_TAG_DIRECT_ATROUS_BEGIN: u32 = 20;
pub const TELEMETRY_TAG_DIRECT_ATROUS_END: u32 = 21;
pub const TELEMETRY_TAG_RT_TRACE: u32 = 22;
pub const TELEMETRY_TAG_RT_ACCUMULATE: u32 = 23;
pub const TELEMETRY_TAG_RT_DENOISE_BEGIN: u32 = 24;
pub const TELEMETRY_TAG_RT_DENOISE_END: u32 = 25;
pub const TELEMETRY_TAG_COMPOSITE: u32 = 26;
pub const TELEMETRY_TAG_UI_PASS: u32 = 27;

const ENTITY_LIGHT_COLLECT_GRID_X: u32 = 19;
const ENTITY_LIGHT_COLLECT_GRID_Y: u32 = 11;
const ENTITY_LIGHT_COLLECT_GRID_Z: u32 = 19;
const ENTITY_LIGHT_ALLOCATE_GROUPS: u32 = 512;

pub struct RenderTargets {
    pub extent: vk::Extent2D,
    pub depth_buffer: GpuImage,
    pub gbuffer0: [GpuImage; 2],
    pub gbuffer1: [GpuImage; 2],
    pub gbuffer2: GpuImage,
    pub rt_radiance: GpuImage,
    pub rt_filtered_output: GpuImage,
    pub direct_radiance: GpuImage,
    pub direct_filtered: GpuImage,
}

pub struct WorldFrameInput<'a> {
    pub gpu: &'a GpuContext,
    pub voxel_gpu: &'a VoxelGpu,
    pub voxel_hiz: &'a mut VoxelHiZ,
    pub entity_light: &'a mut VoxelEntityLight,
    pub voxel_rt: &'a mut VoxelRt,
    pub render_targets: &'a RenderTargets,
    pub config: &'a Config,
    pub command_buffer: vk::CommandBuffer,
    pub frame_index: u32,
    pub swapchain_image: vk::Image,
    pub swapchain_view: vk::ImageView,
    pub swapchain_format: vk::Format,
    pub extent: vk::Extent2D,
    pub camera_position: [f32; 3],
    pub view_projection: Mat4,
    pub snapshot: WorldSnapshotMeta,
    pub edit_job_count: u32,
    pub debug_light_mode: u32,
    pub torch_enabled: bool,
    pub tick: u64,
    pub current_time_seconds: f32,
}

impl RenderTargets {
    pub fn create(
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<Self> {
        let width = extent.width.max(1);
        let height = extent.height.max(1);

        let depth_buffer = GpuImage::create_2d(
            gpu,
            width,
            height,
            gpu.depth_format,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::DEPTH,
        )?;
        let gbuffer_usage = vk::ImageUsageFlags::COLOR_ATTACHMENT
            | vk::ImageUsageFlags::STORAGE
            | vk::ImageUsageFlags::TRANSFER_DST;
        let gbuffer0 = [
            GpuImage::create_2d(
                gpu,
                width,
                height,
                RT_GBUFFER0_FORMAT,
                gbuffer_usage,
                vk::ImageAspectFlags::COLOR,
            )?,
            GpuImage::create_2d(
                gpu,
                width,
                height,
                RT_GBUFFER0_FORMAT,
                gbuffer_usage,
                vk::ImageAspectFlags::COLOR,
            )?,
        ];
        let gbuffer1 = [
            GpuImage::create_2d(
                gpu,
                width,
                height,
                RT_GBUFFER1_FORMAT,
                gbuffer_usage,
                vk::ImageAspectFlags::COLOR,
            )?,
            GpuImage::create_2d(
                gpu,
                width,
                height,
                RT_GBUFFER1_FORMAT,
                gbuffer_usage,
                vk::ImageAspectFlags::COLOR,
            )?,
        ];
        let gbuffer2 = GpuImage::create_2d(
            gpu,
            width,
            height,
            RT_GBUFFER2_FORMAT,
            gbuffer_usage,
            vk::ImageAspectFlags::COLOR,
        )?;
        let hdr_usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_DST;
        let rt_radiance = GpuImage::create_2d(
            gpu,
            width,
            height,
            RT_HDR_FORMAT,
            hdr_usage,
            vk::ImageAspectFlags::COLOR,
        )?;
        let rt_filtered_output = GpuImage::create_2d(
            gpu,
            width,
            height,
            RT_HDR_FORMAT,
            hdr_usage,
            vk::ImageAspectFlags::COLOR,
        )?;
        let direct_radiance = GpuImage::create_2d(
            gpu,
            width,
            height,
            RT_HDR_FORMAT,
            hdr_usage,
            vk::ImageAspectFlags::COLOR,
        )?;
        let direct_filtered = GpuImage::create_2d(
            gpu,
            width,
            height,
            RT_HDR_FORMAT,
            hdr_usage,
            vk::ImageAspectFlags::COLOR,
        )?;

        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1);
        submit_one_time_graphics(gpu, one_time_cmd, |device, cmd| {
            let images = [
                gbuffer0[0].image,
                gbuffer0[1].image,
                gbuffer1[0].image,
                gbuffer1[1].image,
                rt_radiance.image,
                rt_filtered_output.image,
                direct_radiance.image,
                direct_filtered.image,
            ];
            let to_clear: Vec<vk::ImageMemoryBarrier2<'_>> = images
                .iter()
                .map(|&image| {
                    vk::ImageMemoryBarrier2::default()
                        .image(image)
                        .subresource_range(range)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
                        .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                })
                .collect();
            let dep_in = vk::DependencyInfo::default().image_memory_barriers(&to_clear);
            let zero = vk::ClearColorValue {
                float32: [0.0, 0.0, 0.0, 0.0],
            };
            let to_general: Vec<vk::ImageMemoryBarrier2<'_>> = images
                .iter()
                .map(|&image| {
                    vk::ImageMemoryBarrier2::default()
                        .image(image)
                        .subresource_range(range)
                        .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .new_layout(vk::ImageLayout::GENERAL)
                        .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
                        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                        .dst_access_mask(
                            vk::AccessFlags2::SHADER_STORAGE_READ
                                | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                        )
                })
                .collect();
            let dep_out = vk::DependencyInfo::default().image_memory_barriers(&to_general);
            unsafe {
                device.cmd_pipeline_barrier2(cmd, &dep_in);
                for &image in &images {
                    device.cmd_clear_color_image(
                        cmd,
                        image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        &zero,
                        &[range],
                    );
                }
                device.cmd_pipeline_barrier2(cmd, &dep_out);
            }
        })?;

        Ok(Self {
            extent: vk::Extent2D { width, height },
            depth_buffer,
            gbuffer0,
            gbuffer1,
            gbuffer2,
            rt_radiance,
            rt_filtered_output,
            direct_radiance,
            direct_filtered,
        })
    }

    pub fn recreate(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<()> {
        self.destroy(gpu);
        *self = Self::create(gpu, one_time_cmd, extent)?;
        Ok(())
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        self.direct_filtered.destroy(gpu);
        self.direct_radiance.destroy(gpu);
        self.rt_filtered_output.destroy(gpu);
        self.rt_radiance.destroy(gpu);
        self.gbuffer2.destroy(gpu);
        self.gbuffer1[1].destroy(gpu);
        self.gbuffer1[0].destroy(gpu);
        self.gbuffer0[1].destroy(gpu);
        self.gbuffer0[0].destroy(gpu);
        self.depth_buffer.destroy(gpu);
    }
}

pub fn record_world_and_ui_frame<F>(
    input: &mut WorldFrameInput<'_>,
    hooks: &mut ExecutorHooks<'_>,
    record_ui: F,
) -> bool
where
    F: FnOnce(&ash::Device, vk::CommandBuffer) + 'static,
{
    let _render_zone = vox_tracy::zone_span("render_frame");
    let frame_slot = input.frame_index % input.config.frames_in_flight;
    let visible_count = input.snapshot.visible_count;
    let coarse_visible_count = input.snapshot.coarse_visible_count;
    let has_world = visible_count > 0 || coarse_visible_count > 0;

    if !input.config.occlusion_hiz {
        input.voxel_hiz.hiz_valid = false;
    } else if input.voxel_hiz.hiz_valid {
        let dx = input.camera_position[0] - input.voxel_hiz.previous_camera_position[0];
        let dy = input.camera_position[1] - input.voxel_hiz.previous_camera_position[1];
        let dz = input.camera_position[2] - input.voxel_hiz.previous_camera_position[2];
        if dx * dx + dy * dy + dz * dz > RT_CAMERA_CUT_DISTANCE_SQUARED {
            input.voxel_hiz.hiz_valid = false;
        }
    }
    let hiz_active = input.config.occlusion_hiz && input.voxel_hiz.hiz_valid;
    let gi_active = input.voxel_rt.gi_enabled && input.config.path_tracing_radius > 0;

    if has_world {
        input.voxel_rt.check_camera_cut(input.camera_position);
    }

    update_light_globals(
        input.voxel_gpu,
        input.entity_light,
        input.config,
        frame_slot,
        input.camera_position,
        input.debug_light_mode,
        input.torch_enabled,
        input.snapshot.light_grid_min,
        input.snapshot.publish_id > 0,
        input.extent,
        input.tick,
        input.current_time_seconds,
    );

    input.voxel_hiz.update_globals(
        input.voxel_gpu,
        frame_slot,
        hiz_active,
        input.gpu.device_sampler_filter_minmax_supported,
        input.extent,
    );
    let light_addresses = input.entity_light.light_addresses(input.gpu, frame_slot);
    input.voxel_rt.update_globals(
        input.voxel_gpu,
        input.config,
        frame_slot,
        input.extent,
        input.tick,
        light_addresses,
    );

    let highlight_offset = (input.voxel_gpu.target_highlight_alignment as u32) * frame_slot;
    let light_offset = (input.voxel_gpu.light_globals_alignment as u32) * frame_slot;
    let dynamic_offsets = [highlight_offset, light_offset];
    let rt_globals_offset = (frame_slot as vk::DeviceSize) * input.voxel_gpu.rt_globals_alignment;
    let hiz_globals_offset = (frame_slot as vk::DeviceSize) * input.voxel_gpu.hiz_globals_alignment;

    let push_constants = VoxelPushConstants {
        view_projection_matrix: input.view_projection.to_cols_array_2d(),
        camera_position: input.camera_position,
        visible_chunk_offset: frame_slot * input.config.visible_capacity,
        batch_job_offset: frame_slot * input.config.coarse_visible_capacity,
        edit_job_offset: frame_slot * (MAX_EDIT_JOBS_PER_FLUSH as u32),
        visible_chunk_capacity: input.config.visible_capacity,
        stamp_job_count: 0,
    };
    let coarse_push_constants = VoxelPushConstants {
        view_projection_matrix: input.view_projection.to_cols_array_2d(),
        camera_position: input.camera_position,
        visible_chunk_offset: 0,
        batch_job_offset: frame_slot * input.config.coarse_visible_capacity,
        edit_job_offset: frame_slot * input.config.coarse_work_queue_slot_words,
        visible_chunk_capacity: input.config.coarse_visible_capacity,
        stamp_job_count: 0,
    };

    let state_offset = (frame_slot as u64)
        * (input.config.work_queue_slot_words as u64)
        * (size_of::<u32>() as u64);
    let heavy_state_offset =
        (frame_slot as u64) * (WORK_QUEUE_STATE_WORDS as u64) * (size_of::<u32>() as u64);
    let coarse_state_offset = (frame_slot as u64)
        * (input.config.coarse_work_queue_slot_words as u64)
        * (size_of::<u32>() as u64);
    let entity_light_state_offset =
        (frame_slot as u64) * (LIGHT_STATE_WORDS_PER_FRAME as u64) * (size_of::<u32>() as u64);
    let entity_light_state_bytes = (LIGHT_STATE_WORDS_PER_FRAME as u64) * (size_of::<u32>() as u64);

    let screen_extent = vk::Extent3D {
        width: input.extent.width.max(1),
        height: input.extent.height.max(1),
        depth: 1,
    };
    let hiz_extent = vk::Extent3D {
        width: input.voxel_hiz.pyramid_width.max(1),
        height: input.voxel_hiz.pyramid_height.max(1),
        depth: 1,
    };

    let rt_history_index = input.voxel_rt.history_index;
    let (history_in_img, history_in_view, history_out_img, history_out_view) =
        if rt_history_index == 0 {
            (
                input.voxel_rt.history_a.image,
                input.voxel_rt.history_a.view,
                input.voxel_rt.history_b.image,
                input.voxel_rt.history_b.view,
            )
        } else {
            (
                input.voxel_rt.history_b.image,
                input.voxel_rt.history_b.view,
                input.voxel_rt.history_a.image,
                input.voxel_rt.history_a.view,
            )
        };

    let rejected_frame = &input.voxel_hiz.rejected_frames[frame_slot as usize];
    let entity_frame = &input.entity_light.frame_buffers[frame_slot as usize];

    let mut graph = FrameGraph::begin_frame(false);
    let mut occupancy_pool = graph.import_buffer(
        "occupancy_pool",
        input.voxel_gpu.occupancy_pool.handle,
        input.voxel_gpu.occupancy_pool.size,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut material_plane_pool = graph.import_buffer(
        "material_plane_pool",
        input.voxel_gpu.material_plane_pool.handle,
        input.voxel_gpu.material_plane_pool.size,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut chunk_headers = graph.import_buffer(
        "chunk_headers",
        input.voxel_gpu.chunk_headers.handle,
        input.voxel_gpu.chunk_headers.size,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let special_voxel_records = graph.import_buffer(
        "special_voxel_records",
        input.voxel_gpu.special_voxel_records.handle,
        input.voxel_gpu.special_voxel_records.size,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let chunk_emitter_masks = graph.import_buffer(
        "chunk_emitter_masks",
        input.voxel_gpu.chunk_emitter_masks.handle,
        input.voxel_gpu.chunk_emitter_masks.size,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let edit_results = graph.import_buffer(
        "edit_results",
        input.voxel_gpu.edit_results.handle,
        input.voxel_gpu.edit_results.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut work_queue = graph.import_buffer(
        "work_queue",
        input.voxel_gpu.work_queue.handle,
        input.voxel_gpu.work_queue.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut coarse_work_queue = graph.import_buffer(
        "coarse_work_queue",
        input.voxel_gpu.coarse_work_queue.handle,
        input.voxel_gpu.coarse_work_queue.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut heavy_queue_state = graph.import_buffer(
        "heavy_queue_state",
        input.voxel_gpu.heavy_queue_state.handle,
        input.voxel_gpu.heavy_queue_state.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut heavy_queue_items = graph.import_buffer(
        "heavy_queue_items",
        input.voxel_gpu.heavy_queue_items.handle,
        input.voxel_gpu.heavy_queue_items.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let heavy_queue_readback = graph.import_buffer(
        "heavy_queue_readback",
        input.voxel_gpu.heavy_queue_readback.handle,
        input.voxel_gpu.heavy_queue_readback.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );

    let mut rejected_full_chunks = graph.import_buffer(
        "rejected_full_chunks",
        rejected_frame.full_chunks.handle,
        rejected_frame.full_chunks.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut rejected_full_bricks = graph.import_buffer(
        "rejected_full_bricks",
        rejected_frame.full_bricks.handle,
        rejected_frame.full_bricks.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut rejected_coarse_chunks = graph.import_buffer(
        "rejected_coarse_chunks",
        rejected_frame.coarse_chunks.handle,
        rejected_frame.coarse_chunks.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut rejected_coarse_regions = graph.import_buffer(
        "rejected_coarse_regions",
        rejected_frame.coarse_regions.handle,
        rejected_frame.coarse_regions.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut rejected_heavy_chunks = graph.import_buffer(
        "rejected_heavy_chunks",
        rejected_frame.heavy_chunks.handle,
        rejected_frame.heavy_chunks.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut rejected_heavy_items = graph.import_buffer(
        "rejected_heavy_items",
        rejected_frame.heavy_items.handle,
        rejected_frame.heavy_items.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );

    let mut entity_light_state = graph.import_buffer(
        "entity_light_state",
        input.entity_light.light_state.handle,
        input.entity_light.light_state.size,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let entity_light_readback = graph.import_buffer(
        "entity_light_readback",
        input.entity_light.light_state_readback.handle,
        input.entity_light.light_state_readback.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut entity_light_instances = graph.import_buffer(
        "entity_light_instances",
        entity_frame.instances.handle,
        entity_frame.instances.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut entity_light_id_table = graph.import_buffer(
        "entity_light_id_table",
        entity_frame.id_table.handle,
        entity_frame.id_table.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut entity_light_grid_headers = graph.import_buffer(
        "entity_light_grid_headers",
        entity_frame.grid_headers.handle,
        entity_frame.grid_headers.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut entity_light_grid_indices = graph.import_buffer(
        "entity_light_grid_indices",
        entity_frame.grid_indices.handle,
        entity_frame.grid_indices.size,
        vk::PipelineStageFlags2::TOP_OF_PIPE,
    );
    let mut di_reservoirs_a = graph.import_buffer(
        "di_reservoirs_a",
        input.entity_light.di_reservoirs_a.handle,
        input.entity_light.di_reservoirs_a.size,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut di_reservoirs_b = graph.import_buffer(
        "di_reservoirs_b",
        input.entity_light.di_reservoirs_b.handle,
        input.entity_light.di_reservoirs_b.size,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );

    let mut hiz_pyramid = graph.import_image(
        "hiz_pyramid",
        input.voxel_hiz.pyramid_image.image,
        input.voxel_hiz.pyramid_image.view,
        vk::Format::R32_SFLOAT,
        hiz_extent,
        vk::ImageAspectFlags::COLOR,
        input.voxel_hiz.pyramid_current_layout,
        input.voxel_hiz.pyramid_mip_levels.max(1),
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut depth_buffer = graph.import_image(
        "depth_buffer",
        input.render_targets.depth_buffer.image,
        input.render_targets.depth_buffer.view,
        input.gpu.depth_format,
        screen_extent,
        vk::ImageAspectFlags::DEPTH,
        vk::ImageLayout::UNDEFINED,
        1,
        1,
        vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
            | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
    );
    let gbuffer_current = (rt_history_index as usize) & 1;
    let gbuffer_previous = 1 - gbuffer_current;
    let mut gbuffer0 = graph.import_image(
        "gbuffer0",
        input.render_targets.gbuffer0[gbuffer_current].image,
        input.render_targets.gbuffer0[gbuffer_current].view,
        RT_GBUFFER0_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::UNDEFINED,
        1,
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER
            | vk::PipelineStageFlags2::FRAGMENT_SHADER
            | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
    );
    let mut gbuffer1 = graph.import_image(
        "gbuffer1",
        input.render_targets.gbuffer1[gbuffer_current].image,
        input.render_targets.gbuffer1[gbuffer_current].view,
        RT_GBUFFER1_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::UNDEFINED,
        1,
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER
            | vk::PipelineStageFlags2::FRAGMENT_SHADER
            | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
    );
    let prev_gbuffer0 = graph.import_image(
        "prev_gbuffer0",
        input.render_targets.gbuffer0[gbuffer_previous].image,
        input.render_targets.gbuffer0[gbuffer_previous].view,
        RT_GBUFFER0_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::GENERAL,
        1,
        1,
        vk::PipelineStageFlags2::FRAGMENT_SHADER | vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let prev_gbuffer1 = graph.import_image(
        "prev_gbuffer1",
        input.render_targets.gbuffer1[gbuffer_previous].image,
        input.render_targets.gbuffer1[gbuffer_previous].view,
        RT_GBUFFER1_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::GENERAL,
        1,
        1,
        vk::PipelineStageFlags2::FRAGMENT_SHADER | vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut gbuffer2 = graph.import_image(
        "gbuffer2",
        input.render_targets.gbuffer2.image,
        input.render_targets.gbuffer2.view,
        RT_GBUFFER2_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::UNDEFINED,
        1,
        1,
        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
    );
    let mut rt_radiance = graph.import_image(
        "rt_radiance",
        input.render_targets.rt_radiance.image,
        input.render_targets.rt_radiance.view,
        RT_HDR_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::GENERAL,
        1,
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut rt_history_in = graph.import_image(
        "rt_history_in",
        history_in_img,
        history_in_view,
        RT_HDR_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::GENERAL,
        1,
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut rt_history_out = graph.import_image(
        "rt_history_out",
        history_out_img,
        history_out_view,
        RT_HDR_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::GENERAL,
        1,
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut rt_filtered_output = graph.import_image(
        "rt_filtered_output",
        input.render_targets.rt_filtered_output.image,
        input.render_targets.rt_filtered_output.view,
        RT_HDR_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::GENERAL,
        1,
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut direct_radiance = graph.import_image(
        "direct_radiance",
        input.render_targets.direct_radiance.image,
        input.render_targets.direct_radiance.view,
        RT_HDR_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::GENERAL,
        1,
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut direct_filtered = graph.import_image(
        "direct_filtered",
        input.render_targets.direct_filtered.image,
        input.render_targets.direct_filtered.view,
        RT_HDR_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::GENERAL,
        1,
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut swapchain = graph.import_image(
        "swapchain",
        input.swapchain_image,
        input.swapchain_view,
        input.swapchain_format,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::UNDEFINED,
        1,
        1,
        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
    );

    let gpu_ptr = input.gpu as *const GpuContext as usize;
    let voxel_gpu_ptr = input.voxel_gpu as *const VoxelGpu as usize;
    let hiz_ptr = &*input.voxel_hiz as *const VoxelHiZ as usize;
    let entity_light_ptr = &*input.entity_light as *const VoxelEntityLight as usize;
    let rt_ptr = &*input.voxel_rt as *const VoxelRt as usize;
    let targets_ptr = input.render_targets as *const RenderTargets as usize;
    let extent = input.extent;
    let edit_job_count = input.edit_job_count;
    let max_light_instances = input.config.max_light_instances;
    let dynamic_entity_count = input.entity_light.submitted_entity_count(frame_slot);
    let lighting_direct_restir = input.config.lighting_direct_restir;
    let occlusion_hiz = input.config.occlusion_hiz;

    if edit_job_count > 0 {
        let apply_edits = graph.add_pass(
            "apply_edits",
            QueueType::Graphics,
            Some(Box::new(move |device, cmd, _fg| {
                let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                dispatch_world_compute(
                    device,
                    cmd,
                    gpu,
                    voxel_gpu,
                    hiz,
                    dynamic_offsets,
                    hiz_globals_offset,
                    &push_constants,
                    voxel_gpu.edit_pipeline,
                    edit_job_count,
                );
            })),
            true,
            TELEMETRY_TAG_APPLY_EDITS,
        );
        occupancy_pool =
            graph.read_write(apply_edits, occupancy_pool, ResourceUsage::ComputeReadWrite);
        material_plane_pool = graph.read_write(
            apply_edits,
            material_plane_pool,
            ResourceUsage::ComputeReadWrite,
        );
        chunk_headers =
            graph.read_write(apply_edits, chunk_headers, ResourceUsage::ComputeReadWrite);
        let _ = graph.read_write(
            apply_edits,
            special_voxel_records,
            ResourceUsage::ComputeReadWrite,
        );
        let _ = graph.read_write(
            apply_edits,
            chunk_emitter_masks,
            ResourceUsage::ComputeReadWrite,
        );
        let _ = graph.read_write(apply_edits, edit_results, ResourceUsage::ComputeReadWrite);
    }

    if has_world {
        let clear_rejected = graph.add_pass(
            "clear_rejected_buffers",
            QueueType::Graphics,
            Some(Box::new(move |device, cmd, _fg| {
                let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                let frame = &hiz.rejected_frames[frame_slot as usize];
                let fill_bytes = (HIZ_REJECTED_STATE_WORDS * 4) as vk::DeviceSize;
                for handle in [
                    frame.full_chunks.handle,
                    frame.full_bricks.handle,
                    frame.coarse_chunks.handle,
                    frame.coarse_regions.handle,
                    frame.heavy_chunks.handle,
                    frame.heavy_items.handle,
                ] {
                    unsafe { device.cmd_fill_buffer(cmd, handle, 0, fill_bytes, 0) };
                }
            })),
            false,
            TELEMETRY_TAG_NONE,
        );
        rejected_full_chunks = graph.write(
            clear_rejected,
            rejected_full_chunks,
            ResourceUsage::TransferDst,
        );
        rejected_full_bricks = graph.write(
            clear_rejected,
            rejected_full_bricks,
            ResourceUsage::TransferDst,
        );
        rejected_coarse_chunks = graph.write(
            clear_rejected,
            rejected_coarse_chunks,
            ResourceUsage::TransferDst,
        );
        rejected_coarse_regions = graph.write(
            clear_rejected,
            rejected_coarse_regions,
            ResourceUsage::TransferDst,
        );
        rejected_heavy_chunks = graph.write(
            clear_rejected,
            rejected_heavy_chunks,
            ResourceUsage::TransferDst,
        );
        rejected_heavy_items = graph.write(
            clear_rejected,
            rejected_heavy_items,
            ResourceUsage::TransferDst,
        );

        if coarse_visible_count > 0 {
            let lod_clear = graph.add_pass(
                "lod_clear_work_queue",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    unsafe {
                        device.cmd_fill_buffer(
                            cmd,
                            voxel_gpu.coarse_work_queue.handle,
                            coarse_state_offset,
                            (COARSE_WORK_QUEUE_STATE_WORDS * 4) as vk::DeviceSize,
                            0,
                        );
                    }
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            coarse_work_queue =
                graph.write(lod_clear, coarse_work_queue, ResourceUsage::TransferDst);

            let lod_build = graph.add_pass(
                "lod_build_work_queue",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                    dispatch_world_compute(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        hiz,
                        dynamic_offsets,
                        hiz_globals_offset,
                        &coarse_push_constants,
                        voxel_gpu.coarse_build_queue_pipeline,
                        coarse_visible_count,
                    );
                })),
                false,
                TELEMETRY_TAG_LOD_WQ_BEGIN,
            );
            let _ = graph.read(lod_build, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(lod_build, chunk_headers, ResourceUsage::ComputeRead);
            let _ = graph.read(lod_build, hiz_pyramid, ResourceUsage::SampledRead);
            coarse_work_queue = graph.read_write(
                lod_build,
                coarse_work_queue,
                ResourceUsage::ComputeReadWrite,
            );
            rejected_coarse_chunks = graph.read_write(
                lod_build,
                rejected_coarse_chunks,
                ResourceUsage::ComputeReadWrite,
            );
            rejected_coarse_regions = graph.read_write(
                lod_build,
                rejected_coarse_regions,
                ResourceUsage::ComputeReadWrite,
            );

            let lod_finalize = graph.add_pass(
                "lod_finalize_work_queue",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                    dispatch_world_compute(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        hiz,
                        dynamic_offsets,
                        hiz_globals_offset,
                        &coarse_push_constants,
                        voxel_gpu.coarse_finalize_queue_pipeline,
                        1,
                    );
                })),
                false,
                TELEMETRY_TAG_LOD_WQ_END,
            );
            coarse_work_queue = graph.read_write(
                lod_finalize,
                coarse_work_queue,
                ResourceUsage::ComputeReadWrite,
            );
            rejected_coarse_chunks = graph.read_write(
                lod_finalize,
                rejected_coarse_chunks,
                ResourceUsage::ComputeReadWrite,
            );
            rejected_coarse_regions = graph.read_write(
                lod_finalize,
                rejected_coarse_regions,
                ResourceUsage::ComputeReadWrite,
            );
        }

        if visible_count > 0 {
            let clear_wq = graph.add_pass(
                "clear_work_queue",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    unsafe {
                        device.cmd_fill_buffer(
                            cmd,
                            voxel_gpu.work_queue.handle,
                            state_offset,
                            (WORK_QUEUE_STATE_WORDS * 4) as vk::DeviceSize,
                            0,
                        );
                    }
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            work_queue = graph.write(clear_wq, work_queue, ResourceUsage::TransferDst);

            let build_wq = graph.add_pass(
                "build_work_queue",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                    dispatch_world_compute(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        hiz,
                        dynamic_offsets,
                        hiz_globals_offset,
                        &push_constants,
                        voxel_gpu.build_work_queue_pipeline,
                        visible_count,
                    );
                })),
                false,
                TELEMETRY_TAG_BUILD_WORK_QUEUE,
            );
            let _ = graph.read(build_wq, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(build_wq, material_plane_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(build_wq, chunk_headers, ResourceUsage::ComputeRead);
            let _ = graph.read(build_wq, hiz_pyramid, ResourceUsage::SampledRead);
            work_queue = graph.read_write(build_wq, work_queue, ResourceUsage::ComputeReadWrite);
            rejected_full_chunks = graph.read_write(
                build_wq,
                rejected_full_chunks,
                ResourceUsage::ComputeReadWrite,
            );
            rejected_full_bricks = graph.read_write(
                build_wq,
                rejected_full_bricks,
                ResourceUsage::ComputeReadWrite,
            );

            let finalize_wq = graph.add_pass(
                "finalize_work_queue",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                    dispatch_world_compute(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        hiz,
                        dynamic_offsets,
                        hiz_globals_offset,
                        &push_constants,
                        voxel_gpu.finalize_work_queue_pipeline,
                        1,
                    );
                })),
                false,
                TELEMETRY_TAG_FINALIZE_WORK_QUEUE,
            );
            work_queue = graph.read_write(finalize_wq, work_queue, ResourceUsage::ComputeReadWrite);
            rejected_full_chunks = graph.read_write(
                finalize_wq,
                rejected_full_chunks,
                ResourceUsage::ComputeReadWrite,
            );
            rejected_full_bricks = graph.read_write(
                finalize_wq,
                rejected_full_bricks,
                ResourceUsage::ComputeReadWrite,
            );

            let clear_hq = graph.add_pass(
                "clear_heavy_queue",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    unsafe {
                        device.cmd_fill_buffer(
                            cmd,
                            voxel_gpu.heavy_queue_state.handle,
                            heavy_state_offset,
                            (WORK_QUEUE_STATE_WORDS * 4) as vk::DeviceSize,
                            0,
                        );
                    }
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            heavy_queue_state =
                graph.write(clear_hq, heavy_queue_state, ResourceUsage::TransferDst);

            let build_hq = graph.add_pass(
                "build_heavy_queue",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                    dispatch_world_compute(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        hiz,
                        dynamic_offsets,
                        hiz_globals_offset,
                        &push_constants,
                        voxel_gpu.build_heavy_queue_pipeline,
                        visible_count,
                    );
                })),
                false,
                TELEMETRY_TAG_HEAVY_WQ_BEGIN,
            );
            let _ = graph.read(build_hq, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(build_hq, chunk_headers, ResourceUsage::ComputeRead);
            let _ = graph.read(build_hq, hiz_pyramid, ResourceUsage::SampledRead);
            heavy_queue_state =
                graph.read_write(build_hq, heavy_queue_state, ResourceUsage::ComputeReadWrite);
            heavy_queue_items =
                graph.read_write(build_hq, heavy_queue_items, ResourceUsage::ComputeReadWrite);
            rejected_heavy_chunks = graph.read_write(
                build_hq,
                rejected_heavy_chunks,
                ResourceUsage::ComputeReadWrite,
            );
            rejected_heavy_items = graph.read_write(
                build_hq,
                rejected_heavy_items,
                ResourceUsage::ComputeReadWrite,
            );

            let finalize_hq = graph.add_pass(
                "finalize_heavy_queue",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                    dispatch_world_compute(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        hiz,
                        dynamic_offsets,
                        hiz_globals_offset,
                        &push_constants,
                        voxel_gpu.finalize_heavy_queue_pipeline,
                        1,
                    );
                })),
                false,
                TELEMETRY_TAG_HEAVY_WQ_END,
            );
            heavy_queue_state = graph.read_write(
                finalize_hq,
                heavy_queue_state,
                ResourceUsage::ComputeReadWrite,
            );
            rejected_heavy_chunks = graph.read_write(
                finalize_hq,
                rejected_heavy_chunks,
                ResourceUsage::ComputeReadWrite,
            );
            rejected_heavy_items = graph.read_write(
                finalize_hq,
                rejected_heavy_items,
                ResourceUsage::ComputeReadWrite,
            );
        }

        let clear_zero = vk::ClearValue {
            color: vk::ClearColorValue {
                float32: [0.0, 0.0, 0.0, 0.0],
            },
        };
        let draw_mesh_p1 = graph.add_graphics_pass(
            "draw_mesh_p1",
            extent,
            Some(Box::new(move |device, cmd, _fg| {
                let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                record_mesh_draw_commands(
                    device,
                    cmd,
                    gpu,
                    voxel_gpu,
                    hiz,
                    extent,
                    dynamic_offsets,
                    hiz_globals_offset,
                    &push_constants,
                    &coarse_push_constants,
                    visible_count,
                    coarse_visible_count,
                    state_offset,
                    heavy_state_offset,
                    coarse_state_offset,
                    (WORK_QUEUE_INDIRECT_X_WORD * 4) as vk::DeviceSize,
                    voxel_gpu.mesh_pipeline,
                    voxel_gpu.heavy_mesh_pipeline,
                    voxel_gpu.coarse_mesh_pipeline,
                );
            })),
            false,
            TELEMETRY_TAG_DRAW_MESH_P1,
        );
        gbuffer0 = graph.attach_color(
            draw_mesh_p1,
            gbuffer0,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            clear_zero,
            false,
        );
        gbuffer1 = graph.attach_color(
            draw_mesh_p1,
            gbuffer1,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            clear_zero,
            false,
        );
        gbuffer2 = graph.attach_color(
            draw_mesh_p1,
            gbuffer2,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            clear_zero,
            false,
        );
        depth_buffer = graph.attach_depth(
            draw_mesh_p1,
            depth_buffer,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue {
                depth_stencil: vk::ClearDepthStencilValue {
                    depth: 1.0,
                    stencil: 0,
                },
            },
            false,
        );
        let _ = graph.read(draw_mesh_p1, occupancy_pool, ResourceUsage::MeshShaderRead);
        let _ = graph.read(
            draw_mesh_p1,
            material_plane_pool,
            ResourceUsage::MeshShaderRead,
        );
        let _ = graph.read(draw_mesh_p1, chunk_headers, ResourceUsage::MeshShaderRead);
        if visible_count > 0 {
            let _ = graph.read(draw_mesh_p1, work_queue, ResourceUsage::IndirectRead);
            let _ = graph.read(draw_mesh_p1, work_queue, ResourceUsage::MeshShaderRead);
            let _ = graph.read(
                draw_mesh_p1,
                heavy_queue_state,
                ResourceUsage::IndirectRead,
            );
            let _ = graph.read(
                draw_mesh_p1,
                heavy_queue_state,
                ResourceUsage::MeshShaderRead,
            );
            let _ = graph.read(
                draw_mesh_p1,
                heavy_queue_items,
                ResourceUsage::MeshShaderRead,
            );
        }
        if coarse_visible_count > 0 {
            let _ = graph.read(
                draw_mesh_p1,
                coarse_work_queue,
                ResourceUsage::IndirectRead,
            );
            let _ = graph.read(
                draw_mesh_p1,
                coarse_work_queue,
                ResourceUsage::MeshShaderRead,
            );
        }

        if occlusion_hiz {
            let hiz_build_p1 = graph.add_pass(
                "hiz_build_p1",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    hiz.record_mip_chain(device, gpu, cmd, targets.depth_buffer.view, extent);
                })),
                !hiz_active,
                TELEMETRY_TAG_HIZ_BUILD_P1,
            );
            let _ = graph.read(hiz_build_p1, depth_buffer, ResourceUsage::DepthSampledRead);
            hiz_pyramid = graph.write(hiz_build_p1, hiz_pyramid, ResourceUsage::ComputeWrite);
        }

        if hiz_active {
            if visible_count > 0 {
                let p2_chunks = graph.add_pass(
                    "build_work_queue_p2_chunks",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                        let buf = hiz.rejected_frames[frame_slot as usize].full_chunks.handle;
                        dispatch_world_compute_indirect(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            hiz,
                            dynamic_offsets,
                            hiz_globals_offset,
                            &push_constants,
                            voxel_gpu.build_work_queue_p2_chunks_pipeline,
                            buf,
                            (HIZ_REJECTED_INDIRECT_X_WORD * 4) as vk::DeviceSize,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                let _ = graph.read(p2_chunks, occupancy_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(p2_chunks, material_plane_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(p2_chunks, chunk_headers, ResourceUsage::ComputeRead);
                let _ = graph.read(p2_chunks, hiz_pyramid, ResourceUsage::SampledRead);
                let _ = graph.read(p2_chunks, rejected_full_chunks, ResourceUsage::IndirectRead);
                let _ = graph.read(p2_chunks, rejected_full_chunks, ResourceUsage::ComputeRead);
                work_queue =
                    graph.read_write(p2_chunks, work_queue, ResourceUsage::ComputeReadWrite);

                let p2_bricks = graph.add_pass(
                    "build_work_queue_p2_bricks",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                        let buf = hiz.rejected_frames[frame_slot as usize].full_bricks.handle;
                        dispatch_world_compute_indirect(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            hiz,
                            dynamic_offsets,
                            hiz_globals_offset,
                            &push_constants,
                            voxel_gpu.build_work_queue_p2_bricks_pipeline,
                            buf,
                            (HIZ_REJECTED_INDIRECT_X_WORD * 4) as vk::DeviceSize,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                let _ = graph.read(p2_bricks, occupancy_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(p2_bricks, material_plane_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(p2_bricks, chunk_headers, ResourceUsage::ComputeRead);
                let _ = graph.read(p2_bricks, hiz_pyramid, ResourceUsage::SampledRead);
                let _ = graph.read(p2_bricks, rejected_full_bricks, ResourceUsage::IndirectRead);
                let _ = graph.read(p2_bricks, rejected_full_bricks, ResourceUsage::ComputeRead);
                work_queue =
                    graph.read_write(p2_bricks, work_queue, ResourceUsage::ComputeReadWrite);

                let finalize_p2 = graph.add_pass(
                    "finalize_work_queue_p2",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                        dispatch_world_compute(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            hiz,
                            dynamic_offsets,
                            hiz_globals_offset,
                            &push_constants,
                            voxel_gpu.finalize_work_queue_p2_pipeline,
                            1,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                let _ = graph.read(
                    finalize_p2,
                    rejected_full_bricks,
                    ResourceUsage::ComputeRead,
                );
                work_queue =
                    graph.read_write(finalize_p2, work_queue, ResourceUsage::ComputeReadWrite);
            }

            if coarse_visible_count > 0 {
                let lod_p2_chunks = graph.add_pass(
                    "lod_build_p2_chunks",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                        let buf = hiz.rejected_frames[frame_slot as usize]
                            .coarse_chunks
                            .handle;
                        dispatch_world_compute_indirect(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            hiz,
                            dynamic_offsets,
                            hiz_globals_offset,
                            &coarse_push_constants,
                            voxel_gpu.coarse_build_queue_p2_chunks_pipeline,
                            buf,
                            (HIZ_REJECTED_INDIRECT_X_WORD * 4) as vk::DeviceSize,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                let _ = graph.read(lod_p2_chunks, occupancy_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(lod_p2_chunks, chunk_headers, ResourceUsage::ComputeRead);
                let _ = graph.read(lod_p2_chunks, hiz_pyramid, ResourceUsage::SampledRead);
                let _ = graph.read(
                    lod_p2_chunks,
                    rejected_coarse_chunks,
                    ResourceUsage::IndirectRead,
                );
                let _ = graph.read(
                    lod_p2_chunks,
                    rejected_coarse_chunks,
                    ResourceUsage::ComputeRead,
                );
                coarse_work_queue = graph.read_write(
                    lod_p2_chunks,
                    coarse_work_queue,
                    ResourceUsage::ComputeReadWrite,
                );

                let lod_p2_regions = graph.add_pass(
                    "lod_build_p2_regions",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                        let buf = hiz.rejected_frames[frame_slot as usize]
                            .coarse_regions
                            .handle;
                        dispatch_world_compute_indirect(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            hiz,
                            dynamic_offsets,
                            hiz_globals_offset,
                            &coarse_push_constants,
                            voxel_gpu.coarse_build_queue_p2_regions_pipeline,
                            buf,
                            (HIZ_REJECTED_INDIRECT_X_WORD * 4) as vk::DeviceSize,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                let _ = graph.read(lod_p2_regions, occupancy_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(lod_p2_regions, chunk_headers, ResourceUsage::ComputeRead);
                let _ = graph.read(lod_p2_regions, hiz_pyramid, ResourceUsage::SampledRead);
                let _ = graph.read(
                    lod_p2_regions,
                    rejected_coarse_regions,
                    ResourceUsage::IndirectRead,
                );
                let _ = graph.read(
                    lod_p2_regions,
                    rejected_coarse_regions,
                    ResourceUsage::ComputeRead,
                );
                coarse_work_queue = graph.read_write(
                    lod_p2_regions,
                    coarse_work_queue,
                    ResourceUsage::ComputeReadWrite,
                );

                let lod_finalize_p2 = graph.add_pass(
                    "lod_finalize_p2",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                        dispatch_world_compute(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            hiz,
                            dynamic_offsets,
                            hiz_globals_offset,
                            &coarse_push_constants,
                            voxel_gpu.coarse_finalize_queue_p2_pipeline,
                            1,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                let _ = graph.read(
                    lod_finalize_p2,
                    rejected_coarse_regions,
                    ResourceUsage::ComputeRead,
                );
                coarse_work_queue = graph.read_write(
                    lod_finalize_p2,
                    coarse_work_queue,
                    ResourceUsage::ComputeReadWrite,
                );
            }

            if visible_count > 0 {
                let heavy_p2_chunks = graph.add_pass(
                    "build_heavy_p2_chunks",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                        let buf = hiz.rejected_frames[frame_slot as usize].heavy_chunks.handle;
                        dispatch_world_compute_indirect(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            hiz,
                            dynamic_offsets,
                            hiz_globals_offset,
                            &push_constants,
                            voxel_gpu.build_heavy_queue_p2_chunks_pipeline,
                            buf,
                            (HIZ_REJECTED_INDIRECT_X_WORD * 4) as vk::DeviceSize,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                let _ = graph.read(heavy_p2_chunks, occupancy_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(heavy_p2_chunks, chunk_headers, ResourceUsage::ComputeRead);
                let _ = graph.read(heavy_p2_chunks, hiz_pyramid, ResourceUsage::SampledRead);
                let _ = graph.read(
                    heavy_p2_chunks,
                    rejected_heavy_chunks,
                    ResourceUsage::IndirectRead,
                );
                let _ = graph.read(
                    heavy_p2_chunks,
                    rejected_heavy_chunks,
                    ResourceUsage::ComputeRead,
                );
                heavy_queue_state = graph.read_write(
                    heavy_p2_chunks,
                    heavy_queue_state,
                    ResourceUsage::ComputeReadWrite,
                );
                heavy_queue_items = graph.read_write(
                    heavy_p2_chunks,
                    heavy_queue_items,
                    ResourceUsage::ComputeReadWrite,
                );

                let heavy_p2_items = graph.add_pass(
                    "build_heavy_p2_items",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                        let buf = hiz.rejected_frames[frame_slot as usize].heavy_items.handle;
                        dispatch_world_compute_indirect(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            hiz,
                            dynamic_offsets,
                            hiz_globals_offset,
                            &push_constants,
                            voxel_gpu.build_heavy_queue_p2_items_pipeline,
                            buf,
                            (HIZ_REJECTED_INDIRECT_X_WORD * 4) as vk::DeviceSize,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                let _ = graph.read(heavy_p2_items, occupancy_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(heavy_p2_items, chunk_headers, ResourceUsage::ComputeRead);
                let _ = graph.read(heavy_p2_items, hiz_pyramid, ResourceUsage::SampledRead);
                let _ = graph.read(
                    heavy_p2_items,
                    rejected_heavy_items,
                    ResourceUsage::IndirectRead,
                );
                let _ = graph.read(
                    heavy_p2_items,
                    rejected_heavy_items,
                    ResourceUsage::ComputeRead,
                );
                heavy_queue_state = graph.read_write(
                    heavy_p2_items,
                    heavy_queue_state,
                    ResourceUsage::ComputeReadWrite,
                );
                heavy_queue_items = graph.read_write(
                    heavy_p2_items,
                    heavy_queue_items,
                    ResourceUsage::ComputeReadWrite,
                );

                let heavy_finalize_p2 = graph.add_pass(
                    "finalize_heavy_p2",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                        dispatch_world_compute(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            hiz,
                            dynamic_offsets,
                            hiz_globals_offset,
                            &push_constants,
                            voxel_gpu.finalize_heavy_queue_p2_pipeline,
                            1,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                let _ = graph.read(
                    heavy_finalize_p2,
                    rejected_heavy_items,
                    ResourceUsage::ComputeRead,
                );
                heavy_queue_state = graph.read_write(
                    heavy_finalize_p2,
                    heavy_queue_state,
                    ResourceUsage::ComputeReadWrite,
                );
            }

            let draw_mesh_p2 = graph.add_graphics_pass(
                "draw_mesh_p2",
                extent,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                    record_mesh_draw_commands(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        hiz,
                        extent,
                        dynamic_offsets,
                        hiz_globals_offset,
                        &push_constants,
                        &coarse_push_constants,
                        visible_count,
                        coarse_visible_count,
                        state_offset,
                        heavy_state_offset,
                        coarse_state_offset,
                        (HIZ_P2_INDIRECT_X_WORD * 4) as vk::DeviceSize,
                        voxel_gpu.mesh_p2_pipeline,
                        voxel_gpu.heavy_mesh_p2_pipeline,
                        voxel_gpu.coarse_mesh_p2_pipeline,
                    );
                })),
                false,
                TELEMETRY_TAG_DRAW_MESH_P2,
            );
            gbuffer0 = graph.attach_color(
                draw_mesh_p2,
                gbuffer0,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            gbuffer1 = graph.attach_color(
                draw_mesh_p2,
                gbuffer1,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            gbuffer2 = graph.attach_color(
                draw_mesh_p2,
                gbuffer2,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            depth_buffer = graph.attach_depth(
                draw_mesh_p2,
                depth_buffer,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            let _ = graph.read(
                draw_mesh_p2,
                occupancy_pool,
                ResourceUsage::MeshShaderRead,
            );
            let _ = graph.read(
                draw_mesh_p2,
                material_plane_pool,
                ResourceUsage::MeshShaderRead,
            );
            let _ = graph.read(
                draw_mesh_p2,
                chunk_headers,
                ResourceUsage::MeshShaderRead,
            );
            if visible_count > 0 {
                let _ = graph.read(draw_mesh_p2, work_queue, ResourceUsage::IndirectRead);
                let _ = graph.read(draw_mesh_p2, work_queue, ResourceUsage::MeshShaderRead);
                let _ = graph.read(
                    draw_mesh_p2,
                    heavy_queue_state,
                    ResourceUsage::IndirectRead,
                );
                let _ = graph.read(
                    draw_mesh_p2,
                    heavy_queue_state,
                    ResourceUsage::MeshShaderRead,
                );
                let _ = graph.read(
                    draw_mesh_p2,
                    heavy_queue_items,
                    ResourceUsage::MeshShaderRead,
                );
                let _ = graph.read(
                    draw_mesh_p2,
                    rejected_full_bricks,
                    ResourceUsage::MeshShaderRead,
                );
                let _ = graph.read(
                    draw_mesh_p2,
                    rejected_heavy_items,
                    ResourceUsage::MeshShaderRead,
                );
            }
            if coarse_visible_count > 0 {
                let _ = graph.read(
                    draw_mesh_p2,
                    coarse_work_queue,
                    ResourceUsage::IndirectRead,
                );
                let _ = graph.read(
                    draw_mesh_p2,
                    coarse_work_queue,
                    ResourceUsage::MeshShaderRead,
                );
                let _ = graph.read(
                    draw_mesh_p2,
                    rejected_coarse_regions,
                    ResourceUsage::MeshShaderRead,
                );
            }

            let hiz_build_p2 = graph.add_pass(
                "hiz_build_p2",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let hiz = unsafe { &*(hiz_ptr as *const VoxelHiZ) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    hiz.record_mip_chain(device, gpu, cmd, targets.depth_buffer.view, extent);
                })),
                true,
                TELEMETRY_TAG_HIZ_BUILD_P2,
            );
            let _ = graph.read(hiz_build_p2, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.write(hiz_build_p2, hiz_pyramid, ResourceUsage::ComputeWrite);
        }

        if visible_count > 0 {
            let heavy_readback = graph.add_pass(
                "heavy_queue_readback",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let region = [vk::BufferCopy::default()
                        .src_offset(heavy_state_offset)
                        .dst_offset(heavy_state_offset)
                        .size((WORK_QUEUE_STATE_WORDS * 4) as vk::DeviceSize)];
                    unsafe {
                        device.cmd_copy_buffer(
                            cmd,
                            voxel_gpu.heavy_queue_state.handle,
                            voxel_gpu.heavy_queue_readback.handle,
                            &region,
                        );
                    }
                })),
                true,
                TELEMETRY_TAG_NONE,
            );
            let _ = graph.read(
                heavy_readback,
                heavy_queue_state,
                ResourceUsage::TransferSrc,
            );
            let _ = graph.write(
                heavy_readback,
                heavy_queue_readback,
                ResourceUsage::TransferDst,
            );
        }

        let light_clear = graph.add_pass(
            "entity_light_clear",
            QueueType::Graphics,
            Some(Box::new(move |device, cmd, _fg| {
                let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                let frame = &entity_light.frame_buffers[frame_slot as usize];
                unsafe {
                    device.cmd_fill_buffer(
                        cmd,
                        entity_light.light_state.handle,
                        entity_light_state_offset,
                        entity_light_state_bytes,
                        0,
                    );
                    device.cmd_fill_buffer(
                        cmd,
                        frame.id_table.handle,
                        0,
                        (LIGHT_ID_TABLE_CAPACITY as u64) * 2 * (size_of::<u32>() as u64),
                        0,
                    );
                    device.cmd_fill_buffer(
                        cmd,
                        frame.grid_headers.handle,
                        0,
                        (ENTITY_LIGHT_GRID_CELL_COUNT as u64) * 2 * (size_of::<u32>() as u64),
                        0,
                    );
                }
            })),
            false,
            TELEMETRY_TAG_ENTITY_LIGHT_CLEAR,
        );
        entity_light_state =
            graph.write(light_clear, entity_light_state, ResourceUsage::TransferDst);
        entity_light_id_table = graph.write(
            light_clear,
            entity_light_id_table,
            ResourceUsage::TransferDst,
        );
        entity_light_grid_headers = graph.write(
            light_clear,
            entity_light_grid_headers,
            ResourceUsage::TransferDst,
        );

        let light_collect = graph.add_pass(
            "light_collect_emitters",
            QueueType::Graphics,
            Some(Box::new(move |device, cmd, _fg| {
                let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                bind_compute_and_push_rt_globals(
                    device,
                    cmd,
                    gpu,
                    voxel_gpu,
                    dynamic_offsets,
                    rt_globals_offset,
                    &push_constants,
                );
                unsafe {
                    if dynamic_entity_count > 0 {
                        device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            entity_light.collect_dynamic_pipeline,
                        );
                        device.cmd_dispatch(cmd, dynamic_entity_count.div_ceil(64), 1, 1);
                    }
                    device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        entity_light.collect_chunks_pipeline,
                    );
                    device.cmd_dispatch(
                        cmd,
                        ENTITY_LIGHT_COLLECT_GRID_X,
                        ENTITY_LIGHT_COLLECT_GRID_Y,
                        ENTITY_LIGHT_COLLECT_GRID_Z,
                    );
                }
            })),
            false,
            TELEMETRY_TAG_LIGHT_COLLECT_EMITTERS,
        );
        let _ = graph.read(light_collect, occupancy_pool, ResourceUsage::ComputeRead);
        let _ = graph.read(light_collect, chunk_headers, ResourceUsage::ComputeRead);
        let _ = graph.read(
            light_collect,
            chunk_emitter_masks,
            ResourceUsage::ComputeRead,
        );
        entity_light_state = graph.read_write(
            light_collect,
            entity_light_state,
            ResourceUsage::ComputeReadWrite,
        );
        entity_light_instances = graph.write(
            light_collect,
            entity_light_instances,
            ResourceUsage::ComputeWrite,
        );
        entity_light_id_table = graph.read_write(
            light_collect,
            entity_light_id_table,
            ResourceUsage::ComputeReadWrite,
        );

        let light_grid_count = graph.add_pass(
            "light_grid_count",
            QueueType::Graphics,
            Some(Box::new(move |device, cmd, _fg| {
                let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                bind_compute_and_push_rt_globals(
                    device,
                    cmd,
                    gpu,
                    voxel_gpu,
                    dynamic_offsets,
                    rt_globals_offset,
                    &push_constants,
                );
                unsafe {
                    device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        entity_light.grid_count_pipeline,
                    );
                    device.cmd_dispatch(cmd, max_light_instances.div_ceil(64), 1, 1);
                }
            })),
            false,
            TELEMETRY_TAG_LIGHT_GRID_COUNT,
        );
        let _ = graph.read(
            light_grid_count,
            entity_light_state,
            ResourceUsage::ComputeRead,
        );
        let _ = graph.read(
            light_grid_count,
            entity_light_instances,
            ResourceUsage::ComputeRead,
        );
        entity_light_grid_headers = graph.read_write(
            light_grid_count,
            entity_light_grid_headers,
            ResourceUsage::ComputeReadWrite,
        );

        let light_grid_allocate = graph.add_pass(
            "light_grid_allocate",
            QueueType::Graphics,
            Some(Box::new(move |device, cmd, _fg| {
                let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                bind_compute_and_push_rt_globals(
                    device,
                    cmd,
                    gpu,
                    voxel_gpu,
                    dynamic_offsets,
                    rt_globals_offset,
                    &push_constants,
                );
                unsafe {
                    device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        entity_light.grid_allocate_pipeline,
                    );
                    device.cmd_dispatch(cmd, ENTITY_LIGHT_ALLOCATE_GROUPS, 1, 1);
                }
            })),
            false,
            TELEMETRY_TAG_LIGHT_GRID_ALLOCATE,
        );
        entity_light_state = graph.read_write(
            light_grid_allocate,
            entity_light_state,
            ResourceUsage::ComputeReadWrite,
        );
        entity_light_grid_headers = graph.read_write(
            light_grid_allocate,
            entity_light_grid_headers,
            ResourceUsage::ComputeReadWrite,
        );

        let light_grid_scatter = graph.add_pass(
            "light_grid_scatter",
            QueueType::Graphics,
            Some(Box::new(move |device, cmd, _fg| {
                let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                bind_compute_and_push_rt_globals(
                    device,
                    cmd,
                    gpu,
                    voxel_gpu,
                    dynamic_offsets,
                    rt_globals_offset,
                    &push_constants,
                );
                unsafe {
                    device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::COMPUTE,
                        entity_light.grid_scatter_pipeline,
                    );
                    device.cmd_dispatch(cmd, max_light_instances.div_ceil(64), 1, 1);
                }
            })),
            false,
            TELEMETRY_TAG_LIGHT_GRID_SCATTER,
        );
        let _ = graph.read(
            light_grid_scatter,
            entity_light_state,
            ResourceUsage::ComputeRead,
        );
        let _ = graph.read(
            light_grid_scatter,
            entity_light_instances,
            ResourceUsage::ComputeRead,
        );
        entity_light_grid_headers = graph.read_write(
            light_grid_scatter,
            entity_light_grid_headers,
            ResourceUsage::ComputeReadWrite,
        );
        entity_light_grid_indices = graph.write(
            light_grid_scatter,
            entity_light_grid_indices,
            ResourceUsage::ComputeWrite,
        );

        let light_readback = graph.add_pass(
            "entity_light_readback",
            QueueType::Graphics,
            Some(Box::new(move |device, cmd, _fg| {
                let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                let region = [vk::BufferCopy::default()
                    .src_offset(entity_light_state_offset)
                    .dst_offset(entity_light_state_offset)
                    .size(entity_light_state_bytes)];
                unsafe {
                    device.cmd_copy_buffer(
                        cmd,
                        entity_light.light_state.handle,
                        entity_light.light_state_readback.handle,
                        &region,
                    );
                }
            })),
            true,
            TELEMETRY_TAG_NONE,
        );
        let _ = graph.read(
            light_readback,
            entity_light_state,
            ResourceUsage::TransferSrc,
        );
        let _ = graph.write(
            light_readback,
            entity_light_readback,
            ResourceUsage::TransferDst,
        );

        if lighting_direct_restir {
            let direct_initial = graph.add_pass(
                "light_direct_initial_temporal",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_light_direct_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        entity_light.direct_initial_temporal_pipeline,
                        extent,
                    );
                })),
                false,
                TELEMETRY_TAG_DIRECT_INITIAL_TEMPORAL,
            );
            let _ = graph.read(direct_initial, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_initial, gbuffer1, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_initial, gbuffer2, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_initial, prev_gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_initial, prev_gbuffer1, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_initial, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(
                direct_initial,
                entity_light_instances,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(
                direct_initial,
                entity_light_id_table,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(
                direct_initial,
                entity_light_grid_headers,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(
                direct_initial,
                entity_light_grid_indices,
                ResourceUsage::ComputeRead,
            );
            di_reservoirs_a = graph.read_write(
                direct_initial,
                di_reservoirs_a,
                ResourceUsage::ComputeReadWrite,
            );
            di_reservoirs_b = graph.read_write(
                direct_initial,
                di_reservoirs_b,
                ResourceUsage::ComputeReadWrite,
            );

            let direct_spatial = graph.add_pass(
                "light_direct_spatial",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_light_direct_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        entity_light.direct_spatial_pipeline,
                        extent,
                    );
                })),
                false,
                TELEMETRY_TAG_DIRECT_SPATIAL,
            );
            let _ = graph.read(direct_spatial, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_spatial, gbuffer1, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_spatial, gbuffer2, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_spatial, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(
                direct_spatial,
                entity_light_instances,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(direct_spatial, di_reservoirs_a, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_spatial, di_reservoirs_b, ResourceUsage::ComputeRead);
            direct_radiance =
                graph.write(direct_spatial, direct_radiance, ResourceUsage::ComputeWrite);

            let atrous1 = graph.add_pass(
                "light_direct_atrous_1",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_light_direct_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        entity_light.direct_atrous_pipelines[0],
                        extent,
                    );
                })),
                false,
                TELEMETRY_TAG_DIRECT_ATROUS_BEGIN,
            );
            let _ = graph.read(atrous1, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous1, gbuffer1, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous1, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous1, direct_radiance, ResourceUsage::ComputeRead);
            direct_filtered = graph.write(atrous1, direct_filtered, ResourceUsage::ComputeWrite);

            let atrous2 = graph.add_pass(
                "light_direct_atrous_2",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_light_direct_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        entity_light.direct_atrous_pipelines[1],
                        extent,
                    );
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            let _ = graph.read(atrous2, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous2, gbuffer1, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous2, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous2, direct_filtered, ResourceUsage::ComputeRead);
            direct_radiance = graph.write(atrous2, direct_radiance, ResourceUsage::ComputeWrite);

            let atrous3 = graph.add_pass(
                "light_direct_atrous_3",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let entity_light = unsafe { &*(entity_light_ptr as *const VoxelEntityLight) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_light_direct_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        entity_light.direct_atrous_pipelines[2],
                        extent,
                    );
                })),
                false,
                TELEMETRY_TAG_DIRECT_ATROUS_END,
            );
            let _ = graph.read(atrous3, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous3, gbuffer1, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous3, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous3, direct_radiance, ResourceUsage::ComputeRead);
            direct_filtered = graph.write(atrous3, direct_filtered, ResourceUsage::ComputeWrite);
        }

        if gi_active {
            let rt_trace = graph.add_pass(
                "rt_trace",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        rt,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.rt_trace_pipeline,
                        extent,
                        true,
                    );
                })),
                false,
                TELEMETRY_TAG_RT_TRACE,
            );
            let _ = graph.read(rt_trace, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_trace, gbuffer1, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_trace, gbuffer2, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_trace, entity_light_instances, ResourceUsage::ComputeRead);
            let _ = graph.read(
                rt_trace,
                entity_light_grid_headers,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(
                rt_trace,
                entity_light_grid_indices,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(rt_trace, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_trace, chunk_headers, ResourceUsage::ComputeRead);
            rt_radiance = graph.write(rt_trace, rt_radiance, ResourceUsage::ComputeWrite);

            let rt_accumulate = graph.add_pass(
                "rt_accumulate",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        rt,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.accumulate_pipelines[rt_history_index as usize],
                        extent,
                        false,
                    );
                })),
                true,
                TELEMETRY_TAG_RT_ACCUMULATE,
            );
            let _ = graph.read(rt_accumulate, rt_radiance, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_accumulate, rt_history_in, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_accumulate, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_accumulate, gbuffer1, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_accumulate, prev_gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_accumulate, prev_gbuffer1, ResourceUsage::ComputeRead);
            rt_history_out =
                graph.write(rt_accumulate, rt_history_out, ResourceUsage::ComputeWrite);

            let denoise_base: usize = if rt_history_index == 0 { 3 } else { 0 };
            let rt_denoise0 = graph.add_pass(
                "rt_denoise_pass0",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        rt,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.denoise_pipelines[denoise_base],
                        extent,
                        false,
                    );
                })),
                false,
                TELEMETRY_TAG_RT_DENOISE_BEGIN,
            );
            let _ = graph.read(rt_denoise0, rt_history_out, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_denoise0, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_denoise0, gbuffer1, ResourceUsage::ComputeRead);
            rt_radiance = graph.write(rt_denoise0, rt_radiance, ResourceUsage::ComputeWrite);

            let rt_denoise1 = graph.add_pass(
                "rt_denoise_pass1",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        rt,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.denoise_pipelines[denoise_base + 1],
                        extent,
                        false,
                    );
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            let _ = graph.read(rt_denoise1, rt_radiance, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_denoise1, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_denoise1, gbuffer1, ResourceUsage::ComputeRead);
            rt_history_in = graph.write(rt_denoise1, rt_history_in, ResourceUsage::ComputeWrite);

            let rt_denoise2 = graph.add_pass(
                "rt_denoise_pass2",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        rt,
                        targets,
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.denoise_pipelines[denoise_base + 2],
                        extent,
                        false,
                    );
                })),
                false,
                TELEMETRY_TAG_RT_DENOISE_END,
            );
            let _ = graph.read(rt_denoise2, rt_history_in, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_denoise2, gbuffer0, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_denoise2, gbuffer1, ResourceUsage::ComputeRead);
            rt_filtered_output =
                graph.write(rt_denoise2, rt_filtered_output, ResourceUsage::ComputeWrite);
        }

        let composite = graph.add_graphics_pass(
            "composite",
            extent,
            Some(Box::new(move |device, cmd, _fg| {
                let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                record_composite_pass(
                    device,
                    cmd,
                    gpu,
                    voxel_gpu,
                    rt,
                    targets,
                    gbuffer_current,
                    extent,
                    dynamic_offsets,
                    rt_globals_offset,
                    &push_constants,
                    gi_active,
                );
            })),
            false,
            TELEMETRY_TAG_COMPOSITE,
        );
        swapchain = graph.attach_color(
            composite,
            swapchain,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.0, 0.2, 0.8, 1.0],
                },
            },
            false,
        );
        let _ = graph.read(composite, gbuffer0, ResourceUsage::FragmentRead);
        let _ = graph.read(composite, gbuffer1, ResourceUsage::FragmentRead);
        let _ = graph.read(composite, gbuffer2, ResourceUsage::FragmentRead);
        let _ = graph.read(composite, direct_filtered, ResourceUsage::FragmentRead);
        if gi_active {
            let _ = graph.read(composite, rt_filtered_output, ResourceUsage::FragmentRead);
        }
    } else {
        let clear_world =
            graph.add_graphics_pass("clear_world", extent, None, false, TELEMETRY_TAG_NONE);
        swapchain = graph.attach_color(
            clear_world,
            swapchain,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.0, 0.2, 0.8, 1.0],
                },
            },
            false,
        );
    }

    let ui_pass = graph.add_graphics_pass(
        "ui_overlay",
        extent,
        Some(Box::new(move |device, cmd, _fg| {
            record_ui(device, cmd);
        })),
        true,
        TELEMETRY_TAG_UI_PASS,
    );
    swapchain = graph.attach_color(
        ui_pass,
        swapchain,
        vk::AttachmentLoadOp::LOAD,
        vk::AttachmentStoreOp::STORE,
        vk::ClearValue::default(),
        false,
    );

    let present_pass = graph.add_pass(
        "present_transition",
        QueueType::Graphics,
        None,
        true,
        TELEMETRY_TAG_NONE,
    );
    let _ = graph.read(present_pass, swapchain, ResourceUsage::Present);

    let compile_err = graph.compile(None);
    if compile_err != CompileError::None {
        error!("Frame Graph compile falhou: {:?}", compile_err);
        return false;
    }

    let cross_frame_barrier = [vk::MemoryBarrier2::default()
        .src_stage_mask(
            vk::PipelineStageFlags2::COMPUTE_SHADER
                | vk::PipelineStageFlags2::TRANSFER
                | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
        )
        .src_access_mask(
            vk::AccessFlags2::SHADER_STORAGE_WRITE
                | vk::AccessFlags2::TRANSFER_WRITE
                | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
        )
        .dst_stage_mask(
            vk::PipelineStageFlags2::COMPUTE_SHADER
                | vk::PipelineStageFlags2::TRANSFER
                | vk::PipelineStageFlags2::TASK_SHADER_EXT
                | vk::PipelineStageFlags2::MESH_SHADER_EXT
                | vk::PipelineStageFlags2::FRAGMENT_SHADER
                | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
        )
        .dst_access_mask(
            vk::AccessFlags2::SHADER_STORAGE_READ
                | vk::AccessFlags2::SHADER_STORAGE_WRITE
                | vk::AccessFlags2::SHADER_SAMPLED_READ
                | vk::AccessFlags2::TRANSFER_READ
                | vk::AccessFlags2::TRANSFER_WRITE
                | vk::AccessFlags2::COLOR_ATTACHMENT_READ
                | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
        )];
    let dep_info = vk::DependencyInfo::default().memory_barriers(&cross_frame_barrier);
    unsafe {
        input
            .gpu
            .device
            .cmd_pipeline_barrier2(input.command_buffer, &dep_info);
    }

    graph.execute(Some(&input.gpu.device), input.command_buffer, hooks);

    for &pass_handle in &graph.execution_order {
        let pass = &graph.passes[pass_handle.0 as usize];
        for barrier in &pass.image_barriers {
            if barrier.image == input.voxel_hiz.pyramid_image.image {
                input.voxel_hiz.pyramid_current_layout = barrier.new_layout;
            }
        }
    }

    if has_world {
        input.voxel_hiz.previous_view_projection = input.view_projection;
        input.voxel_hiz.previous_camera_position = input.camera_position;
        input.voxel_hiz.hiz_valid = input.config.occlusion_hiz;

        input.voxel_rt.previous_view_projection = input.view_projection;
        input.voxel_rt.previous_camera_position = input.camera_position;
        input.voxel_rt.history_valid = true;
        input.voxel_rt.history_index = (input.voxel_rt.history_index + 1) % 2;

        input.entity_light.previous_camera_position = input.camera_position;
        input.entity_light.history_valid = input.config.lighting_direct_restir;
        input.entity_light.history_index = (input.entity_light.history_index + 1) % 2;
        input.entity_light.frames_recorded += 1;
    } else {
        input.voxel_hiz.hiz_valid = false;
    }

    true
}

fn push_hiz_descriptors(
    command_buffer: vk::CommandBuffer,
    bind_point: vk::PipelineBindPoint,
    layout: vk::PipelineLayout,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_hiz: &VoxelHiZ,
    hiz_globals_offset: vk::DeviceSize,
) {
    let Some(push_loader) = gpu.push_descriptor_loader.as_ref() else {
        return;
    };
    let pyramid_info = [vk::DescriptorImageInfo::default()
        .sampler(voxel_hiz.minmax_sampler)
        .image_view(voxel_hiz.pyramid_image.view)
        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
    let hiz_globals_info = [vk::DescriptorBufferInfo::default()
        .buffer(voxel_gpu.hiz_globals_ubo.handle)
        .offset(hiz_globals_offset)
        .range(size_of::<HiZGlobals>() as vk::DeviceSize)];
    let writes = [
        vk::WriteDescriptorSet::default()
            .dst_binding(FRAME_PUSH_BINDING_HIZ_PYRAMID)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&pyramid_info),
        vk::WriteDescriptorSet::default()
            .dst_binding(FRAME_PUSH_BINDING_HIZ_GLOBALS)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .buffer_info(&hiz_globals_info),
    ];
    push_descriptors(push_loader, command_buffer, bind_point, layout, 1, &writes);
}

fn bind_compute_and_push_rt_globals(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [vk::WriteDescriptorSet::default()
            .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .buffer_info(&rt_globals_info)];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_world_compute(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_hiz: &VoxelHiZ,
    dynamic_offsets: [u32; 2],
    hiz_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    group_count_x: u32,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    push_hiz_descriptors(
        command_buffer,
        vk::PipelineBindPoint::COMPUTE,
        gpu.compute_pipeline_layout,
        gpu,
        voxel_gpu,
        voxel_hiz,
        hiz_globals_offset,
    );
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(command_buffer, group_count_x, 1, 1);
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_world_compute_indirect(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_hiz: &VoxelHiZ,
    dynamic_offsets: [u32; 2],
    hiz_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    indirect_buffer: vk::Buffer,
    indirect_offset: vk::DeviceSize,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    push_hiz_descriptors(
        command_buffer,
        vk::PipelineBindPoint::COMPUTE,
        gpu.compute_pipeline_layout,
        gpu,
        voxel_gpu,
        voxel_hiz,
        hiz_globals_offset,
    );
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch_indirect(command_buffer, indirect_buffer, indirect_offset);
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_light_direct_screen(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    gbuffer_current: usize,
    gbuffer_previous: usize,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    extent: vk::Extent2D,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let g0 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer0[gbuffer_current].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let g1 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer1[gbuffer_current].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let g2 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer2.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let pg0 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer0[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let pg1 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer1[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let dr = [vk::DescriptorImageInfo::default()
            .image_view(targets.direct_radiance.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let df = [vk::DescriptorImageInfo::default()
            .image_view(targets.direct_filtered.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rtg = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GBUFFER0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&g0),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GBUFFER1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&g1),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GBUFFER2)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&g2),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_GBUFFER0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&pg0),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_GBUFFER1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&pg1),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DIRECT_RADIANCE)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&dr),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DIRECT_FILTERED)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&df),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rtg),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(
            command_buffer,
            extent.width.max(1).div_ceil(8),
            extent.height.max(1).div_ceil(8),
            1,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_rt_screen(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_rt: &VoxelRt,
    targets: &RenderTargets,
    gbuffer_current: usize,
    gbuffer_previous: usize,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    extent: vk::Extent2D,
    half_width_checkerboard: bool,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let g0 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer0[gbuffer_current].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let g1 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer1[gbuffer_current].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let g2 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer2.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let pg0 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer0[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let pg1 = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer1[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rad = [vk::DescriptorImageInfo::default()
            .image_view(targets.rt_radiance.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let ha = [vk::DescriptorImageInfo::default()
            .image_view(voxel_rt.history_a.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let hb = [vk::DescriptorImageInfo::default()
            .image_view(voxel_rt.history_b.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let fo = [vk::DescriptorImageInfo::default()
            .image_view(targets.rt_filtered_output.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rtg = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GBUFFER0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&g0),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GBUFFER1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&g1),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GBUFFER2)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&g2),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_GBUFFER0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&pg0),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_GBUFFER1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&pg1),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RADIANCE)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&rad),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_HISTORY_A)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&ha),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_HISTORY_B)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&hb),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_FILTERED_OUT)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&fo),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rtg),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
    let dispatch_width = if half_width_checkerboard {
        extent.width.max(1).div_ceil(2)
    } else {
        extent.width.max(1)
    };
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(
            command_buffer,
            dispatch_width.div_ceil(8),
            extent.height.max(1).div_ceil(8),
            1,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn record_mesh_draw_commands(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_hiz: &VoxelHiZ,
    extent: vk::Extent2D,
    dynamic_offsets: [u32; 2],
    hiz_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    coarse_push_constants: &VoxelPushConstants,
    visible_count: u32,
    coarse_visible_count: u32,
    state_offset: vk::DeviceSize,
    heavy_state_offset: vk::DeviceSize,
    coarse_state_offset: vk::DeviceSize,
    indirect_word_offset: vk::DeviceSize,
    full_pipeline: vk::Pipeline,
    heavy_pipeline: vk::Pipeline,
    coarse_pipeline: vk::Pipeline,
) {
    let viewport = [vk::Viewport::default()
        .width(extent.width as f32)
        .height(extent.height as f32)
        .min_depth(0.0)
        .max_depth(1.0)];
    let scissor = [vk::Rect2D::default().extent(extent)];
    unsafe {
        device.cmd_set_viewport(command_buffer, 0, &viewport);
        device.cmd_set_scissor(command_buffer, 0, &scissor);
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    push_hiz_descriptors(
        command_buffer,
        vk::PipelineBindPoint::GRAPHICS,
        gpu.graphics_pipeline_layout,
        gpu,
        voxel_gpu,
        voxel_hiz,
        hiz_globals_offset,
    );
    unsafe {
        if visible_count > 0 {
            device.cmd_push_constants(
                command_buffer,
                gpu.graphics_pipeline_layout,
                vk::ShaderStageFlags::MESH_EXT | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(push_constants),
            );
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                full_pipeline,
            );
            gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
                command_buffer,
                voxel_gpu.work_queue.handle,
                state_offset + indirect_word_offset,
                1,
                12,
            );
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                heavy_pipeline,
            );
            gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
                command_buffer,
                voxel_gpu.heavy_queue_state.handle,
                heavy_state_offset + indirect_word_offset,
                1,
                12,
            );
        }
        if coarse_visible_count > 0 {
            device.cmd_push_constants(
                command_buffer,
                gpu.graphics_pipeline_layout,
                vk::ShaderStageFlags::MESH_EXT | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(coarse_push_constants),
            );
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                coarse_pipeline,
            );
            gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
                command_buffer,
                voxel_gpu.coarse_work_queue.handle,
                coarse_state_offset + indirect_word_offset,
                1,
                12,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn record_composite_pass(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_rt: &VoxelRt,
    targets: &RenderTargets,
    gbuffer_current: usize,
    extent: vk::Extent2D,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    gi_active: bool,
) {
    let viewport = [vk::Viewport::default()
        .width(extent.width as f32)
        .height(extent.height as f32)
        .min_depth(0.0)
        .max_depth(1.0)];
    let scissor = [vk::Rect2D::default().extent(extent)];
    unsafe {
        device.cmd_set_viewport(command_buffer, 0, &viewport);
        device.cmd_set_scissor(command_buffer, 0, &scissor);
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let filtered_view = if gi_active {
            targets.rt_filtered_output.view
        } else {
            voxel_rt.history_a.view
        };
        let gbuffer0_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer0[gbuffer_current].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let gbuffer1_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer1[gbuffer_current].view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let gbuffer2_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.gbuffer2.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let filtered_out_info = [vk::DescriptorImageInfo::default()
            .image_view(filtered_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let direct_filtered_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.direct_filtered.view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GBUFFER0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&gbuffer0_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GBUFFER1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&gbuffer1_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GBUFFER2)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&gbuffer2_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_FILTERED_OUT)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&filtered_out_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DIRECT_FILTERED)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&direct_filtered_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rt_globals_info),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            1,
            &writes,
        );
    }
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.graphics_pipeline_layout,
            vk::ShaderStageFlags::MESH_EXT | vk::ShaderStageFlags::FRAGMENT,
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            voxel_gpu.composite_pipeline,
        );
        device.cmd_draw(command_buffer, 3, 1, 0, 0);
    }
}
