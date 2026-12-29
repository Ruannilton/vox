use std::mem::size_of;

use ash::vk;
use glam::Mat4;
use tracing::{error, info};
use vox_framegraph::{
    BufferDesc, CompileError, ExecutorHooks, FrameGraph, ImageDesc, QueueType, ResourceUsage,
    TransientResourcePool, get_buffer_address, push_descriptors,
};

use crate::atmosphere::AtmosphereFrame;
use crate::config::{Config, GiQuality};
use crate::voxel_engine::WorldSnapshotMeta;
use crate::voxel_entity_light::VoxelEntityLight;
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_gpu_pipelines::{
    RT_ALBEDO_ROUGHNESS_FORMAT, RT_GUIDE_NORMAL_BLOCK_FORMAT, RT_OIT_ACCUM_FORMAT,
    RT_OIT_REVEAL_FORMAT,
};
use crate::voxel_hiz::VoxelHiZ;
use crate::voxel_light::update_light_globals;
use crate::voxel_particles::ParticleFrame;
use crate::voxel_rt::{
    RT_CAMERA_CUT_DISTANCE_SQUARED, VoxelRt, select_compact_hdr_format,
};
use crate::voxel_sky_exposure::{
    SKY_EXPOSURE_GROUPS_X, SKY_EXPOSURE_GROUPS_Z, VoxelSkyExposure,
};
use crate::voxel_surface_cache::VoxelSurfaceCache;
use crate::voxel_types::{
    COARSE_WORK_QUEUE_STATE_WORDS, DIRECT_TILE_SIZE, ENTITY_LIGHT_GRID_CELL_COUNT,
    FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS, FRAME_PUSH_BINDING_CLOUD_IMAGE,
    FRAME_PUSH_BINDING_CLOUD_OUTPUT, FRAME_PUSH_BINDING_DEPTH,
    FRAME_PUSH_BINDING_DIRECT_FILTERED, FRAME_PUSH_BINDING_DIRECT_RADIANCE,
    FRAME_PUSH_BINDING_FILTERED_OUT, FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK,
    FRAME_PUSH_BINDING_HISTORY_A, FRAME_PUSH_BINDING_HISTORY_B, FRAME_PUSH_BINDING_HIZ_GLOBALS,
    FRAME_PUSH_BINDING_HIZ_PYRAMID, FRAME_PUSH_BINDING_OIT_ACCUM, FRAME_PUSH_BINDING_OIT_REVEAL,
    FRAME_PUSH_BINDING_PREV_DEPTH,
    FRAME_PUSH_BINDING_PREV_GUIDE_NORMAL_BLOCK, FRAME_PUSH_BINDING_RADIANCE,
    FRAME_PUSH_BINDING_RT_GLOBALS, GiReservoir, HIZ_P2_INDIRECT_X_WORD, HIZ_REJECTED_STATE_WORDS,
    HiZGlobals, LIGHT_ID_TABLE_CAPACITY, LIGHT_STATE_WORDS_PER_FRAME, MAX_EDIT_JOBS_PER_FLUSH,
    RtGlobals, SC_ACTIVE_DISPATCH_OFFSET, SC_COUNTERS_BYTES, SC_HIT_DISPATCH_OFFSET,
    SC_RAY_DISPATCH_OFFSET, SC_SHADOW_DISPATCH_OFFSET, SURFACE_CACHE_TILE_CAPACITY,
    VoxelPushConstants, WF_COUNTERS_BYTES, WF_HIT_DISPATCH_OFFSET, WF_RAY_DISPATCH_OFFSET,
    WF_SHADOW_DISPATCH_OFFSET, WORK_QUEUE_INDIRECT_X_WORD, WORK_QUEUE_STATE_WORDS, WfHitItem,
    WfRayItem, WfShadowRayItem,
};
use crate::vulkan::{GpuContext, GpuImage, submit_one_time_graphics};

const HIZ_REJECTED_INDIRECT_X_WORD: usize = 1;
const FLUID_MACRO_FINE_GRID_SIDE: u32 = 13;
const FLUID_MACRO_GROUPS_PER_CHUNK: u32 = 16;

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
pub const TELEMETRY_TAG_WF_RAYGEN: u32 = 22;
pub const TELEMETRY_TAG_WF_INTERSECT: u32 = 23;
pub const TELEMETRY_TAG_RT_DENOISE_BEGIN: u32 = 24;
pub const TELEMETRY_TAG_RT_DENOISE_END: u32 = 25;
pub const TELEMETRY_TAG_COMPOSITE: u32 = 26;
pub const TELEMETRY_TAG_UI_PASS: u32 = 27;
pub const TELEMETRY_TAG_WF_HIT_SHADE: u32 = 28;
pub const TELEMETRY_TAG_WF_SHADOW_TRAVERSE: u32 = 29;
pub const TELEMETRY_TAG_GI_RESTIR_TEMPORAL: u32 = 30;
pub const TELEMETRY_TAG_GI_RESTIR_SPATIAL: u32 = 31;
pub const TELEMETRY_TAG_MOB_PROXY_DRAW: u32 = 32;
pub const TELEMETRY_TAG_MOB_CULL: u32 = 33;
pub const TELEMETRY_TAG_MOB_DRAW: u32 = 34;
pub const TELEMETRY_TAG_DRAW_TRANSLUCENT: u32 = 35;
pub const TELEMETRY_TAG_SC_MARK: u32 = 36;
pub const TELEMETRY_TAG_SC_SCHEDULE: u32 = 37;
pub const TELEMETRY_TAG_SC_RAYGEN: u32 = 38;
pub const TELEMETRY_TAG_SC_INTERSECT: u32 = 39;
pub const TELEMETRY_TAG_SC_HIT_SHADE: u32 = 40;
pub const TELEMETRY_TAG_SC_SHADOW: u32 = 41;
pub const TELEMETRY_TAG_SC_INTEGRATE: u32 = 42;
pub const TELEMETRY_TAG_SC_DENOISE: u32 = 43;
pub const TELEMETRY_TAG_FLUID_BUILD_WQ: u32 = 44;
pub const TELEMETRY_TAG_DRAW_FLUID: u32 = 45;
pub const TELEMETRY_TAG_DRAW_COARSE_FLUID: u32 = 46;
pub const TELEMETRY_TAG_FLUID_MICRO_PARTICLES: u32 = 47;
pub const TELEMETRY_TAG_UPSCALE_SCENE: u32 = 48;
pub const TELEMETRY_TAG_SKY_EXPOSURE: u32 = 49;
pub const TELEMETRY_TAG_SUBVOXEL_CULL: u32 = 50;
pub const TELEMETRY_TAG_SUBVOXEL_DRAW_OPAQUE: u32 = 51;
pub const TELEMETRY_TAG_SUBVOXEL_DRAW_TRANSLUCENT: u32 = 52;
pub const TELEMETRY_TAG_SUBVOXEL_HASH_BUILD: u32 = 53;
pub const TELEMETRY_TAG_GI_SPATIAL_VISIBILITY: u32 = 54;
pub const TELEMETRY_TAG_CLOUD_LAYER: u32 = 55;
pub const TELEMETRY_TAG_PARTICLES_UPDATE: u32 = 56;
pub const TELEMETRY_TAG_DRAW_PARTICLES: u32 = 57;

const CLOUD_LAYER_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
const CLOUD_GROUP_SIZE: u32 = 8;
const PARTICLE_DRAW_STRIDE: u32 = 12;
const ENTITY_LIGHT_COLLECT_GRID_X: u32 = 19;
const ENTITY_LIGHT_COLLECT_GRID_Y: u32 = 11;
const ENTITY_LIGHT_COLLECT_GRID_Z: u32 = 19;
const ENTITY_LIGHT_ALLOCATE_GROUPS: u32 = 512;

pub struct RenderTargets {
    pub extent: vk::Extent2D,
    pub depth_buffer: [GpuImage; 2],
    pub guide_normal_block: [GpuImage; 2],
    pub albedo_roughness: GpuImage,
    pub inactive_lighting: GpuImage,
    pub hdr_intermediate_format: vk::Format,
}

pub struct WorldFrameInput<'a> {
    pub gpu: &'a GpuContext,
    pub voxel_gpu: &'a VoxelGpu,
    pub voxel_hiz: &'a mut VoxelHiZ,
    pub entity_light: &'a mut VoxelEntityLight,
    pub voxel_rt: &'a mut VoxelRt,
    pub surface_cache: &'a mut VoxelSurfaceCache,
    pub sky_exposure: &'a mut VoxelSkyExposure,
    pub render_targets: &'a RenderTargets,
    pub transient_pool: &'a mut TransientResourcePool,
    pub frame_graph: &'a mut FrameGraph,
    pub config: &'a Config,
    pub command_buffer: vk::CommandBuffer,
    pub frame_index: u32,
    pub swapchain_image: vk::Image,
    pub swapchain_view: vk::ImageView,
    pub swapchain_format: vk::Format,
    pub swapchain_extent: vk::Extent2D,
    pub render_extent: vk::Extent2D,
    pub camera_position: [f32; 3],
    pub view_projection: Mat4,
    pub snapshot: WorldSnapshotMeta,
    pub edit_job_count: u32,
    pub debug_light_mode: u32,
    pub torch_enabled: bool,
    pub tick: u64,
    pub current_time_seconds: f32,
    pub dynamic_voxel_lights: &'a [crate::voxel_types::LightInstance],
    pub mob_proxies: &'a [crate::voxel_types::MobProxyInstance],
    pub mob_poses: &'a [crate::voxel_types::BoneTransform],
    pub mob_render_instances: &'a [crate::voxel_types::MobRenderInstance],
    pub mob_shadow_discs: &'a [crate::voxel_types::MobShadowDisc],
    pub subvoxel_instances: &'a [crate::voxel_types::SubvoxelRenderInstance],
    pub camera_fluid_state: [f32; 4],
    pub atmosphere: AtmosphereFrame,
    pub sky_state: crate::world_clock::SkyState,
}

impl RenderTargets {
    pub fn create(
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<Self> {
        let width = extent.width.max(1);
        let height = extent.height.max(1);
        let hdr_intermediate_format = select_compact_hdr_format(gpu);

        let depth_usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
            | vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_DST;
        let depth_buffer = [
            GpuImage::create_screen_2d(
                gpu,
                width,
                height,
                gpu.depth_format,
                depth_usage,
                vk::ImageAspectFlags::DEPTH,
            )?,
            GpuImage::create_screen_2d(
                gpu,
                width,
                height,
                gpu.depth_format,
                depth_usage,
                vk::ImageAspectFlags::DEPTH,
            )?,
        ];
        let gbuffer_usage = vk::ImageUsageFlags::COLOR_ATTACHMENT
            | vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_DST;
        let guide_normal_block = [
            GpuImage::create_screen_2d(
                gpu,
                width,
                height,
                RT_GUIDE_NORMAL_BLOCK_FORMAT,
                gbuffer_usage,
                vk::ImageAspectFlags::COLOR,
            )?,
            GpuImage::create_screen_2d(
                gpu,
                width,
                height,
                RT_GUIDE_NORMAL_BLOCK_FORMAT,
                gbuffer_usage,
                vk::ImageAspectFlags::COLOR,
            )?,
        ];
        let albedo_roughness = GpuImage::create_screen_2d(
            gpu,
            width,
            height,
            RT_ALBEDO_ROUGHNESS_FORMAT,
            gbuffer_usage,
            vk::ImageAspectFlags::COLOR,
        )?;
        let inactive_lighting = GpuImage::create_screen_2d(
            gpu,
            1,
            1,
            RT_ALBEDO_ROUGHNESS_FORMAT,
            vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
        )?;

        let color_range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1);
        let depth_range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::DEPTH)
            .base_mip_level(0)
            .level_count(1)
            .base_array_layer(0)
            .layer_count(1);
        submit_one_time_graphics(gpu, one_time_cmd, |device, cmd| {
            let color_images = [
                guide_normal_block[0].image,
                guide_normal_block[1].image,
                albedo_roughness.image,
                inactive_lighting.image,
            ];
            let depth_images = [depth_buffer[0].image, depth_buffer[1].image];
            let mut to_clear: Vec<vk::ImageMemoryBarrier2<'_>> =
                Vec::with_capacity(color_images.len() + depth_images.len());
            for &image in &color_images {
                to_clear.push(
                    vk::ImageMemoryBarrier2::default()
                        .image(image)
                        .subresource_range(color_range)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
                        .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE),
                );
            }
            for &image in &depth_images {
                to_clear.push(
                    vk::ImageMemoryBarrier2::default()
                        .image(image)
                        .subresource_range(depth_range)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
                        .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE),
                );
            }
            let dep_in = vk::DependencyInfo::default().image_memory_barriers(&to_clear);
            let zero_uint = vk::ClearColorValue {
                uint32: [0, 0, 0, 0],
            };
            let zero_float = vk::ClearColorValue {
                float32: [0.0, 0.0, 0.0, 0.0],
            };
            let clear_depth = vk::ClearDepthStencilValue {
                depth: 0.0,
                stencil: 0,
            };
            let mut to_ready: Vec<vk::ImageMemoryBarrier2<'_>> =
                Vec::with_capacity(color_images.len() + depth_images.len());
            for &image in &color_images {
                let (layout, access) = if image == inactive_lighting.image {
                    (
                        vk::ImageLayout::GENERAL,
                        vk::AccessFlags2::SHADER_STORAGE_READ,
                    )
                } else {
                    (
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                        vk::AccessFlags2::SHADER_SAMPLED_READ,
                    )
                };
                to_ready.push(
                    vk::ImageMemoryBarrier2::default()
                        .image(image)
                        .subresource_range(color_range)
                        .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .new_layout(layout)
                        .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
                        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                        .dst_access_mask(access),
                );
            }
            for &image in &depth_images {
                to_ready.push(
                    vk::ImageMemoryBarrier2::default()
                        .image(image)
                        .subresource_range(depth_range)
                        .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
                        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ),
                );
            }
            let dep_out = vk::DependencyInfo::default().image_memory_barriers(&to_ready);
            unsafe {
                device.cmd_pipeline_barrier2(cmd, &dep_in);
                device.cmd_clear_color_image(
                    cmd,
                    guide_normal_block[0].image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &zero_uint,
                    &[color_range],
                );
                device.cmd_clear_color_image(
                    cmd,
                    guide_normal_block[1].image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &zero_uint,
                    &[color_range],
                );
                device.cmd_clear_color_image(
                    cmd,
                    albedo_roughness.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &zero_float,
                    &[color_range],
                );
                device.cmd_clear_color_image(
                    cmd,
                    inactive_lighting.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &zero_float,
                    &[color_range],
                );
                for &image in &depth_images {
                    device.cmd_clear_depth_stencil_image(
                        cmd,
                        image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        &clear_depth,
                        &[depth_range],
                    );
                }
                device.cmd_pipeline_barrier2(cmd, &dep_out);
            }
        })?;

        info!(
            "RenderTargets criados: {}x{}, guide_gbuffer=depth[2]+R32U[2]+RGBA8, hdr_intermediate={:?}",
            width, height, hdr_intermediate_format
        );

        Ok(Self {
            extent: vk::Extent2D { width, height },
            depth_buffer,
            guide_normal_block,
            albedo_roughness,
            inactive_lighting,
            hdr_intermediate_format,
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
        self.inactive_lighting.destroy(gpu);
        self.albedo_roughness.destroy(gpu);
        self.guide_normal_block[1].destroy(gpu);
        self.guide_normal_block[0].destroy(gpu);
        self.depth_buffer[1].destroy(gpu);
        self.depth_buffer[0].destroy(gpu);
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
    let features = input.config.render_features;
    let needs_light_grid = features.needs_light_grid();
    let direct_grid_active = features.direct_grid_active();
    let direct_restir_active = features.direct_restir_active();
    let gi_active = features.gi_active();
    let gi_wavefront_active = features.gi_wavefront_restir_active();
    let gi_surface_cache_active = features.gi_surface_cache_active();
    let gi_bounce_shadows_active = features.gi_bounce_shadows_active();
    let gi_spatial_reuse_active = gi_wavefront_active && features.gi_quality == GiQuality::Full;
    let composite_variant = features.composite_variant();

    if has_world {
        input.voxel_rt.check_camera_cut(input.camera_position);
    }

    let sky_change_rate = input.surface_cache.update_sky_state(input.sky_state);
    if sky_change_rate >= 0.99 && input.surface_cache.did_reset_for_sky_jump() {
        input.voxel_rt.invalidate_history();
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
        input.render_extent,
        input.tick,
        input.current_time_seconds,
        input.sky_state,
        sky_change_rate,
        input.dynamic_voxel_lights,
        &input.atmosphere,
    );

    input.voxel_hiz.update_globals(
        input.voxel_gpu,
        frame_slot,
        hiz_active,
        input.gpu.device_sampler_filter_minmax_supported,
        input.render_extent,
    );
    let inv_view_projection = input.view_projection.inverse();
    let light_addresses = input.entity_light.light_addresses(input.gpu, frame_slot);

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
        width: input.render_extent.width.max(1),
        height: input.render_extent.height.max(1),
        depth: 1,
    };
    let hiz_extent = vk::Extent3D {
        width: input.voxel_hiz.pyramid_width.max(1),
        height: input.voxel_hiz.pyramid_height.max(1),
        depth: 1,
    };

    let rt_history_index = input.voxel_rt.history_index;

    let rejected_frame = &input.voxel_hiz.rejected_frames[frame_slot as usize];
    let entity_frame = input.entity_light.frame_buffers.get(frame_slot as usize);

    input.frame_graph.reset_for_frame(false);
    let graph = &mut *input.frame_graph;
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
    let mut chunk_emitter_masks = graph.import_buffer(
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
    let (
        mut entity_light_instances,
        mut entity_light_id_table,
        mut entity_light_grid_headers,
        mut entity_light_grid_indices,
    ) = if let Some(frame) = entity_frame {
        (
            Some(graph.import_buffer(
                "entity_light_instances",
                frame.instances.handle,
                frame.instances.size,
                vk::PipelineStageFlags2::TOP_OF_PIPE,
            )),
            Some(graph.import_buffer(
                "entity_light_id_table",
                frame.id_table.handle,
                frame.id_table.size,
                vk::PipelineStageFlags2::TOP_OF_PIPE,
            )),
            Some(graph.import_buffer(
                "entity_light_grid_headers",
                frame.grid_headers.handle,
                frame.grid_headers.size,
                vk::PipelineStageFlags2::TOP_OF_PIPE,
            )),
            Some(graph.import_buffer(
                "entity_light_grid_indices",
                frame.grid_indices.handle,
                frame.grid_indices.size,
                vk::PipelineStageFlags2::TOP_OF_PIPE,
            )),
        )
    } else {
        (None, None, None, None)
    };
    let (di_reservoirs_a, di_reservoirs_b) =
        if direct_restir_active
            && let (Some(res_a), Some(res_b)) = (
                input.entity_light.di_reservoirs_a.as_ref(),
                input.entity_light.di_reservoirs_b.as_ref(),
            )
        {
            (
                Some(graph.import_buffer(
                    "di_reservoirs_a",
                    res_a.handle,
                    res_a.size,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                )),
                Some(graph.import_buffer(
                    "di_reservoirs_b",
                    res_b.handle,
                    res_b.size,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                )),
            )
        } else {
            (None, None)
        };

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
    let gbuffer_current = (rt_history_index as usize) & 1;
    let gbuffer_previous = 1 - gbuffer_current;
    let mut depth_buffer = graph.import_image(
        "depth_buffer",
        input.render_targets.depth_buffer[gbuffer_current].image,
        input.render_targets.depth_buffer[gbuffer_current].view,
        input.gpu.depth_format,
        screen_extent,
        vk::ImageAspectFlags::DEPTH,
        vk::ImageLayout::UNDEFINED,
        1,
        1,
        vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
            | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS
            | vk::PipelineStageFlags2::COMPUTE_SHADER
            | vk::PipelineStageFlags2::FRAGMENT_SHADER,
    );
    let prev_depth = graph.import_image(
        "prev_depth",
        input.render_targets.depth_buffer[gbuffer_previous].image,
        input.render_targets.depth_buffer[gbuffer_previous].view,
        input.gpu.depth_format,
        screen_extent,
        vk::ImageAspectFlags::DEPTH,
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        1,
        1,
        vk::PipelineStageFlags2::FRAGMENT_SHADER | vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut guide_normal_block = graph.import_image(
        "guide_normal_block",
        input.render_targets.guide_normal_block[gbuffer_current].image,
        input.render_targets.guide_normal_block[gbuffer_current].view,
        RT_GUIDE_NORMAL_BLOCK_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::UNDEFINED,
        1,
        1,
        vk::PipelineStageFlags2::COMPUTE_SHADER
            | vk::PipelineStageFlags2::FRAGMENT_SHADER
            | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
    );
    let prev_guide_normal_block = graph.import_image(
        "prev_guide_normal_block",
        input.render_targets.guide_normal_block[gbuffer_previous].image,
        input.render_targets.guide_normal_block[gbuffer_previous].view,
        RT_GUIDE_NORMAL_BLOCK_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        1,
        1,
        vk::PipelineStageFlags2::FRAGMENT_SHADER | vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let mut albedo_roughness = graph.import_image(
        "albedo_roughness",
        input.render_targets.albedo_roughness.image,
        input.render_targets.albedo_roughness.view,
        RT_ALBEDO_ROUGHNESS_FORMAT,
        screen_extent,
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::UNDEFINED,
        1,
        1,
        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
            | vk::PipelineStageFlags2::FRAGMENT_SHADER
            | vk::PipelineStageFlags2::COMPUTE_SHADER,
    );
    let hdr_format = input.render_targets.hdr_intermediate_format;
    let half_screen_extent = vk::Extent3D {
        width: screen_extent.width.div_ceil(2).max(1),
        height: screen_extent.height,
        depth: 1,
    };
    let half_pixels = (half_screen_extent.width as u64) * (half_screen_extent.height as u64);
    let mut rt_radiance = graph.create_image(
        "rt_radiance",
        ImageDesc {
            extent: half_screen_extent,
            format: hdr_format,
            usage: vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
            array_layers: 1,
        },
        0,
        0,
    );
    let mut rt_denoise_scratch = graph.create_image(
        "rt_denoise_scratch",
        ImageDesc {
            extent: screen_extent,
            format: hdr_format,
            usage: vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
            array_layers: 1,
        },
        0,
        0,
    );
    let (prev_gi_reservoirs, curr_gi_reservoirs) =
        if gi_wavefront_active
            && let (Some(res_a), Some(res_b)) = (
                input.voxel_rt.gi_reservoirs_a.as_ref(),
                input.voxel_rt.gi_reservoirs_b.as_ref(),
            )
        {
            let gi_res_a = graph.import_buffer(
                "gi_reservoirs_a",
                res_a.handle,
                res_a.size,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
            );
            let gi_res_b = graph.import_buffer(
                "gi_reservoirs_b",
                res_b.handle,
                res_b.size,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
            );
            if rt_history_index == 0 {
                (Some(gi_res_a), Some(gi_res_b))
            } else {
                (Some(gi_res_b), Some(gi_res_a))
            }
        } else {
            (None, None)
        };
    let wf_queue_capacity = if gi_surface_cache_active {
        input.config.surface_cache_ray_budget as u64
    } else {
        half_pixels
    };
    let mut wf_ray_queue = graph.create_buffer(
        "wf_ray_queue",
        BufferDesc {
            size: (wf_queue_capacity * (size_of::<WfRayItem>() as u64)).max(64),
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        },
        0,
    );
    let mut wf_hit_queue = graph.create_buffer(
        "wf_hit_queue",
        BufferDesc {
            size: (wf_queue_capacity * (size_of::<WfHitItem>() as u64)).max(64),
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        },
        0,
    );
    let mut wf_shadow_queue = graph.create_buffer(
        "wf_shadow_queue",
        BufferDesc {
            size: (wf_queue_capacity * (size_of::<WfShadowRayItem>() as u64)).max(64),
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        },
        0,
    );
    let mut gi_reservoirs_temp = graph.create_buffer(
        "gi_reservoirs_temp",
        BufferDesc {
            size: (half_pixels * (size_of::<GiReservoir>() as u64)).max(64),
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        },
        0,
    );
    let mut wf_counters = graph.create_buffer(
        "wf_counters",
        BufferDesc {
            size: WF_COUNTERS_BYTES,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST,
        },
        0,
    );
    let mut sc_active_tiles = graph.create_buffer(
        "sc_active_tiles",
        BufferDesc {
            size: (SURFACE_CACHE_TILE_CAPACITY as u64 * 4).max(64),
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        },
        0,
    );
    let mut sc_counters = graph.create_buffer(
        "sc_counters",
        BufferDesc {
            size: SC_COUNTERS_BYTES,
            usage: vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST,
        },
        0,
    );
    let mut sc_ray_targets = graph.create_buffer(
        "sc_ray_targets",
        BufferDesc {
            size: (wf_queue_capacity * 4).max(64),
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        },
        0,
    );
    let mut sc_ray_radiance = graph.create_buffer(
        "sc_ray_radiance",
        BufferDesc {
            size: (wf_queue_capacity * 4).max(64),
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        },
        0,
    );
    let sc_active_handle_bda = sc_active_tiles;
    let sc_counters_handle_bda = sc_counters;
    let sc_targets_handle_bda = sc_ray_targets;
    let sc_radiance_handle_bda = sc_ray_radiance;
    let sc_stage_ready = gi_surface_cache_active
        && input.surface_cache.buffers.is_some()
        && input.surface_cache.mark_visible_pipeline != vk::Pipeline::null();
    let (
        mut sc_hash_table,
        mut sc_tile_headers,
        sc_luxel_pool_4x4,
        mut sc_filtered_4x4,
        sc_luxel_pool_1x1,
        mut sc_filtered_1x1,
        sc_freelist_4x4,
        sc_freelist_1x1,
    ) = if sc_stage_ready && let Some(sc_bufs) = input.surface_cache.buffers.as_ref() {
        let sc_stage =
            vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::FRAGMENT_SHADER;
        (
            Some(graph.import_buffer("sc_hash_table", sc_bufs.hash_table.handle, sc_bufs.hash_table.size, sc_stage)),
            Some(graph.import_buffer("sc_tile_headers", sc_bufs.tile_headers.handle, sc_bufs.tile_headers.size, sc_stage)),
            Some(graph.import_buffer("sc_luxel_pool_4x4", sc_bufs.luxel_pool_4x4.handle, sc_bufs.luxel_pool_4x4.size, sc_stage)),
            Some(graph.import_buffer("sc_filtered_4x4", sc_bufs.filtered_4x4.handle, sc_bufs.filtered_4x4.size, sc_stage)),
            Some(graph.import_buffer("sc_luxel_pool_1x1", sc_bufs.luxel_pool_1x1.handle, sc_bufs.luxel_pool_1x1.size, sc_stage)),
            Some(graph.import_buffer("sc_filtered_1x1", sc_bufs.filtered_1x1.handle, sc_bufs.filtered_1x1.size, sc_stage)),
            Some(graph.import_buffer("sc_freelist_4x4", sc_bufs.freelist_4x4.handle, sc_bufs.freelist_4x4.size, sc_stage)),
            Some(graph.import_buffer("sc_freelist_1x1", sc_bufs.freelist_1x1.handle, sc_bufs.freelist_1x1.size, sc_stage)),
        )
    } else {
        (None, None, None, None, None, None, None, None)
    };
    let mut sky_exposure_volume = input
        .sky_exposure
        .volume
        .as_ref()
        .filter(|_| features.sky_exposure_active())
        .map(|volume| {
            graph.import_buffer(
                "sky_exposure_volume",
                volume.handle,
                volume.size,
                vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::FRAGMENT_SHADER,
            )
        });
    let sky_exposure_address = if sky_exposure_volume.is_some() {
        input.sky_exposure.volume_address(input.gpu)
    } else {
        0
    };
    let wf_ray_handle_bda = wf_ray_queue;
    let wf_hit_handle_bda = wf_hit_queue;
    let wf_shadow_handle_bda = wf_shadow_queue;
    let wf_counters_handle_bda = wf_counters;
    let gi_temp_handle_bda = gi_reservoirs_temp;
    let mut rt_filtered_output = graph.create_image(
        "rt_filtered_output",
        ImageDesc {
            extent: screen_extent,
            format: hdr_format,
            usage: vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
            array_layers: 1,
        },
        0,
        0,
    );
    let direct_tile_count = u64::from(screen_extent.width.div_ceil(DIRECT_TILE_SIZE))
        * u64::from(screen_extent.height.div_ceil(DIRECT_TILE_SIZE));
    let mut di_tile_activity = graph.create_buffer(
        "di_tile_activity",
        BufferDesc {
            size: (direct_tile_count * (size_of::<u32>() as u64)).max(64),
            usage: vk::BufferUsageFlags::STORAGE_BUFFER,
        },
        0,
    );
    let di_tile_activity_handle_bda = di_tile_activity;
    let mut direct_radiance = graph.create_image(
        "direct_radiance",
        ImageDesc {
            extent: screen_extent,
            format: hdr_format,
            usage: vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
            array_layers: 1,
        },
        0,
        0,
    );
    let mut direct_filtered = graph.create_image(
        "direct_filtered",
        ImageDesc {
            extent: screen_extent,
            format: hdr_format,
            usage: vk::ImageUsageFlags::STORAGE,
            aspect: vk::ImageAspectFlags::COLOR,
            mip_levels: 1,
            array_layers: 1,
        },
        0,
        0,
    );
    let swapchain_extent = input.swapchain_extent;
    let mut swapchain = graph.import_image(
        "swapchain",
        input.swapchain_image,
        input.swapchain_view,
        input.swapchain_format,
        vk::Extent3D {
            width: swapchain_extent.width.max(1),
            height: swapchain_extent.height.max(1),
            depth: 1,
        },
        vk::ImageAspectFlags::COLOR,
        vk::ImageLayout::UNDEFINED,
        1,
        1,
        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
    );
    let scaled_output = input.render_extent != swapchain_extent;
    let mut scene_target = if scaled_output {
        graph.create_image(
            "scene_color",
            ImageDesc {
                extent: screen_extent,
                format: input.swapchain_format,
                usage: vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
                aspect: vk::ImageAspectFlags::COLOR,
                mip_levels: 1,
                array_layers: 1,
            },
            0,
            0,
        )
    } else {
        swapchain
    };

    let gpu_ptr = input.gpu as *const GpuContext as usize;
    let voxel_gpu_ptr = input.voxel_gpu as *const VoxelGpu as usize;
    let hiz_ptr = &*input.voxel_hiz as *const VoxelHiZ as usize;
    let entity_light_ptr = &*input.entity_light as *const VoxelEntityLight as usize;
    let rt_ptr = &*input.voxel_rt as *const VoxelRt as usize;
    let targets_ptr = input.render_targets as *const RenderTargets as usize;
    let extent = input.render_extent;
    let edit_job_count = input.edit_job_count;
    let max_light_instances = input.config.max_light_instances;
    let dynamic_entity_count = input.entity_light.submitted_entity_count(frame_slot);
    let lighting_direct_restir = direct_restir_active;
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
        chunk_emitter_masks = graph.read_write(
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
        let clear_uint_zero = vk::ClearValue {
            color: vk::ClearColorValue {
                uint32: [0, 0, 0, 0],
            },
        };
        guide_normal_block = graph.attach_color(
            draw_mesh_p1,
            guide_normal_block,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            clear_uint_zero,
            false,
        );
        albedo_roughness = graph.attach_color(
            draw_mesh_p1,
            albedo_roughness,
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
                    depth: 0.0,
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
                    hiz.record_mip_chain(
                        device,
                        gpu,
                        cmd,
                        targets.depth_buffer[gbuffer_current].view,
                        extent,
                    );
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
            guide_normal_block = graph.attach_color(
                draw_mesh_p2,
                guide_normal_block,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            albedo_roughness = graph.attach_color(
                draw_mesh_p2,
                albedo_roughness,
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
                    hiz.record_mip_chain(
                        device,
                        gpu,
                        cmd,
                        targets.depth_buffer[gbuffer_current].view,
                        extent,
                    );
                })),
                true,
                TELEMETRY_TAG_HIZ_BUILD_P2,
            );
            let _ = graph.read(hiz_build_p2, depth_buffer, ResourceUsage::DepthSampledRead);
            hiz_pyramid = graph.write(hiz_build_p2, hiz_pyramid, ResourceUsage::ComputeWrite);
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

        if !input.mob_render_instances.is_empty() {
            let gpu_ref = unsafe { &*(gpu_ptr as *const GpuContext) };
            let voxel_gpu_ref = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
            if voxel_gpu_ref.mob_cull_pipeline != vk::Pipeline::null()
                && voxel_gpu_ref.mob_mesh_pipeline != vk::Pipeline::null()
            {
                let max_instances = voxel_gpu_ref.mob_render_instance_capacity;
                let max_poses = voxel_gpu_ref.mob_pose_capacity;
                let instance_count = input.mob_render_instances.len().min(max_instances) as u32;
                let pose_count = input.mob_poses.len().min(max_poses);
                let disc_count = input.mob_shadow_discs.len().min(max_instances);
                let inst_offset = (input.frame_index as usize
                    * max_instances
                    * size_of::<crate::voxel_types::MobRenderInstance>())
                    as vk::DeviceSize;
                let pose_offset = (input.frame_index as usize
                    * max_poses
                    * size_of::<crate::voxel_types::BoneTransform>())
                    as vk::DeviceSize;
                let disc_offset = (input.frame_index as usize
                    * max_instances
                    * size_of::<crate::voxel_types::MobShadowDisc>())
                    as vk::DeviceSize;
                let visible_offset = (input.frame_index as usize
                    * crate::voxel_types::MAX_MOB_VISIBLE_MESHLETS
                    * size_of::<crate::voxel_types::MobVisibleMeshletItem>())
                    as vk::DeviceSize;
                let indirect_offset = (input.frame_index as u64) * 16;
                unsafe {
                    if instance_count > 0 {
                        std::ptr::copy_nonoverlapping(
                            input.mob_render_instances.as_ptr() as *const u8,
                            voxel_gpu_ref
                                .mob_render_instances
                                .mapped_ptr
                                .add(inst_offset as usize),
                            instance_count as usize
                                * size_of::<crate::voxel_types::MobRenderInstance>(),
                        );
                    }
                    if pose_count > 0 {
                        std::ptr::copy_nonoverlapping(
                            input.mob_poses.as_ptr() as *const u8,
                            voxel_gpu_ref.mob_poses.mapped_ptr.add(pose_offset as usize),
                            pose_count * size_of::<crate::voxel_types::BoneTransform>(),
                        );
                    }
                    if disc_count > 0 {
                        std::ptr::copy_nonoverlapping(
                            input.mob_shadow_discs.as_ptr() as *const u8,
                            voxel_gpu_ref
                                .mob_shadow_discs
                                .mapped_ptr
                                .add(disc_offset as usize),
                            disc_count * size_of::<crate::voxel_types::MobShadowDisc>(),
                        );
                    }
                }
                let mob_push = crate::voxel_types::MobPushConstants {
                    view_projection_matrix: input.view_projection.to_cols_array_2d(),
                    atlas_table_address: unsafe {
                        gpu_ref.device.get_buffer_device_address(
                            &vk::BufferDeviceAddressInfo::default()
                                .buffer(voxel_gpu_ref.mob_atlas_table.handle),
                        )
                    },
                    poses_address: unsafe {
                        gpu_ref.device.get_buffer_device_address(
                            &vk::BufferDeviceAddressInfo::default()
                                .buffer(voxel_gpu_ref.mob_poses.handle),
                        )
                    } + pose_offset,
                    instances_address: unsafe {
                        gpu_ref.device.get_buffer_device_address(
                            &vk::BufferDeviceAddressInfo::default()
                                .buffer(voxel_gpu_ref.mob_render_instances.handle),
                        )
                    } + inst_offset,
                    visible_items_address: unsafe {
                        gpu_ref.device.get_buffer_device_address(
                            &vk::BufferDeviceAddressInfo::default()
                                .buffer(voxel_gpu_ref.mob_visible_meshlets.handle),
                        )
                    } + visible_offset,
                    indirect_cmd_address: unsafe {
                        gpu_ref.device.get_buffer_device_address(
                            &vk::BufferDeviceAddressInfo::default()
                                .buffer(voxel_gpu_ref.mob_indirect_draw.handle),
                        )
                    } + indirect_offset,
                    instance_count,
                    max_visible_items: crate::voxel_types::MAX_MOB_VISIBLE_MESHLETS as u32,
                };
                let mob_visible_buf = graph.import_buffer(
                    "mob_visible_meshlets",
                    voxel_gpu_ref.mob_visible_meshlets.handle,
                    voxel_gpu_ref.mob_visible_meshlets.size,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                );
                let mob_indirect_buf = graph.import_buffer(
                    "mob_indirect_draw",
                    voxel_gpu_ref.mob_indirect_draw.handle,
                    voxel_gpu_ref.mob_indirect_draw.size,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                );
                let mob_cull = graph.add_pass(
                    "mob_cull",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let clear_cmd: [u32; 4] = [0, 1, 1, 0];
                        unsafe {
                            device.cmd_update_buffer(
                                cmd,
                                voxel_gpu.mob_indirect_draw.handle,
                                indirect_offset,
                                bytemuck::cast_slice(&clear_cmd),
                            );
                            let barrier = [vk::MemoryBarrier2::default()
                                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                                .dst_access_mask(
                                    vk::AccessFlags2::SHADER_READ
                                        | vk::AccessFlags2::SHADER_WRITE,
                                )];
                            device.cmd_pipeline_barrier2(
                                cmd,
                                &vk::DependencyInfo::default().memory_barriers(&barrier),
                            );
                            device.cmd_bind_pipeline(
                                cmd,
                                vk::PipelineBindPoint::COMPUTE,
                                voxel_gpu.mob_cull_pipeline,
                            );
                            device.cmd_push_constants(
                                cmd,
                                voxel_gpu.mob_pipeline_layout,
                                vk::ShaderStageFlags::COMPUTE
                                    | vk::ShaderStageFlags::MESH_EXT
                                    | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                bytemuck::bytes_of(&mob_push),
                            );
                            device.cmd_dispatch(cmd, instance_count.div_ceil(64), 1, 1);
                        }
                    })),
                    false,
                    TELEMETRY_TAG_MOB_CULL,
                );
                let mob_visible_buf =
                    graph.write(mob_cull, mob_visible_buf, ResourceUsage::ComputeWrite);
                let mob_indirect_buf = graph.read_write(
                    mob_cull,
                    mob_indirect_buf,
                    ResourceUsage::ComputeReadWrite,
                );

                let draw_mobs = graph.add_graphics_pass(
                    "draw_mobs",
                    extent,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let viewports = [vk::Viewport::default()
                            .width(extent.width as f32)
                            .height(extent.height as f32)
                            .min_depth(0.0)
                            .max_depth(1.0)];
                        let scissors = [vk::Rect2D::default()
                            .offset(vk::Offset2D { x: 0, y: 0 })
                            .extent(extent)];
                        unsafe {
                            device.cmd_set_viewport(cmd, 0, &viewports);
                            device.cmd_set_scissor(cmd, 0, &scissors);
                            device.cmd_bind_pipeline(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                voxel_gpu.mob_mesh_pipeline,
                            );
                            device.cmd_push_constants(
                                cmd,
                                voxel_gpu.mob_pipeline_layout,
                                vk::ShaderStageFlags::COMPUTE
                                    | vk::ShaderStageFlags::MESH_EXT
                                    | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                bytemuck::bytes_of(&mob_push),
                            );
                            gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
                                cmd,
                                voxel_gpu.mob_indirect_draw.handle,
                                indirect_offset,
                                1,
                                16,
                            );
                        }
                    })),
                    false,
                    TELEMETRY_TAG_MOB_DRAW,
                );
                let _ = graph.read(draw_mobs, mob_visible_buf, ResourceUsage::MeshShaderRead);
                let _ = graph.read(draw_mobs, mob_indirect_buf, ResourceUsage::IndirectRead);
                guide_normal_block = graph.attach_color(
                    draw_mobs,
                    guide_normal_block,
                    vk::AttachmentLoadOp::LOAD,
                    vk::AttachmentStoreOp::STORE,
                    vk::ClearValue::default(),
                    false,
                );
                albedo_roughness = graph.attach_color(
                    draw_mobs,
                    albedo_roughness,
                    vk::AttachmentLoadOp::LOAD,
                    vk::AttachmentStoreOp::STORE,
                    vk::ClearValue::default(),
                    false,
                );
                depth_buffer = graph.attach_depth(
                    draw_mobs,
                    depth_buffer,
                    vk::AttachmentLoadOp::LOAD,
                    vk::AttachmentStoreOp::STORE,
                    vk::ClearValue::default(),
                    false,
                );
            }
        }

        if !input.mob_proxies.is_empty() {
            let gpu_ref = unsafe { &*(gpu_ptr as *const GpuContext) };
            let voxel_gpu_ref = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
            if voxel_gpu_ref.mob_proxy_pipeline != vk::Pipeline::null() {
                let max_count = voxel_gpu_ref.mob_proxy_instance_capacity;
                let mob_proxy_count = input.mob_proxies.len().min(max_count) as u32;
                let slot_offset_bytes = (input.frame_index as usize
                    * max_count
                    * size_of::<crate::voxel_types::MobProxyInstance>())
                    as vk::DeviceSize;
                let copy_bytes =
                    mob_proxy_count as usize * size_of::<crate::voxel_types::MobProxyInstance>();
                unsafe {
                    let dst = voxel_gpu_ref
                        .mob_proxy_instances
                        .mapped_ptr
                        .add(slot_offset_bytes as usize);
                    std::ptr::copy_nonoverlapping(
                        input.mob_proxies.as_ptr() as *const u8,
                        dst,
                        copy_bytes,
                    );
                }
                let bda_info = vk::BufferDeviceAddressInfo::default()
                    .buffer(voxel_gpu_ref.mob_proxy_instances.handle);
                let instances_address =
                    unsafe { gpu_ref.device.get_buffer_device_address(&bda_info) }
                        + slot_offset_bytes;
                let mob_push = crate::voxel_types::MobProxyPushConstants {
                    view_projection_matrix: input.view_projection.to_cols_array_2d(),
                    instances_address,
                    instance_count: mob_proxy_count,
                    padding: 0,
                };
                let draw_mob_proxies = graph.add_graphics_pass(
                    "draw_mob_proxies",
                    extent,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let viewports = [vk::Viewport::default()
                            .width(extent.width as f32)
                            .height(extent.height as f32)
                            .min_depth(0.0)
                            .max_depth(1.0)];
                        let scissors = [vk::Rect2D::default()
                            .offset(vk::Offset2D { x: 0, y: 0 })
                            .extent(extent)];
                        unsafe {
                            device.cmd_set_viewport(cmd, 0, &viewports);
                            device.cmd_set_scissor(cmd, 0, &scissors);
                            device.cmd_bind_pipeline(
                                cmd,
                                vk::PipelineBindPoint::GRAPHICS,
                                voxel_gpu.mob_proxy_pipeline,
                            );
                            device.cmd_push_constants(
                                cmd,
                                voxel_gpu.mob_proxy_pipeline_layout,
                                vk::ShaderStageFlags::MESH_EXT | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                bytemuck::bytes_of(&mob_push),
                            );
                            gpu.mesh_shader_loader
                                .cmd_draw_mesh_tasks(cmd, mob_proxy_count, 1, 1);
                        }
                    })),
                    false,
                    TELEMETRY_TAG_MOB_PROXY_DRAW,
                );
                guide_normal_block = graph.attach_color(
                    draw_mob_proxies,
                    guide_normal_block,
                    vk::AttachmentLoadOp::LOAD,
                    vk::AttachmentStoreOp::STORE,
                    vk::ClearValue::default(),
                    false,
                );
                albedo_roughness = graph.attach_color(
                    draw_mob_proxies,
                    albedo_roughness,
                    vk::AttachmentLoadOp::LOAD,
                    vk::AttachmentStoreOp::STORE,
                    vk::ClearValue::default(),
                    false,
                );
                depth_buffer = graph.attach_depth(
                    draw_mob_proxies,
                    depth_buffer,
                    vk::AttachmentLoadOp::LOAD,
                    vk::AttachmentStoreOp::STORE,
                    vk::ClearValue::default(),
                    false,
                );
            }
        }

        if let Some(volume_handle) = sky_exposure_volume
            && let Some(packed_layer) = input.sky_exposure.next_layer(
                input.snapshot.world_revision,
                edit_job_count > 0,
                input.camera_position,
            )
        {
            let sky_push_constants = VoxelPushConstants {
                batch_job_offset: packed_layer,
                ..push_constants
            };
            let sky_pipeline = input.sky_exposure.update_pipeline;
            let sky_update = graph.add_pass(
                "sky_exposure_update",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    dispatch_sc_compute(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &sky_push_constants,
                        sky_pipeline,
                        SKY_EXPOSURE_GROUPS_X,
                        SKY_EXPOSURE_GROUPS_Z,
                        1,
                    );
                })),
                false,
                TELEMETRY_TAG_SKY_EXPOSURE,
            );
            let _ = graph.read(sky_update, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(sky_update, chunk_headers, ResourceUsage::ComputeRead);
            sky_exposure_volume =
                Some(graph.read_write(sky_update, volume_handle, ResourceUsage::ComputeReadWrite));
        }

        let subvoxel_instance_count = {
            let voxel_gpu_ref = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
            if voxel_gpu_ref.subvoxel_cull_pipeline != vk::Pipeline::null() {
                input
                    .subvoxel_instances
                    .len()
                    .min(voxel_gpu_ref.subvoxel_gpu.max_instances as usize) as u32
            } else {
                0
            }
        };
        let mut subvoxel_indirect_buf_opt = None;
        let mut subvoxel_translucent_buf_opt = None;
        if subvoxel_instance_count > 0 {
            let voxel_gpu_ref = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
            let subvoxel_indirect_buf = graph.import_buffer(
                "subvoxel_indirect_cmds",
                voxel_gpu_ref.subvoxel_gpu.indirect_cmds.handle,
                voxel_gpu_ref.subvoxel_gpu.indirect_cmds.size,
                vk::PipelineStageFlags2::ALL_COMMANDS,
            );
            let subvoxel_outside_buf = graph.import_buffer(
                "subvoxel_opaque_outside_items",
                voxel_gpu_ref.subvoxel_gpu.opaque_outside_items.handle,
                voxel_gpu_ref.subvoxel_gpu.opaque_outside_items.size,
                vk::PipelineStageFlags2::ALL_COMMANDS,
            );
            let subvoxel_inside_buf = graph.import_buffer(
                "subvoxel_opaque_inside_items",
                voxel_gpu_ref.subvoxel_gpu.opaque_inside_items.handle,
                voxel_gpu_ref.subvoxel_gpu.opaque_inside_items.size,
                vk::PipelineStageFlags2::ALL_COMMANDS,
            );
            let subvoxel_translucent_buf = graph.import_buffer(
                "subvoxel_translucent_items",
                voxel_gpu_ref.subvoxel_gpu.translucent_items.handle,
                voxel_gpu_ref.subvoxel_gpu.translucent_items.size,
                vk::PipelineStageFlags2::ALL_COMMANDS,
            );
            let subvoxel_hash_buf = graph.import_buffer(
                "subvoxel_hash_table",
                voxel_gpu_ref.subvoxel_gpu.hash_table.handle,
                voxel_gpu_ref.subvoxel_gpu.hash_table.size,
                vk::PipelineStageFlags2::ALL_COMMANDS,
            );
            let hiz_pyramid_view_cull = input.voxel_hiz.pyramid_image.view;
            let hiz_sampler_cull = input.voxel_hiz.minmax_sampler;
            let hiz_globals_offset_cull = hiz_globals_offset;
            let subvoxel_cull = graph.add_pass(
                "subvoxel_cull",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    unsafe {
                        device.cmd_bind_descriptor_sets(
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            gpu.compute_pipeline_layout,
                            0,
                            &[voxel_gpu.descriptor_set],
                            &dynamic_offsets,
                        );
                        device.cmd_push_constants(
                            cmd,
                            gpu.compute_pipeline_layout,
                            vk::ShaderStageFlags::COMPUTE,
                            0,
                            bytemuck::bytes_of(&push_constants),
                        );
                    }
                    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
                        let hiz_info = [vk::DescriptorImageInfo::default()
                            .sampler(hiz_sampler_cull)
                            .image_view(hiz_pyramid_view_cull)
                            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
                        let hiz_g = [vk::DescriptorBufferInfo::default()
                            .buffer(voxel_gpu.hiz_globals_ubo.handle)
                            .offset(hiz_globals_offset_cull)
                            .range(size_of::<HiZGlobals>() as vk::DeviceSize)];
                        let rtg = [vk::DescriptorBufferInfo::default()
                            .buffer(voxel_gpu.rt_globals_ubo.handle)
                            .offset(rt_globals_offset)
                            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
                        let writes = [
                            vk::WriteDescriptorSet::default()
                                .dst_binding(FRAME_PUSH_BINDING_HIZ_PYRAMID)
                                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                                .image_info(&hiz_info),
                            vk::WriteDescriptorSet::default()
                                .dst_binding(FRAME_PUSH_BINDING_HIZ_GLOBALS)
                                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                                .buffer_info(&hiz_g),
                            vk::WriteDescriptorSet::default()
                                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                                .buffer_info(&rtg),
                        ];
                        push_descriptors(
                            push_loader,
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            gpu.compute_pipeline_layout,
                            1,
                            &writes,
                        );
                    }
                    let compute_barrier = vk::MemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                        .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                        .dst_access_mask(
                            vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
                        );
                    let barriers = [compute_barrier];
                    let dep = vk::DependencyInfo::default().memory_barriers(&barriers);
                    unsafe {
                        device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            voxel_gpu.subvoxel_cull_reset_pipeline,
                        );
                        device.cmd_dispatch(cmd, 1, 1, 1);
                        device.cmd_pipeline_barrier2(cmd, &dep);
                        device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            voxel_gpu.subvoxel_cull_pipeline,
                        );
                        device.cmd_dispatch(cmd, subvoxel_instance_count.div_ceil(64), 1, 1);
                        device.cmd_pipeline_barrier2(cmd, &dep);
                        device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            voxel_gpu.subvoxel_cull_finalize_pipeline,
                        );
                        device.cmd_dispatch(cmd, 1, 1, 1);
                    }
                })),
                false,
                TELEMETRY_TAG_SUBVOXEL_CULL,
            );
            let subvoxel_indirect_buf =
                graph.read_write(subvoxel_cull, subvoxel_indirect_buf, ResourceUsage::ComputeReadWrite);
            let subvoxel_outside_buf =
                graph.write(subvoxel_cull, subvoxel_outside_buf, ResourceUsage::ComputeWrite);
            let subvoxel_inside_buf =
                graph.write(subvoxel_cull, subvoxel_inside_buf, ResourceUsage::ComputeWrite);
            let subvoxel_translucent_buf =
                graph.write(subvoxel_cull, subvoxel_translucent_buf, ResourceUsage::ComputeWrite);
            let _ = graph.read(subvoxel_cull, hiz_pyramid, ResourceUsage::SampledRead);

            let hash_clear_groups =
                (crate::voxel_types::SUBVOXEL_HASH_CAPACITY as u32).div_ceil(64);
            let subvoxel_hash_build = graph.add_pass(
                "subvoxel_hash_build",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    unsafe {
                        device.cmd_bind_descriptor_sets(
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            gpu.compute_pipeline_layout,
                            0,
                            &[voxel_gpu.descriptor_set],
                            &dynamic_offsets,
                        );
                        device.cmd_push_constants(
                            cmd,
                            gpu.compute_pipeline_layout,
                            vk::ShaderStageFlags::COMPUTE,
                            0,
                            bytemuck::bytes_of(&push_constants),
                        );
                    }
                    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
                        let rtg = [vk::DescriptorBufferInfo::default()
                            .buffer(voxel_gpu.rt_globals_ubo.handle)
                            .offset(rt_globals_offset)
                            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
                        let writes = [vk::WriteDescriptorSet::default()
                            .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                            .buffer_info(&rtg)];
                        push_descriptors(
                            push_loader,
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            gpu.compute_pipeline_layout,
                            1,
                            &writes,
                        );
                    }
                    let compute_barrier = vk::MemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                        .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                        .dst_access_mask(
                            vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
                        );
                    let barriers = [compute_barrier];
                    let dep = vk::DependencyInfo::default().memory_barriers(&barriers);
                    unsafe {
                        device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            voxel_gpu.subvoxel_hash_clear_pipeline,
                        );
                        device.cmd_dispatch(cmd, hash_clear_groups, 1, 1);
                        device.cmd_pipeline_barrier2(cmd, &dep);
                        device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::COMPUTE,
                            voxel_gpu.subvoxel_hash_build_pipeline,
                        );
                        device.cmd_dispatch(cmd, subvoxel_instance_count.div_ceil(64), 1, 1);
                    }
                })),
                true,
                TELEMETRY_TAG_SUBVOXEL_HASH_BUILD,
            );
            let _ = graph.write(subvoxel_hash_build, subvoxel_hash_buf, ResourceUsage::ComputeWrite);

            let draw_subvoxels_opaque = graph.add_graphics_pass(
                "draw_subvoxels_opaque",
                extent,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let viewports = [vk::Viewport::default()
                        .width(extent.width as f32)
                        .height(extent.height as f32)
                        .min_depth(0.0)
                        .max_depth(1.0)];
                    let scissors = [vk::Rect2D::default()
                        .offset(vk::Offset2D { x: 0, y: 0 })
                        .extent(extent)];
                    unsafe {
                        device.cmd_set_viewport(cmd, 0, &viewports);
                        device.cmd_set_scissor(cmd, 0, &scissors);
                        device.cmd_bind_descriptor_sets(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            gpu.graphics_pipeline_layout,
                            0,
                            &[voxel_gpu.descriptor_set],
                            &dynamic_offsets,
                        );
                        device.cmd_push_constants(
                            cmd,
                            gpu.graphics_pipeline_layout,
                            vk::ShaderStageFlags::MESH_EXT | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&push_constants),
                        );
                    }
                    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
                        let rtg = [vk::DescriptorBufferInfo::default()
                            .buffer(voxel_gpu.rt_globals_ubo.handle)
                            .offset(rt_globals_offset)
                            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
                        let writes = [vk::WriteDescriptorSet::default()
                            .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                            .buffer_info(&rtg)];
                        push_descriptors(
                            push_loader,
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            gpu.graphics_pipeline_layout,
                            1,
                            &writes,
                        );
                    }
                    unsafe {
                        device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            voxel_gpu.subvoxel_opaque_outside_pipeline,
                        );
                        gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
                            cmd,
                            voxel_gpu.subvoxel_gpu.indirect_cmds.handle,
                            0,
                            1,
                            12,
                        );
                        device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            voxel_gpu.subvoxel_opaque_inside_pipeline,
                        );
                        gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
                            cmd,
                            voxel_gpu.subvoxel_gpu.indirect_cmds.handle,
                            12,
                            1,
                            12,
                        );
                    }
                })),
                false,
                TELEMETRY_TAG_SUBVOXEL_DRAW_OPAQUE,
            );
            let _ = graph.read(draw_subvoxels_opaque, subvoxel_indirect_buf, ResourceUsage::IndirectRead);
            let _ = graph.read(draw_subvoxels_opaque, subvoxel_indirect_buf, ResourceUsage::MeshShaderRead);
            let _ = graph.read(draw_subvoxels_opaque, subvoxel_outside_buf, ResourceUsage::MeshShaderRead);
            let _ = graph.read(draw_subvoxels_opaque, subvoxel_inside_buf, ResourceUsage::MeshShaderRead);
            guide_normal_block = graph.attach_color(
                draw_subvoxels_opaque,
                guide_normal_block,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            albedo_roughness = graph.attach_color(
                draw_subvoxels_opaque,
                albedo_roughness,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            depth_buffer = graph.attach_depth(
                draw_subvoxels_opaque,
                depth_buffer,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );

            subvoxel_indirect_buf_opt = Some(subvoxel_indirect_buf);
            subvoxel_translucent_buf_opt = Some(subvoxel_translucent_buf);
        }

        if needs_light_grid
            && let (
                Some(instances_handle),
                Some(id_table_handle),
                Some(grid_headers_handle),
                Some(grid_indices_handle),
            ) = (
                entity_light_instances,
                entity_light_id_table,
                entity_light_grid_headers,
                entity_light_grid_indices,
            )
        {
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
            let id_table_handle =
                graph.write(light_clear, id_table_handle, ResourceUsage::TransferDst);
            let grid_headers_handle =
                graph.write(light_clear, grid_headers_handle, ResourceUsage::TransferDst);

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
            let instances_handle =
                graph.write(light_collect, instances_handle, ResourceUsage::ComputeWrite);
            let id_table_handle = graph.read_write(
                light_collect,
                id_table_handle,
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
                instances_handle,
                ResourceUsage::ComputeRead,
            );
            let grid_headers_handle = graph.read_write(
                light_grid_count,
                grid_headers_handle,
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
            let grid_headers_handle = graph.read_write(
                light_grid_allocate,
                grid_headers_handle,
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
                instances_handle,
                ResourceUsage::ComputeRead,
            );
            let grid_headers_handle = graph.read_write(
                light_grid_scatter,
                grid_headers_handle,
                ResourceUsage::ComputeReadWrite,
            );
            let grid_indices_handle = graph.write(
                light_grid_scatter,
                grid_indices_handle,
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

            entity_light_instances = Some(instances_handle);
            entity_light_id_table = Some(id_table_handle);
            entity_light_grid_headers = Some(grid_headers_handle);
            entity_light_grid_indices = Some(grid_indices_handle);
        }

        if lighting_direct_restir
            && let (
                Some(instances_handle),
                Some(id_table_handle),
                Some(grid_headers_handle),
                Some(grid_indices_handle),
                Some(di_a_handle),
                Some(di_b_handle),
            ) = (
                entity_light_instances,
                entity_light_id_table,
                entity_light_grid_headers,
                entity_light_grid_indices,
                di_reservoirs_a,
                di_reservoirs_b,
            )
        {
            let dr_handle = direct_radiance;
            let df_handle = direct_filtered;
            let direct_initial = graph.add_pass(
                "light_direct_initial_temporal",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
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
                        fg.get_vk_image_view(dr_handle),
                        fg.get_vk_image_view(df_handle),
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
            let _ = graph.read(direct_initial, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(
                direct_initial,
                guide_normal_block,
                ResourceUsage::SampledRead,
            );
            let _ = graph.read(
                direct_initial,
                albedo_roughness,
                ResourceUsage::SampledRead,
            );
            let _ = graph.read(direct_initial, prev_depth, ResourceUsage::DepthSampledRead);
            let _ = graph.read(
                direct_initial,
                prev_guide_normal_block,
                ResourceUsage::SampledRead,
            );
            let _ = graph.read(direct_initial, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(
                direct_initial,
                instances_handle,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(
                direct_initial,
                id_table_handle,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(
                direct_initial,
                grid_headers_handle,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(
                direct_initial,
                grid_indices_handle,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(direct_initial, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_initial, chunk_headers, ResourceUsage::ComputeRead);
            let di_a_handle = graph.read_write(
                direct_initial,
                di_a_handle,
                ResourceUsage::ComputeReadWrite,
            );
            let di_b_handle = graph.read_write(
                direct_initial,
                di_b_handle,
                ResourceUsage::ComputeReadWrite,
            );
            di_tile_activity = graph.write(
                direct_initial,
                di_tile_activity,
                ResourceUsage::ComputeWrite,
            );
            direct_radiance = graph.write(
                direct_initial,
                direct_radiance,
                ResourceUsage::ComputeWrite,
            );
            direct_filtered = graph.write(
                direct_initial,
                direct_filtered,
                ResourceUsage::ComputeWrite,
            );

            let dr_handle_spatial = direct_radiance;
            let df_handle_spatial = direct_filtered;
            let direct_spatial = graph.add_pass(
                "light_direct_spatial",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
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
                        fg.get_vk_image_view(dr_handle_spatial),
                        fg.get_vk_image_view(df_handle_spatial),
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
            let _ = graph.read(direct_spatial, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(
                direct_spatial,
                guide_normal_block,
                ResourceUsage::SampledRead,
            );
            let _ = graph.read(
                direct_spatial,
                albedo_roughness,
                ResourceUsage::SampledRead,
            );
            let _ = graph.read(direct_spatial, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(
                direct_spatial,
                instances_handle,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(
                direct_spatial,
                id_table_handle,
                ResourceUsage::ComputeRead,
            );
            let _ = graph.read(direct_spatial, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_spatial, chunk_headers, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_spatial, di_a_handle, ResourceUsage::ComputeRead);
            let _ = graph.read(direct_spatial, di_b_handle, ResourceUsage::ComputeRead);
            di_tile_activity = graph.read_write(
                direct_spatial,
                di_tile_activity,
                ResourceUsage::ComputeReadWrite,
            );
            direct_radiance =
                graph.write(direct_spatial, direct_radiance, ResourceUsage::ComputeWrite);

            let dr_handle_a1 = direct_radiance;
            let df_handle_a1 = direct_filtered;
            let atrous1 = graph.add_pass(
                "light_direct_atrous_1",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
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
                        fg.get_vk_image_view(dr_handle_a1),
                        fg.get_vk_image_view(df_handle_a1),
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
            let _ = graph.read(atrous1, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(atrous1, guide_normal_block, ResourceUsage::SampledRead);
            let _ = graph.read(atrous1, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous1, di_tile_activity, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous1, direct_radiance, ResourceUsage::ComputeRead);
            direct_filtered = graph.write(atrous1, direct_filtered, ResourceUsage::ComputeWrite);

            let dr_handle_a2 = direct_radiance;
            let df_handle_a2 = direct_filtered;
            let atrous2 = graph.add_pass(
                "light_direct_atrous_2",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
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
                        fg.get_vk_image_view(dr_handle_a2),
                        fg.get_vk_image_view(df_handle_a2),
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
            let _ = graph.read(atrous2, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(atrous2, guide_normal_block, ResourceUsage::SampledRead);
            let _ = graph.read(atrous2, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous2, di_tile_activity, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous2, direct_filtered, ResourceUsage::ComputeRead);
            direct_radiance = graph.write(atrous2, direct_radiance, ResourceUsage::ComputeWrite);

            let dr_handle_a3 = direct_radiance;
            let df_handle_a3 = direct_filtered;
            let atrous3 = graph.add_pass(
                "light_direct_atrous_3",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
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
                        fg.get_vk_image_view(dr_handle_a3),
                        fg.get_vk_image_view(df_handle_a3),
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
            let _ = graph.read(atrous3, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(atrous3, guide_normal_block, ResourceUsage::SampledRead);
            let _ = graph.read(atrous3, entity_light_state, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous3, di_tile_activity, ResourceUsage::ComputeRead);
            let _ = graph.read(atrous3, direct_radiance, ResourceUsage::ComputeRead);
            direct_filtered = graph.write(atrous3, direct_filtered, ResourceUsage::ComputeWrite);
        }

        if gi_wavefront_active
            && let (Some(prev_gi_reservoirs), Some(mut curr_gi_reservoirs)) =
                (prev_gi_reservoirs, curr_gi_reservoirs)
        {
            let wf_cnt_clear = wf_counters;
            let wf_clear = graph.add_pass(
                "wf_clear_counters",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let buf = fg.get_vk_buffer(wf_cnt_clear);
                    unsafe { device.cmd_fill_buffer(cmd, buf, 0, WF_COUNTERS_BYTES, 0) };
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            wf_counters = graph.write(wf_clear, wf_counters, ResourceUsage::TransferDst);

            let rt_rad_rg = rt_radiance;
            let rt_scr_rg = rt_denoise_scratch;
            let rt_flt_rg = rt_filtered_output;
            let wf_raygen = graph.add_pass(
                "wf_raygen",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        fg.get_vk_image_view(rt_rad_rg),
                        fg.get_vk_image_view(rt_scr_rg),
                        fg.get_vk_image_view(rt_flt_rg),
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.wf_raygen_pipeline,
                        extent,
                        true,
                    );
                })),
                false,
                TELEMETRY_TAG_WF_RAYGEN,
            );
            let _ = graph.read(wf_raygen, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(wf_raygen, guide_normal_block, ResourceUsage::SampledRead);
            wf_ray_queue = graph.write(wf_raygen, wf_ray_queue, ResourceUsage::ComputeWrite);
            curr_gi_reservoirs =
                graph.write(wf_raygen, curr_gi_reservoirs, ResourceUsage::ComputeWrite);
            rt_radiance = graph.write(wf_raygen, rt_radiance, ResourceUsage::ComputeWrite);
            wf_counters = graph.read_write(wf_raygen, wf_counters, ResourceUsage::ComputeReadWrite);

            let wf_finalize_ray = graph.add_pass(
                "wf_finalize_ray",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    dispatch_rt_single(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.wf_finalize_ray_pipeline,
                    );
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            wf_counters =
                graph.read_write(wf_finalize_ray, wf_counters, ResourceUsage::ComputeReadWrite);

            let rt_rad_is = rt_radiance;
            let rt_scr_is = rt_denoise_scratch;
            let rt_flt_is = rt_filtered_output;
            let wf_cnt_is = wf_counters;
            let wf_intersect = graph.add_pass(
                "wf_intersect",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_indirect(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        fg.get_vk_image_view(rt_rad_is),
                        fg.get_vk_image_view(rt_scr_is),
                        fg.get_vk_image_view(rt_flt_is),
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.wf_intersect_pipeline,
                        fg.get_vk_buffer(wf_cnt_is),
                        WF_RAY_DISPATCH_OFFSET,
                    );
                })),
                false,
                TELEMETRY_TAG_WF_INTERSECT,
            );
            let _ = graph.read(wf_intersect, wf_counters, ResourceUsage::IndirectRead);
            let _ = graph.read(wf_intersect, wf_ray_queue, ResourceUsage::ComputeRead);
            let _ = graph.read(wf_intersect, guide_normal_block, ResourceUsage::SampledRead);
            if let Some(volume_handle) = sky_exposure_volume {
                let _ = graph.read(wf_intersect, volume_handle, ResourceUsage::ComputeRead);
            }
            let _ = graph.read(wf_intersect, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(wf_intersect, chunk_headers, ResourceUsage::ComputeRead);
            wf_hit_queue = graph.write(wf_intersect, wf_hit_queue, ResourceUsage::ComputeWrite);
            curr_gi_reservoirs = graph.read_write(
                wf_intersect,
                curr_gi_reservoirs,
                ResourceUsage::ComputeReadWrite,
            );
            rt_radiance =
                graph.read_write(wf_intersect, rt_radiance, ResourceUsage::ComputeReadWrite);
            wf_counters =
                graph.read_write(wf_intersect, wf_counters, ResourceUsage::ComputeReadWrite);

            let wf_finalize_hit = graph.add_pass(
                "wf_finalize_hit",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    dispatch_rt_single(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.wf_finalize_hit_pipeline,
                    );
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            wf_counters =
                graph.read_write(wf_finalize_hit, wf_counters, ResourceUsage::ComputeReadWrite);

            let rt_rad_hs = rt_radiance;
            let rt_scr_hs = rt_denoise_scratch;
            let rt_flt_hs = rt_filtered_output;
            let wf_cnt_hs = wf_counters;
            let wf_hit_shade = graph.add_pass(
                "wf_hit_shade",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_indirect(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        fg.get_vk_image_view(rt_rad_hs),
                        fg.get_vk_image_view(rt_scr_hs),
                        fg.get_vk_image_view(rt_flt_hs),
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.wf_hit_shade_pipeline,
                        fg.get_vk_buffer(wf_cnt_hs),
                        WF_HIT_DISPATCH_OFFSET,
                    );
                })),
                false,
                TELEMETRY_TAG_WF_HIT_SHADE,
            );
            let _ = graph.read(wf_hit_shade, wf_counters, ResourceUsage::IndirectRead);
            let _ = graph.read(wf_hit_shade, wf_hit_queue, ResourceUsage::ComputeRead);
            if needs_light_grid
                && let (
                    Some(instances_handle),
                    Some(grid_headers_handle),
                    Some(grid_indices_handle),
                ) = (
                    entity_light_instances,
                    entity_light_grid_headers,
                    entity_light_grid_indices,
                )
            {
                let _ = graph.read(wf_hit_shade, instances_handle, ResourceUsage::ComputeRead);
                let _ = graph.read(wf_hit_shade, grid_headers_handle, ResourceUsage::ComputeRead);
                let _ = graph.read(wf_hit_shade, grid_indices_handle, ResourceUsage::ComputeRead);
            }
            rt_radiance =
                graph.read_write(wf_hit_shade, rt_radiance, ResourceUsage::ComputeReadWrite);
            if gi_bounce_shadows_active {
                wf_shadow_queue =
                    graph.write(wf_hit_shade, wf_shadow_queue, ResourceUsage::ComputeWrite);
            }
            wf_counters =
                graph.read_write(wf_hit_shade, wf_counters, ResourceUsage::ComputeReadWrite);

            if gi_bounce_shadows_active {
                let wf_finalize_shadow = graph.add_pass(
                    "wf_finalize_shadow",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                        dispatch_rt_single(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            dynamic_offsets,
                            rt_globals_offset,
                            &push_constants,
                            rt.wf_finalize_shadow_pipeline,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                wf_counters = graph.read_write(
                    wf_finalize_shadow,
                    wf_counters,
                    ResourceUsage::ComputeReadWrite,
                );

                let rt_rad_sh = rt_radiance;
                let rt_scr_sh = rt_denoise_scratch;
                let rt_flt_sh = rt_filtered_output;
                let wf_cnt_sh = wf_counters;
                let wf_shadow_traverse = graph.add_pass(
                    "wf_shadow_traverse",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                        let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                        dispatch_rt_indirect(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            targets,
                            fg.get_vk_image_view(rt_rad_sh),
                            fg.get_vk_image_view(rt_scr_sh),
                            fg.get_vk_image_view(rt_flt_sh),
                            gbuffer_current,
                            gbuffer_previous,
                            dynamic_offsets,
                            rt_globals_offset,
                            &push_constants,
                            rt.wf_shadow_traverse_pipeline,
                            fg.get_vk_buffer(wf_cnt_sh),
                            WF_SHADOW_DISPATCH_OFFSET,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_WF_SHADOW_TRAVERSE,
                );
                let _ = graph.read(wf_shadow_traverse, wf_counters, ResourceUsage::IndirectRead);
                let _ = graph.read(wf_shadow_traverse, wf_counters, ResourceUsage::ComputeRead);
                let _ = graph.read(
                    wf_shadow_traverse,
                    wf_shadow_queue,
                    ResourceUsage::ComputeRead,
                );
                let _ = graph.read(
                    wf_shadow_traverse,
                    curr_gi_reservoirs,
                    ResourceUsage::ComputeRead,
                );
                let _ = graph.read(
                    wf_shadow_traverse,
                    occupancy_pool,
                    ResourceUsage::ComputeRead,
                );
                let _ = graph.read(
                    wf_shadow_traverse,
                    chunk_headers,
                    ResourceUsage::ComputeRead,
                );
                rt_radiance = graph.read_write(
                    wf_shadow_traverse,
                    rt_radiance,
                    ResourceUsage::ComputeReadWrite,
                );
            }

            let rt_rad_gt = rt_radiance;
            let rt_scr_gt = rt_denoise_scratch;
            let rt_flt_gt = rt_filtered_output;
            let gi_temporal = graph.add_pass(
                "gi_restir_temporal",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        fg.get_vk_image_view(rt_rad_gt),
                        fg.get_vk_image_view(rt_scr_gt),
                        fg.get_vk_image_view(rt_flt_gt),
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.gi_restir_temporal_pipeline,
                        extent,
                        true,
                    );
                })),
                false,
                TELEMETRY_TAG_GI_RESTIR_TEMPORAL,
            );
            let _ = graph.read(gi_temporal, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(gi_temporal, guide_normal_block, ResourceUsage::SampledRead);
            let _ = graph.read(gi_temporal, prev_depth, ResourceUsage::DepthSampledRead);
            let _ = graph.read(
                gi_temporal,
                prev_guide_normal_block,
                ResourceUsage::SampledRead,
            );
            let _ = graph.read(gi_temporal, rt_radiance, ResourceUsage::ComputeRead);
            let _ = graph.read(gi_temporal, curr_gi_reservoirs, ResourceUsage::ComputeRead);
            let _ = graph.read(gi_temporal, prev_gi_reservoirs, ResourceUsage::ComputeRead);
            gi_reservoirs_temp =
                graph.write(gi_temporal, gi_reservoirs_temp, ResourceUsage::ComputeWrite);

            let rt_rad_gs = rt_radiance;
            let rt_scr_gs = rt_denoise_scratch;
            let rt_flt_gs = rt_filtered_output;
            let gi_spatial = graph.add_pass(
                "gi_restir_spatial",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        fg.get_vk_image_view(rt_rad_gs),
                        fg.get_vk_image_view(rt_scr_gs),
                        fg.get_vk_image_view(rt_flt_gs),
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.gi_restir_spatial_pipeline,
                        extent,
                        true,
                    );
                })),
                true,
                TELEMETRY_TAG_GI_RESTIR_SPATIAL,
            );
            let _ = graph.read(gi_spatial, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(gi_spatial, guide_normal_block, ResourceUsage::SampledRead);
            let _ = graph.read(gi_spatial, gi_reservoirs_temp, ResourceUsage::ComputeRead);
            let _ = graph.read(gi_spatial, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(gi_spatial, chunk_headers, ResourceUsage::ComputeRead);
            curr_gi_reservoirs =
                graph.write(gi_spatial, curr_gi_reservoirs, ResourceUsage::ComputeWrite);
            wf_shadow_queue =
                graph.write(gi_spatial, wf_shadow_queue, ResourceUsage::ComputeWrite);
            wf_counters =
                graph.read_write(gi_spatial, wf_counters, ResourceUsage::ComputeReadWrite);

            if gi_spatial_reuse_active {
                let wf_finalize_spatial = graph.add_pass(
                    "wf_finalize_spatial",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                        dispatch_rt_single(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            dynamic_offsets,
                            rt_globals_offset,
                            &push_constants,
                            rt.wf_finalize_spatial_pipeline,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                wf_counters = graph.read_write(
                    wf_finalize_spatial,
                    wf_counters,
                    ResourceUsage::ComputeReadWrite,
                );

                let rt_rad_gv = rt_radiance;
                let rt_scr_gv = rt_denoise_scratch;
                let rt_flt_gv = rt_filtered_output;
                let wf_cnt_gv = wf_counters;
                let gi_visibility = graph.add_pass(
                    "gi_spatial_visibility",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                        let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                        dispatch_rt_indirect(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            targets,
                            fg.get_vk_image_view(rt_rad_gv),
                            fg.get_vk_image_view(rt_scr_gv),
                            fg.get_vk_image_view(rt_flt_gv),
                            gbuffer_current,
                            gbuffer_previous,
                            dynamic_offsets,
                            rt_globals_offset,
                            &push_constants,
                            rt.gi_spatial_visibility_pipeline,
                            fg.get_vk_buffer(wf_cnt_gv),
                            WF_SHADOW_DISPATCH_OFFSET,
                        );
                    })),
                    true,
                    TELEMETRY_TAG_GI_SPATIAL_VISIBILITY,
                );
                let _ = graph.read(gi_visibility, wf_counters, ResourceUsage::IndirectRead);
                let _ = graph.read(gi_visibility, wf_counters, ResourceUsage::ComputeRead);
                let _ = graph.read(gi_visibility, wf_shadow_queue, ResourceUsage::ComputeRead);
                let _ = graph.read(
                    gi_visibility,
                    gi_reservoirs_temp,
                    ResourceUsage::ComputeRead,
                );
                let _ = graph.read(gi_visibility, occupancy_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(gi_visibility, chunk_headers, ResourceUsage::ComputeRead);
                curr_gi_reservoirs = graph.read_write(
                    gi_visibility,
                    curr_gi_reservoirs,
                    ResourceUsage::ComputeReadWrite,
                );
            }

            let rt_rad_d0 = rt_radiance;
            let rt_scr_d0 = rt_denoise_scratch;
            let rt_flt_d0 = rt_filtered_output;
            let rt_denoise0 = graph.add_pass(
                "rt_denoise_pass0",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        fg.get_vk_image_view(rt_rad_d0),
                        fg.get_vk_image_view(rt_scr_d0),
                        fg.get_vk_image_view(rt_flt_d0),
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.denoise_pipelines[0],
                        extent,
                        true,
                    );
                })),
                false,
                TELEMETRY_TAG_RT_DENOISE_BEGIN,
            );
            let _ = graph.read(rt_denoise0, curr_gi_reservoirs, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_denoise0, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(rt_denoise0, guide_normal_block, ResourceUsage::SampledRead);
            rt_filtered_output =
                graph.write(rt_denoise0, rt_filtered_output, ResourceUsage::ComputeWrite);

            let rt_rad_d1 = rt_radiance;
            let rt_scr_d1 = rt_denoise_scratch;
            let rt_flt_d1 = rt_filtered_output;
            let rt_denoise1 = graph.add_pass(
                "rt_denoise_pass1",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        fg.get_vk_image_view(rt_rad_d1),
                        fg.get_vk_image_view(rt_scr_d1),
                        fg.get_vk_image_view(rt_flt_d1),
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.denoise_pipelines[1],
                        extent,
                        true,
                    );
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            let _ = graph.read(rt_denoise1, rt_filtered_output, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_denoise1, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(rt_denoise1, guide_normal_block, ResourceUsage::SampledRead);
            rt_denoise_scratch =
                graph.write(rt_denoise1, rt_denoise_scratch, ResourceUsage::ComputeWrite);

            let rt_rad_d2 = rt_radiance;
            let rt_scr_d2 = rt_denoise_scratch;
            let rt_flt_d2 = rt_filtered_output;
            let rt_denoise2 = graph.add_pass(
                "rt_denoise_pass2",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let rt = unsafe { &*(rt_ptr as *const VoxelRt) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_rt_screen(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        fg.get_vk_image_view(rt_rad_d2),
                        fg.get_vk_image_view(rt_scr_d2),
                        fg.get_vk_image_view(rt_flt_d2),
                        gbuffer_current,
                        gbuffer_previous,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        rt.denoise_pipelines[2],
                        extent,
                        false,
                    );
                })),
                false,
                TELEMETRY_TAG_RT_DENOISE_END,
            );
            let _ = graph.read(rt_denoise2, rt_denoise_scratch, ResourceUsage::ComputeRead);
            let _ = graph.read(rt_denoise2, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(rt_denoise2, guide_normal_block, ResourceUsage::SampledRead);
            rt_filtered_output =
                graph.write(rt_denoise2, rt_filtered_output, ResourceUsage::ComputeWrite);
        }

        if sc_stage_ready
            && let (
                Some(mut ht),
                Some(mut th),
                Some(mut lp4),
                Some(mut f4),
                Some(mut lp1),
                Some(mut f1),
                Some(mut fl4),
                Some(mut fl1),
            ) = (
                sc_hash_table,
                sc_tile_headers,
                sc_luxel_pool_4x4,
                sc_filtered_4x4,
                sc_luxel_pool_1x1,
                sc_filtered_1x1,
                sc_freelist_4x4,
                sc_freelist_1x1,
            )
        {
            let player_light = input.torch_enabled.then_some([
                input.camera_position[0],
                input.camera_position[1] - 0.25,
                input.camera_position[2],
            ]);
            input.surface_cache.track_player_light(player_light);
            let sc_ptr = input.surface_cache as *const VoxelSurfaceCache as usize;
            let ray_budget = input.config.surface_cache_ray_budget;

            let sc_cnt_clear = sc_counters;
            let sc_clear = graph.add_pass(
                "sc_clear_counters",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let buf = fg.get_vk_buffer(sc_cnt_clear);
                    unsafe { device.cmd_fill_buffer(cmd, buf, 0, SC_COUNTERS_BYTES, 0) };
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            sc_counters = graph.write(sc_clear, sc_counters, ResourceUsage::TransferDst);

            let sc_mark = graph.add_pass(
                "sc_mark_visible",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    dispatch_sc_mark(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets,
                        gbuffer_current,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        sc.mark_visible_pipeline,
                        extent,
                    );
                })),
                false,
                TELEMETRY_TAG_SC_MARK,
            );
            let _ = graph.read(sc_mark, depth_buffer, ResourceUsage::DepthSampledRead);
            let _ = graph.read(sc_mark, guide_normal_block, ResourceUsage::SampledRead);
            ht = graph.read_write(sc_mark, ht, ResourceUsage::ComputeReadWrite);
            th = graph.read_write(sc_mark, th, ResourceUsage::ComputeReadWrite);
            lp4 = graph.read_write(sc_mark, lp4, ResourceUsage::ComputeReadWrite);
            f4 = graph.read_write(sc_mark, f4, ResourceUsage::ComputeReadWrite);
            lp1 = graph.read_write(sc_mark, lp1, ResourceUsage::ComputeReadWrite);
            f1 = graph.read_write(sc_mark, f1, ResourceUsage::ComputeReadWrite);
            fl4 = graph.read_write(sc_mark, fl4, ResourceUsage::ComputeReadWrite);
            fl1 = graph.read_write(sc_mark, fl1, ResourceUsage::ComputeReadWrite);

            let sc_sched = graph.add_pass(
                "sc_build_schedule",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                    dispatch_sc_compute(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        sc.build_schedule_pipeline,
                        (SURFACE_CACHE_TILE_CAPACITY as u32) / 64,
                        1,
                        1,
                    );
                })),
                false,
                TELEMETRY_TAG_SC_SCHEDULE,
            );
            let _ = graph.read(sc_sched, ht, ResourceUsage::ComputeRead);
            th = graph.read_write(sc_sched, th, ResourceUsage::ComputeReadWrite);
            lp4 = graph.read_write(sc_sched, lp4, ResourceUsage::ComputeReadWrite);
            lp1 = graph.read_write(sc_sched, lp1, ResourceUsage::ComputeReadWrite);
            sc_counters = graph.read_write(sc_sched, sc_counters, ResourceUsage::ComputeReadWrite);
            sc_active_tiles = graph.write(sc_sched, sc_active_tiles, ResourceUsage::ComputeWrite);

            let sc_raygen = graph.add_pass(
                "sc_wf_raygen",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                    dispatch_sc_compute(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        sc.wf_raygen_pipeline,
                        ray_budget.div_ceil(64),
                        1,
                        1,
                    );
                })),
                false,
                TELEMETRY_TAG_SC_RAYGEN,
            );
            let _ = graph.read(sc_raygen, sc_active_tiles, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_raygen, th, ResourceUsage::ComputeRead);
            sc_counters = graph.read_write(sc_raygen, sc_counters, ResourceUsage::ComputeReadWrite);
            wf_ray_queue = graph.write(sc_raygen, wf_ray_queue, ResourceUsage::ComputeWrite);
            sc_ray_targets = graph.write(sc_raygen, sc_ray_targets, ResourceUsage::ComputeWrite);
            sc_ray_radiance = graph.write(sc_raygen, sc_ray_radiance, ResourceUsage::ComputeWrite);

            let sc_fin_ray = graph.add_pass(
                "sc_wf_finalize_ray",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                    dispatch_rt_single(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        sc.wf_finalize_ray_pipeline,
                    );
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            sc_counters = graph.read_write(sc_fin_ray, sc_counters, ResourceUsage::ComputeReadWrite);

            let sc_cnt_is = sc_counters;
            let sc_intersect = graph.add_pass(
                "sc_wf_intersect",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                    dispatch_sc_indirect(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        sc.wf_intersect_pipeline,
                        fg.get_vk_buffer(sc_cnt_is),
                        SC_RAY_DISPATCH_OFFSET,
                    );
                })),
                false,
                TELEMETRY_TAG_SC_INTERSECT,
            );
            let _ = graph.read(sc_intersect, sc_counters, ResourceUsage::IndirectRead);
            let _ = graph.read(sc_intersect, wf_ray_queue, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_intersect, sc_ray_targets, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_intersect, th, ResourceUsage::ComputeRead);
            if let Some(volume_handle) = sky_exposure_volume {
                let _ = graph.read(sc_intersect, volume_handle, ResourceUsage::ComputeRead);
            }
            let _ = graph.read(sc_intersect, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_intersect, chunk_headers, ResourceUsage::ComputeRead);
            sc_counters = graph.read_write(sc_intersect, sc_counters, ResourceUsage::ComputeReadWrite);
            sc_ray_radiance = graph.read_write(sc_intersect, sc_ray_radiance, ResourceUsage::ComputeReadWrite);
            wf_hit_queue = graph.write(sc_intersect, wf_hit_queue, ResourceUsage::ComputeWrite);

            let sc_fin_hit = graph.add_pass(
                "sc_wf_finalize_hit",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                    dispatch_rt_single(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        sc.wf_finalize_hit_pipeline,
                    );
                })),
                false,
                TELEMETRY_TAG_NONE,
            );
            sc_counters = graph.read_write(sc_fin_hit, sc_counters, ResourceUsage::ComputeReadWrite);

            let sc_cnt_hs = sc_counters;
            let sc_hit_shade = graph.add_pass(
                "sc_wf_hit_shade",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                    dispatch_sc_indirect(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        sc.wf_hit_shade_pipeline,
                        fg.get_vk_buffer(sc_cnt_hs),
                        SC_HIT_DISPATCH_OFFSET,
                    );
                })),
                false,
                TELEMETRY_TAG_SC_HIT_SHADE,
            );
            let _ = graph.read(sc_hit_shade, sc_counters, ResourceUsage::IndirectRead);
            let _ = graph.read(sc_hit_shade, wf_hit_queue, ResourceUsage::ComputeRead);
            if needs_light_grid
                && let (
                    Some(instances_handle),
                    Some(grid_headers_handle),
                    Some(grid_indices_handle),
                ) = (
                    entity_light_instances,
                    entity_light_grid_headers,
                    entity_light_grid_indices,
                )
            {
                let _ = graph.read(sc_hit_shade, instances_handle, ResourceUsage::ComputeRead);
                let _ = graph.read(sc_hit_shade, grid_headers_handle, ResourceUsage::ComputeRead);
                let _ = graph.read(sc_hit_shade, grid_indices_handle, ResourceUsage::ComputeRead);
            }
            sc_counters = graph.read_write(sc_hit_shade, sc_counters, ResourceUsage::ComputeReadWrite);
            sc_ray_radiance = graph.read_write(sc_hit_shade, sc_ray_radiance, ResourceUsage::ComputeReadWrite);
            ht = graph.read_write(sc_hit_shade, ht, ResourceUsage::ComputeReadWrite);
            th = graph.read_write(sc_hit_shade, th, ResourceUsage::ComputeReadWrite);
            lp4 = graph.read_write(sc_hit_shade, lp4, ResourceUsage::ComputeReadWrite);
            f4 = graph.read_write(sc_hit_shade, f4, ResourceUsage::ComputeReadWrite);
            lp1 = graph.read_write(sc_hit_shade, lp1, ResourceUsage::ComputeReadWrite);
            f1 = graph.read_write(sc_hit_shade, f1, ResourceUsage::ComputeReadWrite);
            fl4 = graph.read_write(sc_hit_shade, fl4, ResourceUsage::ComputeReadWrite);
            fl1 = graph.read_write(sc_hit_shade, fl1, ResourceUsage::ComputeReadWrite);
            if gi_bounce_shadows_active {
                wf_shadow_queue = graph.write(sc_hit_shade, wf_shadow_queue, ResourceUsage::ComputeWrite);
            }

            if gi_bounce_shadows_active {
                let sc_fin_sh = graph.add_pass(
                    "sc_wf_finalize_shadow",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                        dispatch_rt_single(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            dynamic_offsets,
                            rt_globals_offset,
                            &push_constants,
                            sc.wf_finalize_shadow_pipeline,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_NONE,
                );
                sc_counters = graph.read_write(sc_fin_sh, sc_counters, ResourceUsage::ComputeReadWrite);

                let sc_cnt_sh = sc_counters;
                let sc_shadow = graph.add_pass(
                    "sc_wf_shadow_traverse",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                        dispatch_sc_indirect(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            dynamic_offsets,
                            rt_globals_offset,
                            &push_constants,
                            sc.wf_shadow_traverse_pipeline,
                            fg.get_vk_buffer(sc_cnt_sh),
                            SC_SHADOW_DISPATCH_OFFSET,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_SC_SHADOW,
                );
                let _ = graph.read(sc_shadow, sc_counters, ResourceUsage::IndirectRead);
                let _ = graph.read(sc_shadow, wf_shadow_queue, ResourceUsage::ComputeRead);
                let _ = graph.read(sc_shadow, occupancy_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(sc_shadow, chunk_headers, ResourceUsage::ComputeRead);
                sc_ray_radiance = graph.read_write(sc_shadow, sc_ray_radiance, ResourceUsage::ComputeReadWrite);
            }

            let sc_cnt_int = sc_counters;
            let sc_integrate = graph.add_pass(
                "sc_luxel_integrate",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                    dispatch_sc_indirect(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        sc.luxel_integrate_pipeline,
                        fg.get_vk_buffer(sc_cnt_int),
                        SC_RAY_DISPATCH_OFFSET,
                    );
                })),
                false,
                TELEMETRY_TAG_SC_INTEGRATE,
            );
            let _ = graph.read(sc_integrate, sc_counters, ResourceUsage::IndirectRead);
            let _ = graph.read(sc_integrate, sc_ray_targets, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_integrate, sc_ray_radiance, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_integrate, th, ResourceUsage::ComputeRead);
            lp4 = graph.read_write(sc_integrate, lp4, ResourceUsage::ComputeReadWrite);
            lp1 = graph.read_write(sc_integrate, lp1, ResourceUsage::ComputeReadWrite);

            let sc_cnt_dn = sc_counters;
            let sc_denoise = graph.add_pass(
                "sc_denoise_coplanar",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let sc = unsafe { &*(sc_ptr as *const VoxelSurfaceCache) };
                    dispatch_sc_indirect(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        sc.denoise_coplanar_pipeline,
                        fg.get_vk_buffer(sc_cnt_dn),
                        SC_ACTIVE_DISPATCH_OFFSET,
                    );
                })),
                false,
                TELEMETRY_TAG_SC_DENOISE,
            );
            let _ = graph.read(sc_denoise, sc_counters, ResourceUsage::IndirectRead);
            let _ = graph.read(sc_denoise, sc_active_tiles, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_denoise, ht, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_denoise, th, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_denoise, lp4, ResourceUsage::ComputeRead);
            let _ = graph.read(sc_denoise, lp1, ResourceUsage::ComputeRead);
            f4 = graph.write(sc_denoise, f4, ResourceUsage::ComputeWrite);
            f1 = graph.write(sc_denoise, f1, ResourceUsage::ComputeWrite);

            sc_hash_table = Some(ht);
            sc_tile_headers = Some(th);
            let _ = lp4;
            sc_filtered_4x4 = Some(f4);
            let _ = lp1;
            sc_filtered_1x1 = Some(f1);
            let _ = fl4;
            let _ = fl1;
        }

        let mut oit_accum = graph.create_image(
            "oit_accum",
            ImageDesc {
                extent: screen_extent,
                format: RT_OIT_ACCUM_FORMAT,
                usage: vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                aspect: vk::ImageAspectFlags::COLOR,
                mip_levels: 1,
                array_layers: 1,
            },
            0,
            0,
        );
        let mut oit_reveal = graph.create_image(
            "oit_reveal",
            ImageDesc {
                extent: screen_extent,
                format: RT_OIT_REVEAL_FORMAT,
                usage: vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
                aspect: vk::ImageAspectFlags::COLOR,
                mip_levels: 1,
                array_layers: 1,
            },
            0,
            0,
        );
        let macro_radius = input
            .config
            .radius_generation
            .max(input.config.radius_vision)
            .clamp(8, 24) as i32;
        let cam_chunk_x = crate::voxel_engine::floor_div_i32(
            input.camera_position[0].floor() as i32,
            crate::voxel_types::CHUNK_SIZE,
        );
        let cam_chunk_z = crate::voxel_engine::floor_div_i32(
            input.camera_position[2].floor() as i32,
            crate::voxel_types::CHUNK_SIZE,
        );
        let macro_grid_side = (macro_radius * 2 + 1) as u32;
        let macro_tile_count = macro_grid_side * macro_grid_side;
        let _ = (cam_chunk_x, cam_chunk_z);

        let fluid_voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
        let mut fluid_wq_resource = None;
        let mut active_meso_slots = 0u32;
        let mut fluid_wq_offset = 0u64;
        if let Some(fluid_gpu) = fluid_voxel_gpu.fluid_gpu.as_ref() {
            active_meso_slots = fluid_gpu.active_slot_count();
            fluid_wq_offset = (frame_slot as u64) * fluid_gpu.work_queue_slot_bytes();
            if active_meso_slots > 0
                && fluid_voxel_gpu.fluid_build_wq_pipeline != vk::Pipeline::null()
                && fluid_voxel_gpu.fluid_finalize_wq_pipeline != vk::Pipeline::null()
            {
                let fluid_wq_handle = fluid_gpu.fluid_work_queue.handle;
                let fluid_wq_size = fluid_gpu.fluid_work_queue.size;
                let fluid_wq = graph.import_buffer(
                    "fluid_work_queue",
                    fluid_wq_handle,
                    fluid_wq_size,
                    vk::PipelineStageFlags2::ALL_COMMANDS,
                );
                let fluid_wq_pass = graph.add_pass(
                    "fluid_build_wq",
                    QueueType::Graphics,
                    Some(Box::new(move |device, cmd, _fg| {
                        let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                        let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                        record_fluid_build_wq_pass(
                            device,
                            cmd,
                            gpu,
                            voxel_gpu,
                            dynamic_offsets,
                            rt_globals_offset,
                            &push_constants,
                            active_meso_slots,
                            fluid_wq_offset,
                        );
                    })),
                    false,
                    TELEMETRY_TAG_FLUID_BUILD_WQ,
                );
                let fluid_wq = graph.write(fluid_wq_pass, fluid_wq, ResourceUsage::ComputeReadWrite);
                let _ = graph.read(fluid_wq_pass, occupancy_pool, ResourceUsage::ComputeRead);
                let _ = graph.read(fluid_wq_pass, chunk_headers, ResourceUsage::ComputeRead);
                fluid_wq_resource = Some(fluid_wq);
            }
        }

        let draw_translucent = graph.add_graphics_pass(
            "draw_translucent",
            extent,
            Some(Box::new(move |device, cmd, _fg| {
                let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                record_translucent_pass(
                    device,
                    cmd,
                    gpu,
                    voxel_gpu,
                    extent,
                    dynamic_offsets,
                    rt_globals_offset,
                    &push_constants,
                    visible_count,
                    state_offset,
                    heavy_state_offset,
                );
            })),
            false,
            TELEMETRY_TAG_DRAW_TRANSLUCENT,
        );
        oit_accum = graph.attach_color(
            draw_translucent,
            oit_accum,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.0, 0.0, 0.0, 0.0],
                },
            },
            false,
        );
        oit_reveal = graph.attach_color(
            draw_translucent,
            oit_reveal,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [1.0, 0.0, 0.0, 0.0],
                },
            },
            false,
        );
        let _ = graph.attach_depth(
            draw_translucent,
            depth_buffer,
            vk::AttachmentLoadOp::LOAD,
            vk::AttachmentStoreOp::NONE,
            vk::ClearValue::default(),
            true,
        );
        let _ = graph.read(
            draw_translucent,
            occupancy_pool,
            ResourceUsage::MeshShaderRead,
        );
        let _ = graph.read(
            draw_translucent,
            occupancy_pool,
            ResourceUsage::FragmentRead,
        );
        let _ = graph.read(
            draw_translucent,
            material_plane_pool,
            ResourceUsage::MeshShaderRead,
        );
        let _ = graph.read(
            draw_translucent,
            material_plane_pool,
            ResourceUsage::FragmentRead,
        );
        let _ = graph.read(
            draw_translucent,
            chunk_headers,
            ResourceUsage::MeshShaderRead,
        );
        let _ = graph.read(
            draw_translucent,
            chunk_headers,
            ResourceUsage::FragmentRead,
        );
        if visible_count > 0 {
            let _ = graph.read(draw_translucent, work_queue, ResourceUsage::IndirectRead);
            let _ = graph.read(draw_translucent, work_queue, ResourceUsage::MeshShaderRead);
            let _ = graph.read(
                draw_translucent,
                heavy_queue_state,
                ResourceUsage::IndirectRead,
            );
            let _ = graph.read(
                draw_translucent,
                heavy_queue_state,
                ResourceUsage::MeshShaderRead,
            );
            let _ = graph.read(
                draw_translucent,
                heavy_queue_items,
                ResourceUsage::MeshShaderRead,
            );
        }
        if direct_grid_active
            && let (
                Some(instances_handle),
                Some(grid_headers_handle),
                Some(grid_indices_handle),
            ) = (
                entity_light_instances,
                entity_light_grid_headers,
                entity_light_grid_indices,
            )
        {
            let _ = graph.read(
                draw_translucent,
                entity_light_state,
                ResourceUsage::FragmentRead,
            );
            let _ = graph.read(
                draw_translucent,
                instances_handle,
                ResourceUsage::FragmentRead,
            );
            let _ = graph.read(
                draw_translucent,
                grid_headers_handle,
                ResourceUsage::FragmentRead,
            );
            let _ = graph.read(
                draw_translucent,
                grid_indices_handle,
                ResourceUsage::FragmentRead,
            );
        }

        if let (Some(subvoxel_indirect_buf), Some(subvoxel_translucent_buf)) =
            (subvoxel_indirect_buf_opt, subvoxel_translucent_buf_opt)
        {
            let depth_for_subvoxel = depth_buffer;
            let draw_subvoxels_translucent = graph.add_graphics_pass(
                "draw_subvoxels_translucent",
                extent,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let depth_view = fg.get_vk_image_view(depth_for_subvoxel);
                    let viewports = [vk::Viewport::default()
                        .width(extent.width as f32)
                        .height(extent.height as f32)
                        .min_depth(0.0)
                        .max_depth(1.0)];
                    let scissors = [vk::Rect2D::default()
                        .offset(vk::Offset2D { x: 0, y: 0 })
                        .extent(extent)];
                    unsafe {
                        device.cmd_set_viewport(cmd, 0, &viewports);
                        device.cmd_set_scissor(cmd, 0, &scissors);
                        device.cmd_bind_descriptor_sets(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            gpu.graphics_pipeline_layout,
                            0,
                            &[voxel_gpu.descriptor_set],
                            &dynamic_offsets,
                        );
                        device.cmd_push_constants(
                            cmd,
                            gpu.graphics_pipeline_layout,
                            vk::ShaderStageFlags::MESH_EXT | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&push_constants),
                        );
                    }
                    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
                        let depth_info = [vk::DescriptorImageInfo::default()
                            .image_view(depth_view)
                            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
                        let rtg = [vk::DescriptorBufferInfo::default()
                            .buffer(voxel_gpu.rt_globals_ubo.handle)
                            .offset(rt_globals_offset)
                            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
                        let writes = [
                            vk::WriteDescriptorSet::default()
                                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                                .image_info(&depth_info),
                            vk::WriteDescriptorSet::default()
                                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                                .buffer_info(&rtg),
                        ];
                        push_descriptors(
                            push_loader,
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            gpu.graphics_pipeline_layout,
                            1,
                            &writes,
                        );
                    }
                    unsafe {
                        device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            voxel_gpu.subvoxel_translucent_pipeline,
                        );
                        gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
                            cmd,
                            voxel_gpu.subvoxel_gpu.indirect_cmds.handle,
                            24,
                            1,
                            12,
                        );
                    }
                })),
                false,
                TELEMETRY_TAG_SUBVOXEL_DRAW_TRANSLUCENT,
            );
            oit_accum = graph.attach_color(
                draw_subvoxels_translucent,
                oit_accum,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            oit_reveal = graph.attach_color(
                draw_subvoxels_translucent,
                oit_reveal,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            let _ = graph.read(
                draw_subvoxels_translucent,
                depth_for_subvoxel,
                ResourceUsage::FragmentRead,
            );
            let _ = graph.read(
                draw_subvoxels_translucent,
                subvoxel_indirect_buf,
                ResourceUsage::IndirectRead,
            );
            let _ = graph.read(
                draw_subvoxels_translucent,
                subvoxel_indirect_buf,
                ResourceUsage::MeshShaderRead,
            );
            let _ = graph.read(
                draw_subvoxels_translucent,
                subvoxel_translucent_buf,
                ResourceUsage::MeshShaderRead,
            );
        }

        if let Some(fluid_gpu) = fluid_voxel_gpu.fluid_gpu.as_ref()
            && fluid_voxel_gpu.fluid_macro_mesh_pipeline != vk::Pipeline::null()
            && macro_tile_count > 0
        {
            let micro_state = graph.import_buffer(
                "micro_particle_state_draw",
                fluid_gpu.micro_particle_state.handle,
                fluid_gpu.micro_particle_state.size,
                vk::PipelineStageFlags2::ALL_COMMANDS,
            );
            let fluid_depth_handle = depth_buffer;
            let draw_fluid = graph.add_graphics_pass(
                "draw_fluid",
                extent,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let fluid_depth_view = fg.get_vk_image_view(fluid_depth_handle);
                    record_fluid_pass(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        extent,
                        fluid_depth_view,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        visible_count,
                        macro_tile_count,
                        active_meso_slots,
                        fluid_wq_offset,
                    );
                })),
                false,
                TELEMETRY_TAG_DRAW_FLUID,
            );
            oit_accum = graph.attach_color(
                draw_fluid,
                oit_accum,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            oit_reveal = graph.attach_color(
                draw_fluid,
                oit_reveal,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            let _ = graph.attach_depth(
                draw_fluid,
                depth_buffer,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::NONE,
                vk::ClearValue::default(),
                true,
            );
            if let Some(wq) = fluid_wq_resource {
                let _ = graph.read(draw_fluid, wq, ResourceUsage::IndirectRead);
                let _ = graph.read(draw_fluid, wq, ResourceUsage::MeshShaderRead);
            }
            let _ = graph.read(draw_fluid, micro_state, ResourceUsage::IndirectRead);
            let _ = graph.read(draw_fluid, occupancy_pool, ResourceUsage::MeshShaderRead);
            let _ = graph.read(draw_fluid, chunk_headers, ResourceUsage::MeshShaderRead);
        }

        if let Some(particles) = input.atmosphere.particles {
            let import = |graph: &mut FrameGraph, name, (buffer, size)| {
                graph.import_buffer(name, buffer, size, vk::PipelineStageFlags2::ALL_COMMANDS)
            };
            let mut particle_pool = import(graph, "particles", particles.particles);
            let mut visible_particles =
                import(graph, "particles_visible", particles.visible);
            let mut particle_indirect =
                import(graph, "particles_indirect", particles.indirect);
            let particles_update = graph.add_pass(
                "particles_update",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, _fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    record_particles_update(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        &particles,
                    );
                })),
                false,
                TELEMETRY_TAG_PARTICLES_UPDATE,
            );
            let _ = graph.read(particles_update, occupancy_pool, ResourceUsage::ComputeRead);
            let _ = graph.read(particles_update, chunk_headers, ResourceUsage::ComputeRead);
            if let Some(volume_handle) = sky_exposure_volume {
                let _ = graph.read(particles_update, volume_handle, ResourceUsage::ComputeRead);
            }
            particle_pool =
                graph.read_write(particles_update, particle_pool, ResourceUsage::ComputeReadWrite);
            visible_particles =
                graph.write(particles_update, visible_particles, ResourceUsage::ComputeWrite);
            particle_indirect = graph.read_write(
                particles_update,
                particle_indirect,
                ResourceUsage::ComputeReadWrite,
            );

            let particle_depth_handle = depth_buffer;
            let draw_particles = graph.add_graphics_pass(
                "draw_particles",
                extent,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    record_particles_draw(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        extent,
                        fg.get_vk_image_view(particle_depth_handle),
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        &particles,
                    );
                })),
                false,
                TELEMETRY_TAG_DRAW_PARTICLES,
            );
            oit_accum = graph.attach_color(
                draw_particles,
                oit_accum,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            oit_reveal = graph.attach_color(
                draw_particles,
                oit_reveal,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::STORE,
                vk::ClearValue::default(),
                false,
            );
            let _ = graph.attach_depth(
                draw_particles,
                depth_buffer,
                vk::AttachmentLoadOp::LOAD,
                vk::AttachmentStoreOp::NONE,
                vk::ClearValue::default(),
                true,
            );
            let _ = graph.read(draw_particles, particle_pool, ResourceUsage::MeshShaderRead);
            let _ = graph.read(draw_particles, visible_particles, ResourceUsage::MeshShaderRead);
            let _ = graph.read(draw_particles, particle_indirect, ResourceUsage::IndirectRead);
            let _ = graph.read(draw_particles, particle_indirect, ResourceUsage::MeshShaderRead);
            if let Some(volume_handle) = sky_exposure_volume {
                let _ = graph.read(draw_particles, volume_handle, ResourceUsage::MeshShaderRead);
            }
        }

        let cloud_layer_image = input.atmosphere.cloud_pipeline.map(|cloud_pipeline| {
            let cloud_extent = vk::Extent3D {
                width: screen_extent.width.div_ceil(2),
                height: screen_extent.height.div_ceil(2),
                depth: 1,
            };
            let cloud_target = graph.create_image(
                "cloud_layer",
                ImageDesc {
                    extent: cloud_extent,
                    format: CLOUD_LAYER_FORMAT,
                    usage: vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
                    aspect: vk::ImageAspectFlags::COLOR,
                    mip_levels: 1,
                    array_layers: 1,
                },
                0,
                0,
            );
            let cloud_pass = graph.add_pass(
                "cloud_layer",
                QueueType::Graphics,
                Some(Box::new(move |device, cmd, fg| {
                    let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                    let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                    let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                    record_cloud_layer(
                        device,
                        cmd,
                        gpu,
                        voxel_gpu,
                        targets.depth_buffer[gbuffer_current].view,
                        fg.get_vk_image_view(cloud_target),
                        cloud_extent,
                        dynamic_offsets,
                        rt_globals_offset,
                        &push_constants,
                        cloud_pipeline,
                    );
                })),
                false,
                TELEMETRY_TAG_CLOUD_LAYER,
            );
            let _ = graph.read(cloud_pass, depth_buffer, ResourceUsage::DepthSampledRead);
            if let Some(volume_handle) = sky_exposure_volume {
                let _ = graph.read(cloud_pass, volume_handle, ResourceUsage::ComputeRead);
            }
            graph.write(cloud_pass, cloud_target, ResourceUsage::ComputeWrite)
        });

        let comp_rt_filtered_handle = rt_filtered_output;
        let comp_direct_filtered_handle = direct_filtered;
        let comp_oit_accum_handle = oit_accum;
        let comp_oit_reveal_handle = oit_reveal;
        let composite = graph.add_graphics_pass(
            "composite",
            extent,
            Some(Box::new(move |device, cmd, fg| {
                let gpu = unsafe { &*(gpu_ptr as *const GpuContext) };
                let voxel_gpu = unsafe { &*(voxel_gpu_ptr as *const VoxelGpu) };
                let targets = unsafe { &*(targets_ptr as *const RenderTargets) };
                let rt_filtered_view = if gi_wavefront_active {
                    fg.get_vk_image_view(comp_rt_filtered_handle)
                } else {
                    targets.inactive_lighting.view
                };
                let direct_filtered_view = if lighting_direct_restir {
                    fg.get_vk_image_view(comp_direct_filtered_handle)
                } else {
                    targets.inactive_lighting.view
                };
                record_composite_pass(
                    device,
                    cmd,
                    gpu,
                    voxel_gpu,
                    targets,
                    rt_filtered_view,
                    direct_filtered_view,
                    fg.get_vk_image_view(comp_oit_accum_handle),
                    fg.get_vk_image_view(comp_oit_reveal_handle),
                    cloud_layer_image.map_or(targets.albedo_roughness.view, |cloud_image| {
                        fg.get_vk_image_view(cloud_image)
                    }),
                    gbuffer_current,
                    extent,
                    dynamic_offsets,
                    rt_globals_offset,
                    &push_constants,
                    composite_variant,
                );
            })),
            false,
            TELEMETRY_TAG_COMPOSITE,
        );
        scene_target = graph.attach_color(
            composite,
            scene_target,
            vk::AttachmentLoadOp::CLEAR,
            vk::AttachmentStoreOp::STORE,
            vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.0, 0.2, 0.8, 1.0],
                },
            },
            false,
        );
        let _ = graph.read(composite, depth_buffer, ResourceUsage::DepthSampledRead);
        let _ = graph.read(composite, guide_normal_block, ResourceUsage::SampledRead);
        let _ = graph.read(composite, albedo_roughness, ResourceUsage::SampledRead);
        let _ = graph.read(composite, oit_accum, ResourceUsage::SampledRead);
        let _ = graph.read(composite, oit_reveal, ResourceUsage::SampledRead);
        if let Some(cloud_image) = cloud_layer_image {
            let _ = graph.read(composite, cloud_image, ResourceUsage::SampledRead);
        }
        if lighting_direct_restir {
            let _ = graph.read(composite, direct_filtered, ResourceUsage::FragmentRead);
        }
        if direct_grid_active
            && let (
                Some(instances_handle),
                Some(grid_headers_handle),
                Some(grid_indices_handle),
            ) = (
                entity_light_instances,
                entity_light_grid_headers,
                entity_light_grid_indices,
            )
        {
            let _ = graph.read(composite, entity_light_state, ResourceUsage::FragmentRead);
            let _ = graph.read(composite, instances_handle, ResourceUsage::FragmentRead);
            let _ = graph.read(composite, grid_headers_handle, ResourceUsage::FragmentRead);
            let _ = graph.read(composite, grid_indices_handle, ResourceUsage::FragmentRead);
        }
        if let Some(volume_handle) = sky_exposure_volume {
            let _ = graph.read(draw_translucent, volume_handle, ResourceUsage::FragmentRead);
            let _ = graph.read(composite, volume_handle, ResourceUsage::FragmentRead);
        }
        if gi_wavefront_active {
            let _ = graph.read(composite, rt_filtered_output, ResourceUsage::FragmentRead);
        }
        if sc_stage_ready
            && let (Some(ht), Some(th), Some(f4), Some(f1)) = (
                sc_hash_table,
                sc_tile_headers,
                sc_filtered_4x4,
                sc_filtered_1x1,
            )
        {
            let _ = graph.read(draw_translucent, ht, ResourceUsage::FragmentRead);
            let _ = graph.read(draw_translucent, th, ResourceUsage::FragmentRead);
            let _ = graph.read(draw_translucent, f4, ResourceUsage::FragmentRead);
            let _ = graph.read(draw_translucent, f1, ResourceUsage::FragmentRead);
            let _ = graph.read(composite, ht, ResourceUsage::FragmentRead);
            let _ = graph.read(composite, th, ResourceUsage::FragmentRead);
            let _ = graph.read(composite, f4, ResourceUsage::FragmentRead);
            let _ = graph.read(composite, f1, ResourceUsage::FragmentRead);
        }
    } else {
        let clear_world =
            graph.add_graphics_pass("clear_world", extent, None, false, TELEMETRY_TAG_NONE);
        scene_target = graph.attach_color(
            clear_world,
            scene_target,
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

    if scaled_output {
        let scene_color = scene_target;
        let swapchain_target = swapchain;
        let upscale = graph.add_pass(
            "upscale_scene",
            QueueType::Graphics,
            Some(Box::new(move |device, cmd, fg| {
                record_upscale_blit(
                    device,
                    cmd,
                    fg.get_vk_image(scene_color),
                    extent,
                    fg.get_vk_image(swapchain_target),
                    swapchain_extent,
                );
            })),
            false,
            TELEMETRY_TAG_UPSCALE_SCENE,
        );
        let _ = graph.read(upscale, scene_color, ResourceUsage::TransferSrc);
        swapchain = graph.write(upscale, swapchain, ResourceUsage::TransferDst);
    } else {
        swapchain = scene_target;
    }

    let ui_pass = graph.add_graphics_pass(
        "ui_overlay",
        swapchain_extent,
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

    let compile_result = {
        let allocator_guard = input.gpu.allocator.lock();
        if let Some(allocator) = allocator_guard.as_ref() {
            graph.compile_vulkan(&input.gpu.device, allocator, input.transient_pool)
        } else {
            Err(CompileError::InvalidHandle)
        }
    };
    if let Err(compile_err) = compile_result {
        error!("Frame Graph compile falhou: {:?}", compile_err);
        return false;
    }

    let (wf_addresses, gi_reservoirs_temp_address, sc_globals_addr) =
        if has_world && gi_wavefront_active {
            let ray_addr = get_buffer_address(&input.gpu.device, graph, wf_ray_handle_bda);
            let hit_addr = get_buffer_address(&input.gpu.device, graph, wf_hit_handle_bda);
            let shadow_addr =
                get_buffer_address(&input.gpu.device, graph, wf_shadow_handle_bda);
            let counters_addr =
                get_buffer_address(&input.gpu.device, graph, wf_counters_handle_bda);
            let temp_addr = get_buffer_address(&input.gpu.device, graph, gi_temp_handle_bda);
            (
                [ray_addr, hit_addr, shadow_addr, counters_addr],
                temp_addr,
                0u64,
            )
        } else if has_world && sc_stage_ready {
            let ray_addr = get_buffer_address(&input.gpu.device, graph, wf_ray_handle_bda);
            let hit_addr = get_buffer_address(&input.gpu.device, graph, wf_hit_handle_bda);
            let shadow_addr = if gi_bounce_shadows_active {
                get_buffer_address(&input.gpu.device, graph, wf_shadow_handle_bda)
            } else {
                0u64
            };
            let sc_active_addr =
                get_buffer_address(&input.gpu.device, graph, sc_active_handle_bda);
            let sc_counters_addr =
                get_buffer_address(&input.gpu.device, graph, sc_counters_handle_bda);
            let sc_targets_addr =
                get_buffer_address(&input.gpu.device, graph, sc_targets_handle_bda);
            let sc_radiance_addr =
                get_buffer_address(&input.gpu.device, graph, sc_radiance_handle_bda);
            let globals_addr = input.surface_cache.update_globals(
                input.gpu,
                frame_slot,
                input.config,
                [
                    sc_active_addr,
                    sc_counters_addr,
                    sc_targets_addr,
                    sc_radiance_addr,
                ],
            );
            input.surface_cache.clear_frame_dirty_spheres();
            ([ray_addr, hit_addr, shadow_addr, 0u64], 0u64, globals_addr)
        } else {
            ([0u64; 4], 0u64, 0u64)
        };
    let di_tile_activity_address = if has_world && lighting_direct_restir {
        get_buffer_address(&input.gpu.device, graph, di_tile_activity_handle_bda)
    } else {
        0
    };
    input.voxel_rt.update_globals(
        input.gpu,
        input.voxel_gpu,
        input.config,
        frame_slot,
        input.render_extent,
        input.tick,
        inv_view_projection,
        light_addresses,
        wf_addresses,
        gi_reservoirs_temp_address,
        sc_globals_addr,
        sky_exposure_address,
        di_tile_activity_address,
    );
    if !input.mob_shadow_discs.is_empty() {
        let max_instances = input.voxel_gpu.mob_render_instance_capacity;
        let disc_count = input.mob_shadow_discs.len().min(max_instances);
        let disc_offset = (frame_slot as usize
            * max_instances
            * size_of::<crate::voxel_types::MobShadowDisc>())
            as vk::DeviceSize;
        unsafe {
            let disc_addr = input.gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default()
                    .buffer(input.voxel_gpu.mob_shadow_discs.handle),
            ) + disc_offset;
            let rt_dst = input.voxel_gpu.rt_globals_ubo.mapped_ptr.add(
                (frame_slot as usize) * (input.voxel_gpu.rt_globals_alignment as usize),
            ) as *mut RtGlobals;
            (*rt_dst).mob_shadow_disc_count = disc_count as u32;
            (*rt_dst).mob_shadow_discs_address = disc_addr;
        }
    }
    if let Some(fluid_gpu) = input.voxel_gpu.fluid_gpu.as_ref() {
        let macro_radius = input
            .config
            .radius_generation
            .max(input.config.radius_vision)
            .clamp(8, 24) as i32;
        let cam_cx = crate::voxel_engine::floor_div_i32(
            input.camera_position[0].floor() as i32,
            crate::voxel_types::CHUNK_SIZE,
        );
        let cam_cz = crate::voxel_engine::floor_div_i32(
            input.camera_position[2].floor() as i32,
            crate::voxel_types::CHUNK_SIZE,
        );
        let macro_grid_origin = [cam_cx - macro_radius, cam_cz - macro_radius];
        let macro_grid_side = (macro_radius * 2 + 1) as u32;
        let fluid_addr = fluid_gpu.write_frame_globals(
            input.gpu,
            frame_slot,
            input.camera_fluid_state,
            macro_grid_side * macro_grid_side,
            macro_grid_origin,
            macro_grid_side,
        );
        unsafe {
            let rt_dst = input.voxel_gpu.rt_globals_ubo.mapped_ptr.add(
                (frame_slot as usize) * (input.voxel_gpu.rt_globals_alignment as usize),
            ) as *mut RtGlobals;
            (*rt_dst).fluid_globals_address = fluid_addr;
            (*rt_dst).subvoxel_globals_address = input
                .voxel_gpu
                .subvoxel_gpu
                .globals_address_for_frame(input.gpu, input.frame_index);
        }
    }

    let cross_frame_barrier = [vk::MemoryBarrier2::default()
        .src_stage_mask(
            vk::PipelineStageFlags2::COMPUTE_SHADER
                | vk::PipelineStageFlags2::TRANSFER
                | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
        )
        .src_access_mask(
            vk::AccessFlags2::SHADER_STORAGE_WRITE
                | vk::AccessFlags2::TRANSFER_WRITE
                | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
                | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
        )
        .dst_stage_mask(
            vk::PipelineStageFlags2::COMPUTE_SHADER
                | vk::PipelineStageFlags2::TRANSFER
                | vk::PipelineStageFlags2::TASK_SHADER_EXT
                | vk::PipelineStageFlags2::MESH_SHADER_EXT
                | vk::PipelineStageFlags2::FRAGMENT_SHADER
                | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
        )
        .dst_access_mask(
            vk::AccessFlags2::SHADER_STORAGE_READ
                | vk::AccessFlags2::SHADER_STORAGE_WRITE
                | vk::AccessFlags2::SHADER_SAMPLED_READ
                | vk::AccessFlags2::TRANSFER_READ
                | vk::AccessFlags2::TRANSFER_WRITE
                | vk::AccessFlags2::COLOR_ATTACHMENT_READ
                | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
                | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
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
        input.voxel_rt.previous_inv_view_projection = inv_view_projection;
        input.voxel_rt.previous_camera_position = input.camera_position;
        input.voxel_rt.history_valid = gi_active;
        input.voxel_rt.history_index = (input.voxel_rt.history_index + 1) % 2;

        input.entity_light.previous_camera_position = input.camera_position;
        input.entity_light.history_valid = direct_restir_active;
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
    direct_radiance_view: vk::ImageView,
    direct_filtered_view: vk::ImageView,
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
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let albedo_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.albedo_roughness.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let prev_depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let prev_guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let dr = [vk::DescriptorImageInfo::default()
            .image_view(direct_radiance_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let df = [vk::DescriptorImageInfo::default()
            .image_view(direct_filtered_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rtg = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&albedo_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&prev_depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&prev_guide_info),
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
fn bind_rt_compute_descriptors(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    rt_radiance_view: vk::ImageView,
    rt_denoise_scratch_view: vk::ImageView,
    rt_filtered_view: vk::ImageView,
    gbuffer_current: usize,
    gbuffer_previous: usize,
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
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let albedo_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.albedo_roughness.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let prev_depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let prev_guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let rad = [vk::DescriptorImageInfo::default()
            .image_view(rt_radiance_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let scratch = [vk::DescriptorImageInfo::default()
            .image_view(rt_denoise_scratch_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let fo = [vk::DescriptorImageInfo::default()
            .image_view(rt_filtered_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rtg = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&albedo_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&prev_depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&prev_guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RADIANCE)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&rad),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_HISTORY_A)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&scratch),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_HISTORY_B)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&scratch),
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
}

#[allow(clippy::too_many_arguments)]
fn dispatch_rt_screen(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    rt_radiance_view: vk::ImageView,
    rt_denoise_scratch_view: vk::ImageView,
    rt_filtered_view: vk::ImageView,
    gbuffer_current: usize,
    gbuffer_previous: usize,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    extent: vk::Extent2D,
    half_width_checkerboard: bool,
) {
    bind_rt_compute_descriptors(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        targets,
        rt_radiance_view,
        rt_denoise_scratch_view,
        rt_filtered_view,
        gbuffer_current,
        gbuffer_previous,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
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
fn dispatch_rt_indirect(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    rt_radiance_view: vk::ImageView,
    rt_denoise_scratch_view: vk::ImageView,
    rt_filtered_view: vk::ImageView,
    gbuffer_current: usize,
    gbuffer_previous: usize,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    indirect_buffer: vk::Buffer,
    indirect_offset: vk::DeviceSize,
) {
    bind_rt_compute_descriptors(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        targets,
        rt_radiance_view,
        rt_denoise_scratch_view,
        rt_filtered_view,
        gbuffer_current,
        gbuffer_previous,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch_indirect(command_buffer, indirect_buffer, indirect_offset);
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_rt_single(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
) {
    bind_compute_and_push_rt_globals(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(command_buffer, 1, 1, 1);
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

fn record_fluid_build_wq_pass(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    visible_count: u32,
    fluid_wq_offset: vk::DeviceSize,
) {
    let Some(fluid_gpu) = voxel_gpu.fluid_gpu.as_ref() else {
        return;
    };
    if visible_count == 0
        || voxel_gpu.fluid_build_wq_pipeline == vk::Pipeline::null()
        || voxel_gpu.fluid_finalize_wq_pipeline == vk::Pipeline::null()
    {
        return;
    }
    unsafe {
        device.cmd_fill_buffer(
            command_buffer,
            fluid_gpu.fluid_work_queue.handle,
            fluid_wq_offset,
            32,
            0,
        );
        let fill_barrier = [vk::BufferMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(
                vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
            )
            .buffer(fluid_gpu.fluid_work_queue.handle)
            .offset(fluid_wq_offset)
            .size(32)];
        device.cmd_pipeline_barrier2(
            command_buffer,
            &vk::DependencyInfo::default().buffer_memory_barriers(&fill_barrier),
        );
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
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
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            voxel_gpu.fluid_build_wq_pipeline,
        );
        device.cmd_dispatch(command_buffer, visible_count, 1, 1);
        let build_barrier = [vk::BufferMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(
                vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
            )
            .buffer(fluid_gpu.fluid_work_queue.handle)
            .offset(fluid_wq_offset)
            .size(32)];
        device.cmd_pipeline_barrier2(
            command_buffer,
            &vk::DependencyInfo::default().buffer_memory_barriers(&build_barrier),
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            voxel_gpu.fluid_finalize_wq_pipeline,
        );
        device.cmd_dispatch(command_buffer, 1, 1, 1);
    }
}

#[allow(clippy::too_many_arguments)]
fn bind_wboit_mesh_state(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    extent: vk::Extent2D,
    depth_view: vk::ImageView,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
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
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(depth_view)
            .image_layout(vk::ImageLayout::DEPTH_READ_ONLY_OPTIMAL)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rt_globals_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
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
    }
}

#[allow(clippy::too_many_arguments)]
fn record_cloud_layer(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    depth_view: vk::ImageView,
    cloud_view: vk::ImageView,
    cloud_extent: vk::Extent3D,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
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
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(depth_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let cloud_info = [vk::DescriptorImageInfo::default()
            .image_view(cloud_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_CLOUD_OUTPUT)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&cloud_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rt_globals_info),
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
            cloud_extent.width.div_ceil(CLOUD_GROUP_SIZE),
            cloud_extent.height.div_ceil(CLOUD_GROUP_SIZE),
            1,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn record_particles_update(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    particles: &ParticleFrame,
) {
    bind_compute_and_push_rt_globals(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    let (indirect_buffer, indirect_size) = particles.indirect;
    let shader_access = vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE;
    let indirect_barrier = |source_stage, source_access, target_stage, target_access| {
        let barrier = [vk::BufferMemoryBarrier2::default()
            .src_stage_mask(source_stage)
            .src_access_mask(source_access)
            .dst_stage_mask(target_stage)
            .dst_access_mask(target_access)
            .buffer(indirect_buffer)
            .offset(0)
            .size(indirect_size)];
        unsafe {
            device.cmd_pipeline_barrier2(
                command_buffer,
                &vk::DependencyInfo::default().buffer_memory_barriers(&barrier),
            );
        }
    };
    indirect_barrier(
        vk::PipelineStageFlags2::COMPUTE_SHADER,
        shader_access,
        vk::PipelineStageFlags2::ALL_TRANSFER,
        vk::AccessFlags2::TRANSFER_WRITE,
    );
    unsafe {
        device.cmd_fill_buffer(command_buffer, indirect_buffer, 0, indirect_size, 0);
    }
    indirect_barrier(
        vk::PipelineStageFlags2::ALL_TRANSFER,
        vk::AccessFlags2::TRANSFER_WRITE,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
        shader_access,
    );
    unsafe {
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            particles.update_pipeline,
        );
        device.cmd_dispatch(command_buffer, particles.update_groups, 1, 1);
    }
    indirect_barrier(
        vk::PipelineStageFlags2::COMPUTE_SHADER,
        shader_access,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
        shader_access,
    );
    unsafe {
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            particles.finalize_pipeline,
        );
        device.cmd_dispatch(command_buffer, 1, 1, 1);
    }
}

#[allow(clippy::too_many_arguments)]
fn record_particles_draw(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    extent: vk::Extent2D,
    depth_view: vk::ImageView,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    particles: &ParticleFrame,
) {
    bind_wboit_mesh_state(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        extent,
        depth_view,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            particles.draw_pipeline,
        );
        gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
            command_buffer,
            particles.indirect.0,
            0,
            1,
            PARTICLE_DRAW_STRIDE,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn record_fluid_pass(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    extent: vk::Extent2D,
    depth_view: vk::ImageView,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    _visible_count: u32,
    macro_tile_count: u32,
    active_meso_slots: u32,
    fluid_wq_offset: vk::DeviceSize,
) {
    let Some(fluid_gpu) = voxel_gpu.fluid_gpu.as_ref() else {
        return;
    };
    bind_wboit_mesh_state(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        extent,
        depth_view,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        if macro_tile_count > 0 && voxel_gpu.fluid_macro_mesh_pipeline != vk::Pipeline::null() {
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                voxel_gpu.fluid_macro_mesh_pipeline,
            );
            let fine_group_count = FLUID_MACRO_FINE_GRID_SIDE
                * FLUID_MACRO_FINE_GRID_SIDE
                * FLUID_MACRO_GROUPS_PER_CHUNK;
            gpu.mesh_shader_loader.cmd_draw_mesh_tasks(
                command_buffer,
                macro_tile_count + fine_group_count,
                1,
                1,
            );
        }
        if active_meso_slots > 0 && voxel_gpu.fluid_meso_mesh_pipeline != vk::Pipeline::null() {
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                voxel_gpu.fluid_meso_mesh_pipeline,
            );
            gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
                command_buffer,
                fluid_gpu.fluid_work_queue.handle,
                fluid_wq_offset + 8,
                1,
                12,
            );
        }
        if voxel_gpu.fluid_micro_mesh_pipeline != vk::Pipeline::null() {
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                voxel_gpu.fluid_micro_mesh_pipeline,
            );
            gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
                command_buffer,
                fluid_gpu.micro_particle_state.handle,
                4,
                1,
                12,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn record_translucent_pass(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    extent: vk::Extent2D,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    visible_count: u32,
    state_offset: vk::DeviceSize,
    heavy_state_offset: vk::DeviceSize,
) {
    if visible_count == 0 {
        return;
    }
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
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            1,
            &writes,
        );
    }
    let indirect_offset = (WORK_QUEUE_INDIRECT_X_WORD * 4) as vk::DeviceSize;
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
            voxel_gpu.translucent_mesh_pipeline,
        );
        gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
            command_buffer,
            voxel_gpu.work_queue.handle,
            state_offset + indirect_offset,
            1,
            12,
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            voxel_gpu.translucent_heavy_mesh_pipeline,
        );
        gpu.mesh_shader_loader.cmd_draw_mesh_tasks_indirect(
            command_buffer,
            voxel_gpu.heavy_queue_state.handle,
            heavy_state_offset + indirect_offset,
            1,
            12,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn record_upscale_blit(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    source_image: vk::Image,
    source_extent: vk::Extent2D,
    destination_image: vk::Image,
    destination_extent: vk::Extent2D,
) {
    let color_layer = vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1);
    let corner = |extent: vk::Extent2D| vk::Offset3D {
        x: extent.width as i32,
        y: extent.height as i32,
        z: 1,
    };
    let regions = [vk::ImageBlit2::default()
        .src_subresource(color_layer)
        .src_offsets([vk::Offset3D::default(), corner(source_extent)])
        .dst_subresource(color_layer)
        .dst_offsets([vk::Offset3D::default(), corner(destination_extent)])];
    let blit_info = vk::BlitImageInfo2::default()
        .src_image(source_image)
        .src_image_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
        .dst_image(destination_image)
        .dst_image_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
        .regions(&regions)
        .filter(vk::Filter::LINEAR);
    unsafe { device.cmd_blit_image2(command_buffer, &blit_info) };
}

fn record_composite_pass(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    filtered_view: vk::ImageView,
    direct_filtered_view: vk::ImageView,
    oit_accum_view: vk::ImageView,
    oit_reveal_view: vk::ImageView,
    cloud_view: vk::ImageView,
    gbuffer_current: usize,
    extent: vk::Extent2D,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    composite_variant: usize,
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
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let albedo_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.albedo_roughness.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let filtered_out_info = [vk::DescriptorImageInfo::default()
            .image_view(filtered_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let direct_filtered_info = [vk::DescriptorImageInfo::default()
            .image_view(direct_filtered_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let oit_accum_info = [vk::DescriptorImageInfo::default()
            .image_view(oit_accum_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let oit_reveal_info = [vk::DescriptorImageInfo::default()
            .image_view(oit_reveal_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let cloud_info = [vk::DescriptorImageInfo::default()
            .image_view(cloud_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&albedo_info),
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
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_OIT_ACCUM)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&oit_accum_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_OIT_REVEAL)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&oit_reveal_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_CLOUD_IMAGE)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&cloud_info),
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
            voxel_gpu.composite_pipelines[composite_variant.min(2)],
        );
        device.cmd_draw(command_buffer, 3, 1, 0, 0);
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_sc_mark(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    gbuffer_current: usize,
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
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let rtg = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&guide_info),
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
            extent.width.max(1).div_ceil(2).div_ceil(8),
            extent.height.max(1).div_ceil(2).div_ceil(8),
            1,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_sc_compute(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    group_x: u32,
    group_y: u32,
    group_z: u32,
) {
    bind_compute_and_push_rt_globals(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(command_buffer, group_x, group_y, group_z);
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_sc_indirect(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    indirect_buffer: vk::Buffer,
    indirect_offset: vk::DeviceSize,
) {
    bind_compute_and_push_rt_globals(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch_indirect(command_buffer, indirect_buffer, indirect_offset);
    }
}
