package engine

import "core:c"
import "core:log"
import "core:mem"
import vma "shared:vma"
import vk "vendor:vulkan"

VoxelGpu :: struct {
	scratch:                               GpuBuffer,
	generation_jobs:                       GpuBuffer,
	generation_jobs_mapped:                [^]ChunkGenerationJob,
	full_stamp_jobs:                       GpuBuffer,
	full_stamp_jobs_mapped:                [^]StampChunkJob,
	full_stamp_edits:                      GpuBuffer,
	full_stamp_edits_mapped:               [^]u32,
	occupancy_pool:                        GpuBuffer,
	material_plane_pool:                   GpuBuffer,
	chunk_headers:                         GpuBuffer,
	special_voxel_records:                 GpuBuffer,
	block_registry:                        GpuBuffer,
	visible_chunks:                        GpuBuffer,
	visible_chunks_mapped:                 [^]VisibleChunk,
	mesh_templates:                        GpuBuffer,
	template_vertices:                     GpuBuffer,
	template_triangles:                    GpuBuffer,
	template_uvs:                          GpuBuffer,
	template_colors:                       GpuBuffer,
	heavy_templates:                       GpuBuffer,
	template_meshlets:                     GpuBuffer,
	heavy_queue_state:                     GpuBuffer,
	heavy_queue_items:                     GpuBuffer,
	heavy_queue_readback:                  GpuBuffer,
	heavy_queue_readback_mapped:           [^]u32,
	heavy_queue_overflowed:                bool,
	heavy_queue_overflow_logged:           bool,
	work_queue:                            GpuBuffer,
	edit_jobs:                             GpuBuffer,
	edit_jobs_mapped:                      [^]EditChunkJob,
	voxel_edits:                           GpuBuffer,
	voxel_edits_mapped:                    [^]u32,
	edit_results:                          GpuBuffer,
	edit_results_mapped:                   [^]u32,
	mirror_export_ring:                    GpuBuffer,
	mirror_export_ring_mapped:             [^]u16,
	mirror_heightmap_ring:                 GpuBuffer,
	mirror_heightmap_ring_mapped:          [^]u16,
	chunk_result_flags:                    GpuBuffer,
	chunk_result_flags_mapped:             [^]u32,
	biome_definitions:                     GpuBuffer,
	biome_noise_layers:                    GpuBuffer,
	biome_globals:                         GpuBuffer,
	target_highlight_ubo:                  GpuBuffer,
	target_highlight_ubo_mapped:           [^]u8,
	target_highlight_alignment:            vk.DeviceSize,
	chunk_grid:                            GpuBuffer,
	chunk_grid_mapped:                     [^]u32,
	sparse_template_descriptors:           GpuBuffer,
	sparse_bitmasks:                       GpuBuffer,
	sparse_palettes:                       GpuBuffer,
	sparse_color_indices:                  GpuBuffer,
	coarse_generation_jobs:                GpuBuffer,
	coarse_generation_jobs_mapped:         [^]CoarseGenerationJob,
	coarse_stamp_jobs:                     GpuBuffer,
	coarse_stamp_jobs_mapped:              [^]CoarseStampJob,
	coarse_stamp_cells:                    GpuBuffer,
	coarse_stamp_cells_mapped:             [^]u32,
	coarse_occupancy_pool:                 GpuBuffer,
	coarse_material_pool:                  GpuBuffer,
	coarse_chunk_headers:                  GpuBuffer,
	coarse_visible_chunks:                 GpuBuffer,
	coarse_visible_chunks_mapped:          [^]VisibleCoarseChunk,
	coarse_work_queue:                     GpuBuffer,
	coarse_timeline_semaphore:             vk.Semaphore,
	coarse_command_buffers:                []vk.CommandBuffer,
	lod_shader_module:                     vk.ShaderModule,
	lod_generate_pipeline:                 vk.Pipeline,
	coarse_stamp_pipeline:                 vk.Pipeline,
	coarse_build_queue_pipeline:           vk.Pipeline,
	coarse_finalize_queue_pipeline:        vk.Pipeline,
	coarse_build_queue_p2_chunks_pipeline: vk.Pipeline,
	coarse_build_queue_p2_regions_pipeline: vk.Pipeline,
	coarse_finalize_queue_p2_pipeline:     vk.Pipeline,
	coarse_mesh_pipeline:                  vk.Pipeline,
	coarse_mesh_prepass_pipeline:          vk.Pipeline,
	coarse_mesh_prepass_p2_pipeline:       vk.Pipeline,
	light_globals_ubo:                     GpuBuffer,
	light_globals_ubo_mapped:              [^]u8,
	light_globals_alignment:               vk.DeviceSize,
	light_pool:                            GpuBuffer,
	light_jobs:                            GpuBuffer,
	light_jobs_mapped:                     [^]LightJob,
	light_emitter_definitions:             GpuBuffer,
	chunk_emitter_masks:                   GpuBuffer,
	dummy_buffer:                          GpuBuffer,
	albedo_palette_image:                  vk.Image,
	albedo_palette_allocation:             vma.Allocation,
	albedo_palette_view:                   vk.ImageView,
	albedo_mip_levels:                     u32,
	pbr_dummy_image:                       vk.Image,
	pbr_dummy_allocation:                  vma.Allocation,
	pbr_dummy_view:                        vk.ImageView,
	texture_sampler:                       vk.Sampler,
	descriptor_pool:                       vk.DescriptorPool,
	descriptor_set:                        vk.DescriptorSet,
	shader_module:                         vk.ShaderModule,
	edit_shader_module:                    vk.ShaderModule,
	render_shader_module:                  vk.ShaderModule,
	rt_shader_module:                      vk.ShaderModule,
	generation_pipeline:                   vk.Pipeline,
	packing_pipeline:                      vk.Pipeline,
	stamp_pipeline:                        vk.Pipeline,
	build_work_queue_pipeline:             vk.Pipeline,
	finalize_work_queue_pipeline:          vk.Pipeline,
	build_work_queue_p2_chunks_pipeline:   vk.Pipeline,
	build_work_queue_p2_bricks_pipeline:   vk.Pipeline,
	finalize_work_queue_p2_pipeline:       vk.Pipeline,
	edit_pipeline:                         vk.Pipeline,
	mesh_pipeline:                         vk.Pipeline,
	mesh_prepass_pipeline:                 vk.Pipeline,
	mesh_prepass_p2_pipeline:              vk.Pipeline,
	light_shader_module:                   vk.ShaderModule,
	heavy_shader_module:                   vk.ShaderModule,
	build_heavy_queue_pipeline:            vk.Pipeline,
	finalize_heavy_queue_pipeline:         vk.Pipeline,
	build_heavy_queue_p2_chunks_pipeline:  vk.Pipeline,
	build_heavy_queue_p2_items_pipeline:   vk.Pipeline,
	finalize_heavy_queue_p2_pipeline:      vk.Pipeline,
	heavy_mesh_pipeline:                   vk.Pipeline,
	heavy_mesh_prepass_pipeline:           vk.Pipeline,
	heavy_mesh_prepass_p2_pipeline:        vk.Pipeline,
	light_seed_pipeline:                   vk.Pipeline,
	light_propagate_pipeline:              vk.Pipeline,
	compute_command_pool:                  vk.CommandPool,
	compute_command_buffers:               []vk.CommandBuffer,
}

voxel_gpu: VoxelGpu

voxel_gpu_init :: proc() {
	log.info("Inicializando recursos GPU do voxel engine")

	voxel_gpu.compute_command_buffers = make([]vk.CommandBuffer, config.batches_in_flight)

	vk_check(
		vk.CreateCommandPool(
			app.vkDevice,
			&vk.CommandPoolCreateInfo {
				sType            = .COMMAND_POOL_CREATE_INFO,
				queueFamilyIndex = app.queues[.Compute].familyIndex,
				flags            = {.TRANSIENT, .RESET_COMMAND_BUFFER},
			},
			nil,
			&voxel_gpu.compute_command_pool,
		),
	)
	vk_check(
		vk.AllocateCommandBuffers(
			app.vkDevice,
			&vk.CommandBufferAllocateInfo {
				sType              = .COMMAND_BUFFER_ALLOCATE_INFO,
				commandPool        = voxel_gpu.compute_command_pool,
				level              = .PRIMARY,
				commandBufferCount = u32(len(voxel_gpu.compute_command_buffers)),
			},
			&voxel_gpu.compute_command_buffers[0],
		),
	)

	voxel_gpu.scratch = gpu_buffer_create(
		vk.DeviceSize(u64(config.scratch_chunks) * u64(CHUNK_VOXEL_COUNT) * size_of(u32)),
		{.STORAGE_BUFFER},
		"vram/scratch_dense",
	)
	mapped_jobs: rawptr
	voxel_gpu.generation_jobs, mapped_jobs = gpu_buffer_create_host(
		vk.DeviceSize(u64(config.scratch_chunks) * size_of(ChunkGenerationJob)),
		{.STORAGE_BUFFER},
		"vram/generation_jobs",
	)
	voxel_gpu.generation_jobs_mapped = cast([^]ChunkGenerationJob)mapped_jobs

	mapped_full_stamp_jobs: rawptr
	voxel_gpu.full_stamp_jobs, mapped_full_stamp_jobs = gpu_buffer_create_host(
		vk.DeviceSize(u64(config.scratch_chunks) * size_of(StampChunkJob)),
		{.STORAGE_BUFFER},
		"vram/full_stamp_jobs",
	)
	voxel_gpu.full_stamp_jobs_mapped = cast([^]StampChunkJob)mapped_full_stamp_jobs

	mapped_full_stamp_edits: rawptr
	voxel_gpu.full_stamp_edits, mapped_full_stamp_edits = gpu_buffer_create_host(
		vk.DeviceSize(u64(config.batches_in_flight) * u64(MAX_STAMP_EDITS_PER_BATCH) * size_of(u32)),
		{.STORAGE_BUFFER},
		"vram/full_stamp_edits",
	)
	voxel_gpu.full_stamp_edits_mapped = cast([^]u32)mapped_full_stamp_edits

	voxel_gpu.occupancy_pool = gpu_buffer_create(
		vk.DeviceSize(u64(config.resident_slots) * u64(OCCUPANCY_WORDS_PER_CHUNK) * size_of(u32)),
		{.STORAGE_BUFFER, .TRANSFER_SRC, .TRANSFER_DST},
		"vram/occupancy_pool",
	)
	voxel_gpu.material_plane_pool = gpu_buffer_create(
		vk.DeviceSize(u64(config.resident_slots) * u64(MATERIAL_WORDS_PER_CHUNK) * size_of(u32)),
		{.STORAGE_BUFFER, .TRANSFER_SRC},
		"vram/material_plane_pool",
	)
	voxel_gpu.chunk_headers = gpu_buffer_create(
		vk.DeviceSize(u64(config.resident_slots) * size_of(ChunkHeader)),
		{.STORAGE_BUFFER, .TRANSFER_SRC},
		"vram/chunk_headers",
	)
	voxel_gpu.special_voxel_records = gpu_buffer_create(
		vk.DeviceSize(
			u64(config.resident_slots) * u64(SPECIAL_RECORDS_PER_CHUNK) * size_of(SpecialVoxelRecord),
		),
		{.STORAGE_BUFFER},
		"vram/special_voxel_records",
	)
	voxel_gpu.block_registry = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_assets.registry)) * size_of(BlockDefinition), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/block_registry",
	)

	visible_mapped: rawptr
	voxel_gpu.visible_chunks, visible_mapped = gpu_buffer_create_host(
		vk.DeviceSize(
			u64(config.frames_in_flight) * u64(config.visible_capacity) * size_of(VisibleChunk),
		),
		{.STORAGE_BUFFER},
		"vram/visible_chunks",
	)
	voxel_gpu.visible_chunks_mapped = cast([^]VisibleChunk)visible_mapped
	voxel_gpu.mesh_templates = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_assets.templates)) * size_of(MeshTemplate), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/mesh_templates",
	)
	voxel_gpu.template_vertices = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_assets.vertices)) * 4 * size_of(f32), 16)),
		{.STORAGE_BUFFER, .TRANSFER_SRC, .TRANSFER_DST},
		"vram/template_vertices",
	)
	voxel_gpu.template_triangles = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_assets.triangles)) * size_of(u32), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/template_triangles",
	)

	voxel_gpu.template_uvs = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_assets.uvs)) * 2 * size_of(f32), 16)),
		{.STORAGE_BUFFER, .TRANSFER_SRC, .TRANSFER_DST},
		"vram/template_uvs",
	)
	voxel_gpu.template_colors = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_assets.colors)) * size_of(u32), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/template_colors",
	)
	voxel_gpu.heavy_templates = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_assets.heavy_templates)) * size_of(HeavyTemplate), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/heavy_templates",
	)
	voxel_gpu.template_meshlets = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_assets.meshlets)) * size_of(TemplateMeshlet), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/template_meshlets",
	)
	voxel_gpu.heavy_queue_state = gpu_buffer_create(
		vk.DeviceSize(u64(config.frames_in_flight) * u64(WORK_QUEUE_STATE_WORDS) * size_of(u32)),
		{.STORAGE_BUFFER, .INDIRECT_BUFFER, .TRANSFER_DST, .TRANSFER_SRC},
		"vram/heavy_queue_state",
	)
	voxel_gpu.heavy_queue_items = gpu_buffer_create(
		vk.DeviceSize(
			u64(config.frames_in_flight) * u64(HEAVY_QUEUE_CAPACITY) * size_of(HeavyWorkItem),
		),
		{.STORAGE_BUFFER},
		"vram/heavy_queue_items",
	)
	mapped_heavy_readback: rawptr
	voxel_gpu.heavy_queue_readback, mapped_heavy_readback = gpu_buffer_create_host(
		vk.DeviceSize(u64(config.frames_in_flight) * u64(WORK_QUEUE_STATE_WORDS) * size_of(u32)),
		{.TRANSFER_DST},
		"ram/heavy_queue_readback",
	)
	voxel_gpu.heavy_queue_readback_mapped = cast([^]u32)mapped_heavy_readback

	voxel_gpu.work_queue = gpu_buffer_create(
		vk.DeviceSize(
			u64(config.frames_in_flight) * u64(config.work_queue_slot_words) * size_of(u32),
		),
		{.STORAGE_BUFFER, .INDIRECT_BUFFER, .TRANSFER_DST, .TRANSFER_SRC},
		"vram/work_queue",
	)

	mapped_edit_jobs: rawptr
	voxel_gpu.edit_jobs, mapped_edit_jobs = gpu_buffer_create_host(
		vk.DeviceSize(config.frames_in_flight) *
		vk.DeviceSize(MAX_EDIT_JOBS_PER_FLUSH) *
		size_of(EditChunkJob),
		{.STORAGE_BUFFER},
		"vram/edit_jobs",
	)
	voxel_gpu.edit_jobs_mapped = cast([^]EditChunkJob)mapped_edit_jobs
	mapped_voxel_edits: rawptr
	voxel_gpu.voxel_edits, mapped_voxel_edits = gpu_buffer_create_host(
		vk.DeviceSize(config.frames_in_flight) * vk.DeviceSize(MAX_EDITS_PER_FLUSH) * size_of(u32),
		{.STORAGE_BUFFER},
		"vram/voxel_edits",
	)
	voxel_gpu.voxel_edits_mapped = cast([^]u32)mapped_voxel_edits
	mapped_edit_results: rawptr
	voxel_gpu.edit_results, mapped_edit_results = gpu_buffer_create_host_flags(
		vk.DeviceSize(config.frames_in_flight) * vk.DeviceSize(MAX_EDITS_PER_FLUSH) * size_of(u32),
		{.STORAGE_BUFFER},
		{.HOST_ACCESS_RANDOM, .MAPPED},
		"vram/edit_results",
	)
	voxel_gpu.edit_results_mapped = cast([^]u32)mapped_edit_results

	mapped_mirror_ring: rawptr
	voxel_gpu.mirror_export_ring, mapped_mirror_ring = gpu_buffer_create_host_flags(
		vk.DeviceSize(config.mirror_ring_slots * CHUNK_VOXEL_COUNT * size_of(u16)),
		{.STORAGE_BUFFER},
		{.HOST_ACCESS_RANDOM, .MAPPED},
		"vram/mirror_export_ring",
	)
	voxel_gpu.mirror_export_ring_mapped = cast([^]u16)mapped_mirror_ring

	mapped_heightmap_ring: rawptr
	voxel_gpu.mirror_heightmap_ring, mapped_heightmap_ring = gpu_buffer_create_host_flags(
		vk.DeviceSize(config.mirror_ring_slots * CHUNK_SIZE * CHUNK_SIZE * size_of(u16)),
		{.STORAGE_BUFFER},
		{.HOST_ACCESS_RANDOM, .MAPPED},
		"vram/mirror_heightmap_ring",
	)
	voxel_gpu.mirror_heightmap_ring_mapped = cast([^]u16)mapped_heightmap_ring

	mapped_result_flags: rawptr
	voxel_gpu.chunk_result_flags, mapped_result_flags = gpu_buffer_create_host_flags(
		vk.DeviceSize(u64(config.resident_slots) * size_of(u32)),
		{.STORAGE_BUFFER},
		{.HOST_ACCESS_RANDOM, .MAPPED},
		"vram/chunk_result_flags",
	)
	voxel_gpu.chunk_result_flags_mapped = cast([^]u32)mapped_result_flags

	mapped_chunk_grid: rawptr
	voxel_gpu.chunk_grid, mapped_chunk_grid = gpu_buffer_create_host_flags(
		vk.DeviceSize(u64(LIGHT_GRID_CELL_COUNT) * size_of(u32)),
		{.STORAGE_BUFFER},
		{.HOST_ACCESS_RANDOM, .MAPPED},
		"vram/chunk_grid",
	)

	voxel_gpu.chunk_grid_mapped = cast([^]u32)mapped_chunk_grid
	for i in 0 ..< LIGHT_GRID_CELL_COUNT {
		voxel_gpu.chunk_grid_mapped[i] = NEIGHBOR_SLOT_INVALID
	}

	if config.legacy_block_light {
		voxel_gpu.light_pool = gpu_buffer_create(
			vk.DeviceSize(u64(config.light_resident_slots) * u64(CHUNK_VOXEL_COUNT) * size_of(u16)),
			{.STORAGE_BUFFER},
			"vram/light_pool",
		)

		mapped_light_jobs: rawptr
		voxel_gpu.light_jobs, mapped_light_jobs = gpu_buffer_create_host_flags(
			vk.DeviceSize(config.frames_in_flight) *
			vk.DeviceSize(MAX_LIGHT_JOBS_PER_FLUSH) *
			size_of(LightJob),
			{.STORAGE_BUFFER},
			{.HOST_ACCESS_SEQUENTIAL_WRITE, .MAPPED},
			"vram/light_jobs",
		)
		voxel_gpu.light_jobs_mapped = cast([^]LightJob)mapped_light_jobs
	}

	emitter_definitions_bytes := vk.DeviceSize(max(u64(len(voxel_assets.emitter_definitions)) * size_of(LightEmitterDefinition), 16))
	voxel_gpu.light_emitter_definitions = gpu_buffer_create(
		emitter_definitions_bytes,
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/light_emitter_definitions",
	)
	if len(voxel_assets.emitter_definitions) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.emitter_definitions),
			vk.DeviceSize(len(voxel_assets.emitter_definitions) * size_of(LightEmitterDefinition)),
			voxel_gpu.light_emitter_definitions.handle,
		)
	}

	chunk_emitter_masks_bytes := vk.DeviceSize(u64(config.resident_slots) * u64(CHUNK_EMITTER_MASK_WORDS_PER_SLOT) * size_of(u32))
	voxel_gpu.chunk_emitter_masks = gpu_buffer_create(
		chunk_emitter_masks_bytes,
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/chunk_emitter_masks",
	)
	gpu_fill_buffer_zero(voxel_gpu.chunk_emitter_masks.handle, chunk_emitter_masks_bytes)

	alignment: vk.DeviceSize = 256
	properties: vk.PhysicalDeviceProperties
	vk.GetPhysicalDeviceProperties(app.vkPhysicalDevice, &properties)
	alignment = max(alignment, vk.DeviceSize(properties.limits.minUniformBufferOffsetAlignment))
	voxel_gpu.target_highlight_alignment = alignment

	mapped_target: rawptr
	voxel_gpu.target_highlight_ubo, mapped_target = gpu_buffer_create_host_flags(
		vk.DeviceSize(config.frames_in_flight) * alignment,
		{.UNIFORM_BUFFER},
		{.HOST_ACCESS_RANDOM, .MAPPED},
		"vram/target_highlight_ubo",
	)
	voxel_gpu.target_highlight_ubo_mapped = cast([^]u8)mapped_target

	mapped_light_globals: rawptr
	voxel_gpu.light_globals_alignment = alignment
	voxel_gpu.light_globals_ubo, mapped_light_globals = gpu_buffer_create_host_flags(
		vk.DeviceSize(config.frames_in_flight) * alignment,
		{.UNIFORM_BUFFER},
		{.HOST_ACCESS_SEQUENTIAL_WRITE, .MAPPED},
		"vram/light_globals_ubo",
	)
	voxel_gpu.light_globals_ubo_mapped = cast([^]u8)mapped_light_globals
	for i in 0 ..< config.frames_in_flight {
		globals: LightGlobals
		globals.grid_dim_chunks = {LIGHT_GRID_DIM_X, LIGHT_GRID_DIM_Y, LIGHT_GRID_DIM_Z, 0}
		slot := voxel_gpu.light_globals_ubo_mapped[int(i) *
		int(voxel_gpu.light_globals_alignment):]
		(cast(^LightGlobals)&slot[0])^ = globals
	}
	voxel_gpu.dummy_buffer = gpu_buffer_create(vk.DeviceSize(16), {.STORAGE_BUFFER}, "vram/dummy_buffer")

	voxel_gpu.biome_definitions = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_biomes.biomes)) * size_of(BiomeDefinition), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/biome_definitions",
	)
	voxel_gpu.biome_noise_layers = gpu_buffer_create(
		vk.DeviceSize(max(u64(len(voxel_biomes.layers)) * size_of(BiomeNoiseLayer), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/biome_noise_layers",
	)
	voxel_gpu.biome_globals = gpu_buffer_create(
		vk.DeviceSize(size_of(BiomeGlobals)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/biome_globals",
	)

	voxel_gpu_init_uploads()

	voxel_gpu.coarse_occupancy_pool = gpu_buffer_create(
		vk.DeviceSize(config.coarse_resident_slots) * COARSE_OCCUPANCY_WORDS_PER_SLOT * size_of(u32),
		{.STORAGE_BUFFER},
		"vram/coarse_occupancy_pool",
	)
	voxel_gpu.coarse_material_pool = gpu_buffer_create(
		vk.DeviceSize(config.coarse_resident_slots) * COARSE_CELL_COUNT * size_of(u16),
		{.STORAGE_BUFFER},
		"vram/coarse_material_pool",
	)
	voxel_gpu.coarse_chunk_headers = gpu_buffer_create(
		vk.DeviceSize(config.coarse_resident_slots) * size_of(CoarseChunkHeader),
		{.STORAGE_BUFFER},
		"vram/coarse_chunk_headers",
	)
	mapped_coarse_jobs: rawptr
	voxel_gpu.coarse_generation_jobs, mapped_coarse_jobs = gpu_buffer_create_host(
		vk.DeviceSize(COARSE_BATCHES_IN_FLIGHT) * vk.DeviceSize(COARSE_CHUNKS_PER_BATCH) * size_of(CoarseGenerationJob),
		{.STORAGE_BUFFER},
		"vram/coarse_generation_jobs",
	)
	voxel_gpu.coarse_generation_jobs_mapped = cast([^]CoarseGenerationJob)mapped_coarse_jobs

	mapped_coarse_stamp_jobs: rawptr
	voxel_gpu.coarse_stamp_jobs, mapped_coarse_stamp_jobs = gpu_buffer_create_host(
		vk.DeviceSize(COARSE_BATCHES_IN_FLIGHT) * vk.DeviceSize(COARSE_CHUNKS_PER_BATCH) * size_of(CoarseStampJob),
		{.STORAGE_BUFFER},
		"vram/coarse_stamp_jobs",
	)
	voxel_gpu.coarse_stamp_jobs_mapped = cast([^]CoarseStampJob)mapped_coarse_stamp_jobs

	mapped_coarse_stamp_cells: rawptr
	voxel_gpu.coarse_stamp_cells, mapped_coarse_stamp_cells = gpu_buffer_create_host(
		vk.DeviceSize(COARSE_BATCHES_IN_FLIGHT) * vk.DeviceSize(MAX_COARSE_STAMP_CELLS_PER_BATCH) * size_of(u32),
		{.STORAGE_BUFFER},
		"vram/coarse_stamp_cells",
	)
	voxel_gpu.coarse_stamp_cells_mapped = cast([^]u32)mapped_coarse_stamp_cells
	mapped_coarse_visible: rawptr
	voxel_gpu.coarse_visible_chunks, mapped_coarse_visible = gpu_buffer_create_host(
		vk.DeviceSize(config.frames_in_flight) * vk.DeviceSize(config.coarse_visible_capacity) * size_of(VisibleCoarseChunk),
		{.STORAGE_BUFFER},
		"vram/coarse_visible_chunks",
	)
	voxel_gpu.coarse_visible_chunks_mapped = cast([^]VisibleCoarseChunk)mapped_coarse_visible
	voxel_gpu.coarse_work_queue = gpu_buffer_create(
		vk.DeviceSize(config.frames_in_flight) * vk.DeviceSize(config.coarse_work_queue_slot_words) * size_of(u32),
		{.STORAGE_BUFFER, .INDIRECT_BUFFER, .TRANSFER_DST, .TRANSFER_SRC},
		"vram/coarse_work_queue",
	)

	timeline_create_info := vk.SemaphoreCreateInfo {
		sType = .SEMAPHORE_CREATE_INFO,
		pNext = &vk.SemaphoreTypeCreateInfo {
			sType         = .SEMAPHORE_TYPE_CREATE_INFO,
			semaphoreType = .TIMELINE,
			initialValue  = 0,
		},
	}
	vk_check(vk.CreateSemaphore(app.vkDevice, &timeline_create_info, nil, &voxel_gpu.coarse_timeline_semaphore))

	voxel_gpu.coarse_command_buffers = make([]vk.CommandBuffer, COARSE_BATCHES_IN_FLIGHT)
	vk_check(
		vk.AllocateCommandBuffers(
			app.vkDevice,
			&vk.CommandBufferAllocateInfo {
				sType              = .COMMAND_BUFFER_ALLOCATE_INFO,
				commandPool        = voxel_gpu.compute_command_pool,
				level              = .PRIMARY,
				commandBufferCount = u32(len(voxel_gpu.coarse_command_buffers)),
			},
			&voxel_gpu.coarse_command_buffers[0],
		),
	)

	voxel_gpu_init_pipelines_and_descriptors()

	voxel_rt_init()
	voxel_hiz_init()
	voxel_entity_light_init()

	telemetry_name_object(cast(u64)cast(uintptr)voxel_gpu.scratch.handle, .BUFFER, "scratch_dense")
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.occupancy_pool.handle,
		.BUFFER,
		"occupancy_pool",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.material_plane_pool.handle,
		.BUFFER,
		"material_plane_pool",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.chunk_headers.handle,
		.BUFFER,
		"chunk_headers",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.visible_chunks.handle,
		.BUFFER,
		"visible_chunks",
	)
	telemetry_name_object(cast(u64)cast(uintptr)voxel_gpu.work_queue.handle, .BUFFER, "work_queue")
	telemetry_name_object(cast(u64)cast(uintptr)voxel_gpu.edit_jobs.handle, .BUFFER, "edit_jobs")
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.voxel_edits.handle,
		.BUFFER,
		"voxel_edits",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.edit_results.handle,
		.BUFFER,
		"edit_results",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.mirror_export_ring.handle,
		.BUFFER,
		"mirror_export_ring",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.mirror_heightmap_ring.handle,
		.BUFFER,
		"mirror_heightmap_ring",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.chunk_result_flags.handle,
		.BUFFER,
		"chunk_result_flags",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.template_uvs.handle,
		.BUFFER,
		"template_uvs",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.target_highlight_ubo.handle,
		.BUFFER,
		"target_highlight_ubo",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.biome_definitions.handle,
		.BUFFER,
		"biome_definitions",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.biome_noise_layers.handle,
		.BUFFER,
		"biome_noise_layers",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.biome_globals.handle,
		.BUFFER,
		"biome_globals",
	)
	telemetry_name_object(cast(u64)cast(uintptr)voxel_gpu.chunk_grid.handle, .BUFFER, "chunk_grid")
	if config.legacy_block_light {
		telemetry_name_object(cast(u64)cast(uintptr)voxel_gpu.light_pool.handle, .BUFFER, "light_pool")
		telemetry_name_object(cast(u64)cast(uintptr)voxel_gpu.light_jobs.handle, .BUFFER, "light_jobs")
	}
	telemetry_name_object(cast(u64)cast(uintptr)voxel_gpu.light_emitter_definitions.handle, .BUFFER, "light_emitter_definitions")
	telemetry_name_object(cast(u64)cast(uintptr)voxel_gpu.chunk_emitter_masks.handle, .BUFFER, "chunk_emitter_masks")
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.light_globals_ubo.handle,
		.BUFFER,
		"light_globals_ubo",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.light_seed_pipeline,
		.PIPELINE,
		"pipeline_light_seed",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.light_propagate_pipeline,
		.PIPELINE,
		"pipeline_light_propagate",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.generation_pipeline,
		.PIPELINE,
		"pipeline_generate",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.packing_pipeline,
		.PIPELINE,
		"pipeline_pack",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.edit_pipeline,
		.PIPELINE,
		"pipeline_apply_voxel_edits",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.build_work_queue_pipeline,
		.PIPELINE,
		"pipeline_build_work_queue",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.finalize_work_queue_pipeline,
		.PIPELINE,
		"pipeline_finalize_work_queue",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.mesh_pipeline,
		.PIPELINE,
		"pipeline_mesh_draw",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.build_heavy_queue_pipeline,
		.PIPELINE,
		"pipeline_build_heavy_queue",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.finalize_heavy_queue_pipeline,
		.PIPELINE,
		"pipeline_finalize_heavy_queue",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.heavy_mesh_pipeline,
		.PIPELINE,
		"pipeline_heavy_mesh_draw",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.heavy_mesh_prepass_pipeline,
		.PIPELINE,
		"pipeline_heavy_mesh_prepass",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.full_stamp_jobs.handle,
		.BUFFER,
		"full_stamp_jobs",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.full_stamp_edits.handle,
		.BUFFER,
		"full_stamp_edits",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.coarse_stamp_jobs.handle,
		.BUFFER,
		"coarse_stamp_jobs",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.coarse_stamp_cells.handle,
		.BUFFER,
		"coarse_stamp_cells",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.stamp_pipeline,
		.PIPELINE,
		"pipeline_stamp_chunk_voxels",
	)
	telemetry_name_object(
		cast(u64)cast(uintptr)voxel_gpu.coarse_stamp_pipeline,
		.PIPELINE,
		"pipeline_lod_stamp_cells",
	)

	debug_texture_parity()
	assets_release_upload_staging()
	log.info("Recursos GPU do voxel engine inicializados")
}

voxel_gpu_destroy :: proc() {
	log.info("Destruindo recursos GPU do voxel engine")
	voxel_entity_light_destroy()
	voxel_hiz_destroy()
	voxel_rt_destroy()
	vk.DestroyDescriptorPool(app.vkDevice, voxel_gpu.descriptor_pool, nil)
	vk.DestroySemaphore(app.vkDevice, voxel_gpu.coarse_timeline_semaphore, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.coarse_mesh_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.coarse_mesh_prepass_p2_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.coarse_mesh_prepass_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.coarse_finalize_queue_p2_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.coarse_build_queue_p2_regions_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.coarse_build_queue_p2_chunks_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.coarse_finalize_queue_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.coarse_build_queue_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.coarse_stamp_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.lod_generate_pipeline, nil)
	vk.DestroyShaderModule(app.vkDevice, voxel_gpu.lod_shader_module, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.mesh_prepass_p2_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.mesh_prepass_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.mesh_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.heavy_mesh_prepass_p2_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.heavy_mesh_prepass_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.heavy_mesh_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.finalize_heavy_queue_p2_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.build_heavy_queue_p2_items_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.build_heavy_queue_p2_chunks_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.build_heavy_queue_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.finalize_heavy_queue_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.light_propagate_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.light_seed_pipeline, nil)
	vk.DestroyShaderModule(app.vkDevice, voxel_gpu.light_shader_module, nil)
	vk.DestroyShaderModule(app.vkDevice, voxel_gpu.heavy_shader_module, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.edit_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.finalize_work_queue_p2_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.build_work_queue_p2_bricks_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.build_work_queue_p2_chunks_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.finalize_work_queue_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.build_work_queue_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.stamp_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.packing_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_gpu.generation_pipeline, nil)
	vk.DestroyShaderModule(app.vkDevice, voxel_gpu.rt_shader_module, nil)
	vk.DestroyShaderModule(app.vkDevice, voxel_gpu.render_shader_module, nil)
	vk.DestroyShaderModule(app.vkDevice, voxel_gpu.edit_shader_module, nil)
	vk.DestroyShaderModule(app.vkDevice, voxel_gpu.shader_module, nil)
	vk.FreeCommandBuffers(
		app.vkDevice,
		voxel_gpu.compute_command_pool,
		u32(len(voxel_gpu.compute_command_buffers)),
		&voxel_gpu.compute_command_buffers[0],
	)
	vk.DestroyCommandPool(app.vkDevice, voxel_gpu.compute_command_pool, nil)

	vk.DestroySampler(app.vkDevice, voxel_gpu.texture_sampler, nil)

	gpu_buffer_destroy(&voxel_gpu.biome_globals)
	gpu_buffer_destroy(&voxel_gpu.biome_noise_layers)
	gpu_buffer_destroy(&voxel_gpu.biome_definitions)
	vk.DestroyImageView(app.vkDevice, voxel_gpu.pbr_dummy_view, nil)
	tracing_vram_free(rawptr(voxel_gpu.pbr_dummy_allocation))
	vma.DestroyImage(app.vmaAllocator, voxel_gpu.pbr_dummy_image, voxel_gpu.pbr_dummy_allocation)
	vk.DestroyImageView(app.vkDevice, voxel_gpu.albedo_palette_view, nil)
	tracing_vram_free(rawptr(voxel_gpu.albedo_palette_allocation))
	vma.DestroyImage(
		app.vmaAllocator,
		voxel_gpu.albedo_palette_image,
		voxel_gpu.albedo_palette_allocation,
	)

	gpu_buffer_destroy(&voxel_gpu.chunk_emitter_masks)
	gpu_buffer_destroy(&voxel_gpu.light_emitter_definitions)
	gpu_buffer_destroy(&voxel_gpu.light_jobs)
	gpu_buffer_destroy(&voxel_gpu.light_pool)
	gpu_buffer_destroy(&voxel_gpu.coarse_work_queue)
	gpu_buffer_destroy(&voxel_gpu.coarse_visible_chunks)
	gpu_buffer_destroy(&voxel_gpu.coarse_chunk_headers)
	gpu_buffer_destroy(&voxel_gpu.coarse_material_pool)
	gpu_buffer_destroy(&voxel_gpu.coarse_occupancy_pool)
	gpu_buffer_destroy(&voxel_gpu.coarse_stamp_cells)
	gpu_buffer_destroy(&voxel_gpu.coarse_stamp_jobs)
	gpu_buffer_destroy(&voxel_gpu.coarse_generation_jobs)
	gpu_buffer_destroy(&voxel_gpu.sparse_color_indices)
	gpu_buffer_destroy(&voxel_gpu.sparse_palettes)
	gpu_buffer_destroy(&voxel_gpu.sparse_bitmasks)
	gpu_buffer_destroy(&voxel_gpu.sparse_template_descriptors)
	gpu_buffer_destroy(&voxel_gpu.light_globals_ubo)
	gpu_buffer_destroy(&voxel_gpu.chunk_grid)
	gpu_buffer_destroy(&voxel_gpu.target_highlight_ubo)
	gpu_buffer_destroy(&voxel_gpu.dummy_buffer)
	gpu_buffer_destroy(&voxel_gpu.chunk_result_flags)
	gpu_buffer_destroy(&voxel_gpu.mirror_heightmap_ring)
	gpu_buffer_destroy(&voxel_gpu.mirror_export_ring)
	gpu_buffer_destroy(&voxel_gpu.edit_results)
	gpu_buffer_destroy(&voxel_gpu.voxel_edits)
	gpu_buffer_destroy(&voxel_gpu.edit_jobs)
	gpu_buffer_destroy(&voxel_gpu.work_queue)
	gpu_buffer_destroy(&voxel_gpu.heavy_queue_readback)
	gpu_buffer_destroy(&voxel_gpu.heavy_queue_items)
	gpu_buffer_destroy(&voxel_gpu.heavy_queue_state)
	gpu_buffer_destroy(&voxel_gpu.template_meshlets)
	gpu_buffer_destroy(&voxel_gpu.heavy_templates)
	gpu_buffer_destroy(&voxel_gpu.template_colors)
	gpu_buffer_destroy(&voxel_gpu.template_uvs)
	gpu_buffer_destroy(&voxel_gpu.template_triangles)
	gpu_buffer_destroy(&voxel_gpu.template_vertices)
	gpu_buffer_destroy(&voxel_gpu.mesh_templates)
	gpu_buffer_destroy(&voxel_gpu.visible_chunks)
	gpu_buffer_destroy(&voxel_gpu.block_registry)
	gpu_buffer_destroy(&voxel_gpu.special_voxel_records)
	gpu_buffer_destroy(&voxel_gpu.chunk_headers)
	gpu_buffer_destroy(&voxel_gpu.material_plane_pool)
	gpu_buffer_destroy(&voxel_gpu.occupancy_pool)
	gpu_buffer_destroy(&voxel_gpu.full_stamp_edits)
	gpu_buffer_destroy(&voxel_gpu.full_stamp_jobs)
	gpu_buffer_destroy(&voxel_gpu.generation_jobs)
	gpu_buffer_destroy(&voxel_gpu.scratch)
	voxel_gpu = {}
}

@(private)
gpu_buffer_create_host :: proc(
	size: vk.DeviceSize,
	usage: vk.BufferUsageFlags,
	name: cstring = "vram/buffer_host",
) -> (
	buffer: GpuBuffer,
	mapped: rawptr,
) {
	return gpu_buffer_create_host_flags(size, usage, {.HOST_ACCESS_SEQUENTIAL_WRITE, .MAPPED}, name)
}

@(private)
gpu_buffer_create_host_flags :: proc(
	size: vk.DeviceSize,
	usage: vk.BufferUsageFlags,
	flags: vma.AllocationCreateFlags,
	name: cstring = "vram/buffer_host",
) -> (
	buffer: GpuBuffer,
	mapped: rawptr,
) {
	buffer.size = size
	resolved_usage := usage
	if app.device_buffer_device_address_supported && (.STORAGE_BUFFER in resolved_usage) {
		resolved_usage += {.SHADER_DEVICE_ADDRESS}
	}
	families := [2]u32{app.queues[.Graphics].familyIndex, app.queues[.Compute].familyIndex}
	buffer_info := vk.BufferCreateInfo {
		sType       = .BUFFER_CREATE_INFO,
		size        = size,
		usage       = resolved_usage,
		sharingMode = .EXCLUSIVE,
	}
	if families[0] != families[1] {
		buffer_info.sharingMode = .CONCURRENT
		buffer_info.queueFamilyIndexCount = 2
		buffer_info.pQueueFamilyIndices = &families[0]
	}
	allocation_info := vma.AllocationCreateInfo {
		usage = .AUTO,
		flags = flags,
	}
	info: vma.AllocationInfo
	vk_check(
		vma.CreateBuffer(
			app.vmaAllocator,
			buffer_info,
			allocation_info,
			&buffer.handle,
			&buffer.allocation,
			&info,
		),
	)
	tracing_vram_alloc(rawptr(buffer.allocation), c.size_t(info.size))
	mapped = info.pMappedData
	return
}

@(private)
gpu_fill_buffer_zero :: proc(buffer: vk.Buffer, size: vk.DeviceSize) {
	command_buffer := voxel_gpu.compute_command_buffers[0]
	vk_check(vk.ResetCommandBuffer(command_buffer, {}))
	vk_check(
		vk.BeginCommandBuffer(
			command_buffer,
			&vk.CommandBufferBeginInfo {
				sType = .COMMAND_BUFFER_BEGIN_INFO,
				flags = {.ONE_TIME_SUBMIT},
			},
		),
	)
	vk.CmdFillBuffer(command_buffer, buffer, 0, size, 0)
	vk_check(vk.EndCommandBuffer(command_buffer))
	submit_info := vk.SubmitInfo2 {
		sType                  = .SUBMIT_INFO_2,
		commandBufferInfoCount = 1,
		pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
			sType         = .COMMAND_BUFFER_SUBMIT_INFO,
			commandBuffer = command_buffer,
		},
	}
	vk_check(gpu_queue_submit2(.Compute, &submit_info))
	gpu_queue_wait_idle(.Compute)
}

@(private)
upload_to_device_buffer :: proc(data: rawptr, size: vk.DeviceSize, dst: vk.Buffer) {
	staging, staging_mapped := gpu_buffer_create_host(size, {.TRANSFER_SRC})
	mem.copy(staging_mapped, data, int(size))
	defer gpu_buffer_destroy(&staging)

	cmd := voxel_gpu.compute_command_buffers[0]
	vk_check(vk.ResetCommandBuffer(cmd, {}))
	begin_info := vk.CommandBufferBeginInfo {
		sType = .COMMAND_BUFFER_BEGIN_INFO,
		flags = {.ONE_TIME_SUBMIT},
	}
	vk_check(vk.BeginCommandBuffer(cmd, &begin_info))
	vk.CmdCopyBuffer(cmd, staging.handle, dst, 1, &vk.BufferCopy{size = size})
	vk_check(vk.EndCommandBuffer(cmd))

	cmd_info := vk.CommandBufferSubmitInfo {
		sType         = .COMMAND_BUFFER_SUBMIT_INFO,
		commandBuffer = cmd,
	}
	submit_info := vk.SubmitInfo2 {
		sType                  = .SUBMIT_INFO_2,
		commandBufferInfoCount = 1,
		pCommandBufferInfos    = &cmd_info,
	}
	vk_check(gpu_queue_submit2(.Compute, &submit_info))
	gpu_device_wait_idle()
}
