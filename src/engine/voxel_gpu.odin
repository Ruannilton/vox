package engine


import "core:c"
import "core:log"
import "core:mem"
import tracy "../../vendor/tracy"
import vma "shared:vma"
import vk "vendor:vulkan"

BLOCK_REGISTRY_CAPACITY :: 256
MESH_TEMPLATE_CAPACITY :: 256

BUILTIN_CUBE_VERTICES :: [24][3]f32 {
	{0, 0, 0},
	{0, 0, 1},
	{0, 1, 1},
	{0, 1, 0},
	{1, 0, 0},
	{1, 0, 1},
	{1, 1, 1},
	{1, 1, 0},
	{0, 1, 1},
	{1, 1, 1},
	{1, 1, 0},
	{0, 1, 0},
	{0, 0, 0},
	{1, 0, 0},
	{1, 0, 1},
	{0, 0, 1},
	{0, 0, 1},
	{1, 0, 1},
	{1, 1, 1},
	{0, 1, 1},
	{0, 0, 0},
	{0, 1, 0},
	{1, 0, 0},
	{1, 1, 0},
}
BUILTIN_CUBE_TRIANGLES :: [12][4]u32 {
	{0, 1, 2, 1},
	{0, 2, 3, 1},
	{4, 6, 5, 0},
	{4, 7, 6, 0},
	{8, 9, 10, 2},
	{8, 10, 11, 2},
	{12, 13, 14, 3},
	{12, 14, 15, 3},
	{16, 17, 18, 4},
	{16, 18, 19, 4},
	{20, 21, 23, 5},
	{20, 23, 22, 5},
}
BUILTIN_PLANT_VERTICES :: [8][3]f32 {
	{0, 0, 0},
	{1, 0, 1},
	{1, 1, 1},
	{0, 1, 0},
	{1, 0, 0},
	{0, 0, 1},
	{0, 1, 1},
	{1, 1, 0},
}

BUILTIN_PLANT_TRIANGLES :: [4][4]u32 {
	{0, 1, 2, CULL_FACE_NEVER},
	{0, 2, 3, CULL_FACE_NEVER},
	{4, 5, 6, CULL_FACE_NEVER},
	{4, 6, 7, CULL_FACE_NEVER},
}

VoxelGpu :: struct {
	scratch:                       GpuBuffer,
	generation_jobs:               GpuBuffer,
	generation_jobs_mapped:        [^]ChunkGenerationJob,
	occupancy_pool:                GpuBuffer,
	material_plane_pool:           GpuBuffer,
	chunk_headers:                 GpuBuffer,
	special_voxel_records:         GpuBuffer,
	block_registry:                GpuBuffer,
	visible_chunks:                GpuBuffer,
	visible_chunks_mapped:         [^]VisibleChunk,
	mesh_templates:                GpuBuffer,
	template_vertices:             GpuBuffer,
	template_triangles:            GpuBuffer,
	template_uvs:                  GpuBuffer,
	template_colors:               GpuBuffer,
	heavy_templates:               GpuBuffer,
	template_meshlets:             GpuBuffer,
	heavy_queue_state:             GpuBuffer,
	heavy_queue_items:             GpuBuffer,
	heavy_queue_readback:          GpuBuffer,
	heavy_queue_readback_mapped:   [^]u32,
	heavy_queue_overflowed:        bool,
	heavy_queue_overflow_logged:   bool,
	work_queue:                    GpuBuffer,
	edit_jobs:                     GpuBuffer,
	edit_jobs_mapped:              [^]EditChunkJob,
	voxel_edits:                   GpuBuffer,
	voxel_edits_mapped:            [^]u32,
	edit_results:                  GpuBuffer,
	edit_results_mapped:           [^]u32,
	mirror_export_ring:            GpuBuffer,
	mirror_export_ring_mapped:     [^]u16,
	mirror_heightmap_ring:         GpuBuffer,
	mirror_heightmap_ring_mapped:  [^]u16,
	chunk_result_flags:            GpuBuffer,
	chunk_result_flags_mapped:     [^]u32,
	biome_definitions:             GpuBuffer,
	biome_noise_layers:            GpuBuffer,
	biome_globals:                 GpuBuffer,
	target_highlight_ubo:          GpuBuffer,
	target_highlight_ubo_mapped:   [^]u8,
	target_highlight_alignment:    vk.DeviceSize,
	chunk_grid:                    GpuBuffer,
	chunk_grid_mapped:             [^]u32,
	sparse_template_descriptors:   GpuBuffer,
	sparse_bitmasks:               GpuBuffer,
	sparse_palettes:               GpuBuffer,
	sparse_color_indices:          GpuBuffer,
	coarse_generation_jobs:        GpuBuffer,
	coarse_generation_jobs_mapped: [^]CoarseGenerationJob,
	coarse_occupancy_pool:         GpuBuffer,
	coarse_material_pool:          GpuBuffer,
	coarse_chunk_headers:          GpuBuffer,
	coarse_visible_chunks:         GpuBuffer,
	coarse_visible_chunks_mapped:  [^]VisibleCoarseChunk,
	coarse_work_queue:             GpuBuffer,
	coarse_timeline_semaphore:     vk.Semaphore,
	coarse_command_buffers:        []vk.CommandBuffer,
	lod_shader_module:                     vk.ShaderModule,
	lod_generate_pipeline:                 vk.Pipeline,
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
	descriptor_set_rt:                     vk.DescriptorSet,
	shader_module:                         vk.ShaderModule,
	edit_shader_module:                    vk.ShaderModule,
	render_shader_module:                  vk.ShaderModule,
	rt_shader_module:                      vk.ShaderModule,
	generation_pipeline:                   vk.Pipeline,
	packing_pipeline:                      vk.Pipeline,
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
	compute_command_pool:          vk.CommandPool,
	compute_command_buffers:       []vk.CommandBuffer,
}

voxel_gpu: VoxelGpu

voxel_gpu_init :: proc() {
	log.info("Inicializando recursos GPU do voxel engine")

	voxel_gpu.compute_command_buffers = make([]vk.CommandBuffer, config.batches_in_flight)

	vk_check(
		vk.CreateCommandPool(
			app.vkDevice,
			&vk.CommandPoolCreateInfo {
				sType = .COMMAND_POOL_CREATE_INFO,
				queueFamilyIndex = app.queues[.Compute].familyIndex,
				flags = {.TRANSIENT, .RESET_COMMAND_BUFFER},
			},
			nil,
			&voxel_gpu.compute_command_pool,
		),
	)
	vk_check(
		vk.AllocateCommandBuffers(
			app.vkDevice,
			&vk.CommandBufferAllocateInfo {
				sType = .COMMAND_BUFFER_ALLOCATE_INFO,
				commandPool = voxel_gpu.compute_command_pool,
				level = .PRIMARY,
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
		vk.DeviceSize(BLOCK_REGISTRY_CAPACITY * size_of(BlockDefinition)),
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
		vk.DeviceSize(MESH_TEMPLATE_CAPACITY * size_of(MeshTemplate)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/mesh_templates",
	)
	voxel_gpu.template_vertices = gpu_buffer_create(
		vk.DeviceSize(VERTEX_POOL_CAPACITY * 4 * size_of(f32)),
		{.STORAGE_BUFFER, .TRANSFER_SRC, .TRANSFER_DST},
		"vram/template_vertices",
	)
	voxel_gpu.template_triangles = gpu_buffer_create(
		vk.DeviceSize(TRIANGLE_POOL_CAPACITY * size_of(u32)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/template_triangles",
	)

	voxel_gpu.template_uvs = gpu_buffer_create(
		vk.DeviceSize(UV_POOL_CAPACITY * 2 * size_of(f32)),
		{.STORAGE_BUFFER, .TRANSFER_SRC, .TRANSFER_DST},
		"vram/template_uvs",
	)
	voxel_gpu.template_colors = gpu_buffer_create(
		vk.DeviceSize(VERTEX_POOL_CAPACITY * size_of(u32)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/template_colors",
	)
	voxel_gpu.heavy_templates = gpu_buffer_create(
		vk.DeviceSize(HEAVY_TEMPLATE_POOL_CAPACITY * size_of(HeavyTemplate)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/heavy_templates",
	)
	voxel_gpu.template_meshlets = gpu_buffer_create(
		vk.DeviceSize(TEMPLATE_MESHLET_POOL_CAPACITY * size_of(TemplateMeshlet)),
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

	emitter_definitions_bytes := vk.DeviceSize(LIGHT_EMITTER_CAPACITY * size_of(LightEmitterDefinition))
	voxel_gpu.light_emitter_definitions = gpu_buffer_create(
		emitter_definitions_bytes,
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/light_emitter_definitions",
	)
	if voxel_assets.loaded {
		upload_to_device_buffer(&voxel_assets.emitter_definitions, emitter_definitions_bytes, voxel_gpu.light_emitter_definitions.handle)
	} else {
		empty_emitters: [LIGHT_EMITTER_CAPACITY]LightEmitterDefinition
		upload_to_device_buffer(&empty_emitters, emitter_definitions_bytes, voxel_gpu.light_emitter_definitions.handle)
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
		vk.DeviceSize(MAX_BIOMES * size_of(BiomeDefinition)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/biome_definitions",
	)
	voxel_gpu.biome_noise_layers = gpu_buffer_create(
		vk.DeviceSize(MAX_BIOME_LAYERS_TOTAL * size_of(BiomeNoiseLayer)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/biome_noise_layers",
	)
	voxel_gpu.biome_globals = gpu_buffer_create(
		vk.DeviceSize(size_of(BiomeGlobals)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/biome_globals",
	)

	if voxel_assets.loaded {
		upload_asset_templates()
		upload_asset_registry()
		upload_asset_textures()
	} else {
		upload_builtin_templates()
		upload_block_registry()
		upload_palette_textures()
	}

	upload_sparse_template_pools()

	upload_biome_tables()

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

	voxel_gpu.shader_module = load_shader_module("./voxel.spv")
	voxel_gpu.edit_shader_module = load_shader_module("./edit.spv")
	voxel_gpu.render_shader_module = load_shader_module("./render.spv")
	voxel_gpu.rt_shader_module = load_shader_module("./rt.spv")
	voxel_gpu.light_shader_module = load_shader_module("./light.spv")
	voxel_gpu.heavy_shader_module = load_shader_module("./heavy.spv")
	voxel_gpu.lod_shader_module = load_shader_module("./lod.spv")

	generation_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.shader_module,
		pName  = "generate_voxels",
	}
	packing_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.shader_module,
		pName  = "pack_chunk",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = generation_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.generation_pipeline,
		),
	)
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = packing_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.packing_pipeline,
		),
	)

	build_queue_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.render_shader_module,
		pName  = "build_work_queue",
	}
	finalize_queue_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.render_shader_module,
		pName  = "finalize_work_queue",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = build_queue_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.build_work_queue_pipeline,
		),
	)
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = finalize_queue_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.finalize_work_queue_pipeline,
		),
	)
	voxel_gpu.build_work_queue_p2_chunks_pipeline = create_compute_pipeline(voxel_gpu.render_shader_module, "build_work_queue_p2_chunks")
	voxel_gpu.build_work_queue_p2_bricks_pipeline = create_compute_pipeline(voxel_gpu.render_shader_module, "build_work_queue_p2_bricks")
	voxel_gpu.finalize_work_queue_p2_pipeline = create_compute_pipeline(voxel_gpu.render_shader_module, "finalize_work_queue_p2")

	edit_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.edit_shader_module,
		pName  = "main",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = edit_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.edit_pipeline,
		),
	)

	build_heavy_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.heavy_shader_module,
		pName  = "build_heavy_queue",
	}
	finalize_heavy_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.heavy_shader_module,
		pName  = "finalize_heavy_queue",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = build_heavy_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.build_heavy_queue_pipeline,
		),
	)
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = finalize_heavy_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.finalize_heavy_queue_pipeline,
		),
	)
	voxel_gpu.build_heavy_queue_p2_chunks_pipeline = create_compute_pipeline(voxel_gpu.heavy_shader_module, "build_heavy_queue_p2_chunks")
	voxel_gpu.build_heavy_queue_p2_items_pipeline = create_compute_pipeline(voxel_gpu.heavy_shader_module, "build_heavy_queue_p2_items")
	voxel_gpu.finalize_heavy_queue_p2_pipeline = create_compute_pipeline(voxel_gpu.heavy_shader_module, "finalize_heavy_queue_p2")

	voxel_render_pipeline_create()

	lod_generate_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.lod_shader_module,
		pName  = "lod_generate",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = lod_generate_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.lod_generate_pipeline,
		),
	)
	coarse_build_queue_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.lod_shader_module,
		pName  = "build_coarse_work_queue",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = coarse_build_queue_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.coarse_build_queue_pipeline,
		),
	)
	coarse_finalize_queue_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.lod_shader_module,
		pName  = "finalize_coarse_work_queue",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = coarse_finalize_queue_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.coarse_finalize_queue_pipeline,
		),
	)
	voxel_gpu.coarse_build_queue_p2_chunks_pipeline = create_compute_pipeline(voxel_gpu.lod_shader_module, "build_coarse_work_queue_p2_chunks")
	voxel_gpu.coarse_build_queue_p2_regions_pipeline = create_compute_pipeline(voxel_gpu.lod_shader_module, "build_coarse_work_queue_p2_regions")
	voxel_gpu.coarse_finalize_queue_p2_pipeline = create_compute_pipeline(voxel_gpu.lod_shader_module, "finalize_coarse_work_queue_p2")

	light_seed_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.light_shader_module,
		pName  = "light_seed",
	}
	light_propagate_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.light_shader_module,
		pName  = "light_propagate",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = light_seed_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.light_seed_pipeline,
		),
	)
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = light_propagate_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.light_propagate_pipeline,
		),
	)

	pool_sizes := [4]vk.DescriptorPoolSize {
		{type = .STORAGE_BUFFER, descriptorCount = DESCRIPTOR_SET_BINDING_COUNT + 4},
		{type = .COMBINED_IMAGE_SAMPLER, descriptorCount = 2},
		{type = .UNIFORM_BUFFER_DYNAMIC, descriptorCount = 3},
		{type = .STORAGE_IMAGE, descriptorCount = RT_DESCRIPTOR_BINDING_RT_GLOBALS},
	}
	vk_check(
		vk.CreateDescriptorPool(
			app.vkDevice,
			&vk.DescriptorPoolCreateInfo {
				sType = .DESCRIPTOR_POOL_CREATE_INFO,
				poolSizeCount = len(pool_sizes),
				pPoolSizes = &pool_sizes[0],
				maxSets = 2,
			},
			nil,
			&voxel_gpu.descriptor_pool,
		),
	)
	set_layouts := [2]vk.DescriptorSetLayout{app.descriptorSetLayout, app.rtDescriptorSetLayout}
	descriptor_sets: [2]vk.DescriptorSet
	vk_check(
		vk.AllocateDescriptorSets(
			app.vkDevice,
			&vk.DescriptorSetAllocateInfo {
				sType = .DESCRIPTOR_SET_ALLOCATE_INFO,
				descriptorPool = voxel_gpu.descriptor_pool,
				descriptorSetCount = 2,
				pSetLayouts = &set_layouts[0],
			},
			&descriptor_sets[0],
		),
	)
	voxel_gpu.descriptor_set = descriptor_sets[0]
	voxel_gpu.descriptor_set_rt = descriptor_sets[1]

	binding_buffers := [DESCRIPTOR_SET_BINDING_COUNT]vk.Buffer {
		0  = voxel_gpu.scratch.handle,
		1  = voxel_gpu.generation_jobs.handle,
		2  = voxel_gpu.occupancy_pool.handle,
		3  = voxel_gpu.material_plane_pool.handle,
		4  = voxel_gpu.chunk_headers.handle,
		5  = voxel_gpu.special_voxel_records.handle,
		6  = voxel_gpu.visible_chunks.handle,
		7  = voxel_gpu.block_registry.handle,
		10 = voxel_gpu.mesh_templates.handle,
		11 = voxel_gpu.template_vertices.handle,
		12 = voxel_gpu.template_triangles.handle,
		13 = voxel_gpu.edit_jobs.handle,
		14 = voxel_gpu.voxel_edits.handle,
		15 = voxel_gpu.edit_results.handle,
		16 = voxel_gpu.mirror_export_ring.handle,
		17 = voxel_gpu.work_queue.handle,
		18 = voxel_gpu.chunk_result_flags.handle,
		19 = voxel_gpu.template_uvs.handle,
		20 = voxel_gpu.mirror_heightmap_ring.handle,
		21 = voxel_gpu.target_highlight_ubo.handle,
		22 = voxel_gpu.biome_definitions.handle,
		23 = voxel_gpu.biome_noise_layers.handle,
		24 = voxel_gpu.biome_globals.handle,
		26 = voxel_gpu.chunk_grid.handle,
		27 = voxel_gpu.light_pool.handle if config.legacy_block_light else voxel_gpu.dummy_buffer.handle,
		28 = voxel_gpu.light_jobs.handle if config.legacy_block_light else voxel_gpu.dummy_buffer.handle,
		29 = voxel_gpu.heavy_templates.handle,
		30 = voxel_gpu.template_meshlets.handle,
		31 = voxel_gpu.heavy_queue_state.handle,
		32 = voxel_gpu.heavy_queue_items.handle,
		33 = voxel_gpu.template_colors.handle,
		34 = voxel_gpu.coarse_generation_jobs.handle,
		35 = voxel_gpu.coarse_occupancy_pool.handle,
		36 = voxel_gpu.coarse_material_pool.handle,
		37 = voxel_gpu.coarse_chunk_headers.handle,
		38 = voxel_gpu.coarse_visible_chunks.handle,
		39 = voxel_gpu.coarse_work_queue.handle,
		40 = voxel_gpu.light_emitter_definitions.handle,
		41 = voxel_gpu.chunk_emitter_masks.handle,
	}
	buffer_infos: [DESCRIPTOR_SET_BINDING_COUNT]vk.DescriptorBufferInfo
	writes: [DESCRIPTOR_SET_BINDING_COUNT]vk.WriteDescriptorSet
	write_count := 0
	for buffer, i in binding_buffers {
		if i == 8 || i == 9 do continue
		if i == 21 || i == 25 do continue
		buffer_infos[i] = {
			buffer = buffer,
			offset = 0,
			range  = vk.DeviceSize(vk.WHOLE_SIZE),
		}
		writes[write_count] = {
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_gpu.descriptor_set,
			dstBinding      = u32(i),
			dstArrayElement = 0,
			descriptorType  = .STORAGE_BUFFER,
			descriptorCount = 1,
			pBufferInfo     = &buffer_infos[i],
		}
		write_count += 1
	}

	image_infos := [2]vk.DescriptorImageInfo {
		{
			sampler = voxel_gpu.texture_sampler,
			imageView = voxel_gpu.albedo_palette_view,
			imageLayout = .SHADER_READ_ONLY_OPTIMAL,
		},
		{
			sampler = voxel_gpu.texture_sampler,
			imageView = voxel_gpu.pbr_dummy_view,
			imageLayout = .SHADER_READ_ONLY_OPTIMAL,
		},
	}
	buffer_infos[21] = {
		buffer = voxel_gpu.target_highlight_ubo.handle,
		offset = 0,
		range  = voxel_gpu.target_highlight_alignment,
	}
	writes[write_count] = {
		sType           = .WRITE_DESCRIPTOR_SET,
		dstSet          = voxel_gpu.descriptor_set,
		dstBinding      = 21,
		dstArrayElement = 0,
		descriptorType  = .UNIFORM_BUFFER_DYNAMIC,
		descriptorCount = 1,
		pBufferInfo     = &buffer_infos[21],
	}
	write_count += 1

	buffer_infos[25] = {
		buffer = voxel_gpu.light_globals_ubo.handle,
		offset = 0,
		range  = voxel_gpu.light_globals_alignment,
	}
	writes[write_count] = {
		sType           = .WRITE_DESCRIPTOR_SET,
		dstSet          = voxel_gpu.descriptor_set,
		dstBinding      = 25,
		dstArrayElement = 0,
		descriptorType  = .UNIFORM_BUFFER_DYNAMIC,
		descriptorCount = 1,
		pBufferInfo     = &buffer_infos[25],
	}
	write_count += 1
	for binding in 8 ..= 9 {
		writes[write_count] = {
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_gpu.descriptor_set,
			dstBinding      = u32(binding),
			dstArrayElement = 0,
			descriptorType  = .COMBINED_IMAGE_SAMPLER,
			descriptorCount = 1,
			pImageInfo      = &image_infos[binding - 8],
		}
		write_count += 1
	}
	vk.UpdateDescriptorSets(app.vkDevice, u32(write_count), raw_data(&writes), 0, nil)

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
	gpu_buffer_destroy(&voxel_gpu.generation_jobs)
	gpu_buffer_destroy(&voxel_gpu.scratch)
	voxel_gpu = {}
}


@(private)
debug_readback_validate :: proc(ve: ^VoxelEngine) {
	coord: ChunkCoordinate
	record: ChunkRecord
	page: ^MirrorChunkPage
	found := false

	for c, r in ve.active_chunks {
		p, ok := ve.mirror.pages[c]
		if r.state != .GENERATING &&
		   ok &&
		   p.state == .MATERIALIZED &&
		   c.y * CHUNK_SIZE <= 1 &&
		   (c.y + 1) * CHUNK_SIZE > 0 {
			coord, record, page, found = c, r, p, true
			break
		}
	}
	if !found {
		for c, r in ve.active_chunks {
			p, ok := ve.mirror.pages[c]
			if r.state != .GENERATING && ok && p.state == .MATERIALIZED {
				coord, record, page, found = c, r, p, true
				break
			}
		}
	}
	if !found {
		for c, r in ve.active_chunks {
			if r.state != .GENERATING {
				coord, record, found = c, r, true
				break
			}
		}
	}
	if !found {
		log.warn("DEBUG READBACK: nenhum chunk concluído para inspecionar")
		return
	}
	slot := record.storage_slot_index

	{

		vertex_count := 32
		uv_count := 0
		if voxel_assets.loaded {
			vertex_count = len(voxel_assets.vertices)
			uv_count = len(voxel_assets.uvs)
		}
		vtx_size := vk.DeviceSize(vertex_count * 4 * size_of(f32))
		uv_size := vk.DeviceSize(uv_count * 2 * size_of(f32))
		rb_size := vtx_size + uv_size
		vtx_rb, vtx_mapped := gpu_buffer_create_host(rb_size, {.TRANSFER_DST})
		vk_check(vk.DeviceWaitIdle(app.vkDevice))
		cmd := voxel_gpu.compute_command_buffers[0]
		vk_check(vk.ResetCommandBuffer(cmd, {}))
		vk_check(
			vk.BeginCommandBuffer(
				cmd,
				&vk.CommandBufferBeginInfo {
					sType = .COMMAND_BUFFER_BEGIN_INFO,
					flags = {.ONE_TIME_SUBMIT},
				},
			),
		)
		vk.CmdCopyBuffer(
			cmd,
			voxel_gpu.template_vertices.handle,
			vtx_rb.handle,
			1,
			&vk.BufferCopy{size = vtx_size},
		)

		if uv_size > 0 {
			uv_copy := vk.BufferCopy {
				dstOffset = vtx_size,
				size      = uv_size,
			}
			vk.CmdCopyBuffer(cmd, voxel_gpu.template_uvs.handle, vtx_rb.handle, 1, &uv_copy)
		}
		vk_check(vk.EndCommandBuffer(cmd))
		vk_check(
			vk.QueueSubmit2(
				app.queues[.Compute].queue,
				1,
				&vk.SubmitInfo2 {
					sType = .SUBMIT_INFO_2,
					commandBufferInfoCount = 1,
					pCommandBufferInfos = &vk.CommandBufferSubmitInfo {
						sType = .COMMAND_BUFFER_SUBMIT_INFO,
						commandBuffer = cmd,
					},
				},
				{},
			),
		)
		vk_check(vk.DeviceWaitIdle(app.vkDevice))

		gpu_vertices := cast([^][4]f32)vtx_mapped
		vtx_errors := 0
		if voxel_assets.loaded {
			for v, i in voxel_assets.vertices {
				if gpu_vertices[i] != v {vtx_errors += 1}
			}
		} else {
			for v, i in BUILTIN_CUBE_VERTICES {
				if gpu_vertices[i].xyz != v {vtx_errors += 1}
			}
			for v, i in BUILTIN_PLANT_VERTICES {
				if gpu_vertices[24 + i].xyz != v {vtx_errors += 1}
			}
		}
		if vtx_errors == 0 {
			if voxel_assets.loaded {
				log.infof(
					"DEBUG READBACK OK: template_vertices ({} vértices, stride 16) == assets JSON",
					vertex_count,
				)
			} else {
				log.info(
					"DEBUG READBACK OK: template_vertices (32 vértices, stride 16) == built-ins (cubo 24 + planta 8)",
				)
			}
		} else {
			log.errorf(
				"DEBUG READBACK FALHOU: template_vertices — {} vértices divergentes",
				vtx_errors,
			)
		}

		if uv_size > 0 {
			gpu_uvs := cast([^][2]f32)mem.ptr_offset(cast(^u8)vtx_mapped, int(vtx_size))
			uv_errors := 0
			for uv, i in voxel_assets.uvs {
				if gpu_uvs[i] != uv {uv_errors += 1}
			}
			if uv_errors == 0 {
				log.infof(
					"DEBUG READBACK OK: template_uvs ({} UVs, stride 8) == assets JSON",
					uv_count,
				)
			} else {
				log.errorf("DEBUG READBACK FALHOU: template_uvs — {} UVs divergentes", uv_errors)
			}
		}
		gpu_buffer_destroy(&vtx_rb)
	}

	header_size := vk.DeviceSize(size_of(ChunkHeader))
	occupancy_size := vk.DeviceSize(OCCUPANCY_WORDS_PER_CHUNK * size_of(u32))
	planes_size := vk.DeviceSize(MATERIAL_WORDS_PER_CHUNK * size_of(u32))
	total := header_size + occupancy_size + planes_size

	readback, readback_mapped := gpu_buffer_create_host(total, {.TRANSFER_DST})
	defer gpu_buffer_destroy(&readback)

	vk_check(vk.DeviceWaitIdle(app.vkDevice))
	cmd := voxel_gpu.compute_command_buffers[0]
	vk_check(vk.ResetCommandBuffer(cmd, {}))
	vk_check(
		vk.BeginCommandBuffer(
			cmd,
			&vk.CommandBufferBeginInfo {
				sType = .COMMAND_BUFFER_BEGIN_INFO,
				flags = {.ONE_TIME_SUBMIT},
			},
		),
	)
	copies := [3]vk.BufferCopy {
		{
			srcOffset = vk.DeviceSize(slot) * header_size,
			dstOffset = 0,
			size      = header_size,
		},
		{
			srcOffset = vk.DeviceSize(slot) * occupancy_size,
			dstOffset = header_size,
			size      = occupancy_size,
		},
		{
			srcOffset = vk.DeviceSize(slot) * planes_size,
			dstOffset = header_size + occupancy_size,
			size      = planes_size,
		},
	}
	src_buffers := [3]vk.Buffer {
		voxel_gpu.chunk_headers.handle,
		voxel_gpu.occupancy_pool.handle,
		voxel_gpu.material_plane_pool.handle,
	}
	for i in 0 ..< 3 {
		vk.CmdCopyBuffer(cmd, src_buffers[i], readback.handle, 1, &copies[i])
	}
	vk_check(vk.EndCommandBuffer(cmd))
	cmd_info := vk.CommandBufferSubmitInfo {
		sType         = .COMMAND_BUFFER_SUBMIT_INFO,
		commandBuffer = cmd,
	}
	vk_check(
		vk.QueueSubmit2(
			app.queues[.Compute].queue,
			1,
			&vk.SubmitInfo2 {
				sType = .SUBMIT_INFO_2,
				commandBufferInfoCount = 1,
				pCommandBufferInfos = &cmd_info,
			},
			{},
		),
	)
	vk_check(vk.DeviceWaitIdle(app.vkDevice))

	header := cast(^ChunkHeader)readback_mapped
	occupancy := cast([^]u32)mem.ptr_offset(cast(^u8)readback_mapped, int(header_size))
	planes := cast([^]u32)mem.ptr_offset(
		cast(^u8)readback_mapped,
		int(header_size + occupancy_size),
	)

	errors := 0
	solid := 0
	dense_checked := false
	if page != nil && page.state == .MATERIALIZED {
		dense_checked = true
		for y in 0 ..< CHUNK_SIZE {
			for z in 0 ..< CHUNK_SIZE {
				for x in 0 ..< CHUNK_SIZE {
					brick_idx := x / 4 + 8 * (z / 4 + 8 * (y / 2))
					bit_idx := x % 4 + 4 * (z % 4 + 4 * (y % 2))
					palette_index: u32 = 0
					for plane in 0 ..< header.plane_count {
						word := planes[int(plane) * BRICKS_PER_CHUNK + brick_idx]
						palette_index |= ((word >> uint(bit_idx)) & 1) << plane
					}
					clamped := min(palette_index, max(header.palette_size, 1) - 1)
					decoded := header.palette[clamped]
					if decoded != 0 do solid += 1

					mi := u32(y) | (u32(z) << 5) | (u32(x) << 10)
					if u32(page.ids[mi]) != decoded {
						errors += 1
					} else if mirror_bit_test(page.solid[:], mi) != block_is_solid(decoded) {
						errors += 1
					}
					solid_word := occupancy[SOLID_WORD_BASE + brick_idx]
					if ((solid_word >> uint(bit_idx)) & 1 != 0) != block_is_solid(decoded) {
						errors += 1
					}
				}
			}
		}
	} else {
		log.info(
			"DEBUG READBACK: chunk sem página MATERIALIZED no mirror — checagem denso pulada (invariantes estruturais mantidas)",
		)
	}

	if header.palette[0] != 0 {
		errors += 1
		log.errorf("DEBUG READBACK: palette[0] = {} (invariante AR violada)", header.palette[0])
	}
	if dense_checked {
		if errors == 0 {
			log.infof(
				"DEBUG READBACK OK: chunk {} slot {} — packed == mirror denso ({} voxels, {} sólidos, paleta {}, planos {}, flags {})",
				coord,
				slot,
				CHUNK_VOXEL_COUNT,
				solid,
				header.palette_size,
				header.plane_count,
				header.flags,
			)
		} else {
			log.errorf(
				"DEBUG READBACK FALHOU: chunk {} slot {} — {} divergências packed×denso",
				coord,
				slot,
				errors,
			)
		}
	} else if errors == 0 {
		log.infof(
			"DEBUG READBACK OK: chunk {} slot {} — invariantes estruturais (paleta {}, planos {}, flags {})",
			coord,
			slot,
			header.palette_size,
			header.plane_count,
			header.flags,
		)
	} else {
		log.errorf(
			"DEBUG READBACK FALHOU: chunk {} slot {} — {} divergências estruturais",
			coord,
			slot,
			errors,
		)
	}
}


debug_texture_parity :: proc() {
	chain := &voxel_assets.texture_mip_chain
	if chain.level_count == 0 || len(chain.pixels) == 0 {
		log.error("DEBUG TEXTURE PARITY FALHOU: cadeia de mipmaps CPU vazia")
		return
	}

	mip_levels := chain.level_count
	layers := chain.layers
	total_size := vk.DeviceSize(chain.total_bytes)
	readback, mapped := gpu_buffer_create_host(total_size, {.TRANSFER_DST})
	defer gpu_buffer_destroy(&readback)

	to_src := vk.ImageMemoryBarrier2 {
		sType = .IMAGE_MEMORY_BARRIER_2,
		image = voxel_gpu.albedo_palette_image,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
		oldLayout = .SHADER_READ_ONLY_OPTIMAL,
		newLayout = .TRANSFER_SRC_OPTIMAL,
		srcStageMask = {.ALL_COMMANDS},
		srcAccessMask = {.SHADER_READ},
		dstStageMask = {.COPY},
		dstAccessMask = {.TRANSFER_READ},
	}
	back_to_read := vk.ImageMemoryBarrier2 {
		sType = .IMAGE_MEMORY_BARRIER_2,
		image = voxel_gpu.albedo_palette_image,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
		oldLayout = .TRANSFER_SRC_OPTIMAL,
		newLayout = .SHADER_READ_ONLY_OPTIMAL,
		srcStageMask = {.COPY},
		srcAccessMask = {.TRANSFER_READ},
		dstStageMask = {.ALL_COMMANDS},
		dstAccessMask = {.SHADER_READ},
	}

	regions: [TEXTURE_MIP_LEVELS_CAP]vk.BufferImageCopy
	for level_index in 0 ..< mip_levels {
		level_info := chain.levels[level_index]
		regions[level_index] = vk.BufferImageCopy {
			bufferOffset = vk.DeviceSize(level_info.offset),
			imageSubresource = {
				aspectMask = {.COLOR},
				mipLevel = level_index,
				baseArrayLayer = 0,
				layerCount = layers,
			},
			imageExtent = {width = level_info.width, height = level_info.height, depth = 1},
		}
	}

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
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &to_src,
		},
	)
	vk.CmdCopyImageToBuffer(
		command_buffer,
		voxel_gpu.albedo_palette_image,
		.TRANSFER_SRC_OPTIMAL,
		readback.handle,
		mip_levels,
		&regions[0],
	)
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &back_to_read,
		},
	)
	vk_check(vk.EndCommandBuffer(command_buffer))
	vk_check(
		vk.QueueSubmit2(
			app.queues[.Compute].queue,
			1,
			&vk.SubmitInfo2 {
				sType = .SUBMIT_INFO_2,
				commandBufferInfoCount = 1,
				pCommandBufferInfos = &vk.CommandBufferSubmitInfo {
					sType = .COMMAND_BUFFER_SUBMIT_INFO,
					commandBuffer = command_buffer,
				},
			},
			{},
		),
	)
	vk_check(vk.QueueWaitIdle(app.queues[.Compute].queue))

	gpu_pixels := (cast([^]u8)mapped)[:int(chain.total_bytes)]
	total_errors: u64 = 0
	for level_index in 0 ..< mip_levels {
		level_info := chain.levels[level_index]
		start_offset := int(level_info.offset)
		end_offset := start_offset + int(level_info.size)
		cpu_level_slice := chain.pixels[start_offset:end_offset]
		gpu_level_slice := gpu_pixels[start_offset:end_offset]

		level_errors: u64 = 0
		for byte_index in 0 ..< len(cpu_level_slice) {
			if gpu_level_slice[byte_index] != cpu_level_slice[byte_index] {
				level_errors += 1
			}
		}
		cpu_hash := texture_mip_fnv1a_64(cpu_level_slice)
		gpu_hash := texture_mip_fnv1a_64(gpu_level_slice)
		total_errors += level_errors
		if level_errors == 0 {
			log.infof(
				"DEBUG TEXTURE PARITY OK [mip {}]: {}x{}x{} ({} bytes) fnv1a_64=0x{:016x}",
				level_index,
				level_info.width,
				level_info.height,
				layers,
				level_info.size,
				gpu_hash,
			)
		} else {
			log.errorf(
				"DEBUG TEXTURE PARITY FALHOU [mip {}]: {} bytes divergentes de {} (cpu=0x{:016x} gpu=0x{:016x})",
				level_index,
				level_errors,
				level_info.size,
				cpu_hash,
				gpu_hash,
			)
		}
	}

	source_label := "JSON" if voxel_assets.loaded else "built-in"
	if total_errors == 0 {
		log.infof(
			"DEBUG TEXTURE PARITY OK ({}): {} níveis, {}x{}x{} camadas, {} bytes totais, 0 bytes divergentes",
			source_label,
			mip_levels,
			chain.width,
			chain.height,
			layers,
			chain.total_bytes,
		)
	} else {
		log.errorf(
			"DEBUG TEXTURE PARITY FALHOU ({}): {} bytes divergentes de {}",
			source_label,
			total_errors,
			chain.total_bytes,
		)
	}
}


debug_texture_validate :: proc() {
	debug_texture_parity()
}


debug_validate_run :: proc(ve: ^VoxelEngine) {
	debug_readback_validate(ve)
}

@(private)
debug_readback_decode_voxels :: proc(
	ve: ^VoxelEngine,
	chunk_coord: ChunkCoordinate,
	local_voxels: [][3]i32,
	tag: string,
) {
	record, found := ve.active_chunks[chunk_coord]
	if !found || record.state == .GENERATING || record.state == .EMPTY {
		log.infof("DEBUG VOXEL {}: chunk {} ausente/gerando/vazio", tag, chunk_coord)
		return
	}
	slot := record.storage_slot_index

	header_size := vk.DeviceSize(size_of(ChunkHeader))
	planes_size := vk.DeviceSize(MATERIAL_WORDS_PER_CHUNK * size_of(u32))
	total := header_size + planes_size
	readback, mapped := gpu_buffer_create_host(total, {.TRANSFER_DST})
	defer gpu_buffer_destroy(&readback)

	vk_check(vk.DeviceWaitIdle(app.vkDevice))
	cmd := voxel_gpu.compute_command_buffers[0]
	vk_check(vk.ResetCommandBuffer(cmd, {}))
	vk_check(
		vk.BeginCommandBuffer(
			cmd,
			&vk.CommandBufferBeginInfo {
				sType = .COMMAND_BUFFER_BEGIN_INFO,
				flags = {.ONE_TIME_SUBMIT},
			},
		),
	)
	copies := [2]vk.BufferCopy {
		{srcOffset = vk.DeviceSize(slot) * header_size, dstOffset = 0, size = header_size},
		{
			srcOffset = vk.DeviceSize(slot) * planes_size,
			dstOffset = header_size,
			size = planes_size,
		},
	}
	vk.CmdCopyBuffer(cmd, voxel_gpu.chunk_headers.handle, readback.handle, 1, &copies[0])
	vk.CmdCopyBuffer(cmd, voxel_gpu.material_plane_pool.handle, readback.handle, 1, &copies[1])
	vk_check(vk.EndCommandBuffer(cmd))
	vk_check(
		vk.QueueSubmit2(
			app.queues[.Compute].queue,
			1,
			&vk.SubmitInfo2 {
				sType = .SUBMIT_INFO_2,
				commandBufferInfoCount = 1,
				pCommandBufferInfos = &vk.CommandBufferSubmitInfo {
					sType = .COMMAND_BUFFER_SUBMIT_INFO,
					commandBuffer = cmd,
				},
			},
			{},
		),
	)
	vk_check(vk.DeviceWaitIdle(app.vkDevice))

	header := cast(^ChunkHeader)mapped
	planes := cast([^]u32)mem.ptr_offset(cast(^u8)mapped, int(header_size))
	for lv in local_voxels {
		brick_idx := int(lv.x / 4 + 8 * (lv.z / 4 + 8 * (lv.y / 2)))
		bit_idx := int(lv.x % 4 + 4 * (lv.z % 4 + 4 * (lv.y % 2)))
		palette_index: u32 = 0
		for plane in 0 ..< header.plane_count {
			word := planes[int(plane) * BRICKS_PER_CHUNK + brick_idx]
			palette_index |= ((word >> uint(bit_idx)) & 1) << plane
		}
		clamped := min(palette_index, max(header.palette_size, 1) - 1)
		log.infof(
			"DEBUG VOXEL {}: chunk {} voxel {} -> id {} (palette_size={}, planes={}, flags={})",
			tag,
			chunk_coord,
			lv,
			header.palette[clamped],
			header.palette_size,
			header.plane_count,
			header.flags,
		)
	}
}


@(private)
debug_mirror_parity :: proc(ve: ^VoxelEngine, chunk_coord: ChunkCoordinate) {
	page, found := ve.mirror.pages[chunk_coord]
	if !found || page.state != .MATERIALIZED {
		log.warnf("DEBUG MIRROR PARITY: chunk {} sem página materializada", chunk_coord)
		return
	}
	record, active := ve.active_chunks[chunk_coord]
	if !active || record.state == .GENERATING || record.state == .EMPTY {
		log.warnf("DEBUG MIRROR PARITY: chunk {} ausente/gerando/vazio", chunk_coord)
		return
	}
	slot := record.storage_slot_index

	header_size := vk.DeviceSize(size_of(ChunkHeader))
	planes_size := vk.DeviceSize(MATERIAL_WORDS_PER_CHUNK * size_of(u32))
	total := header_size + planes_size
	readback, mapped := gpu_buffer_create_host(total, {.TRANSFER_DST})
	defer gpu_buffer_destroy(&readback)

	vk_check(vk.DeviceWaitIdle(app.vkDevice))
	cmd := voxel_gpu.compute_command_buffers[0]
	vk_check(vk.ResetCommandBuffer(cmd, {}))
	vk_check(
		vk.BeginCommandBuffer(
			cmd,
			&vk.CommandBufferBeginInfo {
				sType = .COMMAND_BUFFER_BEGIN_INFO,
				flags = {.ONE_TIME_SUBMIT},
			},
		),
	)
	copies := [2]vk.BufferCopy {
		{srcOffset = vk.DeviceSize(slot) * header_size, dstOffset = 0, size = header_size},
		{
			srcOffset = vk.DeviceSize(slot) * planes_size,
			dstOffset = header_size,
			size = planes_size,
		},
	}
	vk.CmdCopyBuffer(cmd, voxel_gpu.chunk_headers.handle, readback.handle, 1, &copies[0])
	vk.CmdCopyBuffer(cmd, voxel_gpu.material_plane_pool.handle, readback.handle, 1, &copies[1])
	vk_check(vk.EndCommandBuffer(cmd))
	vk_check(
		vk.QueueSubmit2(
			app.queues[.Compute].queue,
			1,
			&vk.SubmitInfo2 {
				sType = .SUBMIT_INFO_2,
				commandBufferInfoCount = 1,
				pCommandBufferInfos = &vk.CommandBufferSubmitInfo {
					sType = .COMMAND_BUFFER_SUBMIT_INFO,
					commandBuffer = cmd,
				},
			},
			{},
		),
	)
	vk_check(vk.DeviceWaitIdle(app.vkDevice))

	header := cast(^ChunkHeader)mapped
	planes := cast([^]u32)mem.ptr_offset(cast(^u8)mapped, int(header_size))
	divergences := 0
	for y in 0 ..< CHUNK_SIZE {
		for z in 0 ..< CHUNK_SIZE {
			for x in 0 ..< CHUNK_SIZE {
				brick_idx := x / 4 + 8 * (z / 4 + 8 * (y / 2))
				bit_idx := x % 4 + 4 * (z % 4 + 4 * (y % 2))
				palette_index: u32 = 0
				for plane in 0 ..< header.plane_count {
					word := planes[int(plane) * BRICKS_PER_CHUNK + brick_idx]
					palette_index |= ((word >> uint(bit_idx)) & 1) << plane
				}
				clamped := min(palette_index, max(header.palette_size, 1) - 1)
				gpu_id := header.palette[clamped]
				mirror_idx := u32(y) | (u32(z) << 5) | (u32(x) << 10)
				if u32(page.ids[mirror_idx]) != gpu_id {
					divergences += 1
				}
			}
		}
	}
	if divergences == 0 {
		log.infof(
			"DEBUG MIRROR PARITY OK: chunk {} — 32768 voxels GPU == mirror (edit_seq {})",
			chunk_coord,
			page.edit_seq,
		)
	} else {
		log.errorf(
			"DEBUG MIRROR PARITY FALHOU: chunk {} — {} divergências",
			chunk_coord,
			divergences,
		)
	}
}


@(private)
upload_asset_templates :: proc() {
	if len(voxel_assets.templates) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.templates),
			vk.DeviceSize(len(voxel_assets.templates) * size_of(MeshTemplate)),
			voxel_gpu.mesh_templates.handle,
		)
	}
	if len(voxel_assets.vertices) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.vertices),
			vk.DeviceSize(len(voxel_assets.vertices) * size_of([4]f32)),
			voxel_gpu.template_vertices.handle,
		)
	}
	if len(voxel_assets.triangles) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.triangles),
			vk.DeviceSize(len(voxel_assets.triangles) * size_of(u32)),
			voxel_gpu.template_triangles.handle,
		)
	}
	if len(voxel_assets.uvs) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.uvs),
			vk.DeviceSize(len(voxel_assets.uvs) * size_of([2]f32)),
			voxel_gpu.template_uvs.handle,
		)
	}
	if len(voxel_assets.heavy_templates) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.heavy_templates),
			vk.DeviceSize(len(voxel_assets.heavy_templates) * size_of(HeavyTemplate)),
			voxel_gpu.heavy_templates.handle,
		)
	}
	if len(voxel_assets.meshlets) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.meshlets),
			vk.DeviceSize(len(voxel_assets.meshlets) * size_of(TemplateMeshlet)),
			voxel_gpu.template_meshlets.handle,
		)
	}
	if len(voxel_assets.colors) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.colors),
			vk.DeviceSize(len(voxel_assets.colors) * size_of(u32)),
			voxel_gpu.template_colors.handle,
		)
	}
}

@(private)
upload_asset_registry :: proc() {
	upload_to_device_buffer(
		&voxel_assets.registry,
		size_of(voxel_assets.registry),
		voxel_gpu.block_registry.handle,
	)
}

@(private)
upload_sparse_template_pools :: proc() {
	descriptors_size := vk.DeviceSize(MESH_TEMPLATE_CAPACITY * size_of(SparseTemplateDescriptor))
	voxel_gpu.sparse_template_descriptors = gpu_buffer_create(descriptors_size, {.STORAGE_BUFFER, .TRANSFER_DST}, "vram/sparse_template_descriptors")
	upload_to_device_buffer(&voxel_assets.sparse_descriptors, descriptors_size, voxel_gpu.sparse_template_descriptors.handle)

	voxel_gpu.sparse_bitmasks = gpu_buffer_create(
		vk.DeviceSize(max(len(voxel_assets.sparse_bitmasks) * size_of(u32), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/sparse_bitmasks",
	)
	if len(voxel_assets.sparse_bitmasks) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.sparse_bitmasks),
			vk.DeviceSize(len(voxel_assets.sparse_bitmasks) * size_of(u32)),
			voxel_gpu.sparse_bitmasks.handle,
		)
	}

	voxel_gpu.sparse_palettes = gpu_buffer_create(
		vk.DeviceSize(max(len(voxel_assets.sparse_palettes) * size_of(u32), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/sparse_palettes",
	)
	if len(voxel_assets.sparse_palettes) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.sparse_palettes),
			vk.DeviceSize(len(voxel_assets.sparse_palettes) * size_of(u32)),
			voxel_gpu.sparse_palettes.handle,
		)
	}

	voxel_gpu.sparse_color_indices = gpu_buffer_create(
		vk.DeviceSize(max(len(voxel_assets.sparse_colors) * size_of(u8), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/sparse_color_indices",
	)
	if len(voxel_assets.sparse_colors) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.sparse_colors),
			vk.DeviceSize(len(voxel_assets.sparse_colors) * size_of(u8)),
			voxel_gpu.sparse_color_indices.handle,
		)
	}

	log.infof(
		"VS-26: pools sparse publicados — {} descritores | {} words bitmask | {} cores | {} índices",
		MESH_TEMPLATE_CAPACITY,
		len(voxel_assets.sparse_bitmasks),
		len(voxel_assets.sparse_palettes),
		len(voxel_assets.sparse_colors),
	)
}

@(private)
upload_biome_tables :: proc() {
	upload_to_device_buffer(
		raw_data(&voxel_biomes.biomes),
		vk.DeviceSize(MAX_BIOMES * size_of(BiomeDefinition)),
		voxel_gpu.biome_definitions.handle,
	)
	upload_to_device_buffer(
		raw_data(&voxel_biomes.layers),
		vk.DeviceSize(MAX_BIOME_LAYERS_TOTAL * size_of(BiomeNoiseLayer)),
		voxel_gpu.biome_noise_layers.handle,
	)
	upload_to_device_buffer(
		&voxel_biomes.globals,
		vk.DeviceSize(size_of(BiomeGlobals)),
		voxel_gpu.biome_globals.handle,
	)
}


@(private)
upload_asset_textures :: proc() {
	ZoneN("assets_texture_decode")
	voxel_assets.texture_mip_chain = texture_mip_chain_generate(
		voxel_assets.texture_pixels,
		voxel_assets.texture_width,
		voxel_assets.texture_height,
		voxel_assets.texture_layers,
		config.texture_max_mip_levels,
		config.texture_mipmaps,
	)
	texture_mip_chain_log("JSON", &voxel_assets.texture_mip_chain)
	upload_albedo_and_dummy_textures(&voxel_assets.texture_mip_chain)
}

@(private)
upload_builtin_templates :: proc() {
	cube_tris, plant_tris: [12]u32
	for t, i in BUILTIN_CUBE_TRIANGLES {
		cube_tris[i] = pack_template_triangle(t[0], t[1], t[2], t[3])
	}
	for t, i in BUILTIN_PLANT_TRIANGLES {
		plant_tris[i] = pack_template_triangle(t[0], t[1], t[2], t[3])
	}

	cube_verts := BUILTIN_CUBE_VERTICES
	plant_verts := BUILTIN_PLANT_VERTICES

	cube_uvs: [24][2]f32 = {
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{0, 1},
		{1, 0},
		{1, 1},
	}
	plant_uvs := [8][2]f32{{0, 0}, {1, 0}, {1, 1}, {0, 1}, {0, 0}, {1, 0}, {1, 1}, {0, 1}}
	log.assert(validate_template(cube_verts[:], cube_tris[:]), "template cubo inválido")
	log.assert(validate_template(plant_verts[:], plant_tris[:4]), "template planta inválido")
	log.assert(validate_template_uvs(1, cube_uvs[:]), "UVs do template cubo fora de [0,1]²")
	log.assert(validate_template_uvs(2, plant_uvs[:]), "UVs do template planta fora de [0,1]²")

	templates := [3]MeshTemplate {
		{uv_offset = NO_TEMPLATE_UV_OFFSET},
		{
			vertex_offset = 0,
			vertex_count = 24,
			triangle_offset = 0,
			triangle_count = 12,
			worst_case_tris = compute_worst_case_tris(cube_tris[:]),
			flags = TEMPLATE_FLAG_HAS_FLUSH_FACES | TEMPLATE_FLAG_FULL_CUBE,
			uv_offset = 0,
		},
		{
			vertex_offset = 24,
			vertex_count = 8,
			triangle_offset = 12,
			triangle_count = 4,
			worst_case_tris = compute_worst_case_tris(plant_tris[:4]),
			flags = 0,
			uv_offset = 24,
		},
	}

	vertices: [32][4]f32
	for v, i in cube_verts do vertices[i] = {v[0], v[1], v[2], 0}
	for v, i in plant_verts do vertices[24 + i] = {v[0], v[1], v[2], 0}
	triangles: [16]u32
	copy(triangles[0:12], cube_tris[:])
	copy(triangles[12:16], plant_tris[:4])
	uvs: [32][2]f32
	copy(uvs[0:24], cube_uvs[:])
	copy(uvs[24:32], plant_uvs[:])

	upload_to_device_buffer(&templates, size_of(templates), voxel_gpu.mesh_templates.handle)
	upload_to_device_buffer(&vertices, size_of(vertices), voxel_gpu.template_vertices.handle)
	upload_to_device_buffer(&triangles, size_of(triangles), voxel_gpu.template_triangles.handle)
	upload_to_device_buffer(&uvs, size_of(uvs), voxel_gpu.template_uvs.handle)
}


@(private)
upload_block_registry :: proc() {
	registry: [BLOCK_REGISTRY_CAPACITY]BlockDefinition

	registry[1] = BlockDefinition {
		mesh_template_index = 1,
		albedo_faces        = {2, 2, 1, 2, 2, 2},
	}
	registry[2] = BlockDefinition {
		mesh_template_index = 1,
		albedo_faces        = {2, 2, 2, 2, 2, 2},
	}
	registry[3] = BlockDefinition {
		mesh_template_index = 1,
		albedo_faces        = {3, 3, 3, 3, 3, 3},
	}

	registry[4] = BlockDefinition {
		mesh_template_index = 2,
		flags               = BLOCK_DEFINITION_FLAG_TRANSPARENT | BLOCK_DEFINITION_FLAG_NON_SOLID,
		albedo_faces        = {4, 4, 4, 4, 4, 4},
	}
	upload_to_device_buffer(&registry, size_of(registry), voxel_gpu.block_registry.handle)
	log.infof(
		"VS-21 fallback grama albedo_faces FACE_NORMALS(+X,-X,+Y,-Y,+Z,-Z) = {} (camadas: 1=grama, 2=terra)",
		registry[1].albedo_faces,
	)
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

@(private="file")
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
	vk_check(
		vk.QueueSubmit2(
			app.queues[.Compute].queue,
			1,
			&vk.SubmitInfo2 {
				sType                  = .SUBMIT_INFO_2,
				commandBufferInfoCount = 1,
				pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
					sType         = .COMMAND_BUFFER_SUBMIT_INFO,
					commandBuffer = command_buffer,
				},
			},
			{},
		),
	)
	vk_check(vk.QueueWaitIdle(app.queues[.Compute].queue))
}

@(private="file")
create_compute_pipeline :: proc(shader_module: vk.ShaderModule, entry_point: cstring) -> (pipeline: vk.Pipeline) {
	stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = shader_module,
		pName  = entry_point,
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&pipeline,
		),
	)
	return
}

@(private)
load_shader_module :: proc(path: string) -> (module: vk.ShaderModule) {
	shader_code := load_file(path, context.temp_allocator)
	vk_check(
		vk.CreateShaderModule(
			app.vkDevice,
			&vk.ShaderModuleCreateInfo {
				sType = .SHADER_MODULE_CREATE_INFO,
				codeSize = len(shader_code),
				pCode = cast(^u32)raw_data(shader_code),
			},
			nil,
			&module,
		),
	)
	return
}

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
	buffer_info := vk.BufferCreateInfo {
		sType       = .BUFFER_CREATE_INFO,
		size        = size,
		usage       = usage,
		sharingMode = .EXCLUSIVE,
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
	vk_check(vk.QueueSubmit2(app.queues[.Compute].queue, 1, &submit_info, {}))
	vk_check(vk.DeviceWaitIdle(app.vkDevice))
}

@(private)
gpu_image_2d_array_create :: proc(
	width, height, layers, mip_levels: u32,
	name: cstring,
) -> (
	image: vk.Image,
	allocation: vma.Allocation,
) {
	families := [2]u32{app.queues[.Graphics].familyIndex, app.queues[.Compute].familyIndex}
	image_info := vk.ImageCreateInfo {
		sType = .IMAGE_CREATE_INFO,
		imageType = .D2,
		format = .R8G8B8A8_UNORM,
		extent = {width = width, height = height, depth = 1},
		mipLevels = mip_levels,
		arrayLayers = layers,
		samples = {._1},
		tiling = .OPTIMAL,
		usage = {.SAMPLED, .TRANSFER_DST, .TRANSFER_SRC},
	}
	if families[0] != families[1] {
		image_info.sharingMode = .CONCURRENT
		image_info.queueFamilyIndexCount = 2
		image_info.pQueueFamilyIndices = &families[0]
	}
	allocation_create_info := vma.AllocationCreateInfo {
		usage = .AUTO,
	}
	allocation_info: vma.AllocationInfo
	vk_check(
		vma.CreateImage(app.vmaAllocator, image_info, allocation_create_info, &image, &allocation, &allocation_info),
	)
	tracing_vram_alloc(rawptr(allocation), c.size_t(allocation_info.size))
	return
}

@(private)
gpu_image_2d_array_view_create :: proc(image: vk.Image, layers, mip_levels: u32) -> (view: vk.ImageView) {
	vk_check(
		vk.CreateImageView(
			app.vkDevice,
			&vk.ImageViewCreateInfo {
				sType = .IMAGE_VIEW_CREATE_INFO,
				image = image,
				viewType = .D2_ARRAY,
				format = .R8G8B8A8_UNORM,
				subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
			},
			nil,
			&view,
		),
	)
	return
}

@(private)
upload_to_device_image :: proc(
	pixels: rawptr,
	size: vk.DeviceSize,
	dst: vk.Image,
	levels: []Texture_Mip_Level_Info,
	layers: u32,
) {
	mip_levels := u32(len(levels))
	assert(mip_levels >= 1 && mip_levels <= TEXTURE_MIP_LEVELS_CAP)

	staging, staging_mapped := gpu_buffer_create_host(size, {.TRANSFER_SRC})
	mem.copy(staging_mapped, pixels, int(size))
	defer gpu_buffer_destroy(&staging)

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

	to_transfer := vk.ImageMemoryBarrier2 {
		sType = .IMAGE_MEMORY_BARRIER_2,
		image = dst,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
		oldLayout = .UNDEFINED,
		newLayout = .TRANSFER_DST_OPTIMAL,
		srcStageMask = {},
		srcAccessMask = {},
		dstStageMask = {.COPY},
		dstAccessMask = {.TRANSFER_WRITE},
	}
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &to_transfer,
		},
	)

	regions: [TEXTURE_MIP_LEVELS_CAP]vk.BufferImageCopy
	for level_index in 0 ..< mip_levels {
		level_info := levels[level_index]
		regions[level_index] = vk.BufferImageCopy {
			bufferOffset = vk.DeviceSize(level_info.offset),
			imageSubresource = {
				aspectMask = {.COLOR},
				mipLevel = level_index,
				baseArrayLayer = 0,
				layerCount = layers,
			},
			imageExtent = {width = level_info.width, height = level_info.height, depth = 1},
		}
	}
	vk.CmdCopyBufferToImage(command_buffer, staging.handle, dst, .TRANSFER_DST_OPTIMAL, mip_levels, &regions[0])

	to_read := vk.ImageMemoryBarrier2 {
		sType = .IMAGE_MEMORY_BARRIER_2,
		image = dst,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
		oldLayout = .TRANSFER_DST_OPTIMAL,
		newLayout = .SHADER_READ_ONLY_OPTIMAL,
		srcStageMask = {.COPY},
		srcAccessMask = {.TRANSFER_WRITE},
		dstStageMask = {.ALL_COMMANDS},
		dstAccessMask = {.SHADER_READ},
	}
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &to_read,
		},
	)
	vk_check(vk.EndCommandBuffer(command_buffer))

	vk_check(
		vk.QueueSubmit2(
			app.queues[.Compute].queue,
			1,
			&vk.SubmitInfo2 {
				sType = .SUBMIT_INFO_2,
				commandBufferInfoCount = 1,
				pCommandBufferInfos = &vk.CommandBufferSubmitInfo {
					sType = .COMMAND_BUFFER_SUBMIT_INFO,
					commandBuffer = command_buffer,
				},
			},
			{},
		),
	)
	vk_check(vk.DeviceWaitIdle(app.vkDevice))
}

@(private)
upload_palette_textures :: proc() {
	LAYER :: ALBEDO_PALETTE_LAYER_SIZE
	LAYERS :: ALBEDO_PALETTE_LAYERS

	colors: [LAYERS][3]u8
	for &color in colors do color = {128, 128, 128}
	colors[0] = {0, 0, 0}
	colors[1] = {89, 191, 64}
	colors[2] = {128, 89, 51}
	colors[3] = {140, 140, 148}
	colors[4] = {60, 160, 60}

	mip0_pixels := make([]u8, LAYERS * LAYER * LAYER * 4, context.allocator)
	defer delete(mip0_pixels)
	for layer_index in 0 ..< LAYERS {
		layer_base := layer_index * LAYER * LAYER * 4
		layer_color := colors[layer_index]
		for texel_index in 0 ..< LAYER * LAYER {
			pixel_offset := layer_base + texel_index * 4
			mip0_pixels[pixel_offset + 0] = layer_color[0]
			mip0_pixels[pixel_offset + 1] = layer_color[1]
			mip0_pixels[pixel_offset + 2] = layer_color[2]
			mip0_pixels[pixel_offset + 3] = 255
		}
	}

	voxel_assets.texture_width = LAYER
	voxel_assets.texture_height = LAYER
	voxel_assets.texture_layers = LAYERS
	voxel_assets.texture_mip_chain = texture_mip_chain_generate(
		mip0_pixels,
		LAYER,
		LAYER,
		LAYERS,
		config.texture_max_mip_levels,
		config.texture_mipmaps,
	)
	texture_mip_chain_log("built-in", &voxel_assets.texture_mip_chain)
	upload_albedo_and_dummy_textures(&voxel_assets.texture_mip_chain)
}

@(private="file")
upload_albedo_and_dummy_textures :: proc(chain: ^Texture_Mip_Chain) {
	voxel_gpu.albedo_mip_levels = chain.level_count

	voxel_gpu.albedo_palette_image, voxel_gpu.albedo_palette_allocation =
		gpu_image_2d_array_create(chain.width, chain.height, chain.layers, chain.level_count, "vram/albedo_palette")
	voxel_gpu.albedo_palette_view = gpu_image_2d_array_view_create(
		voxel_gpu.albedo_palette_image,
		chain.layers,
		chain.level_count,
	)

	voxel_gpu.pbr_dummy_image, voxel_gpu.pbr_dummy_allocation = gpu_image_2d_array_create(1, 1, 1, 1, "vram/pbr_dummy")
	voxel_gpu.pbr_dummy_view = gpu_image_2d_array_view_create(voxel_gpu.pbr_dummy_image, 1, 1)

	voxel_gpu.texture_sampler = create_block_texture_sampler(chain.level_count)

	{
		ZoneN("assets_texture_mip_upload")
		upload_to_device_image(
			raw_data(chain.pixels),
			vk.DeviceSize(chain.total_bytes),
			voxel_gpu.albedo_palette_image,
			chain.levels[:chain.level_count],
			chain.layers,
		)
	}

	black := [4]u8{0, 0, 0, 255}
	dummy_levels := [1]Texture_Mip_Level_Info {
		{width = 1, height = 1, offset = 0, size = 4},
	}
	upload_to_device_image(&black, vk.DeviceSize(4), voxel_gpu.pbr_dummy_image, dummy_levels[:], 1)
}

@(private="file")
create_block_texture_sampler :: proc(mip_levels: u32) -> (sampler: vk.Sampler) {
	min_filter: vk.Filter = .NEAREST
	mipmap_mode: vk.SamplerMipmapMode = .NEAREST
	max_lod: f32 = 0.0
	mip_lod_bias: f32 = 0.0
	anisotropy_enable: b32 = false
	max_anisotropy: f32 = 1.0

	if config.texture_mipmaps {
		switch config.texture_filter {
		case .TRILINEAR:
			min_filter = .LINEAR
			mipmap_mode = .LINEAR
		case .NEAREST_MIP_LINEAR:
			min_filter = .NEAREST
			mipmap_mode = .LINEAR
		case .NEAREST:
			min_filter = .NEAREST
			mipmap_mode = .NEAREST
		}
		effective_levels := max(u32(1), mip_levels)
		max_lod = f32(effective_levels - 1)
		mip_lod_bias = clamp(config.texture_lod_bias, -app.device_max_sampler_lod_bias, app.device_max_sampler_lod_bias)

		if config.texture_anisotropy > 1 {
			if app.device_sampler_anisotropy_supported {
				anisotropy_enable = true
				max_anisotropy = min(f32(config.texture_anisotropy), app.device_max_sampler_anisotropy)
			} else {
				log.warnf(
					"VS-29: anisotropia solicitada ({}) mas samplerAnisotropy indisponível no device; usando anisotropyEnable=false",
					config.texture_anisotropy,
				)
			}
		}
	}

	sampler_info := vk.SamplerCreateInfo {
		sType            = .SAMPLER_CREATE_INFO,
		magFilter        = .NEAREST,
		minFilter        = min_filter,
		mipmapMode       = mipmap_mode,
		addressModeU     = .REPEAT,
		addressModeV     = .REPEAT,
		addressModeW     = .REPEAT,
		mipLodBias       = mip_lod_bias,
		anisotropyEnable = anisotropy_enable,
		maxAnisotropy    = max_anisotropy,
		minLod           = 0.0,
		maxLod           = max_lod,
	}
	vk_check(vk.CreateSampler(app.vkDevice, &sampler_info, nil, &sampler))

	log.infof(
		"VS-29 sampler criado: magFilter=NEAREST minFilter={} mipmapMode={} minLod={:.1f} maxLod={:.1f} mipLodBias={:.2f} anisotropyEnable={} maxAnisotropy={:.1f}",
		min_filter,
		mipmap_mode,
		sampler_info.minLod,
		sampler_info.maxLod,
		sampler_info.mipLodBias,
		bool(sampler_info.anisotropyEnable),
		sampler_info.maxAnisotropy,
	)
	return sampler
}
