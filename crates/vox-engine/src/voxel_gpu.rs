use std::mem::size_of;
use std::path::Path;
use std::ptr;

use ash::vk;
use tracing::info;
use vox_vpack::{ColumnTileSample, NoiseGraphHeader, NoiseNodeOp};

use crate::config::Config;
use crate::job_system::JobSystem;
use crate::slang_linker::WorldgenEntryPoint;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_gpu_pipelines::{create_composite_pipeline, init_pipelines_and_descriptors};
use crate::voxel_gpu_uploads::upload_initial_assets;
use crate::voxel_types::{
    BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, BlockDefinition,
    CHUNK_EMITTER_MASK_WORDS_PER_SLOT, CHUNK_SIZE, CHUNK_VOXEL_COUNT, COARSE_BATCHES_IN_FLIGHT,
    COARSE_CELL_COUNT, COARSE_CHUNKS_PER_BATCH, COARSE_OCCUPANCY_WORDS_PER_SLOT,
    COARSE_STAMP_BUFFER_WORDS, ChunkGenerationJob, ChunkHeader, CoarseChunkHeader,
    CoarseGenerationJob, CoarseStampJob,
    EditChunkJob, HEAVY_QUEUE_CAPACITY, HeavyTemplate, HeavyWorkItem, HiZGlobals,
    LIGHT_GRID_CELL_COUNT, LIGHT_GRID_DIM_X, LIGHT_GRID_DIM_Y, LIGHT_GRID_DIM_Z, LIGHT_SKY_HORIZON,
    LIGHT_SKY_ZENITH, LIGHT_SUN_COLOR, LIGHT_SUN_DIRECTION, LightEmitterDefinition, LightGlobals,
    LightJob, MATERIAL_WORDS_PER_CHUNK, MAX_EDIT_JOBS_PER_FLUSH,
    MAX_EDITS_PER_FLUSH, MAX_LIGHT_JOBS_PER_FLUSH, MAX_MOB_POSE_BONES, MAX_MOB_PROXY_INSTANCES,
    MAX_MOB_VISIBLE_MESHLETS, MeshTemplate, MobArchetypeGpu,
    MobGpuTable, MobMeshletHeader, MobPartFrameDesc, MobProxyInstance, MobRenderInstance,
    MobShadowDisc, MobTextureDesc, MobVertex, MobVisibleMeshletItem, BoneTransform,
    NEIGHBOR_SLOT_INVALID, OCCUPANCY_WORDS_PER_CHUNK, RtGlobals, SPECIAL_RECORDS_PER_CHUNK,
    SparseTemplateDescriptor, SpecialVoxelRecord, StampChunkJob, TargetHighlightUbo,
    TemplateMeshlet, VisibleChunk, VisibleCoarseChunk, WORK_QUEUE_STATE_WORDS,
};
use crate::voxel_underground_gpu::UndergroundGpu;
use crate::voxel_vegetation_gpu::{VegetationGpu, create_vegetation_gpu};
use crate::vulkan::{GpuBuffer, GpuContext, GpuImage, fill_buffer_zero};

#[derive(Debug, thiserror::Error)]
pub enum VoxelGpuError {
    #[error("erro Vulkan ao inicializar VoxelGpu: {0}")]
    Vulkan(#[from] vk::Result),
    #[error("falha ao linkar shaders worldgen Slang: {0}")]
    WorldgenLink(#[from] crate::slang_linker::SlangLinkError),
}

struct VoxelCommandPools {
    compute_command_pool: vk::CommandPool,
    compute_command_buffers: Vec<vk::CommandBuffer>,
    coarse_command_pool: vk::CommandPool,
    coarse_command_buffers: Vec<vk::CommandBuffer>,
    worldgen_probe_command_pool: vk::CommandPool,
    worldgen_probe_command_buffer: vk::CommandBuffer,
    worldgen_probe_fence: vk::Fence,
}

struct MobGpuBuffers {
    mob_proxy_instances: GpuBuffer,
    mob_atlas_table: GpuBuffer,
    mob_vertices: GpuBuffer,
    mob_triangles: GpuBuffer,
    mob_meshlets: GpuBuffer,
    mob_part_frames: GpuBuffer,
    mob_archetypes: GpuBuffer,
    mob_texture_descs: GpuBuffer,
    mob_texture_pixels: GpuBuffer,
    mob_poses: GpuBuffer,
    mob_render_instances: GpuBuffer,
    mob_shadow_discs: GpuBuffer,
    mob_visible_meshlets: GpuBuffer,
    mob_indirect_draw: GpuBuffer,
}

pub struct VoxelGpu {
    pub scratch: GpuBuffer,
    pub generation_jobs: GpuBuffer,
    pub full_stamp_jobs: GpuBuffer,
    pub full_stamp_edits: GpuBuffer,
    pub occupancy_pool: GpuBuffer,
    pub material_plane_pool: GpuBuffer,
    pub chunk_headers: GpuBuffer,
    pub special_voxel_records: GpuBuffer,
    pub block_registry: GpuBuffer,
    pub visible_chunks: GpuBuffer,
    pub mesh_templates: GpuBuffer,
    pub template_vertices: GpuBuffer,
    pub template_triangles: GpuBuffer,
    pub template_uvs: GpuBuffer,
    pub template_colors: GpuBuffer,
    pub heavy_templates: GpuBuffer,
    pub template_meshlets: GpuBuffer,
    pub heavy_queue_state: GpuBuffer,
    pub heavy_queue_items: GpuBuffer,
    pub heavy_queue_readback: GpuBuffer,
    pub work_queue: GpuBuffer,
    pub edit_jobs: GpuBuffer,
    pub voxel_edits: GpuBuffer,
    pub edit_results: GpuBuffer,
    pub mirror_export_ring: GpuBuffer,
    pub mirror_heightmap_ring: GpuBuffer,
    pub chunk_result_flags: GpuBuffer,
    pub biome_definitions: GpuBuffer,
    pub biome_noise_layers: GpuBuffer,
    pub biome_globals: GpuBuffer,
    pub hydrology_table_header: GpuBuffer,
    pub hydrology_table_slots: GpuBuffer,
    pub hydrology_tiles_pool: GpuBuffer,
    pub biome_custom_params: GpuBuffer,
    pub noise_graph_headers: GpuBuffer,
    pub noise_graph_ops: GpuBuffer,
    pub column_tiles_scratch: GpuBuffer,
    pub worldgen_probe_globals: GpuBuffer,
    pub worldgen_probe_requests: GpuBuffer,
    pub worldgen_probe_results: GpuBuffer,
    pub worldgen_probe_request_address: u64,
    pub worldgen_probe_result_address: u64,
    pub target_highlight_ubo: GpuBuffer,
    pub target_highlight_alignment: vk::DeviceSize,
    pub chunk_grid: GpuBuffer,
    pub sparse_template_descriptors: GpuBuffer,
    pub sparse_bitmasks: GpuBuffer,
    pub sparse_palettes: GpuBuffer,
    pub sparse_color_indices: GpuBuffer,
    pub coarse_generation_jobs: GpuBuffer,
    pub coarse_stamp_jobs: GpuBuffer,
    pub coarse_stamp_cells: GpuBuffer,
    pub coarse_occupancy_pool: GpuBuffer,
    pub coarse_material_pool: GpuBuffer,
    pub coarse_chunk_headers: GpuBuffer,
    pub coarse_visible_chunks: GpuBuffer,
    pub coarse_work_queue: GpuBuffer,
    pub light_globals_ubo: GpuBuffer,
    pub light_globals_alignment: vk::DeviceSize,
    pub light_pool: GpuBuffer,
    pub light_jobs: GpuBuffer,
    pub light_emitter_definitions: GpuBuffer,
    pub chunk_emitter_masks: GpuBuffer,
    pub dummy_buffer: GpuBuffer,
    pub rt_globals_ubo: GpuBuffer,
    pub rt_globals_alignment: vk::DeviceSize,
    pub hiz_globals_ubo: GpuBuffer,
    pub hiz_globals_alignment: vk::DeviceSize,
    pub hiz_rejected_dummy: GpuBuffer,
    pub mob_proxy_instances: GpuBuffer,
    pub mob_proxy_instance_capacity: usize,
    pub mob_atlas_table: GpuBuffer,
    pub mob_vertices: GpuBuffer,
    pub mob_triangles: GpuBuffer,
    pub mob_meshlets: GpuBuffer,
    pub mob_part_frames: GpuBuffer,
    pub mob_archetypes: GpuBuffer,
    pub mob_texture_descs: GpuBuffer,
    pub mob_texture_pixels: GpuBuffer,
    pub mob_poses: GpuBuffer,
    pub mob_render_instances: GpuBuffer,
    pub mob_shadow_discs: GpuBuffer,
    pub mob_visible_meshlets: GpuBuffer,
    pub mob_indirect_draw: GpuBuffer,
    pub mob_pose_capacity: usize,
    pub mob_render_instance_capacity: usize,
    pub subvoxel_gpu: crate::subvoxel_pool::SubvoxelGpu,
    pub fluid_gpu: Option<crate::voxel_fluid_gpu::VoxelFluidGpu>,
    pub fluid_render_shader_module: vk::ShaderModule,
    pub fluid_particles_shader_module: vk::ShaderModule,
    pub fluid_build_wq_pipeline: vk::Pipeline,
    pub fluid_finalize_wq_pipeline: vk::Pipeline,
    pub fluid_meso_mesh_pipeline: vk::Pipeline,
    pub fluid_macro_mesh_pipeline: vk::Pipeline,
    pub fluid_coarse_build_wq_pipeline: vk::Pipeline,
    pub fluid_coarse_finalize_wq_pipeline: vk::Pipeline,
    pub fluid_coarse_mesh_pipeline: vk::Pipeline,
    pub fluid_micro_step_pipeline: vk::Pipeline,
    pub fluid_micro_mesh_pipeline: vk::Pipeline,
    pub albedo_palette: GpuImage,
    pub albedo_mip_levels: u32,
    pub pbr_dummy: GpuImage,
    pub texture_sampler: vk::Sampler,
    pub descriptor_pool: vk::DescriptorPool,
    pub descriptor_set: vk::DescriptorSet,
    pub shader_module: vk::ShaderModule,
    pub(crate) worldgen_shader_modules: [vk::ShaderModule; WorldgenEntryPoint::ALL.len()],
    pub edit_shader_module: vk::ShaderModule,
    pub render_shader_module: vk::ShaderModule,
    pub heavy_shader_module: vk::ShaderModule,
    pub lod_shader_module: vk::ShaderModule,
    pub light_shader_module: vk::ShaderModule,
    pub mob_proxy_shader_module: vk::ShaderModule,
    pub mob_proxy_pipeline_layout: vk::PipelineLayout,
    pub mob_render_shader_module: vk::ShaderModule,
    pub mob_pipeline_layout: vk::PipelineLayout,
    pub worldgen_columns_pipeline: vk::Pipeline,
    pub generation_pipeline: vk::Pipeline,
    pub decorate_underground_pipeline: vk::Pipeline,
    pub generate_ores_pipeline: vk::Pipeline,
    pub worldgen_probe_pipeline: vk::Pipeline,
    pub packing_pipeline: vk::Pipeline,
    pub stamp_pipeline: vk::Pipeline,
    pub edit_pipeline: vk::Pipeline,
    pub build_work_queue_pipeline: vk::Pipeline,
    pub finalize_work_queue_pipeline: vk::Pipeline,
    pub build_work_queue_p2_chunks_pipeline: vk::Pipeline,
    pub build_work_queue_p2_bricks_pipeline: vk::Pipeline,
    pub finalize_work_queue_p2_pipeline: vk::Pipeline,
    pub build_heavy_queue_pipeline: vk::Pipeline,
    pub finalize_heavy_queue_pipeline: vk::Pipeline,
    pub build_heavy_queue_p2_chunks_pipeline: vk::Pipeline,
    pub build_heavy_queue_p2_items_pipeline: vk::Pipeline,
    pub finalize_heavy_queue_p2_pipeline: vk::Pipeline,
    pub lod_generate_pipeline: vk::Pipeline,
    pub coarse_stamp_pipeline: vk::Pipeline,
    pub coarse_build_queue_pipeline: vk::Pipeline,
    pub coarse_finalize_queue_pipeline: vk::Pipeline,
    pub coarse_build_queue_p2_chunks_pipeline: vk::Pipeline,
    pub coarse_build_queue_p2_regions_pipeline: vk::Pipeline,
    pub coarse_finalize_queue_p2_pipeline: vk::Pipeline,
    pub light_seed_pipeline: vk::Pipeline,
    pub light_propagate_pipeline: vk::Pipeline,
    pub mesh_pipeline: vk::Pipeline,
    pub mesh_p2_pipeline: vk::Pipeline,
    pub heavy_mesh_pipeline: vk::Pipeline,
    pub heavy_mesh_p2_pipeline: vk::Pipeline,
    pub coarse_mesh_pipeline: vk::Pipeline,
    pub coarse_mesh_p2_pipeline: vk::Pipeline,
    pub translucent_mesh_pipeline: vk::Pipeline,
    pub translucent_heavy_mesh_pipeline: vk::Pipeline,
    pub composite_pipelines: [vk::Pipeline; 3],
    pub mob_proxy_pipeline: vk::Pipeline,
    pub mob_cull_pipeline: vk::Pipeline,
    pub mob_mesh_pipeline: vk::Pipeline,
    pub subvoxel_shader_module: vk::ShaderModule,
    pub subvoxel_cull_reset_pipeline: vk::Pipeline,
    pub subvoxel_cull_pipeline: vk::Pipeline,
    pub subvoxel_cull_finalize_pipeline: vk::Pipeline,
    pub subvoxel_hash_clear_pipeline: vk::Pipeline,
    pub subvoxel_hash_build_pipeline: vk::Pipeline,
    pub subvoxel_opaque_outside_pipeline: vk::Pipeline,
    pub subvoxel_opaque_inside_pipeline: vk::Pipeline,
    pub subvoxel_translucent_pipeline: vk::Pipeline,
    pub compute_command_pool: vk::CommandPool,
    pub compute_command_buffers: Vec<vk::CommandBuffer>,
    pub coarse_command_pool: vk::CommandPool,
    pub coarse_command_buffers: Vec<vk::CommandBuffer>,
    pub worldgen_probe_command_pool: vk::CommandPool,
    pub worldgen_probe_command_buffer: vk::CommandBuffer,
    pub worldgen_probe_fence: vk::Fence,
    pub vegetation: Option<VegetationGpu>,
    pub underground: UndergroundGpu,
}

impl VoxelGpu {
    pub fn create(
        gpu: &GpuContext,
        config: &Config,
        assets: &VoxelAssets,
        swapchain_format: vk::Format,
        shader_dir: &Path,
        job_system: &JobSystem,
    ) -> Result<Self, VoxelGpuError> {
        info!("Inicializando recursos GPU do voxel engine");

        let command_pools = create_command_pools(gpu, config)?;

        let alignment = (256 as vk::DeviceSize).max(gpu.min_uniform_buffer_offset_alignment);

        let scratch = GpuBuffer::create(
            gpu,
            (config.scratch_chunks as u64) * (CHUNK_VOXEL_COUNT as u64) * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let generation_jobs = GpuBuffer::create_host_sequential(
            gpu,
            (config.scratch_chunks as u64) * (size_of::<ChunkGenerationJob>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let full_stamp_jobs = GpuBuffer::create_host_sequential(
            gpu,
            (config.scratch_chunks as u64) * (size_of::<StampChunkJob>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let full_stamp_edits = GpuBuffer::create_host_sequential(
            gpu,
            (config.batches_in_flight as u64)
                * (config.chunks_per_batch as u64)
                * (CHUNK_VOXEL_COUNT as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let occupancy_pool = GpuBuffer::create(
            gpu,
            (config.resident_slots as u64)
                * (OCCUPANCY_WORDS_PER_CHUNK as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let material_plane_pool = GpuBuffer::create(
            gpu,
            (config.resident_slots as u64)
                * (MATERIAL_WORDS_PER_CHUNK as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let chunk_headers = GpuBuffer::create(
            gpu,
            (config.resident_slots as u64) * (size_of::<ChunkHeader>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let special_voxel_records = GpuBuffer::create(
            gpu,
            (config.resident_slots as u64)
                * (SPECIAL_RECORDS_PER_CHUNK as u64)
                * (size_of::<SpecialVoxelRecord>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let block_registry = GpuBuffer::create(
            gpu,
            ((assets.registry.len() as u64) * (size_of::<BlockDefinition>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let visible_chunks = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64)
                * (config.visible_capacity as u64)
                * (size_of::<VisibleChunk>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let mesh_templates = GpuBuffer::create(
            gpu,
            ((assets.templates.len() as u64) * (size_of::<MeshTemplate>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let template_vertices = GpuBuffer::create(
            gpu,
            ((assets.vertices.len() as u64) * (size_of::<[f32; 4]>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let template_triangles = GpuBuffer::create(
            gpu,
            ((assets.triangles.len() as u64) * (size_of::<u32>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let template_uvs = GpuBuffer::create(
            gpu,
            ((assets.uvs.len() as u64) * (size_of::<[f32; 2]>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let template_colors = GpuBuffer::create(
            gpu,
            ((assets.colors.len() as u64) * (size_of::<u32>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let heavy_templates = GpuBuffer::create(
            gpu,
            ((assets.heavy_templates.len() as u64) * (size_of::<HeavyTemplate>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let template_meshlets = GpuBuffer::create(
            gpu,
            ((assets.meshlets.len() as u64) * (size_of::<TemplateMeshlet>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let heavy_queue_state = GpuBuffer::create(
            gpu,
            (config.frames_in_flight as u64)
                * (WORK_QUEUE_STATE_WORDS as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let heavy_queue_items = GpuBuffer::create(
            gpu,
            (config.frames_in_flight as u64)
                * (HEAVY_QUEUE_CAPACITY as u64)
                * (size_of::<HeavyWorkItem>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let heavy_queue_readback = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64)
                * (WORK_QUEUE_STATE_WORDS as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let work_queue = GpuBuffer::create(
            gpu,
            (config.frames_in_flight as u64)
                * (config.work_queue_slot_words as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let edit_jobs = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64)
                * (MAX_EDIT_JOBS_PER_FLUSH as u64)
                * (size_of::<EditChunkJob>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let voxel_edits = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64)
                * (MAX_EDITS_PER_FLUSH as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let edit_results = GpuBuffer::create_host_random(
            gpu,
            (config.frames_in_flight as u64)
                * (MAX_EDITS_PER_FLUSH as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let mirror_export_ring = GpuBuffer::create_host_random(
            gpu,
            (config.mirror_ring_slots as u64)
                * (CHUNK_VOXEL_COUNT as u64)
                * (size_of::<u16>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let mirror_heightmap_ring = GpuBuffer::create_host_random(
            gpu,
            (config.mirror_ring_slots as u64)
                * (CHUNK_SIZE as u64)
                * (CHUNK_SIZE as u64)
                * (size_of::<u16>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let chunk_result_flags = GpuBuffer::create_host_random(
            gpu,
            (config.resident_slots as u64) * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let chunk_grid = GpuBuffer::create_host_random(
            gpu,
            (LIGHT_GRID_CELL_COUNT as u64) * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        unsafe {
            let slice = std::slice::from_raw_parts_mut(
                chunk_grid.mapped_ptr as *mut u32,
                LIGHT_GRID_CELL_COUNT,
            );
            slice.fill(NEIGHBOR_SLOT_INVALID);
        }

        let (light_pool, light_jobs) = if config.legacy_block_light {
            (
                GpuBuffer::create(
                    gpu,
                    (config.light_resident_slots as u64)
                        * (CHUNK_VOXEL_COUNT as u64)
                        * (size_of::<u16>() as u64),
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )?,
                GpuBuffer::create_host_sequential(
                    gpu,
                    (config.frames_in_flight as u64)
                        * (MAX_LIGHT_JOBS_PER_FLUSH as u64)
                        * (size_of::<LightJob>() as u64),
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )?,
            )
        } else {
            (GpuBuffer::default(), GpuBuffer::default())
        };

        let light_emitter_definitions = GpuBuffer::create(
            gpu,
            ((assets.emitter_definitions.len() as u64)
                * (size_of::<LightEmitterDefinition>() as u64))
                .max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let chunk_emitter_masks_bytes = (config.resident_slots as u64)
            * (CHUNK_EMITTER_MASK_WORDS_PER_SLOT as u64)
            * (size_of::<u32>() as u64);
        let chunk_emitter_masks = GpuBuffer::create(
            gpu,
            chunk_emitter_masks_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        fill_buffer_zero(
            gpu,
            command_pools.compute_command_buffers[0],
            chunk_emitter_masks.handle,
            chunk_emitter_masks_bytes,
        )?;

        let target_highlight_ubo = GpuBuffer::create_host_random(
            gpu,
            (config.frames_in_flight as u64) * alignment,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
        )?;
        unsafe {
            ptr::write_bytes(
                target_highlight_ubo.mapped_ptr,
                0,
                (config.frames_in_flight as usize) * (alignment as usize),
            );
            for frame_slot in 0..config.frames_in_flight as usize {
                let target_ptr = target_highlight_ubo
                    .mapped_ptr
                    .add(frame_slot * alignment as usize)
                    as *mut TargetHighlightUbo;
                *target_ptr = TargetHighlightUbo::default();
            }
        }

        let light_globals_alignment =
            (size_of::<LightGlobals>() as vk::DeviceSize).div_ceil(alignment) * alignment;
        let light_globals_ubo = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64) * light_globals_alignment,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
        )?;
        for frame_slot in 0..config.frames_in_flight as usize {
            let defaults = LightGlobals {
                sun_direction: LIGHT_SUN_DIRECTION,
                sun_color: LIGHT_SUN_COLOR,
                sky_zenith: LIGHT_SKY_ZENITH,
                sky_horizon: LIGHT_SKY_HORIZON,
                grid_min_chunk: [i32::MAX, i32::MAX, i32::MAX, 0],
                grid_dim_chunks: [LIGHT_GRID_DIM_X, LIGHT_GRID_DIM_Y, LIGHT_GRID_DIM_Z, 0],
                params: [
                    (config.shadow_distance as f32) * (CHUNK_SIZE as f32),
                    1.0,
                    0.0,
                    (config.shadow_distance as f32) * (CHUNK_SIZE as f32),
                ],
                ..Default::default()
            };
            unsafe {
                let dst = light_globals_ubo
                    .mapped_ptr
                    .add(frame_slot * light_globals_alignment as usize)
                    as *mut LightGlobals;
                *dst = defaults;
            }
        }

        let rt_globals_alignment =
            (size_of::<RtGlobals>() as vk::DeviceSize).div_ceil(alignment) * alignment;
        let rt_globals_ubo = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64) * rt_globals_alignment,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
        )?;
        unsafe {
            ptr::write_bytes(
                rt_globals_ubo.mapped_ptr,
                0,
                (config.frames_in_flight as usize) * (rt_globals_alignment as usize),
            );
            for frame_slot in 0..config.frames_in_flight as usize {
                let dst = rt_globals_ubo
                    .mapped_ptr
                    .add(frame_slot * rt_globals_alignment as usize)
                    as *mut RtGlobals;
                *dst = RtGlobals::default();
            }
        }

        let hiz_rejected_dummy = GpuBuffer::create(
            gpu,
            256,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        fill_buffer_zero(
            gpu,
            command_pools.compute_command_buffers[0],
            hiz_rejected_dummy.handle,
            256,
        )?;
        let rejected_base_address = hiz_rejected_dummy.device_address(gpu);

        let hiz_globals_ubo = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64) * alignment,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
        )?;
        unsafe {
            ptr::write_bytes(
                hiz_globals_ubo.mapped_ptr,
                0,
                (config.frames_in_flight as usize) * (alignment as usize),
            );
            for frame_slot in 0..config.frames_in_flight as usize {
                let dst = hiz_globals_ubo
                    .mapped_ptr
                    .add(frame_slot * alignment as usize)
                    as *mut HiZGlobals;
                *dst = HiZGlobals {
                    rejected_full_chunks_address: rejected_base_address,
                    rejected_full_bricks_address: rejected_base_address + 32,
                    rejected_coarse_chunks_address: rejected_base_address + 64,
                    rejected_coarse_regions_address: rejected_base_address + 96,
                    rejected_heavy_chunks_address: rejected_base_address + 128,
                    rejected_heavy_items_address: rejected_base_address + 160,
                    ..Default::default()
                };
            }
        }

        let dummy_buffer = GpuBuffer::create(gpu, 16, vk::BufferUsageFlags::STORAGE_BUFFER)?;

        let biome_definitions = GpuBuffer::create(
            gpu,
            ((assets.biomes.biomes.len() as u64) * (size_of::<BiomeDefinition>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let biome_noise_layers = GpuBuffer::create(
            gpu,
            ((assets.biomes.layers.len() as u64) * (size_of::<BiomeNoiseLayer>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let biome_globals = GpuBuffer::create(
            gpu,
            size_of::<BiomeGlobals>() as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let hydrology_table_header = GpuBuffer::create(
            gpu,
            size_of::<crate::voxel_hydrology::HydrologyTableHeader>() as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let hydrology_table_slots = GpuBuffer::create_host_sequential(
            gpu,
            vox_config::hydrology_entries_bytes(config.hydrology_window_side()),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let hydrology_tiles_pool = GpuBuffer::create_host_sequential(
            gpu,
            vox_config::hydrology_tiles_bytes(config.hydrology_window_side()),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        unsafe {
            std::ptr::write_bytes(
                hydrology_table_slots.mapped_ptr,
                u8::MAX,
                hydrology_table_slots.size as usize,
            )
        };
        let biome_custom_params = GpuBuffer::create(
            gpu,
            (assets.biome_custom_params.len() as u64).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let noise_graph_headers = GpuBuffer::create(
            gpu,
            ((assets.compiled_noise_graphs.headers.len() as u64)
                * (size_of::<NoiseGraphHeader>() as u64))
                .max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let noise_graph_ops = GpuBuffer::create(
            gpu,
            ((assets.compiled_noise_graphs.ops.len() as u64) * (size_of::<NoiseNodeOp>() as u64))
                .max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let column_tiles_scratch = GpuBuffer::create(
            gpu,
            ((config.scratch_chunks as u64) * 1156 * (size_of::<ColumnTileSample>() as u64))
                .max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let worldgen_probe_globals = GpuBuffer::create_host_sequential(
            gpu,
            size_of::<crate::voxel_types::WorldgenProbeGlobals>() as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let worldgen_probe_requests = GpuBuffer::create_host_sequential(
            gpu,
            4096 * (size_of::<[i32; 2]>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let worldgen_probe_results = GpuBuffer::create_host_random(
            gpu,
            4096 * (size_of::<[u32; 2]>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let worldgen_probe_request_address = unsafe {
            gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(worldgen_probe_requests.handle),
            )
        };
        let worldgen_probe_result_address = unsafe {
            gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(worldgen_probe_results.handle),
            )
        };

        let sparse_template_descriptors = GpuBuffer::create(
            gpu,
            ((assets.sparse_descriptors.len() as u64)
                * (size_of::<SparseTemplateDescriptor>() as u64))
                .max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let sparse_bitmasks = GpuBuffer::create(
            gpu,
            ((assets.sparse_bitmasks.len() as u64) * (size_of::<u32>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let sparse_palettes = GpuBuffer::create(
            gpu,
            ((assets.sparse_palettes.len() as u64) * (size_of::<u32>() as u64)).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let sparse_color_indices = GpuBuffer::create(
            gpu,
            (assets.sparse_colors.len() as u64).max(16),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;

        let coarse_occupancy_pool = GpuBuffer::create(
            gpu,
            (config.coarse_resident_slots as u64)
                * (COARSE_OCCUPANCY_WORDS_PER_SLOT as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let coarse_material_pool = GpuBuffer::create(
            gpu,
            (config.coarse_resident_slots as u64)
                * (COARSE_CELL_COUNT as u64)
                * (size_of::<u16>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let coarse_chunk_headers = GpuBuffer::create(
            gpu,
            (config.coarse_resident_slots as u64) * (size_of::<CoarseChunkHeader>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let coarse_generation_jobs = GpuBuffer::create_host_random(
            gpu,
            (COARSE_BATCHES_IN_FLIGHT as u64)
                * (COARSE_CHUNKS_PER_BATCH as u64)
                * (size_of::<CoarseGenerationJob>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let coarse_stamp_jobs = GpuBuffer::create_host_sequential(
            gpu,
            (COARSE_BATCHES_IN_FLIGHT as u64)
                * (COARSE_CHUNKS_PER_BATCH as u64)
                * (size_of::<CoarseStampJob>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let coarse_stamp_cells = GpuBuffer::create_host_sequential(
            gpu,
            (COARSE_STAMP_BUFFER_WORDS as u64) * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let coarse_visible_chunks = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64)
                * (config.coarse_visible_capacity as u64)
                * (size_of::<VisibleCoarseChunk>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let coarse_work_queue = GpuBuffer::create(
            gpu,
            (config.frames_in_flight as u64)
                * (config.coarse_work_queue_slot_words as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;

        let baked_mobs = crate::mob_baker::BakedMobAtlas::build_from_assets(assets);
        let mob_buffers = create_mob_gpu_buffers(gpu, config, &baked_mobs)?;

        let mut voxel_gpu = Self {
            scratch,
            generation_jobs,
            full_stamp_jobs,
            full_stamp_edits,
            occupancy_pool,
            material_plane_pool,
            chunk_headers,
            special_voxel_records,
            block_registry,
            visible_chunks,
            mesh_templates,
            template_vertices,
            template_triangles,
            template_uvs,
            template_colors,
            heavy_templates,
            template_meshlets,
            heavy_queue_state,
            heavy_queue_items,
            heavy_queue_readback,
            work_queue,
            edit_jobs,
            voxel_edits,
            edit_results,
            mirror_export_ring,
            mirror_heightmap_ring,
            chunk_result_flags,
            biome_definitions,
            biome_noise_layers,
            biome_globals,
            hydrology_table_header,
            hydrology_table_slots,
            hydrology_tiles_pool,
            biome_custom_params,
            noise_graph_headers,
            noise_graph_ops,
            column_tiles_scratch,
            worldgen_probe_globals,
            worldgen_probe_requests,
            worldgen_probe_results,
            worldgen_probe_request_address,
            worldgen_probe_result_address,
            target_highlight_ubo,
            target_highlight_alignment: alignment,
            chunk_grid,
            sparse_template_descriptors,
            sparse_bitmasks,
            sparse_palettes,
            sparse_color_indices,
            coarse_generation_jobs,
            coarse_stamp_jobs,
            coarse_stamp_cells,
            coarse_occupancy_pool,
            coarse_material_pool,
            coarse_chunk_headers,
            coarse_visible_chunks,
            coarse_work_queue,
            light_globals_ubo,
            light_globals_alignment,
            light_pool,
            light_jobs,
            light_emitter_definitions,
            chunk_emitter_masks,
            dummy_buffer,
            rt_globals_ubo,
            rt_globals_alignment,
            hiz_globals_ubo,
            hiz_globals_alignment: alignment,
            hiz_rejected_dummy,
            mob_proxy_instances: mob_buffers.mob_proxy_instances,
            mob_proxy_instance_capacity: MAX_MOB_PROXY_INSTANCES,
            mob_atlas_table: mob_buffers.mob_atlas_table,
            mob_vertices: mob_buffers.mob_vertices,
            mob_triangles: mob_buffers.mob_triangles,
            mob_meshlets: mob_buffers.mob_meshlets,
            mob_part_frames: mob_buffers.mob_part_frames,
            mob_archetypes: mob_buffers.mob_archetypes,
            mob_texture_descs: mob_buffers.mob_texture_descs,
            mob_texture_pixels: mob_buffers.mob_texture_pixels,
            mob_poses: mob_buffers.mob_poses,
            mob_render_instances: mob_buffers.mob_render_instances,
            mob_shadow_discs: mob_buffers.mob_shadow_discs,
            mob_visible_meshlets: mob_buffers.mob_visible_meshlets,
            mob_indirect_draw: mob_buffers.mob_indirect_draw,
            mob_pose_capacity: MAX_MOB_POSE_BONES,
            mob_render_instance_capacity: MAX_MOB_PROXY_INSTANCES,
            subvoxel_gpu: crate::subvoxel_pool::SubvoxelGpu::create(gpu, config)?,
            fluid_gpu: if config.fluids_enabled {
                Some(crate::voxel_fluid_gpu::VoxelFluidGpu::create(
                    gpu,
                    config,
                    &assets.fluid_definitions,
                )?)
            } else {
                None
            },
            fluid_render_shader_module: vk::ShaderModule::null(),
            fluid_particles_shader_module: vk::ShaderModule::null(),
            fluid_build_wq_pipeline: vk::Pipeline::null(),
            fluid_finalize_wq_pipeline: vk::Pipeline::null(),
            fluid_meso_mesh_pipeline: vk::Pipeline::null(),
            fluid_macro_mesh_pipeline: vk::Pipeline::null(),
            fluid_coarse_build_wq_pipeline: vk::Pipeline::null(),
            fluid_coarse_finalize_wq_pipeline: vk::Pipeline::null(),
            fluid_coarse_mesh_pipeline: vk::Pipeline::null(),
            fluid_micro_step_pipeline: vk::Pipeline::null(),
            fluid_micro_mesh_pipeline: vk::Pipeline::null(),
            albedo_palette: GpuImage::default(),
            albedo_mip_levels: 1,
            pbr_dummy: GpuImage::default(),
            texture_sampler: vk::Sampler::null(),
            descriptor_pool: vk::DescriptorPool::null(),
            descriptor_set: vk::DescriptorSet::null(),
            shader_module: vk::ShaderModule::null(),
            worldgen_shader_modules: [vk::ShaderModule::null(); WorldgenEntryPoint::ALL.len()],
            edit_shader_module: vk::ShaderModule::null(),
            render_shader_module: vk::ShaderModule::null(),
            heavy_shader_module: vk::ShaderModule::null(),
            lod_shader_module: vk::ShaderModule::null(),
            light_shader_module: vk::ShaderModule::null(),
            mob_proxy_shader_module: vk::ShaderModule::null(),
            mob_proxy_pipeline_layout: vk::PipelineLayout::null(),
            mob_render_shader_module: vk::ShaderModule::null(),
            mob_pipeline_layout: vk::PipelineLayout::null(),
            subvoxel_shader_module: vk::ShaderModule::null(),
            subvoxel_cull_reset_pipeline: vk::Pipeline::null(),
            subvoxel_cull_pipeline: vk::Pipeline::null(),
            subvoxel_cull_finalize_pipeline: vk::Pipeline::null(),
            subvoxel_hash_clear_pipeline: vk::Pipeline::null(),
            subvoxel_hash_build_pipeline: vk::Pipeline::null(),
            subvoxel_opaque_outside_pipeline: vk::Pipeline::null(),
            subvoxel_opaque_inside_pipeline: vk::Pipeline::null(),
            subvoxel_translucent_pipeline: vk::Pipeline::null(),
            worldgen_columns_pipeline: vk::Pipeline::null(),
            generation_pipeline: vk::Pipeline::null(),
            decorate_underground_pipeline: vk::Pipeline::null(),
            generate_ores_pipeline: vk::Pipeline::null(),
            worldgen_probe_pipeline: vk::Pipeline::null(),
            packing_pipeline: vk::Pipeline::null(),
            stamp_pipeline: vk::Pipeline::null(),
            edit_pipeline: vk::Pipeline::null(),
            build_work_queue_pipeline: vk::Pipeline::null(),
            finalize_work_queue_pipeline: vk::Pipeline::null(),
            build_work_queue_p2_chunks_pipeline: vk::Pipeline::null(),
            build_work_queue_p2_bricks_pipeline: vk::Pipeline::null(),
            finalize_work_queue_p2_pipeline: vk::Pipeline::null(),
            build_heavy_queue_pipeline: vk::Pipeline::null(),
            finalize_heavy_queue_pipeline: vk::Pipeline::null(),
            build_heavy_queue_p2_chunks_pipeline: vk::Pipeline::null(),
            build_heavy_queue_p2_items_pipeline: vk::Pipeline::null(),
            finalize_heavy_queue_p2_pipeline: vk::Pipeline::null(),
            lod_generate_pipeline: vk::Pipeline::null(),
            coarse_stamp_pipeline: vk::Pipeline::null(),
            coarse_build_queue_pipeline: vk::Pipeline::null(),
            coarse_finalize_queue_pipeline: vk::Pipeline::null(),
            coarse_build_queue_p2_chunks_pipeline: vk::Pipeline::null(),
            coarse_build_queue_p2_regions_pipeline: vk::Pipeline::null(),
            coarse_finalize_queue_p2_pipeline: vk::Pipeline::null(),
            light_seed_pipeline: vk::Pipeline::null(),
            light_propagate_pipeline: vk::Pipeline::null(),
            mesh_pipeline: vk::Pipeline::null(),
            mesh_p2_pipeline: vk::Pipeline::null(),
            heavy_mesh_pipeline: vk::Pipeline::null(),
            heavy_mesh_p2_pipeline: vk::Pipeline::null(),
            coarse_mesh_pipeline: vk::Pipeline::null(),
            coarse_mesh_p2_pipeline: vk::Pipeline::null(),
            translucent_mesh_pipeline: vk::Pipeline::null(),
            translucent_heavy_mesh_pipeline: vk::Pipeline::null(),
            composite_pipelines: [vk::Pipeline::null(); 3],
            mob_proxy_pipeline: vk::Pipeline::null(),
            mob_cull_pipeline: vk::Pipeline::null(),
            mob_mesh_pipeline: vk::Pipeline::null(),
            compute_command_pool: command_pools.compute_command_pool,
            compute_command_buffers: command_pools.compute_command_buffers,
            coarse_command_pool: command_pools.coarse_command_pool,
            coarse_command_buffers: command_pools.coarse_command_buffers,
            worldgen_probe_command_pool: command_pools.worldgen_probe_command_pool,
            worldgen_probe_command_buffer: command_pools.worldgen_probe_command_buffer,
            worldgen_probe_fence: command_pools.worldgen_probe_fence,
            vegetation: create_vegetation_gpu(gpu, &assets.vegetation_rules)?,
            underground: UndergroundGpu::create(gpu, assets)?,
        };

        let linked_worldgen = crate::slang_linker::link_worldgen_shaders(shader_dir, assets)?;

        upload_initial_assets(
            gpu,
            config,
            assets,
            &linked_worldgen.biome_generator_ids,
            &mut voxel_gpu,
        )?;
        crate::voxel_gpu_uploads::upload_baked_mob_atlas(
            gpu,
            voxel_gpu.compute_command_buffers[0],
            &baked_mobs,
            &voxel_gpu,
        )?;
        init_pipelines_and_descriptors(
            gpu,
            config,
            swapchain_format,
            shader_dir,
            &linked_worldgen,
            &mut voxel_gpu,
            job_system,
        )?;
        #[cfg(debug_assertions)]
        {
            use crate::debug::journal::vram_capture::name_buffers;
            name_buffers!(
                voxel_gpu, slots = config.resident_slots;
                occupancy_pool,
                material_plane_pool,
                chunk_headers,
                special_voxel_records,
                chunk_emitter_masks,
                chunk_result_flags,
            );
            name_buffers!(
                voxel_gpu;
                scratch,
                generation_jobs,
                full_stamp_jobs,
                full_stamp_edits,
                block_registry,
                visible_chunks,
                mesh_templates,
                template_vertices,
                template_triangles,
                template_uvs,
                template_colors,
                heavy_templates,
                template_meshlets,
                heavy_queue_state,
                heavy_queue_items,
                heavy_queue_readback,
                work_queue,
                edit_jobs,
                voxel_edits,
                edit_results,
                mirror_export_ring,
                mirror_heightmap_ring,
                biome_definitions,
                biome_noise_layers,
                biome_globals,
                hydrology_table_header,
                hydrology_table_slots,
                hydrology_tiles_pool,
                biome_custom_params,
                noise_graph_headers,
                noise_graph_ops,
                column_tiles_scratch,
                worldgen_probe_globals,
                worldgen_probe_requests,
                worldgen_probe_results,
                target_highlight_ubo,
                chunk_grid,
                sparse_template_descriptors,
                sparse_bitmasks,
                sparse_palettes,
                sparse_color_indices,
                coarse_generation_jobs,
                coarse_stamp_jobs,
                coarse_stamp_cells,
                coarse_occupancy_pool,
                coarse_material_pool,
                coarse_chunk_headers,
                coarse_visible_chunks,
                coarse_work_queue,
                light_globals_ubo,
                light_pool,
                light_jobs,
                light_emitter_definitions,
                dummy_buffer,
                rt_globals_ubo,
                hiz_globals_ubo,
                hiz_rejected_dummy,
                mob_proxy_instances,
                mob_atlas_table,
                mob_vertices,
                mob_triangles,
                mob_meshlets,
                mob_part_frames,
                mob_archetypes,
                mob_texture_descs,
                mob_texture_pixels,
                mob_poses,
                mob_render_instances,
                mob_shadow_discs,
                mob_visible_meshlets,
                mob_indirect_draw,
            );
        }
        info!("Recursos GPU do voxel engine inicializados");
        Ok(voxel_gpu)
    }

    pub fn recreate_streaming_buffers(
        &mut self,
        gpu: &GpuContext,
        config: &Config,
        assets: &VoxelAssets,
    ) -> ash::prelude::VkResult<()> {
        let _zone = vox_tracy::zone_span("streaming_recreate_buffers");
        self.occupancy_pool.destroy(gpu);
        self.material_plane_pool.destroy(gpu);
        self.chunk_headers.destroy(gpu);
        self.special_voxel_records.destroy(gpu);
        self.visible_chunks.destroy(gpu);
        self.work_queue.destroy(gpu);
        self.chunk_result_flags.destroy(gpu);
        self.chunk_emitter_masks.destroy(gpu);
        self.mirror_export_ring.destroy(gpu);
        self.mirror_heightmap_ring.destroy(gpu);
        self.coarse_occupancy_pool.destroy(gpu);
        self.coarse_material_pool.destroy(gpu);
        self.coarse_chunk_headers.destroy(gpu);
        self.coarse_visible_chunks.destroy(gpu);
        self.coarse_work_queue.destroy(gpu);
        self.light_pool.destroy(gpu);
        self.hydrology_table_slots.destroy(gpu);
        self.hydrology_tiles_pool.destroy(gpu);
        if let Some(mut fluid_gpu) = self.fluid_gpu.take() {
            fluid_gpu.destroy(gpu);
        }

        self.occupancy_pool = GpuBuffer::create(
            gpu,
            (config.resident_slots as u64)
                * (OCCUPANCY_WORDS_PER_CHUNK as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_SRC
                | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        self.material_plane_pool = GpuBuffer::create(
            gpu,
            (config.resident_slots as u64)
                * (MATERIAL_WORDS_PER_CHUNK as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        self.chunk_headers = GpuBuffer::create(
            gpu,
            (config.resident_slots as u64) * (size_of::<ChunkHeader>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        self.special_voxel_records = GpuBuffer::create(
            gpu,
            (config.resident_slots as u64)
                * (SPECIAL_RECORDS_PER_CHUNK as u64)
                * (size_of::<SpecialVoxelRecord>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        self.visible_chunks = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64)
                * (config.visible_capacity as u64)
                * (size_of::<VisibleChunk>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        self.work_queue = GpuBuffer::create(
            gpu,
            (config.frames_in_flight as u64)
                * (config.work_queue_slot_words as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        self.mirror_export_ring = GpuBuffer::create_host_random(
            gpu,
            (config.mirror_ring_slots as u64)
                * (CHUNK_VOXEL_COUNT as u64)
                * (size_of::<u16>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        self.mirror_heightmap_ring = GpuBuffer::create_host_random(
            gpu,
            (config.mirror_ring_slots as u64)
                * (CHUNK_SIZE as u64)
                * (CHUNK_SIZE as u64)
                * (size_of::<u16>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        self.chunk_result_flags = GpuBuffer::create_host_random(
            gpu,
            (config.resident_slots as u64) * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        unsafe {
            let slice = std::slice::from_raw_parts_mut(
                self.chunk_grid.mapped_ptr as *mut u32,
                LIGHT_GRID_CELL_COUNT,
            );
            slice.fill(NEIGHBOR_SLOT_INVALID);
        }
        self.light_pool = if config.legacy_block_light {
            GpuBuffer::create(
                gpu,
                (config.light_resident_slots as u64)
                    * (CHUNK_VOXEL_COUNT as u64)
                    * (size_of::<u16>() as u64),
                vk::BufferUsageFlags::STORAGE_BUFFER,
            )?
        } else {
            GpuBuffer::default()
        };
        let chunk_emitter_masks_bytes = (config.resident_slots as u64)
            * (CHUNK_EMITTER_MASK_WORDS_PER_SLOT as u64)
            * (size_of::<u32>() as u64);
        self.chunk_emitter_masks = GpuBuffer::create(
            gpu,
            chunk_emitter_masks_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        fill_buffer_zero(
            gpu,
            self.compute_command_buffers[0],
            self.chunk_emitter_masks.handle,
            chunk_emitter_masks_bytes,
        )?;
        self.coarse_occupancy_pool = GpuBuffer::create(
            gpu,
            (config.coarse_resident_slots as u64)
                * (COARSE_OCCUPANCY_WORDS_PER_SLOT as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        self.coarse_material_pool = GpuBuffer::create(
            gpu,
            (config.coarse_resident_slots as u64)
                * (COARSE_CELL_COUNT as u64)
                * (size_of::<u16>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        self.coarse_chunk_headers = GpuBuffer::create(
            gpu,
            (config.coarse_resident_slots as u64) * (size_of::<CoarseChunkHeader>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        self.coarse_visible_chunks = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64)
                * (config.coarse_visible_capacity as u64)
                * (size_of::<VisibleCoarseChunk>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        self.coarse_work_queue = GpuBuffer::create(
            gpu,
            (config.frames_in_flight as u64)
                * (config.coarse_work_queue_slot_words as u64)
                * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::INDIRECT_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        self.hydrology_table_slots = GpuBuffer::create_host_sequential(
            gpu,
            vox_config::hydrology_entries_bytes(config.hydrology_window_side()),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        self.hydrology_tiles_pool = GpuBuffer::create_host_sequential(
            gpu,
            vox_config::hydrology_tiles_bytes(config.hydrology_window_side()),
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        unsafe {
            std::ptr::write_bytes(
                self.hydrology_table_slots.mapped_ptr,
                u8::MAX,
                self.hydrology_table_slots.size as usize,
            );
        }
        crate::voxel_gpu_uploads::upload_hydrology_header_and_biome_globals(
            gpu,
            self.compute_command_buffers[0],
            config,
            assets,
            self,
        )?;
        if config.fluids_enabled {
            self.fluid_gpu = Some(crate::voxel_fluid_gpu::VoxelFluidGpu::create(
                gpu,
                config,
                &assets.fluid_definitions,
            )?);
        }
        crate::voxel_gpu_pipelines::update_descriptor_set(gpu, config, self);
        #[cfg(debug_assertions)]
        {
            use crate::debug::journal::vram_capture::name_buffers;
            name_buffers!(
                self, slots = config.resident_slots;
                occupancy_pool,
                material_plane_pool,
                chunk_headers,
                special_voxel_records,
                chunk_emitter_masks,
                chunk_result_flags,
            );
            name_buffers!(
                self;
                visible_chunks,
                work_queue,
                mirror_export_ring,
                mirror_heightmap_ring,
                coarse_occupancy_pool,
                coarse_material_pool,
                coarse_chunk_headers,
                coarse_visible_chunks,
                coarse_work_queue,
                light_pool,
                hydrology_table_slots,
                hydrology_tiles_pool,
            );
        }
        Ok(())
    }

    pub fn probe_worldgen_columns(
        &self,
        gpu: &GpuContext,
        columns: &[[i32; 2]],
    ) -> Vec<(u32, u32)> {
        probe_worldgen_columns_raw(
            gpu,
            self.descriptor_set,
            self.worldgen_probe_pipeline,
            self.worldgen_probe_command_buffer,
            self.worldgen_probe_fence,
            self.worldgen_probe_globals.mapped_ptr,
            self.worldgen_probe_requests.mapped_ptr,
            self.worldgen_probe_results.mapped_ptr,
            self.worldgen_probe_request_address,
            self.worldgen_probe_result_address,
            columns,
        )
    }

    pub fn recreate_composite_pipeline(
        &mut self,
        gpu: &GpuContext,
        swapchain_format: vk::Format,
    ) -> ash::prelude::VkResult<()> {
        for variant in 0..3 {
            if self.composite_pipelines[variant] != vk::Pipeline::null() {
                unsafe { gpu.device.destroy_pipeline(self.composite_pipelines[variant], None) };
                self.composite_pipelines[variant] = vk::Pipeline::null();
            }
            self.composite_pipelines[variant] = create_composite_pipeline(
                gpu,
                self.render_shader_module,
                swapchain_format,
                variant as u32,
            )?;
        }
        Ok(())
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        if let Some(vegetation) = &mut self.vegetation {
            vegetation.wait_pipeline();
        }
        info!("Destruindo recursos GPU do voxel engine");
        unsafe {
            if self.descriptor_pool != vk::DescriptorPool::null() {
                gpu.device
                    .destroy_descriptor_pool(self.descriptor_pool, None);
                self.descriptor_pool = vk::DescriptorPool::null();
            }
            for pipeline in &mut self.composite_pipelines {
                if *pipeline != vk::Pipeline::null() {
                    gpu.device.destroy_pipeline(*pipeline, None);
                    *pipeline = vk::Pipeline::null();
                }
            }
            for pipeline in [
                &mut self.fluid_micro_mesh_pipeline,
                &mut self.fluid_micro_step_pipeline,
                &mut self.fluid_coarse_mesh_pipeline,
                &mut self.fluid_coarse_finalize_wq_pipeline,
                &mut self.fluid_coarse_build_wq_pipeline,
                &mut self.fluid_macro_mesh_pipeline,
                &mut self.fluid_meso_mesh_pipeline,
                &mut self.fluid_finalize_wq_pipeline,
                &mut self.fluid_build_wq_pipeline,
                &mut self.mob_mesh_pipeline,
                &mut self.subvoxel_cull_reset_pipeline,
                &mut self.subvoxel_cull_pipeline,
                &mut self.subvoxel_cull_finalize_pipeline,
                &mut self.subvoxel_hash_clear_pipeline,
                &mut self.subvoxel_hash_build_pipeline,
                &mut self.subvoxel_opaque_outside_pipeline,
                &mut self.subvoxel_opaque_inside_pipeline,
                &mut self.subvoxel_translucent_pipeline,
                &mut self.mob_cull_pipeline,
                &mut self.mob_proxy_pipeline,
                &mut self.coarse_mesh_p2_pipeline,
                &mut self.translucent_mesh_pipeline,
                &mut self.translucent_heavy_mesh_pipeline,
                &mut self.coarse_mesh_pipeline,
                &mut self.heavy_mesh_p2_pipeline,
                &mut self.heavy_mesh_pipeline,
                &mut self.mesh_p2_pipeline,
                &mut self.mesh_pipeline,
                &mut self.light_propagate_pipeline,
                &mut self.light_seed_pipeline,
                &mut self.coarse_finalize_queue_p2_pipeline,
                &mut self.coarse_build_queue_p2_regions_pipeline,
                &mut self.coarse_build_queue_p2_chunks_pipeline,
                &mut self.coarse_finalize_queue_pipeline,
                &mut self.coarse_build_queue_pipeline,
                &mut self.coarse_stamp_pipeline,
                &mut self.lod_generate_pipeline,
                &mut self.finalize_heavy_queue_p2_pipeline,
                &mut self.build_heavy_queue_p2_items_pipeline,
                &mut self.build_heavy_queue_p2_chunks_pipeline,
                &mut self.finalize_heavy_queue_pipeline,
                &mut self.build_heavy_queue_pipeline,
                &mut self.finalize_work_queue_p2_pipeline,
                &mut self.build_work_queue_p2_bricks_pipeline,
                &mut self.build_work_queue_p2_chunks_pipeline,
                &mut self.finalize_work_queue_pipeline,
                &mut self.build_work_queue_pipeline,
                &mut self.edit_pipeline,
                &mut self.stamp_pipeline,
                &mut self.packing_pipeline,
                &mut self.worldgen_probe_pipeline,
                &mut self.generation_pipeline,
                &mut self.decorate_underground_pipeline,
                &mut self.generate_ores_pipeline,
                &mut self.worldgen_columns_pipeline,
            ] {
                if *pipeline != vk::Pipeline::null() {
                    gpu.device.destroy_pipeline(*pipeline, None);
                    *pipeline = vk::Pipeline::null();
                }
            }
            for module in [
                &mut self.fluid_particles_shader_module,
                &mut self.fluid_render_shader_module,
                &mut self.mob_render_shader_module,
                &mut self.subvoxel_shader_module,
                &mut self.mob_proxy_shader_module,
                &mut self.light_shader_module,
                &mut self.lod_shader_module,
                &mut self.heavy_shader_module,
                &mut self.render_shader_module,
                &mut self.edit_shader_module,
                &mut self.shader_module,
            ]
            .into_iter()
            .chain(self.worldgen_shader_modules.iter_mut())
            {
                if *module != vk::ShaderModule::null() {
                    gpu.device.destroy_shader_module(*module, None);
                    *module = vk::ShaderModule::null();
                }
            }
            if self.mob_pipeline_layout != vk::PipelineLayout::null() {
                gpu.device
                    .destroy_pipeline_layout(self.mob_pipeline_layout, None);
                self.mob_pipeline_layout = vk::PipelineLayout::null();
            }
            if self.mob_proxy_pipeline_layout != vk::PipelineLayout::null() {
                gpu.device
                    .destroy_pipeline_layout(self.mob_proxy_pipeline_layout, None);
                self.mob_proxy_pipeline_layout = vk::PipelineLayout::null();
            }
            if self.worldgen_probe_fence != vk::Fence::null() {
                gpu.device.destroy_fence(self.worldgen_probe_fence, None);
                self.worldgen_probe_fence = vk::Fence::null();
            }
            if self.worldgen_probe_command_pool != vk::CommandPool::null() {
                gpu.device
                    .destroy_command_pool(self.worldgen_probe_command_pool, None);
                self.worldgen_probe_command_pool = vk::CommandPool::null();
                self.worldgen_probe_command_buffer = vk::CommandBuffer::null();
            }
            if self.coarse_command_pool != vk::CommandPool::null() {
                gpu.device
                    .destroy_command_pool(self.coarse_command_pool, None);
                self.coarse_command_pool = vk::CommandPool::null();
                self.coarse_command_buffers.clear();
            }
            if self.compute_command_pool != vk::CommandPool::null() {
                gpu.device
                    .destroy_command_pool(self.compute_command_pool, None);
                self.compute_command_pool = vk::CommandPool::null();
                self.compute_command_buffers.clear();
            }
            if self.texture_sampler != vk::Sampler::null() {
                gpu.device.destroy_sampler(self.texture_sampler, None);
                self.texture_sampler = vk::Sampler::null();
            }
        }

        if let Some(mut vegetation) = self.vegetation.take() {
            vegetation.destroy(gpu);
        }
        self.underground.destroy(gpu);
        self.pbr_dummy.destroy(gpu);
        self.albedo_palette.destroy(gpu);

        if let Some(mut fluid_gpu) = self.fluid_gpu.take() {
            fluid_gpu.destroy(gpu);
        }
        self.subvoxel_gpu.destroy(gpu);
        self.mob_indirect_draw.destroy(gpu);
        self.mob_visible_meshlets.destroy(gpu);
        self.mob_shadow_discs.destroy(gpu);
        self.mob_render_instances.destroy(gpu);
        self.mob_poses.destroy(gpu);
        self.mob_texture_pixels.destroy(gpu);
        self.mob_texture_descs.destroy(gpu);
        self.mob_archetypes.destroy(gpu);
        self.mob_part_frames.destroy(gpu);
        self.mob_meshlets.destroy(gpu);
        self.mob_triangles.destroy(gpu);
        self.mob_vertices.destroy(gpu);
        self.mob_atlas_table.destroy(gpu);
        self.mob_proxy_instances.destroy(gpu);
        self.hiz_rejected_dummy.destroy(gpu);
        self.hiz_globals_ubo.destroy(gpu);
        self.rt_globals_ubo.destroy(gpu);
        self.dummy_buffer.destroy(gpu);
        self.chunk_emitter_masks.destroy(gpu);
        self.light_emitter_definitions.destroy(gpu);
        self.light_jobs.destroy(gpu);
        self.light_pool.destroy(gpu);
        self.light_globals_ubo.destroy(gpu);
        self.coarse_work_queue.destroy(gpu);
        self.coarse_visible_chunks.destroy(gpu);
        self.coarse_chunk_headers.destroy(gpu);
        self.coarse_material_pool.destroy(gpu);
        self.coarse_occupancy_pool.destroy(gpu);
        self.coarse_stamp_cells.destroy(gpu);
        self.coarse_stamp_jobs.destroy(gpu);
        self.coarse_generation_jobs.destroy(gpu);
        self.sparse_color_indices.destroy(gpu);
        self.sparse_palettes.destroy(gpu);
        self.sparse_bitmasks.destroy(gpu);
        self.sparse_template_descriptors.destroy(gpu);
        self.chunk_grid.destroy(gpu);
        self.target_highlight_ubo.destroy(gpu);
        self.worldgen_probe_results.destroy(gpu);
        self.worldgen_probe_requests.destroy(gpu);
        self.worldgen_probe_globals.destroy(gpu);
        self.column_tiles_scratch.destroy(gpu);
        self.noise_graph_ops.destroy(gpu);
        self.noise_graph_headers.destroy(gpu);
        self.biome_custom_params.destroy(gpu);
        self.hydrology_tiles_pool.destroy(gpu);
        self.hydrology_table_slots.destroy(gpu);
        self.hydrology_table_header.destroy(gpu);
        self.biome_globals.destroy(gpu);
        self.biome_noise_layers.destroy(gpu);
        self.biome_definitions.destroy(gpu);
        self.chunk_result_flags.destroy(gpu);
        self.mirror_heightmap_ring.destroy(gpu);
        self.mirror_export_ring.destroy(gpu);
        self.edit_results.destroy(gpu);
        self.voxel_edits.destroy(gpu);
        self.edit_jobs.destroy(gpu);
        self.work_queue.destroy(gpu);
        self.heavy_queue_readback.destroy(gpu);
        self.heavy_queue_items.destroy(gpu);
        self.heavy_queue_state.destroy(gpu);
        self.template_meshlets.destroy(gpu);
        self.heavy_templates.destroy(gpu);
        self.template_colors.destroy(gpu);
        self.template_uvs.destroy(gpu);
        self.template_triangles.destroy(gpu);
        self.template_vertices.destroy(gpu);
        self.mesh_templates.destroy(gpu);
        self.visible_chunks.destroy(gpu);
        self.block_registry.destroy(gpu);
        self.special_voxel_records.destroy(gpu);
        self.chunk_headers.destroy(gpu);
        self.material_plane_pool.destroy(gpu);
        self.occupancy_pool.destroy(gpu);
        self.full_stamp_edits.destroy(gpu);
        self.full_stamp_jobs.destroy(gpu);
        self.generation_jobs.destroy(gpu);
        self.scratch.destroy(gpu);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn probe_worldgen_columns_raw(
    gpu: &GpuContext,
    descriptor_set: vk::DescriptorSet,
    probe_pipeline: vk::Pipeline,
    command_buffer: vk::CommandBuffer,
    fence: vk::Fence,
    globals_ptr: *mut u8,
    requests_ptr: *mut u8,
    results_ptr: *mut u8,
    request_address: u64,
    result_address: u64,
    columns: &[[i32; 2]],
) -> Vec<(u32, u32)> {
    let _zone = vox_tracy::zone_span("worldgen_gpu_probe");
    if columns.is_empty() {
        return Vec::new();
    }
    let mut output = Vec::with_capacity(columns.len());
    let dynamic_offsets = [0u32, 0u32];

    for chunk in columns.chunks(4096) {
        let count = chunk.len() as u32;
        unsafe {
            let req_slice =
                std::slice::from_raw_parts_mut(requests_ptr as *mut [i32; 2], chunk.len());
            req_slice.copy_from_slice(chunk);
            *(globals_ptr as *mut crate::voxel_types::WorldgenProbeGlobals) =
                crate::voxel_types::WorldgenProbeGlobals {
                    request_address,
                    result_address,
                    count,
                    padding: [0; 3],
                };

            let _ = gpu
                .device
                .reset_command_buffer(command_buffer, vk::CommandBufferResetFlags::empty());
            let begin_info = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            let _ = gpu.device.begin_command_buffer(command_buffer, &begin_info);
            gpu.device.cmd_bind_descriptor_sets(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                gpu.compute_pipeline_layout,
                0,
                &[descriptor_set],
                &dynamic_offsets,
            );
            gpu.device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                probe_pipeline,
            );
            gpu.device
                .cmd_dispatch(command_buffer, count.div_ceil(64), 1, 1);

            let memory_barrier = vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ);
            let memory_barriers = [memory_barrier];
            let dependency_info = vk::DependencyInfo::default().memory_barriers(&memory_barriers);
            gpu.device
                .cmd_pipeline_barrier2(command_buffer, &dependency_info);
            let _ = gpu.device.end_command_buffer(command_buffer);

            let command_buffers = [command_buffer];
            let submit_info = vk::SubmitInfo::default().command_buffers(&command_buffers);
            {
                let queue = gpu.queues.compute.queue.lock();
                let _ = gpu.device.queue_submit(*queue, &[submit_info], fence);
            }
            let _ = gpu.device.wait_for_fences(&[fence], true, u64::MAX);
            let _ = gpu.device.reset_fences(&[fence]);

            let res_slice = std::slice::from_raw_parts(results_ptr as *const [u32; 2], chunk.len());
            for &[height, biome_index] in res_slice {
                output.push((height, biome_index));
            }
        }
    }
    output
}

fn create_command_pools(
    gpu: &GpuContext,
    config: &Config,
) -> ash::prelude::VkResult<VoxelCommandPools> {
    let pool_info = vk::CommandPoolCreateInfo::default()
        .queue_family_index(gpu.queues.compute.family_index)
        .flags(
            vk::CommandPoolCreateFlags::TRANSIENT
                | vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER,
        );
    // SAFETY: `gpu.device` e valido e `pool_info` referencia uma queue family ativa.
    let compute_command_pool = unsafe { gpu.device.create_command_pool(&pool_info, None)? };
    let allocate_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(compute_command_pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(config.batches_in_flight);
    // SAFETY: `compute_command_pool` acabou de ser criado com sucesso neste mesmo device.
    let compute_command_buffers =
        unsafe { gpu.device.allocate_command_buffers(&allocate_info)? };

    // SAFETY: `gpu.device` e valido e `pool_info` referencia uma queue family ativa.
    let coarse_command_pool = unsafe { gpu.device.create_command_pool(&pool_info, None)? };
    let coarse_allocate_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(coarse_command_pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(COARSE_BATCHES_IN_FLIGHT as u32);
    // SAFETY: `coarse_command_pool` acabou de ser criado com sucesso neste mesmo device.
    let coarse_command_buffers =
        unsafe { gpu.device.allocate_command_buffers(&coarse_allocate_info)? };

    // SAFETY: `gpu.device` e valido e `pool_info` referencia uma queue family ativa.
    let worldgen_probe_command_pool =
        unsafe { gpu.device.create_command_pool(&pool_info, None)? };
    let probe_allocate_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(worldgen_probe_command_pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(1);
    // SAFETY: `worldgen_probe_command_pool` acabou de ser criado com sucesso neste mesmo device.
    let worldgen_probe_command_buffer =
        unsafe { gpu.device.allocate_command_buffers(&probe_allocate_info)?[0] };
    // SAFETY: `gpu.device` e valido e `FenceCreateInfo::default()` nao possui ponteiros pNext.
    let worldgen_probe_fence = unsafe {
        gpu.device
            .create_fence(&vk::FenceCreateInfo::default(), None)?
    };

    Ok(VoxelCommandPools {
        compute_command_pool,
        compute_command_buffers,
        coarse_command_pool,
        coarse_command_buffers,
        worldgen_probe_command_pool,
        worldgen_probe_command_buffer,
        worldgen_probe_fence,
    })
}

fn create_mob_gpu_buffers(
    gpu: &GpuContext,
    config: &Config,
    baked_mobs: &crate::mob_baker::BakedMobAtlas,
) -> ash::prelude::VkResult<MobGpuBuffers> {
    let bda_storage =
        vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    let mob_proxy_buffer_size =
        ((config.frames_in_flight as usize) * MAX_MOB_PROXY_INSTANCES * size_of::<MobProxyInstance>())
            as vk::DeviceSize;
    let mob_proxy_instances =
        GpuBuffer::create_host_sequential(gpu, mob_proxy_buffer_size, bda_storage)?;
    let mob_atlas_table = GpuBuffer::create_host_sequential(
        gpu,
        size_of::<MobGpuTable>() as vk::DeviceSize,
        bda_storage,
    )?;
    let mob_vertices = GpuBuffer::create(
        gpu,
        (baked_mobs.vertices.len().max(1) * size_of::<MobVertex>()) as vk::DeviceSize,
        bda_storage | vk::BufferUsageFlags::TRANSFER_DST,
    )?;
    let mob_triangles = GpuBuffer::create(
        gpu,
        (baked_mobs.triangles.len().max(1) * size_of::<u32>()) as vk::DeviceSize,
        bda_storage | vk::BufferUsageFlags::TRANSFER_DST,
    )?;
    let mob_meshlets = GpuBuffer::create(
        gpu,
        (baked_mobs.meshlets.len().max(1) * size_of::<MobMeshletHeader>()) as vk::DeviceSize,
        bda_storage | vk::BufferUsageFlags::TRANSFER_DST,
    )?;
    let mob_part_frames = GpuBuffer::create(
        gpu,
        (baked_mobs.part_frames.len().max(1) * size_of::<MobPartFrameDesc>()) as vk::DeviceSize,
        bda_storage | vk::BufferUsageFlags::TRANSFER_DST,
    )?;
    let mob_archetypes = GpuBuffer::create(
        gpu,
        (baked_mobs.archetypes.len().max(1) * size_of::<MobArchetypeGpu>()) as vk::DeviceSize,
        bda_storage | vk::BufferUsageFlags::TRANSFER_DST,
    )?;
    let mob_texture_descs = GpuBuffer::create(
        gpu,
        (baked_mobs.texture_descs.len().max(1) * size_of::<MobTextureDesc>()) as vk::DeviceSize,
        bda_storage | vk::BufferUsageFlags::TRANSFER_DST,
    )?;
    let mob_texture_pixels = GpuBuffer::create(
        gpu,
        (baked_mobs.texture_pixels.len().max(1) * size_of::<u32>()) as vk::DeviceSize,
        bda_storage | vk::BufferUsageFlags::TRANSFER_DST,
    )?;
    let mob_poses = GpuBuffer::create_host_sequential(
        gpu,
        ((config.frames_in_flight as usize) * MAX_MOB_POSE_BONES * size_of::<BoneTransform>())
            as vk::DeviceSize,
        bda_storage,
    )?;
    let mob_render_instances = GpuBuffer::create_host_sequential(
        gpu,
        ((config.frames_in_flight as usize)
            * MAX_MOB_PROXY_INSTANCES
            * size_of::<MobRenderInstance>()) as vk::DeviceSize,
        bda_storage,
    )?;
    let mob_shadow_discs = GpuBuffer::create_host_sequential(
        gpu,
        ((config.frames_in_flight as usize)
            * MAX_MOB_PROXY_INSTANCES
            * size_of::<MobShadowDisc>()) as vk::DeviceSize,
        bda_storage,
    )?;
    let mob_visible_meshlets = GpuBuffer::create(
        gpu,
        ((config.frames_in_flight as usize)
            * MAX_MOB_VISIBLE_MESHLETS
            * size_of::<MobVisibleMeshletItem>()) as vk::DeviceSize,
        bda_storage,
    )?;
    let mob_indirect_draw = GpuBuffer::create(
        gpu,
        (config.frames_in_flight as u64) * 16,
        bda_storage | vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
    )?;

    // SAFETY: Todos os buffers abaixo foram criados com `SHADER_DEVICE_ADDRESS` e permanecem vivos.
    let table = unsafe {
        MobGpuTable {
            vertices_address: gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(mob_vertices.handle),
            ),
            triangles_address: gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(mob_triangles.handle),
            ),
            meshlets_address: gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(mob_meshlets.handle),
            ),
            part_frames_address: gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(mob_part_frames.handle),
            ),
            archetypes_address: gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(mob_archetypes.handle),
            ),
            texture_descs_address: gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(mob_texture_descs.handle),
            ),
            texture_pixels_address: gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(mob_texture_pixels.handle),
            ),
            reserved: 0,
        }
    };
    mob_atlas_table.write_pod(0, &table);

    Ok(MobGpuBuffers {
        mob_proxy_instances,
        mob_atlas_table,
        mob_vertices,
        mob_triangles,
        mob_meshlets,
        mob_part_frames,
        mob_archetypes,
        mob_texture_descs,
        mob_texture_pixels,
        mob_poses,
        mob_render_instances,
        mob_shadow_discs,
        mob_visible_meshlets,
        mob_indirect_draw,
    })
}
