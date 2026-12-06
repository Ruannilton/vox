package engine

import "core:fmt"
import "core:log"
import "core:os"
import "core:strconv"
import "core:strings"
import vma "shared:vma"
import vk "vendor:vulkan"

CONFIG_DEFAULT_PATH :: "vox.ini"
MIRROR_PAGE_FACTOR_NUMERATOR :: 3
MIRROR_PAGE_FACTOR_DENOMINATOR :: 2
CONFIG_BUDGET_MARGIN_NUMERATOR :: 9
CONFIG_BUDGET_MARGIN_DENOMINATOR :: 10
TEXTURE_ANISOTROPY_MIN :: 1
TEXTURE_ANISOTROPY_MAX :: 16
TEXTURE_LOD_BIAS_MIN :: f32(-2.0)
TEXTURE_LOD_BIAS_MAX :: f32(2.0)
TEXTURE_MAX_MIP_LEVELS_MAX :: 9

Texture_Filter_Mode :: enum {
	TRILINEAR,
	NEAREST_MIP_LINEAR,
	NEAREST,
}

Config :: struct {
	radius_vision:                u32,
	radius_generation:            u32,
	radius_unload:                u32,
	radius_simulation:            u32,
	shadow_distance:              u32,
	path_tracing_radius:          u32,
	light_max_jobs_per_frame:     u32,
	lod_radius_full:              u32,
	lod_radius_coarse:            u32,
	lod_radius_coarse_unload:     u32,
	lod_transition_ms:            u32,
	lod_hysteresis_half_chunks:   u32,
	chunks_per_batch:             u32,
	batches_in_flight:            u32,
	frames_in_flight:             u32,
	texture_mipmaps:              bool,
	texture_filter:               Texture_Filter_Mode,
	texture_anisotropy:           u32,
	texture_lod_bias:             f32,
	texture_max_mip_levels:       u32,
	occlusion_hiz:                bool,
	lighting_direct_restir:       bool,
	legacy_block_light:           bool,
	max_light_instances:          u32,
	full_radius_vision:           u32,
	full_radius_generation:       u32,
	full_radius_unload:           u32,
	light_radius:                 u32,
	light_unload_radius:          u32,
	light_resident_slots:         u32,
	visible_capacity:             u32,
	resident_slots:               u32,
	scratch_chunks:               u32,
	mirror_pages:                 u32,
	mirror_ring_slots:            u32,
	work_item_capacity:           u32,
	work_queue_slot_words:        u32,
	coarse_visible_capacity:      u32,
	coarse_resident_slots:        u32,
	coarse_work_queue_slot_words: u32,
	provisioned_device_bytes:     u64,
	pack_path:                    string,
}

config: Config
config_path: string
config_pack_path_storage: [512]u8

config_summary :: proc() -> string {
	return fmt.tprintf(
		"cfg: visao={} full={}/{}/{} luz={}/{} pt={} simulacao={} lote={}x{} vis_cap={} slots={} light_slots={} scratch={} mirror={}",
		config.radius_vision,
		config.full_radius_vision,
		config.full_radius_generation,
		config.full_radius_unload,
		config.light_radius,
		config.light_unload_radius,
		config.path_tracing_radius,
		config.radius_simulation,
		config.chunks_per_batch,
		config.batches_in_flight,
		config.visible_capacity,
		config.resident_slots,
		config.light_resident_slots,
		config.scratch_chunks,
		config.mirror_pages,
	)
}

config_load :: proc() {
	target_config_path := config_path
	if target_config_path == "" {
		target_config_path = CONFIG_DEFAULT_PATH
	}

	configuration := Config {
		radius_vision              = 8,
		radius_generation          = 9,
		radius_unload              = 10,
		radius_simulation          = 5,
		shadow_distance            = 4,
		path_tracing_radius        = 4,
		light_max_jobs_per_frame   = 128,
		lod_radius_full            = 8,
		lod_radius_coarse          = 24,
		lod_radius_coarse_unload   = 26,
		lod_transition_ms          = 250,
		lod_hysteresis_half_chunks = 1,
		chunks_per_batch           = 16,
		batches_in_flight          = 3,
		frames_in_flight           = 2,
		texture_mipmaps            = true,
		texture_filter             = .TRILINEAR,
		texture_anisotropy         = 8,
		texture_lod_bias           = 0.0,
		texture_max_mip_levels     = 0,
		occlusion_hiz              = true,
		lighting_direct_restir     = true,
		legacy_block_light         = false,
		max_light_instances        = 16384,
		pack_path                  = ASSETS_DEFAULT_PACK_PATH,
	}

	file_data, read_error := os.read_entire_file_from_path(target_config_path, context.temp_allocator)
	if read_error != nil {
		log.warnf(
			"Arquivo de configuração {} não encontrado; usando defaults (visão 8, geração 9, descarga 10, simulação 5, lote 16, lotes em voo 3)",
			target_config_path,
		)
	} else {
		config_parse_ini(string(file_data), target_config_path, &configuration)
	}

	config_derive_and_validate(&configuration)
	config = configuration
	config_log_effective()
}

config_validate_machine :: proc() {
	config.provisioned_device_bytes = config_device_bytes_required()

	budgets: [vk.MAX_MEMORY_HEAPS]vma.Budget
	vma.GetHeapBudgets(app.vmaAllocator, &budgets[0])
	memory_properties: vk.PhysicalDeviceMemoryProperties
	vk.GetPhysicalDeviceMemoryProperties(app.vkPhysicalDevice, &memory_properties)

	device_budget: u64 = 0
	counted_heaps: u32 = 0
	for type_index in 0 ..< memory_properties.memoryTypeCount {
		if .DEVICE_LOCAL in memory_properties.memoryTypes[type_index].propertyFlags {
			heap_index := memory_properties.memoryTypes[type_index].heapIndex
			if (counted_heaps & (u32(1) << heap_index)) == 0 {
				counted_heaps |= u32(1) << heap_index
				device_budget += u64(budgets[heap_index].budget)
			}
		}
	}
	device_budget = (device_budget * CONFIG_BUDGET_MARGIN_NUMERATOR) / CONFIG_BUDGET_MARGIN_DENOMINATOR

	if config.provisioned_device_bytes > device_budget {
		suggested_unload_radius := config.full_radius_unload
		for suggested_unload_radius > config.full_radius_generation + 1 {
			slots := (sphere_count(suggested_unload_radius - 1) * 105 + 99) / 100
			saved_bytes := (u64(config.resident_slots) - slots) * (
				u64(OCCUPANCY_WORDS_PER_CHUNK) * size_of(u32) +
				u64(MATERIAL_WORDS_PER_CHUNK) * size_of(u32) +
				size_of(ChunkHeader) +
				u64(SPECIAL_RECORDS_PER_CHUNK) * size_of(SpecialVoxelRecord) +
				size_of(u32)
			)
			if config.provisioned_device_bytes - saved_bytes <= device_budget {
				suggested_unload_radius -= 1
				break
			}
			suggested_unload_radius -= 1
		}
		floor_message := ""
		if suggested_unload_radius <= config.full_radius_generation + 1 {
			floor_message = " (piso atingido: é preciso reduzir lod.radius_full / lighting.path_tracing_radius / streaming.vision / lod.radius_coarse_unload)"
		}
		config_fatal(
			"Limite de máquina excedido (REQ-CFG-04): os recursos derivados da configuração requerem {} bytes na heap device-local, mas o budget disponível com margem de 10% é {} bytes. Sugestão: reduza streaming.unload / lod.radius_full para ≤ {}{} (ou diminua lod.radius_coarse_unload)",
			config.provisioned_device_bytes,
			device_budget,
			suggested_unload_radius,
			floor_message,
		)
	}

	log.infof(
		"validação de máquina OK — {} bytes provisionados (device-local) de {} disponíveis (budget × 0,9)",
		config.provisioned_device_bytes,
		device_budget,
	)
}

texture_mip_chain_level_count :: proc "contextless" (width, height, max_mip_levels: u32, mipmaps_enabled: bool) -> u32 {
	if !mipmaps_enabled {
		return 1
	}
	maximum_dimension := max(width, height)
	if maximum_dimension == 0 {
		return 1
	}
	full_levels: u32 = 0
	remaining := maximum_dimension
	for remaining > 0 {
		full_levels += 1
		remaining >>= 1
	}
	if max_mip_levels > 0 && max_mip_levels < full_levels {
		return max_mip_levels
	}
	return full_levels
}

texture_mip_chain_total_bytes :: proc "contextless" (width, height, layers, mip_levels: u32) -> u64 {
	if width == 0 || height == 0 || layers == 0 || mip_levels == 0 {
		return 0
	}
	total_bytes: u64 = 0
	for level_index in 0 ..< mip_levels {
		shift_amount := min(level_index, 31)
		level_width := max(u64(1), u64(width) >> shift_amount)
		level_height := max(u64(1), u64(height) >> shift_amount)
		total_bytes += level_width * level_height * u64(layers) * 4
	}
	return total_bytes
}

@(private)
config_device_bytes_required :: proc() -> u64 {
	slots := u64(config.resident_slots)
	light_slots := u64(config.light_resident_slots)
	visible := u64(config.visible_capacity)
	scratch := u64(config.scratch_chunks)
	frames := u64(config.frames_in_flight)

	pools := slots * (
		u64(OCCUPANCY_WORDS_PER_CHUNK) * size_of(u32) +
		u64(MATERIAL_WORDS_PER_CHUNK) * size_of(u32) +
		size_of(ChunkHeader) +
		u64(SPECIAL_RECORDS_PER_CHUNK) * size_of(SpecialVoxelRecord)
	)
	light_pool := light_slots * u64(CHUNK_VOXEL_COUNT) * size_of(u16) if config.legacy_block_light else u64(0)
	chunk_grid := u64(LIGHT_GRID_CELL_COUNT) * size_of(u32)
	light_jobs := frames * u64(MAX_LIGHT_JOBS_PER_FLUSH) * size_of(LightJob) if config.legacy_block_light else u64(0)
	emitter_definitions := max(u64(len(voxel_assets.emitter_definitions)) * size_of(LightEmitterDefinition), 16)
	chunk_emitter_masks := slots * u64(CHUNK_EMITTER_MASK_WORDS_PER_SLOT) * size_of(u32)
	pixel_count := max(u64(app.windowWidth), 1) * max(u64(app.windowHeight), 1)
	entity_light_bytes :=
		2 * frames * u64(LIGHT_STATE_WORDS_PER_FRAME) * size_of(u32) +
		u64(config.max_light_instances) * size_of(LightInstance) +
		frames * u64(MAX_DYNAMIC_ENTITY_LIGHTS) * size_of(LightInstance) +
		u64(LIGHT_ID_TABLE_CAPACITY) * 2 * size_of(u32) +
		u64(ENTITY_LIGHT_GRID_CELL_COUNT) * 2 * size_of(u32) +
		u64(MAX_ENTITY_LIGHT_GRID_INDICES) * size_of(u32) +
		2 * pixel_count * 16 +
		2 * pixel_count * 8
	edit_rings := frames * (
		u64(MAX_EDIT_JOBS_PER_FLUSH) * size_of(EditChunkJob) +
		2 * u64(MAX_EDITS_PER_FLUSH) * size_of(u32)
	)
	mirror_rings := u64(config.mirror_ring_slots) * (
		u64(CHUNK_VOXEL_COUNT) * size_of(u16) +
		u64(CHUNK_SIZE * CHUNK_SIZE) * size_of(u16)
	)
	dynamic_ubos := frames * 3 * 256
	work_queue := frames * (u64(WORK_QUEUE_STATE_WORDS) + visible * BRICKS_PER_CHUNK) * size_of(u32)
	heavy_work_queue := frames * (
		u64(WORK_QUEUE_STATE_WORDS) * size_of(u32) +
		u64(HEAVY_QUEUE_CAPACITY) * size_of(HeavyWorkItem)
	)
	scratch_bytes := scratch * u64(CHUNK_VOXEL_COUNT) * size_of(u32)
	visible_chunks := frames * visible * size_of(VisibleChunk)
	generation_jobs := scratch * size_of(ChunkGenerationJob)
	stamp_rings := scratch * size_of(StampChunkJob) +
		u64(config.batches_in_flight) * u64(MAX_STAMP_EDITS_PER_BATCH) * size_of(u32)

	fixed := max(u64(len(voxel_assets.registry)) * size_of(BlockDefinition), 16) +
		max(u64(len(voxel_assets.templates)) * size_of(MeshTemplate), 16) +
		max(u64(len(voxel_assets.heavy_templates)) * size_of(HeavyTemplate), 16) +
		max(u64(len(voxel_assets.meshlets)) * size_of(TemplateMeshlet), 16) +
		max(u64(len(voxel_assets.vertices)) * 4 * size_of(f32), 16) +
		max(u64(len(voxel_assets.colors)) * size_of(u32), 16) +
		max(u64(len(voxel_assets.triangles)) * size_of(u32), 16) +
		max(u64(len(voxel_assets.uvs)) * 2 * size_of(f32), 16) +
		max(u64(len(voxel_biomes.biomes)) * size_of(BiomeDefinition), 16) +
		max(u64(len(voxel_biomes.layers)) * size_of(BiomeNoiseLayer), 16) +
		size_of(BiomeGlobals) +
		16

	sparse_pools := max(u64(len(voxel_assets.sparse_descriptors)) * size_of(SparseTemplateDescriptor), 16) +
		max(u64(len(voxel_assets.sparse_bitmasks)) * size_of(u32), 16) +
		max(u64(len(voxel_assets.sparse_palettes)) * size_of(u32), 16) +
		max(u64(len(voxel_assets.sparse_colors)) * size_of(u8), 16)

	albedo_width := max(voxel_assets.texture_width, u32(1))
	albedo_height := max(voxel_assets.texture_height, u32(1))
	albedo_layers := max(voxel_assets.texture_layers, u32(1))
	albedo_mip_levels := texture_mip_chain_level_count(
		albedo_width,
		albedo_height,
		config.texture_max_mip_levels,
		config.texture_mipmaps,
	)
	albedo_bytes := texture_mip_chain_total_bytes(
		albedo_width,
		albedo_height,
		albedo_layers,
		albedo_mip_levels,
	)
	rt_screen_images := max(u64(app.windowWidth), 1) * max(u64(app.windowHeight), 1) * 48
	ui_ssbo := frames * 1024 * 1024 + 16384

	result_flags := slots * size_of(u32)

	coarse_slots := u64(config.coarse_resident_slots)
	coarse_pools := coarse_slots * (
		u64(COARSE_OCCUPANCY_WORDS_PER_SLOT) * size_of(u32) +
		u64(COARSE_CELL_COUNT) * size_of(u16) +
		size_of(CoarseChunkHeader)
	)
	coarse_work_queue := frames * u64(config.coarse_work_queue_slot_words) * size_of(u32)
	coarse_visible_ring := frames * u64(config.coarse_visible_capacity) * size_of(VisibleCoarseChunk)
	coarse_jobs := u64(COARSE_BATCHES_IN_FLIGHT) * u64(COARSE_CHUNKS_PER_BATCH) * size_of(CoarseGenerationJob)
	coarse_stamp_rings := u64(COARSE_BATCHES_IN_FLIGHT) * (
		u64(COARSE_CHUNKS_PER_BATCH) * size_of(CoarseStampJob) +
		u64(MAX_COARSE_STAMP_CELLS_PER_BATCH) * size_of(u32)
	)

	hiz_width := max(u64(1), (max(u64(app.windowWidth), 1) + 1) / 2)
	hiz_height := max(u64(1), (max(u64(app.windowHeight), 1) + 1) / 2)
	hiz_mip_levels := texture_mip_chain_level_count(u32(hiz_width), u32(hiz_height), 0, true)
	hiz_pyramid_bytes := texture_mip_chain_total_bytes(u32(hiz_width), u32(hiz_height), 1, hiz_mip_levels)
	hiz_rejected_full := frames * (
		visible * size_of(u32) +
		u64(config.work_item_capacity) * size_of(u32) +
		3 * u64(WORK_QUEUE_STATE_WORDS) * size_of(u32)
	)
	hiz_rejected_coarse := frames * (
		u64(config.coarse_visible_capacity) * size_of(u32) +
		u64(config.coarse_visible_capacity) * u64(COARSE_REGIONS_PER_CHUNK) * size_of(u32) +
		3 * u64(COARSE_WORK_QUEUE_STATE_WORDS) * size_of(u32)
	)
	hiz_rejected_heavy := frames * (
		visible * size_of(u32) +
		u64(HEAVY_QUEUE_CAPACITY) * size_of(HeavyWorkItem) +
		3 * u64(WORK_QUEUE_STATE_WORDS) * size_of(u32)
	)
	hiz_rejected_total := max(hiz_rejected_full, max(hiz_rejected_coarse, hiz_rejected_heavy))
	hiz_bytes := hiz_pyramid_bytes + hiz_rejected_total

	return pools + light_pool + chunk_grid + light_jobs + emitter_definitions + chunk_emitter_masks +
		entity_light_bytes + edit_rings + mirror_rings + dynamic_ubos +
		work_queue + heavy_work_queue + scratch_bytes + visible_chunks + generation_jobs + stamp_rings + fixed +
		sparse_pools + albedo_bytes + rt_screen_images + ui_ssbo + result_flags +
		coarse_pools + coarse_work_queue + coarse_visible_ring + coarse_jobs + coarse_stamp_rings + hiz_bytes
}

@(private)
config_derive_and_validate :: proc(configuration: ^Config) {
	if configuration.radius_vision < 1 || configuration.radius_vision > 25 {
		config_fatal(
			"streaming.vision = {} fora do intervalo válido 1..25 (limite de formato: visible_index tem 16 bits no item da fila de trabalho, no máximo 65535 visíveis; vision=26 daria {} > 65535)",
			configuration.radius_vision,
			sphere_count(26),
		)
	}
	if configuration.radius_simulation < 1 {
		config_fatal("streaming.simulation = {} deve ser ≥ 1", configuration.radius_simulation)
	}
	if configuration.shadow_distance < 1 {
		config_fatal("streaming.shadow_distance = {} deve ser ≥ 1 (chunk)", configuration.shadow_distance)
	}
	if configuration.light_max_jobs_per_frame < 1 || configuration.light_max_jobs_per_frame > MAX_LIGHT_JOBS_PER_FLUSH {
		config_fatal(
			"lighting.max_jobs_per_frame = {} fora do intervalo válido 1..{} (teto do ring de jobs)",
			configuration.light_max_jobs_per_frame,
			MAX_LIGHT_JOBS_PER_FLUSH,
		)
	}
	if configuration.shadow_distance > configuration.radius_vision {
		config_fatal(
			"streaming.shadow_distance ({}) deve ser ≤ streaming.vision ({}) — a sombra não pode exceder a distância de render",
			configuration.shadow_distance,
			configuration.radius_vision,
		)
	}
	if configuration.path_tracing_radius > 25 {
		config_fatal("lighting.path_tracing_radius = {} fora do intervalo válido 0..25", configuration.path_tracing_radius)
	}
	if configuration.path_tracing_radius > configuration.radius_vision {
		config_fatal(
			"lighting.path_tracing_radius ({}) deve ser ≤ streaming.vision ({})",
			configuration.path_tracing_radius,
			configuration.radius_vision,
		)
	}
	if configuration.radius_generation < configuration.radius_vision {
		config_fatal(
			"streaming.generation ({}) deve ser ≥ streaming.vision ({})",
			configuration.radius_generation,
			configuration.radius_vision,
		)
	}
	if configuration.radius_generation >= configuration.radius_unload {
		config_fatal(
			"streaming.unload ({}) deve ser > streaming.generation ({}) (histerese estrita)",
			configuration.radius_unload,
			configuration.radius_generation,
		)
	}
	if configuration.chunks_per_batch < 1 || configuration.chunks_per_batch > 64 {
		config_fatal("compute.chunks_per_batch = {} fora do intervalo válido 1..64", configuration.chunks_per_batch)
	}
	if configuration.batches_in_flight < 1 || configuration.batches_in_flight > 8 {
		config_fatal("compute.batches_in_flight = {} fora do intervalo válido 1..8", configuration.batches_in_flight)
	}
	if configuration.frames_in_flight < 2 || configuration.frames_in_flight > MAX_FRAMES_IN_FLIGHT {
		config_fatal(
			"sync.frames_in_flight = {} fora do intervalo válido 2..{}",
			configuration.frames_in_flight,
			MAX_FRAMES_IN_FLIGHT,
		)
	}

	if configuration.lod_radius_full < 1 || configuration.lod_radius_full > configuration.radius_vision {
		config_fatal(
			"lod.radius_full ({}) deve ser ≥ 1 e ≤ streaming.vision ({})",
			configuration.lod_radius_full,
			configuration.radius_vision,
		)
	}
	if configuration.lod_radius_coarse <= configuration.lod_radius_full {
		config_fatal(
			"lod.radius_coarse ({}) deve ser > lod.radius_full ({})",
			configuration.lod_radius_coarse,
			configuration.lod_radius_full,
		)
	}
	if configuration.lod_radius_coarse > 25 {
		config_fatal(
			"lod.radius_coarse = {} excede o limite de formato 25 (visible_index coarse tem 16 bits; esfera(26) = {} > 65.535)",
			configuration.lod_radius_coarse,
			sphere_count(26),
		)
	}
	if configuration.lod_radius_coarse_unload <= configuration.lod_radius_coarse {
		config_fatal(
			"lod.radius_coarse_unload ({}) deve ser > lod.radius_coarse ({}) (histerese estrita)",
			configuration.lod_radius_coarse_unload,
			configuration.lod_radius_coarse,
		)
	}
	if configuration.lod_transition_ms > 1000 {
		config_fatal("lod.transition_ms = {} fora do intervalo válido 0..1000", configuration.lod_transition_ms)
	}
	if configuration.lod_hysteresis_half_chunks < 1 || configuration.lod_hysteresis_half_chunks > 4 {
		config_fatal(
			"lod.hysteresis_half_chunks = {} fora do intervalo válido 1..4 (0,5..2,0 chunks)",
			configuration.lod_hysteresis_half_chunks,
		)
	}
	if configuration.texture_anisotropy < TEXTURE_ANISOTROPY_MIN || configuration.texture_anisotropy > TEXTURE_ANISOTROPY_MAX {
		config_fatal(
			"[textures] anisotropy = {} fora do intervalo válido {}..{}",
			configuration.texture_anisotropy,
			TEXTURE_ANISOTROPY_MIN,
			TEXTURE_ANISOTROPY_MAX,
		)
	}
	if !(configuration.texture_lod_bias >= TEXTURE_LOD_BIAS_MIN && configuration.texture_lod_bias <= TEXTURE_LOD_BIAS_MAX) {
		config_fatal(
			"[textures] lod_bias = {} fora do intervalo válido {:.1f}..{:.1f}",
			configuration.texture_lod_bias,
			TEXTURE_LOD_BIAS_MIN,
			TEXTURE_LOD_BIAS_MAX,
		)
	}
	if configuration.texture_max_mip_levels > TEXTURE_MAX_MIP_LEVELS_MAX {
		config_fatal(
			"[textures] max_mip_levels = {} fora do intervalo válido 0..{}",
			configuration.texture_max_mip_levels,
			TEXTURE_MAX_MIP_LEVELS_MAX,
		)
	}
	if configuration.max_light_instances < 64 || configuration.max_light_instances > 65536 {
		config_fatal(
			"[lighting] max_light_instances = {} fora do intervalo válido 64..65536",
			configuration.max_light_instances,
		)
	}

	hysteresis_margin := (configuration.lod_hysteresis_half_chunks + 1) / 2 + 1
	desired_full_vision := max(
		configuration.lod_radius_full + hysteresis_margin,
		max(configuration.radius_simulation, max(configuration.path_tracing_radius, configuration.shadow_distance)),
	)
	configuration.full_radius_vision = min(configuration.radius_vision, desired_full_vision)

	desired_full_generation := max(configuration.full_radius_vision + 1, configuration.path_tracing_radius + 2)
	configuration.full_radius_generation = min(configuration.radius_generation, desired_full_generation)
	if configuration.full_radius_generation < configuration.full_radius_vision {
		configuration.full_radius_generation = configuration.full_radius_vision
	}

	unload_delta := clamp(configuration.radius_unload - configuration.radius_generation, 1, 2)
	configuration.full_radius_unload = min(configuration.radius_unload, configuration.full_radius_generation + unload_delta)
	if configuration.full_radius_unload <= configuration.full_radius_generation {
		configuration.full_radius_unload = configuration.full_radius_generation + 1
	}

	configuration.light_radius = min(
		configuration.full_radius_vision,
		max(configuration.lod_radius_full + 1, configuration.path_tracing_radius + 1),
	)
	configuration.light_unload_radius = min(configuration.full_radius_unload, configuration.light_radius + 1)
	if configuration.light_unload_radius <= configuration.light_radius {
		configuration.light_unload_radius = configuration.light_radius + 1
	}

	visible := sphere_count(configuration.full_radius_vision)
	generation := sphere_count(configuration.full_radius_generation)
	resident := (sphere_count(configuration.full_radius_unload) * 105 + 99) / 100
	light_resident := (sphere_count(configuration.light_unload_radius) * 105 + 99) / 100
	simulation := sphere_count(configuration.radius_simulation)
	scratch := u64(configuration.batches_in_flight) * u64(configuration.chunks_per_batch)

	if visible == 0 || visible > u64(max(u32)) ||
	   generation == 0 || generation > u64(max(u32)) ||
	   simulation == 0 || simulation > u64(max(u32)) ||
	   scratch == 0 || scratch > u64(max(u32)) {
		config_fatal("capacidade derivada excede u32 (overflow); reduza os parâmetros de streaming/compute")
	}
	if resident >= 65535 {
		config_fatal(
			"full_radius_unload = {} produz {} slots residentes, acima do limite de 65534 (0xFFFF reservado para sentinela)",
			configuration.full_radius_unload,
			resident,
		)
	}
	if light_resident >= 65535 {
		config_fatal(
			"light_unload_radius = {} produz {} slots de luz, acima do limite de 65534 (0xFFFF reservado para sentinela)",
			configuration.light_unload_radius,
			light_resident,
		)
	}
	if scratch > 256 {
		config_fatal(
			"scratch_chunks = batches_in_flight ({}) × chunks_per_batch ({}) = {} excede o limite de 256",
			configuration.batches_in_flight,
			configuration.chunks_per_batch,
			scratch,
		)
	}

	work_items := visible * BRICKS_PER_CHUNK
	if work_items > u64(max(u32)) {
		config_fatal("work_item_capacity derivada excede u32 (overflow); reduza streaming.vision")
	}

	pages := (simulation * MIRROR_PAGE_FACTOR_NUMERATOR + MIRROR_PAGE_FACTOR_DENOMINATOR - 1) / MIRROR_PAGE_FACTOR_DENOMINATOR
	ring := next_power_of_two(scratch)
	if ring < 64 do ring = 64

	configuration.visible_capacity = u32(visible)
	configuration.resident_slots = u32(resident)
	configuration.light_resident_slots = u32(light_resident)
	configuration.scratch_chunks = u32(scratch)
	configuration.mirror_pages = u32(pages)
	configuration.mirror_ring_slots = u32(ring)
	configuration.work_item_capacity = u32(work_items)
	configuration.work_queue_slot_words = u32(WORK_QUEUE_STATE_WORDS) + configuration.work_item_capacity

	coarse_visible := sphere_count(configuration.lod_radius_coarse)
	coarse_resident := (sphere_count(configuration.lod_radius_coarse_unload) * 105 + 99) / 100
	if coarse_visible == 0 || coarse_visible > 65535 {
		config_fatal("lod.radius_coarse = {} produz {} visíveis coarse, acima do limite de 65.535", configuration.lod_radius_coarse, coarse_visible)
	}
	if coarse_resident > u64(max(u32)) {
		config_fatal("slots coarse derivados excedem u32; reduza lod.radius_coarse_unload")
	}
	coarse_items := coarse_visible * COARSE_REGIONS_PER_CHUNK
	if coarse_items > u64(max(u32)) {
		config_fatal("itens da fila coarse excedem u32; reduza lod.radius_coarse")
	}
	configuration.coarse_visible_capacity = u32(coarse_visible)
	configuration.coarse_resident_slots = u32(coarse_resident)
	configuration.coarse_work_queue_slot_words = u32(COARSE_WORK_QUEUE_STATE_WORDS) + u32(coarse_items)
}

@(private)
config_fatal :: proc(format: string, arguments: ..any) -> ! {
	log.errorf(format, ..arguments)
	os.exit(1)
}

@(private)
config_log_effective :: proc() {
	log.infof(
		"Config efetiva: visão={} geração={} descarga={} full_efetivo={}/{}/{} luz_efetivo={}/{} pt_raio={} simulação={} sombra={} luz_lote={} lote={}×{} frames={} → visíveis={} slots={} light_slots={} scratch={} páginas_mirror={} ring_mirror={} itens_fila={} | lod: full={} coarse={} coarse_unload={} transição={}ms histerese={}/2 → visíveis_coarse={} slots_coarse={} | [textures]: mipmaps={} filter={} anisotropy={} lod_bias={:.2f} max_mip_levels={} | [occlusion]: hiz={} | [lighting]: direct_restir={} legacy_block_light={} max_light_instances={}",
		config.radius_vision,
		config.radius_generation,
		config.radius_unload,
		config.full_radius_vision,
		config.full_radius_generation,
		config.full_radius_unload,
		config.light_radius,
		config.light_unload_radius,
		config.path_tracing_radius,
		config.radius_simulation,
		config.shadow_distance,
		config.light_max_jobs_per_frame,
		config.chunks_per_batch,
		config.batches_in_flight,
		config.frames_in_flight,
		config.visible_capacity,
		config.resident_slots,
		config.light_resident_slots,
		config.scratch_chunks,
		config.mirror_pages,
		config.mirror_ring_slots,
		config.work_item_capacity,
		config.lod_radius_full,
		config.lod_radius_coarse,
		config.lod_radius_coarse_unload,
		config.lod_transition_ms,
		config.lod_hysteresis_half_chunks,
		config.coarse_visible_capacity,
		config.coarse_resident_slots,
		config.texture_mipmaps,
		texture_filter_name(config.texture_filter),
		config.texture_anisotropy,
		config.texture_lod_bias,
		config.texture_max_mip_levels,
		config.occlusion_hiz,
		config.lighting_direct_restir,
		config.legacy_block_light,
		config.max_light_instances,
	)
}

@(private)
config_parse_ini :: proc(text: string, path: string, configuration: ^Config) {
	section := ""
	lines := strings.split(text, "\n", context.temp_allocator)
	for line_raw, line_index in lines {
		line := strings.trim_space(line_raw)
		if comment_index := strings.index(line, ";"); comment_index >= 0 {
			line = strings.trim_space(line[:comment_index])
		}
		if line == "" do continue

		if line[0] == '[' {
			if len(line) < 2 || line[len(line) - 1] != ']' {
				config_fatal("{}:{}: seção malformada '{}' (esperado [nome])", path, line_index + 1, line)
			}
			section = line[1:len(line) - 1]
			if !is_valid_ini_section(section) {
				log.warnf("{}:{}: seção desconhecida '[{}]'; chaves nela serão ignoradas", path, line_index + 1, section)
			}
			continue
		}

		equals_index := strings.index(line, "=")
		if equals_index < 0 {
			config_fatal("{}:{}: linha malformada '{}' (esperado chave=valor)", path, line_index + 1, line)
		}
		key := strings.trim_space(line[:equals_index])
		value_raw := strings.trim_space(line[equals_index + 1:])

		if !is_valid_ini_section(section) {
			continue
		}

		if section == "occlusion" {
			switch key {
			case "hiz":
				configuration.occlusion_hiz = parse_bool_value(value_raw, path, line_index, "[occlusion] hiz")
			case:
				config_fatal("{}:{}: chave desconhecida '[occlusion] {}' (esperado hiz)", path, line_index + 1, key)
			}
			continue
		}

		if section == "assets" {
			switch key {
			case "pack":
				if value_raw == "" {
					config_fatal("{}:{}: '[assets] pack' não pode ser vazio", path, line_index + 1)
				}
				if len(value_raw) > len(config_pack_path_storage) {
					config_fatal("{}:{}: '[assets] pack' excede {} bytes", path, line_index + 1, len(config_pack_path_storage))
				}
				copy(config_pack_path_storage[:], value_raw)
				configuration.pack_path = string(config_pack_path_storage[:len(value_raw)])
			case:
				log.warnf("{}:{}: chave desconhecida '[assets] {}'; ignorada", path, line_index + 1, key)
			}
			continue
		}

		if section == "textures" {
			switch key {
			case "mipmaps":
				configuration.texture_mipmaps = parse_bool_value(value_raw, path, line_index, "[textures] mipmaps")
			case "filter":
				switch value_raw {
				case "trilinear":
					configuration.texture_filter = .TRILINEAR
				case "nearest_mip_linear":
					configuration.texture_filter = .NEAREST_MIP_LINEAR
				case "nearest":
					configuration.texture_filter = .NEAREST
				case:
					config_fatal(
						"{}:{}: valor malformado '{}' para '[textures] filter' (esperado trilinear, nearest_mip_linear ou nearest)",
						path, line_index + 1, value_raw,
					)
				}
			case "anisotropy":
				parsed_value, parse_ok := strconv.parse_u64(value_raw, 10)
				if !parse_ok || parsed_value > u64(max(u32)) {
					config_fatal(
						"{}:{}: valor malformado '{}' para '[textures] anisotropy' (esperado inteiro entre 1 e 16)",
						path, line_index + 1, value_raw,
					)
				}
				configuration.texture_anisotropy = u32(parsed_value)
			case "lod_bias":
				parsed_bias, parse_ok := strconv.parse_f32(value_raw)
				if !parse_ok {
					config_fatal(
						"{}:{}: valor malformado '{}' para '[textures] lod_bias' (esperado número real entre -2.0 e 2.0)",
						path, line_index + 1, value_raw,
					)
				}
				configuration.texture_lod_bias = parsed_bias
			case "max_mip_levels":
				parsed_value, parse_ok := strconv.parse_u64(value_raw, 10)
				if !parse_ok || parsed_value > u64(max(u32)) {
					config_fatal(
						"{}:{}: valor malformado '{}' para '[textures] max_mip_levels' (esperado inteiro entre 0 e 9)",
						path, line_index + 1, value_raw,
					)
				}
				configuration.texture_max_mip_levels = u32(parsed_value)
			case:
				log.warnf("{}:{}: chave desconhecida '[textures] {}'; ignorada", path, line_index + 1, key)
			}
			continue
		}

		if section == "lighting" {
			if key == "direct_restir" {
				configuration.lighting_direct_restir = parse_bool_value(value_raw, path, line_index, "[lighting] direct_restir")
				continue
			}
			if key == "legacy_block_light" {
				configuration.legacy_block_light = parse_bool_value(value_raw, path, line_index, "[lighting] legacy_block_light")
				continue
			}
		}

		destination_field: ^u32
		full_key := strings.concatenate({section, ".", key}, context.temp_allocator)
		switch full_key {
		case "streaming.vision":
			destination_field = &configuration.radius_vision
		case "streaming.generation":
			destination_field = &configuration.radius_generation
		case "streaming.unload":
			destination_field = &configuration.radius_unload
		case "streaming.simulation":
			destination_field = &configuration.radius_simulation
		case "streaming.shadow_distance":
			destination_field = &configuration.shadow_distance
		case "lighting.max_jobs_per_frame":
			destination_field = &configuration.light_max_jobs_per_frame
		case "lighting.path_tracing_radius":
			destination_field = &configuration.path_tracing_radius
		case "lighting.max_light_instances":
			destination_field = &configuration.max_light_instances
		case "lod.radius_full":
			destination_field = &configuration.lod_radius_full
		case "lod.radius_coarse":
			destination_field = &configuration.lod_radius_coarse
		case "lod.radius_coarse_unload":
			destination_field = &configuration.lod_radius_coarse_unload
		case "lod.transition_ms":
			destination_field = &configuration.lod_transition_ms
		case "lod.hysteresis_half_chunks":
			destination_field = &configuration.lod_hysteresis_half_chunks
		case "compute.chunks_per_batch":
			destination_field = &configuration.chunks_per_batch
		case "compute.batches_in_flight":
			destination_field = &configuration.batches_in_flight
		case "sync.frames_in_flight":
			destination_field = &configuration.frames_in_flight
		case:
			log.warnf("{}:{}: chave desconhecida '[{}] {}'; ignorada", path, line_index + 1, section, key)
			continue
		}

		parsed_value, parse_ok := strconv.parse_u64(value_raw, 10)
		if !parse_ok || parsed_value > u64(max(u32)) {
			config_fatal(
				"{}:{}: valor malformado '{}' para '{}' (esperado inteiro de 32 bits não negativo)",
				path, line_index + 1, value_raw, full_key,
			)
		}
		destination_field^ = u32(parsed_value)
	}
}

@(private="file")
is_valid_ini_section :: proc "contextless" (section: string) -> bool {
	return section == "streaming" ||
		section == "compute" ||
		section == "sync" ||
		section == "lod" ||
		section == "lighting" ||
		section == "textures" ||
		section == "occlusion" ||
		section == "assets"
}

@(private="file")
parse_bool_value :: proc(value_raw: string, path: string, line_index: int, key_label: string) -> bool {
	if value_raw == "true" {
		return true
	}
	if value_raw == "false" {
		return false
	}
	config_fatal(
		"{}:{}: valor malformado '{}' para '{}' (esperado true ou false)",
		path, line_index + 1, value_raw, key_label,
	)
}

@(private="file")
texture_filter_name :: proc "contextless" (filter: Texture_Filter_Mode) -> string {
	switch filter {
	case .TRILINEAR:
		return "trilinear"
	case .NEAREST_MIP_LINEAR:
		return "nearest_mip_linear"
	case .NEAREST:
		return "nearest"
	}
	return "trilinear"
}

@(private)
sphere_count :: proc "contextless" (radius: u32) -> u64 {
	radius_i64 := i64(radius)
	count: u64 = 0
	for x in -radius_i64 ..= radius_i64 {
		for y in -radius_i64 ..= radius_i64 {
			for z in -radius_i64 ..= radius_i64 {
				if x * x + y * y + z * z <= radius_i64 * radius_i64 {
					count += 1
				}
			}
		}
	}
	return count
}

@(private)
next_power_of_two :: proc "contextless" (value: u64) -> u64 {
	power_of_two: u64 = 1
	for power_of_two < value {
		power_of_two *= 2
	}
	return power_of_two
}
