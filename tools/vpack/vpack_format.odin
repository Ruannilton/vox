package vpack

import "core:fmt"
import "core:hash"
import "core:mem"
import "core:slice"
import "core:strings"

VPACK_SECTION_COUNT :: 57

VpackSectionId :: enum u32 {
	MOD_MANIFESTS             = 0,
	BLOCK_NAMES               = 1,
	BLOCK_REGISTRY            = 2,
	BLOCK_PHYSICS             = 3,
	MESH_TEMPLATES            = 4,
	HEAVY_TEMPLATES           = 5,
	TEMPLATE_MESHLETS         = 6,
	TEMPLATE_VERTICES         = 7,
	TEMPLATE_COLORS           = 8,
	TEMPLATE_TRIANGLES        = 9,
	TEMPLATE_UVS              = 10,
	SPARSE_DESCRIPTORS        = 11,
	SPARSE_BITMASKS           = 12,
	SPARSE_PALETTES           = 13,
	SPARSE_COLORS             = 14,
	LIGHT_EMITTERS            = 15,
	BIOME_GLOBALS             = 16,
	BIOME_DEFINITIONS         = 17,
	BIOME_NOISE_LAYERS        = 18,
	TEXTURE_MIPS_RGBA8        = 19,
	STRUCTURE_DEFINITIONS     = 20,
	STRUCTURE_NAMES           = 21,
	STRUCTURE_HANDLERS        = 22,
	STRUCTURE_VOXELS          = 23,
	STRUCTURE_PALETTE_ENTRIES = 24,
	STRUCTURE_PARAMS          = 25,
	BIOME_STRUCTURES          = 26,
	WASM_MODULES              = 27,
	WORLDGEN_MODULES          = 28,
	WORLDGEN_CONFIG           = 29,
	BIOME_GENERATORS          = 30,
	BIOME_CUSTOM_PARAMS       = 31,
	WORLDGEN_GRAPHS           = 32,
	BLOCK_BEHAVIORS           = 33,
	ECS_WASM_MODULES          = 34,
	BLOCK_TAGS                = 35,
	MOB_SPECIES               = 36,
	MOB_RIGS                  = 37,
	BLOCKBENCH_MODELS         = 38,
	ENTITY_PREFABS            = 39,
	MOB_TAGS                  = 40,
	STRUCTURE_TAGS            = 41,
	BLOCK_RULES               = 42,
	WORLD_TICKERS             = 43,
	FLUID_NAMES               = 44,
	FLUID_DEFINITIONS         = 45,
	WFC_RULES                 = 46,
	VEGETATION_RULES          = 47,
	BIOME_NAMES               = 48,
	BIOME_PROPERTIES          = 49,
	PARTICLE_EFFECTS          = 50,
	STRUCTURE_PROPERTIES      = 51,
	UI_SCREENS                = 52,
	UI_STYLES                 = 53,
	UI_PATCHES                = 54,
	UI_TEXTURES               = 55,
	UI_FONTS                  = 56,
}

VpackSection :: struct #packed {
	offset: u64,
	size:   u64,
}

VpackHeader :: struct #packed {
	magic:                      [4]u8,
	version:                    u32,
	flags:                      u32,
	payload_crc32:              u32,
	total_size:                 u64,
	mod_count:                  u32,
	block_count:                u32,
	template_count:             u32,
	heavy_template_count:       u32,
	meshlet_count:              u32,
	vertex_count:               u32,
	triangle_count:             u32,
	uv_count:                   u32,
	sparse_bitmask_word_count:  u32,
	sparse_palette_count:       u32,
	sparse_color_count:         u32,
	emitter_count:              u32,
	biome_count:                u32,
	biome_layer_count:          u32,
	structure_count:            u32,
	structure_voxel_count:      u32,
	structure_palette_count:    u32,
	structure_param_count:      u32,
	biome_structure_count:      u32,
	wasm_module_count:          u32,
	worldgen_module_count:      u32,
	worldgen_graph_count:       u32,
	ecs_wasm_module_count:      u32,
	block_tag_count:            u32,
	mob_species_count:          u32,
	mob_rig_count:              u32,
	blockbench_model_count:     u32,
	entity_prefab_count:        u32,
	mob_tag_count:              u32,
	structure_tag_count:        u32,
	block_rule_count:           u32,
	world_ticker_count:         u32,
	fluid_count:                u32,
	wfc_rules_count:            u32,
	vegetation_rule_count:      u32,
	particle_effect_count:      u32,
	ui_screen_count:            u32,
	ui_style_count:             u32,
	ui_patch_count:             u32,
	ui_texture_count:           u32,
	ui_font_count:              u32,
	texture_width:              u32,
	texture_height:             u32,
	texture_layers:             u32,
	texture_mip_levels:         u32,
	texture_total_bytes:        u64,
	texture_mip_levels_info:    [TEXTURE_MIP_LEVELS_CAP]Texture_Mip_Level_Info,
	sections:                   [VPACK_SECTION_COUNT]VpackSection,
}

VpackModInfo :: struct {
	mod_id:      string,
	mod_version: string,
}

VpackStringPair :: struct {
	key:   string,
	value: string,
}

VpackBinaryEntry :: struct {
	name: string,
	data: []u8,
}

VpackData :: struct {
	mods:                      []VpackModInfo,
	block_names:               []string,
	block_registry:            []BlockDefinition,
	block_physics:             []PhysicsDefinition,
	block_behaviors:           []BlockBehaviorDefinition,
	mesh_templates:            []MeshTemplate,
	heavy_templates:           []HeavyTemplate,
	template_meshlets:         []TemplateMeshlet,
	template_vertices:         [][4]f32,
	template_colors:           []u32,
	template_triangles:        []u32,
	template_uvs:              [][2]f32,
	sparse_descriptors:        []SparseTemplateDescriptor,
	sparse_bitmasks:           []u32,
	sparse_palettes:           []u32,
	sparse_colors:             []u8,
	emitter_definitions:       []LightEmitterDefinition,
	biome_globals:             BiomeGlobals,
	biome_definitions:         []BiomeDefinition,
	biome_noise_layers:        []BiomeNoiseLayer,
	texture_mip_chain:         Texture_Mip_Chain,
	structure_definitions:     []StructureDefinition,
	structure_names:           []string,
	structure_handlers:        []string,
	structure_voxels:          []u32,
	structure_palette_entries: []StructurePaletteEntry,
	structure_params:          []StructureParam,
	biome_structures:          []BiomeStructureEntry,
	wasm_modules:              []VpackWasmModule,
	worldgen_modules:          []VpackWorldgenModule,
	worldgen_config:           VpackWorldgenConfig,
	biome_generators:          []string,
	biome_custom_params:       []u8,
	worldgen_graphs:           []VpackWorldgenGraph,
	ecs_wasm_modules:          []VpackEcsWasmModule,
	block_tags:                []VpackStringPair,
	mob_species:               []VpackStringPair,
	mob_rigs:                  []VpackStringPair,
	blockbench_models:         []VpackStringPair,
	entity_prefabs:            []VpackEntityPrefab,
	mob_tags:                  []VpackStringPair,
	structure_tags:            []VpackStringPair,
	block_rules:               []VpackStringPair,
	world_tickers:             []VpackStringPair,
	fluid_names:               []string,
	fluid_definitions:         []FluidDefinition,
	wfc_rules:                 []VpackStringPair,
	vegetation_rules:          []VpackStringPair,
	biome_names:               []string,
	biome_properties:          []VpackStringPair,
	particle_effects:          []VpackStringPair,
	structure_properties:      []VpackStringPair,
	ui_screens:                []VpackStringPair,
	ui_styles:                 []VpackStringPair,
	ui_patches:                []VpackStringPair,
	ui_textures:               []VpackBinaryEntry,
	ui_fonts:                  []VpackBinaryEntry,
}

#assert(size_of(VpackSection) == 16)
#assert(size_of(VpackHeader) == 1340)

vpack_encode :: proc(data: ^VpackData, allocator := context.allocator) -> (bytes: []u8, error_message: string) {
	if len(data.block_registry) == 0 || len(data.block_registry) > MAX_BLOCK_ID + 1 {
		return nil, fmt.tprintf("vpack_encode: block_count inválido ({})", len(data.block_registry))
	}
	if len(data.block_physics) != len(data.block_registry) {
		return nil, "vpack_encode: block_physics deve ter mesmo tamanho que block_registry"
	}
	if len(data.block_names) != len(data.block_registry) {
		return nil, "vpack_encode: block_names deve ter mesmo tamanho que block_registry"
	}
	if len(data.sparse_descriptors) != len(data.mesh_templates) {
		return nil, "vpack_encode: sparse_descriptors deve ter mesmo tamanho que mesh_templates"
	}
	if len(data.template_colors) != len(data.template_vertices) {
		return nil, "vpack_encode: template_colors deve ter mesmo tamanho que template_vertices"
	}
	if len(data.structure_names) != len(data.structure_definitions) {
		return nil, "vpack_encode: structure_names deve ter mesmo tamanho que structure_definitions"
	}
	if len(data.structure_handlers) != len(data.structure_definitions) {
		return nil, "vpack_encode: structure_handlers deve ter mesmo tamanho que structure_definitions"
	}

	if len(data.biome_properties) != 0 && len(data.biome_properties) != len(data.biome_definitions) {
		return nil, "vpack_encode: biome_properties deve ter mesmo tamanho que biome_definitions"
	}

	mod_manifests_bytes := encode_mod_manifests(data.mods, context.temp_allocator)
	block_names_bytes := encode_string_table(data.block_names, context.temp_allocator)
	structure_names_bytes := encode_string_table(data.structure_names, context.temp_allocator)
	structure_handlers_bytes := encode_string_table(data.structure_handlers, context.temp_allocator)
	wasm_modules_bytes, wasm_err := encode_wasm_modules(data.wasm_modules, context.temp_allocator)
	if wasm_err != "" {
		return nil, wasm_err
	}
	ecs_wasm_modules_bytes, ecs_wasm_err := encode_ecs_wasm_modules(data.ecs_wasm_modules, context.temp_allocator)
	if ecs_wasm_err != "" {
		return nil, ecs_wasm_err
	}
	worldgen_modules_bytes := encode_worldgen_modules(data.worldgen_modules, context.temp_allocator)
	worldgen_graphs_bytes := encode_worldgen_graphs(data.worldgen_graphs, context.temp_allocator)
	worldgen_config_strings := [2]string{
		data.worldgen_config.pipeline_name,
		data.worldgen_config.default_biome_generator,
	}
	worldgen_config_bytes := encode_string_table(worldgen_config_strings[:], context.temp_allocator)
	biome_generators_slice := data.biome_generators
	if len(biome_generators_slice) == 0 && len(data.biome_definitions) > 0 {
		biome_generators_slice = make([]string, len(data.biome_definitions), context.temp_allocator)
	}
	biome_generators_bytes := encode_string_table(biome_generators_slice, context.temp_allocator)
	biome_names_slice := data.biome_names
	if len(biome_names_slice) == 0 && len(data.biome_definitions) > 0 {
		biome_names_slice = make([]string, len(data.biome_definitions), context.temp_allocator)
	}
	biome_names_bytes := encode_string_table(biome_names_slice, context.temp_allocator)

	section_payloads: [VPACK_SECTION_COUNT][]u8
	section_payloads[VpackSectionId.MOD_MANIFESTS] = mod_manifests_bytes
	section_payloads[VpackSectionId.BLOCK_NAMES] = block_names_bytes
	section_payloads[VpackSectionId.BLOCK_REGISTRY] = slice.to_bytes(data.block_registry)
	section_payloads[VpackSectionId.BLOCK_PHYSICS] = slice.to_bytes(data.block_physics)
	section_payloads[VpackSectionId.MESH_TEMPLATES] = slice.to_bytes(data.mesh_templates)
	section_payloads[VpackSectionId.HEAVY_TEMPLATES] = slice.to_bytes(data.heavy_templates)
	section_payloads[VpackSectionId.TEMPLATE_MESHLETS] = slice.to_bytes(data.template_meshlets)
	section_payloads[VpackSectionId.TEMPLATE_VERTICES] = slice.to_bytes(data.template_vertices)
	section_payloads[VpackSectionId.TEMPLATE_COLORS] = slice.to_bytes(data.template_colors)
	section_payloads[VpackSectionId.TEMPLATE_TRIANGLES] = slice.to_bytes(data.template_triangles)
	section_payloads[VpackSectionId.TEMPLATE_UVS] = slice.to_bytes(data.template_uvs)
	section_payloads[VpackSectionId.SPARSE_DESCRIPTORS] = slice.to_bytes(data.sparse_descriptors)
	section_payloads[VpackSectionId.SPARSE_BITMASKS] = slice.to_bytes(data.sparse_bitmasks)
	section_payloads[VpackSectionId.SPARSE_PALETTES] = slice.to_bytes(data.sparse_palettes)
	section_payloads[VpackSectionId.SPARSE_COLORS] = data.sparse_colors
	section_payloads[VpackSectionId.LIGHT_EMITTERS] = slice.to_bytes(data.emitter_definitions)
	biome_globals_copy := data.biome_globals
	section_payloads[VpackSectionId.BIOME_GLOBALS] = slice.bytes_from_ptr(&biome_globals_copy, size_of(BiomeGlobals))
	section_payloads[VpackSectionId.BIOME_DEFINITIONS] = slice.to_bytes(data.biome_definitions)
	section_payloads[VpackSectionId.BIOME_NOISE_LAYERS] = slice.to_bytes(data.biome_noise_layers)
	section_payloads[VpackSectionId.TEXTURE_MIPS_RGBA8] = data.texture_mip_chain.pixels
	section_payloads[VpackSectionId.STRUCTURE_DEFINITIONS] = slice.to_bytes(data.structure_definitions)
	section_payloads[VpackSectionId.STRUCTURE_NAMES] = structure_names_bytes
	section_payloads[VpackSectionId.STRUCTURE_HANDLERS] = structure_handlers_bytes
	section_payloads[VpackSectionId.STRUCTURE_VOXELS] = slice.to_bytes(data.structure_voxels)
	section_payloads[VpackSectionId.STRUCTURE_PALETTE_ENTRIES] = slice.to_bytes(data.structure_palette_entries)
	section_payloads[VpackSectionId.STRUCTURE_PARAMS] = slice.to_bytes(data.structure_params)
	section_payloads[VpackSectionId.BIOME_STRUCTURES] = slice.to_bytes(data.biome_structures)
	section_payloads[VpackSectionId.WASM_MODULES] = wasm_modules_bytes
	section_payloads[VpackSectionId.WORLDGEN_MODULES] = worldgen_modules_bytes
	section_payloads[VpackSectionId.WORLDGEN_CONFIG] = worldgen_config_bytes
	section_payloads[VpackSectionId.BIOME_GENERATORS] = biome_generators_bytes
	section_payloads[VpackSectionId.BIOME_CUSTOM_PARAMS] = data.biome_custom_params
	section_payloads[VpackSectionId.WORLDGEN_GRAPHS] = worldgen_graphs_bytes
	block_behaviors_slice := data.block_behaviors
	if len(block_behaviors_slice) == 0 {
		block_behaviors_slice = make([]BlockBehaviorDefinition, len(data.block_registry), context.temp_allocator)
	}
	section_payloads[VpackSectionId.BLOCK_BEHAVIORS] = slice.to_bytes(block_behaviors_slice)
	section_payloads[VpackSectionId.ECS_WASM_MODULES] = ecs_wasm_modules_bytes
	section_payloads[VpackSectionId.BLOCK_TAGS] = encode_string_pairs(data.block_tags, context.temp_allocator)
	section_payloads[VpackSectionId.MOB_SPECIES] = encode_string_pairs(data.mob_species, context.temp_allocator)
	section_payloads[VpackSectionId.MOB_RIGS] = encode_string_pairs(data.mob_rigs, context.temp_allocator)
	section_payloads[VpackSectionId.BLOCKBENCH_MODELS] = encode_string_pairs(data.blockbench_models, context.temp_allocator)
	section_payloads[VpackSectionId.ENTITY_PREFABS] = encode_entity_prefabs(data.entity_prefabs, context.temp_allocator)
	section_payloads[VpackSectionId.MOB_TAGS] = encode_string_pairs(data.mob_tags, context.temp_allocator)
	section_payloads[VpackSectionId.STRUCTURE_TAGS] = encode_string_pairs(data.structure_tags, context.temp_allocator)
	section_payloads[VpackSectionId.BLOCK_RULES] = encode_string_pairs(data.block_rules, context.temp_allocator)
	section_payloads[VpackSectionId.WORLD_TICKERS] = encode_string_pairs(data.world_tickers, context.temp_allocator)
	section_payloads[VpackSectionId.FLUID_NAMES] = encode_string_table(data.fluid_names, context.temp_allocator)
	section_payloads[VpackSectionId.FLUID_DEFINITIONS] = slice.to_bytes(data.fluid_definitions)
	section_payloads[VpackSectionId.WFC_RULES] = encode_string_pairs(data.wfc_rules, context.temp_allocator)
	section_payloads[VpackSectionId.VEGETATION_RULES] = encode_string_pairs(data.vegetation_rules, context.temp_allocator)
	section_payloads[VpackSectionId.BIOME_NAMES] = biome_names_bytes
	biome_properties := data.biome_properties
	if len(biome_properties) == 0 {
		biome_properties = make([]VpackStringPair, len(data.biome_definitions), context.temp_allocator)
	}
	section_payloads[VpackSectionId.BIOME_PROPERTIES] = encode_string_pairs(biome_properties, context.temp_allocator)
	section_payloads[VpackSectionId.PARTICLE_EFFECTS] = encode_string_pairs(data.particle_effects, context.temp_allocator)
	structure_properties := data.structure_properties
	if len(structure_properties) == 0 {
		structure_properties = make([]VpackStringPair, len(data.structure_definitions), context.temp_allocator)
	}
	section_payloads[VpackSectionId.STRUCTURE_PROPERTIES] = encode_string_pairs(structure_properties, context.temp_allocator)
	section_payloads[VpackSectionId.UI_SCREENS] = encode_string_pairs(data.ui_screens, context.temp_allocator)
	section_payloads[VpackSectionId.UI_STYLES] = encode_string_pairs(data.ui_styles, context.temp_allocator)
	section_payloads[VpackSectionId.UI_PATCHES] = encode_string_pairs(data.ui_patches, context.temp_allocator)
	section_payloads[VpackSectionId.UI_TEXTURES] = encode_binary_entries(data.ui_textures, context.temp_allocator)
	section_payloads[VpackSectionId.UI_FONTS] = encode_binary_entries(data.ui_fonts, context.temp_allocator)

	header := VpackHeader {
		magic                     = VPCK_MAGIC,
		version                   = VPCK_VERSION,
		flags                     = 0,
		payload_crc32             = 0,
		mod_count                 = u32(len(data.mods)),
		block_count               = u32(len(data.block_registry)),
		template_count            = u32(len(data.mesh_templates)),
		heavy_template_count      = u32(len(data.heavy_templates)),
		meshlet_count             = u32(len(data.template_meshlets)),
		vertex_count              = u32(len(data.template_vertices)),
		triangle_count            = u32(len(data.template_triangles)),
		uv_count                  = u32(len(data.template_uvs)),
		sparse_bitmask_word_count = u32(len(data.sparse_bitmasks)),
		sparse_palette_count      = u32(len(data.sparse_palettes)),
		sparse_color_count        = u32(len(data.sparse_colors)),
		emitter_count             = u32(len(data.emitter_definitions)),
		biome_count               = u32(len(data.biome_definitions)),
		biome_layer_count         = u32(len(data.biome_noise_layers)),
		structure_count           = u32(len(data.structure_definitions)),
		structure_voxel_count     = u32(len(data.structure_voxels)),
		structure_palette_count   = u32(len(data.structure_palette_entries)),
		structure_param_count     = u32(len(data.structure_params)),
		biome_structure_count     = u32(len(data.biome_structures)),
		wasm_module_count         = u32(len(data.wasm_modules)),
		worldgen_module_count     = u32(len(data.worldgen_modules)),
		worldgen_graph_count      = u32(len(data.worldgen_graphs)),
		ecs_wasm_module_count     = u32(len(data.ecs_wasm_modules)),
		block_tag_count           = u32(len(data.block_tags)),
		mob_species_count         = u32(len(data.mob_species)),
		mob_rig_count             = u32(len(data.mob_rigs)),
		blockbench_model_count    = u32(len(data.blockbench_models)),
		entity_prefab_count       = u32(len(data.entity_prefabs)),
		mob_tag_count             = u32(len(data.mob_tags)),
		structure_tag_count       = u32(len(data.structure_tags)),
		block_rule_count          = u32(len(data.block_rules)),
		world_ticker_count        = u32(len(data.world_tickers)),
		fluid_count               = u32(len(data.fluid_definitions)),
		wfc_rules_count           = u32(len(data.wfc_rules)),
		vegetation_rule_count     = u32(len(data.vegetation_rules)),
		particle_effect_count     = u32(len(data.particle_effects)),
		ui_screen_count           = u32(len(data.ui_screens)),
		ui_style_count            = u32(len(data.ui_styles)),
		ui_patch_count            = u32(len(data.ui_patches)),
		ui_texture_count          = u32(len(data.ui_textures)),
		ui_font_count             = u32(len(data.ui_fonts)),
		texture_width             = data.texture_mip_chain.width,
		texture_height            = data.texture_mip_chain.height,
		texture_layers            = data.texture_mip_chain.layers,
		texture_mip_levels        = data.texture_mip_chain.level_count,
		texture_total_bytes       = data.texture_mip_chain.total_bytes,
		texture_mip_levels_info   = data.texture_mip_chain.levels,
	}

	cursor := align_up_16(u64(size_of(VpackHeader)))
	for section_index in 0 ..< VPACK_SECTION_COUNT {
		payload := section_payloads[section_index]
		header.sections[section_index] = VpackSection {
			offset = cursor,
			size   = u64(len(payload)),
		}
		cursor = align_up_16(cursor + u64(len(payload)))
	}
	header.total_size = cursor

	output := make([]u8, int(cursor), allocator)
	for section_index in 0 ..< VPACK_SECTION_COUNT {
		payload := section_payloads[section_index]
		if len(payload) > 0 {
			section_info := header.sections[section_index]
			mem.copy(raw_data(output[section_info.offset:]), raw_data(payload), len(payload))
		}
	}

	header_bytes := slice.bytes_from_ptr(&header, size_of(VpackHeader))
	mem.copy(raw_data(output), raw_data(header_bytes), size_of(VpackHeader))
	header.payload_crc32 = hash.crc32(output[size_of(VpackHeader):])
	mem.copy(raw_data(output), &header, size_of(VpackHeader))

	return output, ""
}

vpack_decode :: proc(
	raw_data_bytes: []u8,
	allocator := context.allocator,
) -> (data: VpackData, error_message: string) {
	if len(raw_data_bytes) < size_of(VpackHeader) {
		return {}, "arquivo .vpack truncado (menor que o header)"
	}

	header: VpackHeader
	mem.copy(&header, raw_data(raw_data_bytes), size_of(VpackHeader))
	if header.magic != VPCK_MAGIC {
		return {}, fmt.tprintf("magic .vpack inválido: '{}'", string(header.magic[:]))
	}
	if header.version != VPCK_VERSION {
		return {}, fmt.tprintf("versão .vpack não suportada: {} (esperado {})", header.version, VPCK_VERSION)
	}
	if header.total_size != u64(len(raw_data_bytes)) {
		return {}, fmt.tprintf("tamanho .vpack divergente: arquivo={} header={}", len(raw_data_bytes), header.total_size)
	}

	computed_crc := hash.crc32(raw_data_bytes[size_of(VpackHeader):])
	if computed_crc != header.payload_crc32 {
		return {}, fmt.tprintf("CRC32 .vpack inválido: calculado=0x%08X esperado=0x%08X", computed_crc, header.payload_crc32)
	}

	if header.block_count == 0 || header.block_count > MAX_BLOCK_ID + 1 {
		return {}, fmt.tprintf("block_count inválido no .vpack: {}", header.block_count)
	}
	if header.texture_mip_levels > TEXTURE_MIP_LEVELS_CAP {
		return {}, fmt.tprintf("texture_mip_levels inválido no .vpack: {}", header.texture_mip_levels)
	}

	for section_info, section_index in header.sections {
		if !range_within_bounds(section_info.offset, section_info.size, header.total_size) {
			return {}, fmt.tprintf("seção {} fora dos limites do .vpack", section_index)
		}
	}

	validate_section_size :: proc(header: ^VpackHeader, section_id: VpackSectionId, expected_bytes: u64) -> bool {
		return header.sections[section_id].size == expected_bytes
	}

	if !validate_section_size(&header, .BLOCK_REGISTRY, u64(header.block_count) * size_of(BlockDefinition)) ||
	   !validate_section_size(&header, .BLOCK_PHYSICS, u64(header.block_count) * size_of(PhysicsDefinition)) ||
	   !validate_section_size(&header, .MESH_TEMPLATES, u64(header.template_count) * size_of(MeshTemplate)) ||
	   !validate_section_size(&header, .HEAVY_TEMPLATES, u64(header.heavy_template_count) * size_of(HeavyTemplate)) ||
	   !validate_section_size(&header, .TEMPLATE_MESHLETS, u64(header.meshlet_count) * size_of(TemplateMeshlet)) ||
	   !validate_section_size(&header, .TEMPLATE_VERTICES, u64(header.vertex_count) * size_of([4]f32)) ||
	   !validate_section_size(&header, .TEMPLATE_COLORS, u64(header.vertex_count) * size_of(u32)) ||
	   !validate_section_size(&header, .TEMPLATE_TRIANGLES, u64(header.triangle_count) * size_of(u32)) ||
	   !validate_section_size(&header, .TEMPLATE_UVS, u64(header.uv_count) * size_of([2]f32)) ||
	   !validate_section_size(&header, .SPARSE_DESCRIPTORS, u64(header.template_count) * size_of(SparseTemplateDescriptor)) ||
	   !validate_section_size(&header, .SPARSE_BITMASKS, u64(header.sparse_bitmask_word_count) * size_of(u32)) ||
	   !validate_section_size(&header, .SPARSE_PALETTES, u64(header.sparse_palette_count) * size_of(u32)) ||
	   !validate_section_size(&header, .SPARSE_COLORS, u64(header.sparse_color_count) * size_of(u8)) ||
	   !validate_section_size(&header, .LIGHT_EMITTERS, u64(header.emitter_count) * size_of(LightEmitterDefinition)) ||
	   !validate_section_size(&header, .BIOME_GLOBALS, size_of(BiomeGlobals)) ||
	   !validate_section_size(&header, .BIOME_DEFINITIONS, u64(header.biome_count) * size_of(BiomeDefinition)) ||
	   !validate_section_size(&header, .BIOME_NOISE_LAYERS, u64(header.biome_layer_count) * size_of(BiomeNoiseLayer)) ||
	   !validate_section_size(&header, .TEXTURE_MIPS_RGBA8, header.texture_total_bytes) ||
	   !validate_section_size(&header, .STRUCTURE_DEFINITIONS, u64(header.structure_count) * size_of(StructureDefinition)) ||
	   !validate_section_size(&header, .STRUCTURE_VOXELS, u64(header.structure_voxel_count) * size_of(u32)) ||
	   !validate_section_size(&header, .STRUCTURE_PALETTE_ENTRIES, u64(header.structure_palette_count) * size_of(StructurePaletteEntry)) ||
	   !validate_section_size(&header, .STRUCTURE_PARAMS, u64(header.structure_param_count) * size_of(StructureParam)) ||
	   !validate_section_size(&header, .BIOME_STRUCTURES, u64(header.biome_structure_count) * size_of(BiomeStructureEntry)) ||
	   !validate_section_size(&header, .BLOCK_BEHAVIORS, u64(header.block_count) * size_of(BlockBehaviorDefinition)) {
		return {}, "tamanho de seção inconsistente com os contadores do header .vpack"
	}

	section_bytes :: proc(raw_bytes: []u8, header: ^VpackHeader, section_id: VpackSectionId) -> []u8 {
		section_info := header.sections[section_id]
		return raw_bytes[section_info.offset : section_info.offset + section_info.size]
	}

	mods, mods_err := decode_mod_manifests(section_bytes(raw_data_bytes, &header, .MOD_MANIFESTS), int(header.mod_count), allocator)
	if mods_err != "" {
		return {}, mods_err
	}

	block_names, names_err := decode_string_table(section_bytes(raw_data_bytes, &header, .BLOCK_NAMES), int(header.block_count), allocator)
	if names_err != "" {
		for mod_info in mods {
			delete(mod_info.mod_id, allocator)
			delete(mod_info.mod_version, allocator)
		}
		delete(mods, allocator)
		return {}, names_err
	}

	structure_names, structure_names_err := decode_string_table(section_bytes(raw_data_bytes, &header, .STRUCTURE_NAMES), int(header.structure_count), allocator)
	if structure_names_err != "" {
		for name in block_names {
			if name != "" do delete(name, allocator)
		}
		delete(block_names, allocator)
		for mod_info in mods {
			delete(mod_info.mod_id, allocator)
			delete(mod_info.mod_version, allocator)
		}
		delete(mods, allocator)
		return {}, structure_names_err
	}

	structure_handlers, structure_handlers_err := decode_string_table(section_bytes(raw_data_bytes, &header, .STRUCTURE_HANDLERS), int(header.structure_count), allocator)
	if structure_handlers_err != "" {
		for name in structure_names {
			if name != "" do delete(name, allocator)
		}
		delete(structure_names, allocator)
		for name in block_names {
			if name != "" do delete(name, allocator)
		}
		delete(block_names, allocator)
		for mod_info in mods {
			delete(mod_info.mod_id, allocator)
			delete(mod_info.mod_version, allocator)
		}
		delete(mods, allocator)
		return {}, structure_handlers_err
	}

	wasm_modules, wasm_modules_err := decode_wasm_modules(section_bytes(raw_data_bytes, &header, .WASM_MODULES), int(header.wasm_module_count), allocator)
	if wasm_modules_err != "" {
		for name in structure_handlers {
			if name != "" do delete(name, allocator)
		}
		delete(structure_handlers, allocator)
		for name in structure_names {
			if name != "" do delete(name, allocator)
		}
		delete(structure_names, allocator)
		for name in block_names {
			if name != "" do delete(name, allocator)
		}
		delete(block_names, allocator)
		for mod_info in mods {
			delete(mod_info.mod_id, allocator)
			delete(mod_info.mod_version, allocator)
		}
		delete(mods, allocator)
		return {}, wasm_modules_err
	}

	worldgen_modules, worldgen_modules_err := decode_worldgen_modules(section_bytes(raw_data_bytes, &header, .WORLDGEN_MODULES), int(header.worldgen_module_count), allocator)
	if worldgen_modules_err != "" {
		return {}, worldgen_modules_err
	}
	worldgen_config_pairs, worldgen_config_err := decode_string_table(section_bytes(raw_data_bytes, &header, .WORLDGEN_CONFIG), 2, allocator)
	if worldgen_config_err != "" {
		return {}, worldgen_config_err
	}
	worldgen_config := VpackWorldgenConfig {
		pipeline_name           = worldgen_config_pairs[0],
		default_biome_generator = worldgen_config_pairs[1],
	}
	delete(worldgen_config_pairs, allocator)
	biome_generators, biome_generators_err := decode_string_table(section_bytes(raw_data_bytes, &header, .BIOME_GENERATORS), int(header.biome_count), allocator)
	if biome_generators_err != "" {
		return {}, biome_generators_err
	}
	biome_custom_params := slice.clone(section_bytes(raw_data_bytes, &header, .BIOME_CUSTOM_PARAMS), allocator)
	worldgen_graphs, worldgen_graphs_err := decode_worldgen_graphs(section_bytes(raw_data_bytes, &header, .WORLDGEN_GRAPHS), int(header.worldgen_graph_count), allocator)
	if worldgen_graphs_err != "" {
		return {}, worldgen_graphs_err
	}
	block_tags, block_tags_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .BLOCK_TAGS), int(header.block_tag_count), allocator)
	if block_tags_err != "" {
		return {}, block_tags_err
	}
	mob_species, mob_species_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .MOB_SPECIES), int(header.mob_species_count), allocator)
	if mob_species_err != "" {
		return {}, mob_species_err
	}
	mob_rigs, mob_rigs_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .MOB_RIGS), int(header.mob_rig_count), allocator)
	if mob_rigs_err != "" {
		return {}, mob_rigs_err
	}
	blockbench_models, blockbench_models_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .BLOCKBENCH_MODELS), int(header.blockbench_model_count), allocator)
	if blockbench_models_err != "" {
		return {}, blockbench_models_err
	}
	entity_prefabs, entity_prefabs_err := decode_entity_prefabs(section_bytes(raw_data_bytes, &header, .ENTITY_PREFABS), int(header.entity_prefab_count), allocator)
	if entity_prefabs_err != "" {
		return {}, entity_prefabs_err
	}
	mob_tags, mob_tags_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .MOB_TAGS), int(header.mob_tag_count), allocator)
	if mob_tags_err != "" {
		return {}, mob_tags_err
	}
	structure_tags, structure_tags_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .STRUCTURE_TAGS), int(header.structure_tag_count), allocator)
	if structure_tags_err != "" {
		return {}, structure_tags_err
	}
	block_rules, block_rules_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .BLOCK_RULES), int(header.block_rule_count), allocator)
	if block_rules_err != "" {
		return {}, block_rules_err
	}
	world_tickers, world_tickers_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .WORLD_TICKERS), int(header.world_ticker_count), allocator)
	if world_tickers_err != "" {
		return {}, world_tickers_err
	}
	wfc_rules, wfc_rules_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .WFC_RULES), int(header.wfc_rules_count), allocator)
	if wfc_rules_err != "" {
		return {}, wfc_rules_err
	}
	vegetation_rules, vegetation_rules_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .VEGETATION_RULES), int(header.vegetation_rule_count), allocator)
	if vegetation_rules_err != "" {
		return {}, vegetation_rules_err
	}
	biome_names, biome_names_err := decode_string_table(section_bytes(raw_data_bytes, &header, .BIOME_NAMES), int(header.biome_count), allocator)
	if biome_names_err != "" {
		return {}, biome_names_err
	}
	biome_properties, biome_properties_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .BIOME_PROPERTIES), int(header.biome_count), allocator)
	if biome_properties_err != "" {
		return {}, biome_properties_err
	}
	particle_effects, particle_effects_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .PARTICLE_EFFECTS), int(header.particle_effect_count), allocator)
	if particle_effects_err != "" {
		return {}, particle_effects_err
	}
	structure_properties, structure_properties_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .STRUCTURE_PROPERTIES), int(header.structure_count), allocator)
	if structure_properties_err != "" {
		return {}, structure_properties_err
	}
	ui_screens, ui_screens_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .UI_SCREENS), int(header.ui_screen_count), allocator)
	if ui_screens_err != "" {
		return {}, ui_screens_err
	}
	ui_styles, ui_styles_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .UI_STYLES), int(header.ui_style_count), allocator)
	if ui_styles_err != "" {
		return {}, ui_styles_err
	}
	ui_patches, ui_patches_err := decode_string_pairs(section_bytes(raw_data_bytes, &header, .UI_PATCHES), int(header.ui_patch_count), allocator)
	if ui_patches_err != "" {
		return {}, ui_patches_err
	}
	ui_textures, ui_textures_err := decode_binary_entries(section_bytes(raw_data_bytes, &header, .UI_TEXTURES), int(header.ui_texture_count), allocator)
	if ui_textures_err != "" {
		return {}, ui_textures_err
	}
	ui_fonts, ui_fonts_err := decode_binary_entries(section_bytes(raw_data_bytes, &header, .UI_FONTS), int(header.ui_font_count), allocator)
	if ui_fonts_err != "" {
		return {}, ui_fonts_err
	}
	fluid_names, fluid_names_err := decode_string_table(section_bytes(raw_data_bytes, &header, .FLUID_NAMES), int(header.fluid_count), allocator)
	if fluid_names_err != "" {
		return {}, fluid_names_err
	}
	fluid_definitions := clone_typed_section(FluidDefinition, section_bytes(raw_data_bytes, &header, .FLUID_DEFINITIONS), int(header.fluid_count), allocator)

	biome_globals: BiomeGlobals
	biome_globals_bytes := section_bytes(raw_data_bytes, &header, .BIOME_GLOBALS)
	mem.copy(&biome_globals, raw_data(biome_globals_bytes), size_of(BiomeGlobals))

	mip0_bytes := u64(header.texture_width) * u64(header.texture_height) * u64(header.texture_layers) * 4
	texture_pixels := slice.clone(section_bytes(raw_data_bytes, &header, .TEXTURE_MIPS_RGBA8), allocator)

	result := VpackData {
		mods                      = mods,
		block_names               = block_names,
		block_registry            = clone_typed_section(BlockDefinition, section_bytes(raw_data_bytes, &header, .BLOCK_REGISTRY), int(header.block_count), allocator),
		block_physics             = clone_typed_section(PhysicsDefinition, section_bytes(raw_data_bytes, &header, .BLOCK_PHYSICS), int(header.block_count), allocator),
		block_behaviors           = clone_typed_section(BlockBehaviorDefinition, section_bytes(raw_data_bytes, &header, .BLOCK_BEHAVIORS), int(header.block_count), allocator),
		mesh_templates            = clone_typed_section(MeshTemplate, section_bytes(raw_data_bytes, &header, .MESH_TEMPLATES), int(header.template_count), allocator),
		heavy_templates           = clone_typed_section(HeavyTemplate, section_bytes(raw_data_bytes, &header, .HEAVY_TEMPLATES), int(header.heavy_template_count), allocator),
		template_meshlets         = clone_typed_section(TemplateMeshlet, section_bytes(raw_data_bytes, &header, .TEMPLATE_MESHLETS), int(header.meshlet_count), allocator),
		template_vertices         = clone_typed_section([4]f32, section_bytes(raw_data_bytes, &header, .TEMPLATE_VERTICES), int(header.vertex_count), allocator),
		template_colors           = clone_typed_section(u32, section_bytes(raw_data_bytes, &header, .TEMPLATE_COLORS), int(header.vertex_count), allocator),
		template_triangles        = clone_typed_section(u32, section_bytes(raw_data_bytes, &header, .TEMPLATE_TRIANGLES), int(header.triangle_count), allocator),
		template_uvs              = clone_typed_section([2]f32, section_bytes(raw_data_bytes, &header, .TEMPLATE_UVS), int(header.uv_count), allocator),
		sparse_descriptors        = clone_typed_section(SparseTemplateDescriptor, section_bytes(raw_data_bytes, &header, .SPARSE_DESCRIPTORS), int(header.template_count), allocator),
		sparse_bitmasks           = clone_typed_section(u32, section_bytes(raw_data_bytes, &header, .SPARSE_BITMASKS), int(header.sparse_bitmask_word_count), allocator),
		sparse_palettes           = clone_typed_section(u32, section_bytes(raw_data_bytes, &header, .SPARSE_PALETTES), int(header.sparse_palette_count), allocator),
		sparse_colors             = slice.clone(section_bytes(raw_data_bytes, &header, .SPARSE_COLORS), allocator),
		emitter_definitions       = clone_typed_section(LightEmitterDefinition, section_bytes(raw_data_bytes, &header, .LIGHT_EMITTERS), int(header.emitter_count), allocator),
		biome_globals             = biome_globals,
		biome_definitions         = clone_typed_section(BiomeDefinition, section_bytes(raw_data_bytes, &header, .BIOME_DEFINITIONS), int(header.biome_count), allocator),
		biome_noise_layers        = clone_typed_section(BiomeNoiseLayer, section_bytes(raw_data_bytes, &header, .BIOME_NOISE_LAYERS), int(header.biome_layer_count), allocator),
		structure_definitions     = clone_typed_section(StructureDefinition, section_bytes(raw_data_bytes, &header, .STRUCTURE_DEFINITIONS), int(header.structure_count), allocator),
		structure_names           = structure_names,
		structure_handlers        = structure_handlers,
		structure_voxels          = clone_typed_section(u32, section_bytes(raw_data_bytes, &header, .STRUCTURE_VOXELS), int(header.structure_voxel_count), allocator),
		structure_palette_entries = clone_typed_section(StructurePaletteEntry, section_bytes(raw_data_bytes, &header, .STRUCTURE_PALETTE_ENTRIES), int(header.structure_palette_count), allocator),
		structure_params          = clone_typed_section(StructureParam, section_bytes(raw_data_bytes, &header, .STRUCTURE_PARAMS), int(header.structure_param_count), allocator),
		biome_structures          = clone_typed_section(BiomeStructureEntry, section_bytes(raw_data_bytes, &header, .BIOME_STRUCTURES), int(header.biome_structure_count), allocator),
		wasm_modules              = wasm_modules,
		worldgen_modules          = worldgen_modules,
		worldgen_config           = worldgen_config,
		biome_generators          = biome_generators,
		biome_custom_params       = biome_custom_params,
		worldgen_graphs           = worldgen_graphs,
		block_tags                = block_tags,
		mob_species               = mob_species,
		mob_rigs                  = mob_rigs,
		blockbench_models         = blockbench_models,
		entity_prefabs            = entity_prefabs,
		mob_tags                  = mob_tags,
		structure_tags            = structure_tags,
		block_rules               = block_rules,
		world_tickers             = world_tickers,
		wfc_rules                 = wfc_rules,
		vegetation_rules          = vegetation_rules,
		biome_names               = biome_names,
		biome_properties          = biome_properties,
		particle_effects          = particle_effects,
		structure_properties      = structure_properties,
		ui_screens                = ui_screens,
		ui_styles                 = ui_styles,
		ui_patches                = ui_patches,
		ui_textures               = ui_textures,
		ui_fonts                  = ui_fonts,
		fluid_names               = fluid_names,
		fluid_definitions         = fluid_definitions,
		texture_mip_chain         = Texture_Mip_Chain {
			pixels      = texture_pixels,
			levels      = header.texture_mip_levels_info,
			level_count = header.texture_mip_levels,
			width       = header.texture_width,
			height      = header.texture_height,
			layers      = header.texture_layers,
			total_bytes = header.texture_total_bytes,
			mip0_bytes  = mip0_bytes,
		},
	}

	return result, ""
}

vpack_data_destroy :: proc(data: ^VpackData, allocator := context.allocator) {
	for mod_info in data.mods {
		if mod_info.mod_id != "" do delete(mod_info.mod_id, allocator)
		if mod_info.mod_version != "" do delete(mod_info.mod_version, allocator)
	}
	delete(data.mods, allocator)
	for name in data.block_names {
		if name != "" do delete(name, allocator)
	}
	delete(data.block_names, allocator)
	delete(data.block_registry, allocator)
	delete(data.block_physics, allocator)
	delete(data.block_behaviors, allocator)
	delete(data.mesh_templates, allocator)
	delete(data.heavy_templates, allocator)
	delete(data.template_meshlets, allocator)
	delete(data.template_vertices, allocator)
	delete(data.template_colors, allocator)
	delete(data.template_triangles, allocator)
	delete(data.template_uvs, allocator)
	delete(data.sparse_descriptors, allocator)
	delete(data.sparse_bitmasks, allocator)
	delete(data.sparse_palettes, allocator)
	delete(data.sparse_colors, allocator)
	delete(data.emitter_definitions, allocator)
	delete(data.biome_definitions, allocator)
	delete(data.biome_noise_layers, allocator)
	for name in data.structure_names {
		if name != "" do delete(name, allocator)
	}
	delete(data.structure_names, allocator)
	for handler_name in data.structure_handlers {
		if handler_name != "" do delete(handler_name, allocator)
	}
	delete(data.structure_handlers, allocator)
	delete(data.structure_definitions, allocator)
	delete(data.structure_voxels, allocator)
	delete(data.structure_palette_entries, allocator)
	delete(data.structure_params, allocator)
	delete(data.biome_structures, allocator)
	for module in data.wasm_modules {
		if module.handler_name != "" do delete(module.handler_name, allocator)
		if module.wasm_bytes != nil do delete(module.wasm_bytes, allocator)
	}
	delete(data.wasm_modules, allocator)
	for module in data.worldgen_modules {
		if module.module_name != "" do delete(module.module_name, allocator)
		if module.slang_source != "" do delete(module.slang_source, allocator)
	}
	delete(data.worldgen_modules, allocator)
	if data.worldgen_config.pipeline_name != "" do delete(data.worldgen_config.pipeline_name, allocator)
	if data.worldgen_config.default_biome_generator != "" do delete(data.worldgen_config.default_biome_generator, allocator)
	for gen_name in data.biome_generators {
		if gen_name != "" do delete(gen_name, allocator)
	}
	delete(data.biome_generators, allocator)
	delete(data.biome_custom_params, allocator)
	for graph in data.worldgen_graphs {
		if graph.graph_name != "" do delete(graph.graph_name, allocator)
		if graph.json_source != "" do delete(graph.json_source, allocator)
	}
	delete(data.worldgen_graphs, allocator)
	destroy_string_pairs(data.block_tags, allocator)
	destroy_string_pairs(data.mob_species, allocator)
	destroy_string_pairs(data.mob_rigs, allocator)
	destroy_string_pairs(data.blockbench_models, allocator)
	for prefab in data.entity_prefabs {
		if prefab.component_name != "" do delete(prefab.component_name, allocator)
		if prefab.raw_bytes != nil do delete(prefab.raw_bytes, allocator)
	}
	if data.entity_prefabs != nil do delete(data.entity_prefabs, allocator)
	destroy_string_pairs(data.mob_tags, allocator)
	destroy_string_pairs(data.structure_tags, allocator)
	destroy_string_pairs(data.block_rules, allocator)
	destroy_string_pairs(data.world_tickers, allocator)
	destroy_string_pairs(data.wfc_rules, allocator)
	destroy_string_pairs(data.vegetation_rules, allocator)
	for name in data.biome_names {
		if name != "" do delete(name, allocator)
	}
	delete(data.biome_names, allocator)
	destroy_string_pairs(data.biome_properties, allocator)
	destroy_string_pairs(data.particle_effects, allocator)
	destroy_string_pairs(data.structure_properties, allocator)
	destroy_string_pairs(data.ui_screens, allocator)
	destroy_string_pairs(data.ui_styles, allocator)
	destroy_string_pairs(data.ui_patches, allocator)
	destroy_binary_entries(data.ui_textures, allocator)
	destroy_binary_entries(data.ui_fonts, allocator)
	for name in data.fluid_names {
		if name != "" do delete(name, allocator)
	}
	delete(data.fluid_names, allocator)
	delete(data.fluid_definitions, allocator)
	texture_mip_chain_destroy(&data.texture_mip_chain, allocator)
	data^ = {}
}

structure_key_encode :: proc(key: string) -> (buffer: [STRUCTURE_KEY_CAPACITY]u8, length: u32, ok: bool) {
	if len(key) == 0 || len(key) > STRUCTURE_KEY_CAPACITY {
		return {}, 0, false
	}
	mem.copy(raw_data(buffer[:]), raw_data(key), len(key))
	return buffer, u32(len(key)), true
}

structure_key_equals :: proc "contextless" (buffer: ^[STRUCTURE_KEY_CAPACITY]u8, length: u32, key: string) -> bool {
	if int(length) != len(key) || int(length) > STRUCTURE_KEY_CAPACITY {
		return false
	}
	return string(buffer[:int(length)]) == key
}

structure_palette_lookup :: proc "contextless" (entries: []StructurePaletteEntry, key: string) -> (block_id: u32, found: bool) {
	for &entry in entries {
		if structure_key_equals(&entry.key, entry.key_length, key) {
			return entry.block_id, true
		}
	}
	return 0, false
}

structure_param_lookup :: proc "contextless" (params: []StructureParam, key: string, default_value: f32) -> f32 {
	for &param in params {
		if structure_key_equals(&param.key, param.key_length, key) {
			return param.value
		}
	}
	return default_value
}

@(private="file")
clone_typed_section :: proc($T: typeid, raw_bytes: []u8, count: int, allocator := context.allocator) -> []T {
	if count == 0 {
		return nil
	}
	output := make([]T, count, allocator)
	mem.copy(raw_data(output), raw_data(raw_bytes), count * size_of(T))
	return output
}

@(private="file")
encode_string_table :: proc(values: []string, allocator := context.allocator) -> []u8 {
	total_bytes := 0
	for value in values {
		total_bytes += size_of(u32) + len(value)
	}
	output := make([]u8, total_bytes, allocator)
	offset := 0
	for value in values {
		length_value := u32(len(value))
		mem.copy(raw_data(output[offset:]), &length_value, size_of(u32))
		offset += size_of(u32)
		if len(value) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(value), len(value))
			offset += len(value)
		}
	}
	return output
}

@(private="file")
decode_string_table :: proc(raw_bytes: []u8, expected_count: int, allocator := context.allocator) -> ([]string, string) {
	output := make([]string, expected_count, allocator)
	offset := 0
	for index in 0 ..< expected_count {
		if offset + size_of(u32) > len(raw_bytes) {
			for cleanup_index in 0 ..< index {
				delete(output[cleanup_index], allocator)
			}
			delete(output, allocator)
			return nil, "tabela de strings truncada no .vpack"
		}
		length_value: u32
		mem.copy(&length_value, raw_data(raw_bytes[offset:]), size_of(u32))
		offset += size_of(u32)
		if offset + int(length_value) > len(raw_bytes) {
			for cleanup_index in 0 ..< index {
				delete(output[cleanup_index], allocator)
			}
			delete(output, allocator)
			return nil, "string fora dos limites na tabela de strings do .vpack"
		}
		output[index] = strings.clone(string(raw_bytes[offset : offset + int(length_value)]), allocator)
		offset += int(length_value)
	}
	return output, ""
}

@(private="file")
encode_mod_manifests :: proc(mods: []VpackModInfo, allocator := context.allocator) -> []u8 {
	flattened := make([]string, len(mods) * 2, context.temp_allocator)
	for mod_info, index in mods {
		flattened[index * 2] = mod_info.mod_id
		flattened[index * 2 + 1] = mod_info.mod_version
	}
	return encode_string_table(flattened, allocator)
}

@(private="file")
decode_mod_manifests :: proc(raw_bytes: []u8, mod_count: int, allocator := context.allocator) -> ([]VpackModInfo, string) {
	pairs, err := decode_string_table(raw_bytes, mod_count * 2, allocator)
	if err != "" {
		return nil, err
	}
	defer delete(pairs, allocator)
	output := make([]VpackModInfo, mod_count, allocator)
	for index in 0 ..< mod_count {
		output[index] = VpackModInfo {
			mod_id      = pairs[index * 2],
			mod_version = pairs[index * 2 + 1],
		}
	}
	return output, ""
}

@(private="file")
encode_wasm_modules :: proc(modules: []VpackWasmModule, allocator := context.allocator) -> ([]u8, string) {
	total_bytes := 0
	for module in modules {
		if len(module.wasm_bytes) < 8 ||
		   module.wasm_bytes[0] != WASM_MAGIC[0] ||
		   module.wasm_bytes[1] != WASM_MAGIC[1] ||
		   module.wasm_bytes[2] != WASM_MAGIC[2] ||
		   module.wasm_bytes[3] != WASM_MAGIC[3] {
			return nil, fmt.tprintf("vpack_encode: módulo wasm '{}' possui magic inválido", module.handler_name)
		}
		total_bytes += size_of(u32) + len(module.handler_name) + size_of(u32) + len(module.wasm_bytes)
	}
	output := make([]u8, total_bytes, allocator)
	offset := 0
	for module in modules {
		name_len := u32(len(module.handler_name))
		mem.copy(raw_data(output[offset:]), &name_len, size_of(u32))
		offset += size_of(u32)
		if len(module.handler_name) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(module.handler_name), len(module.handler_name))
			offset += len(module.handler_name)
		}
		wasm_len := u32(len(module.wasm_bytes))
		mem.copy(raw_data(output[offset:]), &wasm_len, size_of(u32))
		offset += size_of(u32)
		if len(module.wasm_bytes) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(module.wasm_bytes), len(module.wasm_bytes))
			offset += len(module.wasm_bytes)
		}
	}
	return output, ""
}

@(private="file")
encode_ecs_wasm_modules :: proc(modules: []VpackEcsWasmModule, allocator := context.allocator) -> ([]u8, string) {
	total_bytes := 0
	for module in modules {
		if len(module.wasm_bytes) < 8 ||
		   module.wasm_bytes[0] != WASM_MAGIC[0] ||
		   module.wasm_bytes[1] != WASM_MAGIC[1] ||
		   module.wasm_bytes[2] != WASM_MAGIC[2] ||
		   module.wasm_bytes[3] != WASM_MAGIC[3] {
			return nil, fmt.tprintf("vpack_encode: módulo ECS wasm '{}:{}' possui magic inválido", module.mod_id, module.module_name)
		}
		total_bytes += size_of(u32) + len(module.mod_id) + size_of(u32) + len(module.module_name) + size_of(u32) + len(module.wasm_bytes)
	}
	output := make([]u8, total_bytes, allocator)
	offset := 0
	for module in modules {
		mod_id_len := u32(len(module.mod_id))
		mem.copy(raw_data(output[offset:]), &mod_id_len, size_of(u32))
		offset += size_of(u32)
		if len(module.mod_id) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(module.mod_id), len(module.mod_id))
			offset += len(module.mod_id)
		}
		name_len := u32(len(module.module_name))
		mem.copy(raw_data(output[offset:]), &name_len, size_of(u32))
		offset += size_of(u32)
		if len(module.module_name) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(module.module_name), len(module.module_name))
			offset += len(module.module_name)
		}
		wasm_len := u32(len(module.wasm_bytes))
		mem.copy(raw_data(output[offset:]), &wasm_len, size_of(u32))
		offset += size_of(u32)
		if len(module.wasm_bytes) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(module.wasm_bytes), len(module.wasm_bytes))
			offset += len(module.wasm_bytes)
		}
	}
	return output, ""
}

@(private="file")
decode_wasm_modules :: proc(raw_bytes: []u8, module_count: int, allocator := context.allocator) -> ([]VpackWasmModule, string) {
	if module_count == 0 {
		return nil, ""
	}
	output := make([]VpackWasmModule, module_count, allocator)
	offset := 0
	for index in 0 ..< module_count {
		if offset + size_of(u32) > len(raw_bytes) {
			for cleanup_index in 0 ..< index {
				delete(output[cleanup_index].handler_name, allocator)
				delete(output[cleanup_index].wasm_bytes, allocator)
			}
			delete(output, allocator)
			return nil, "seção WASM_MODULES truncada (name_len)"
		}
		name_len: u32
		mem.copy(&name_len, raw_data(raw_bytes[offset:]), size_of(u32))
		offset += size_of(u32)
		if offset + int(name_len) > len(raw_bytes) {
			for cleanup_index in 0 ..< index {
				delete(output[cleanup_index].handler_name, allocator)
				delete(output[cleanup_index].wasm_bytes, allocator)
			}
			delete(output, allocator)
			return nil, "seção WASM_MODULES truncada (handler_name)"
		}
		handler_name := strings.clone(string(raw_bytes[offset : offset + int(name_len)]), allocator)
		offset += int(name_len)

		if offset + size_of(u32) > len(raw_bytes) {
			delete(handler_name, allocator)
			for cleanup_index in 0 ..< index {
				delete(output[cleanup_index].handler_name, allocator)
				delete(output[cleanup_index].wasm_bytes, allocator)
			}
			delete(output, allocator)
			return nil, "seção WASM_MODULES truncada (wasm_len)"
		}
		wasm_len: u32
		mem.copy(&wasm_len, raw_data(raw_bytes[offset:]), size_of(u32))
		offset += size_of(u32)
		if offset + int(wasm_len) > len(raw_bytes) || wasm_len < 8 {
			delete(handler_name, allocator)
			for cleanup_index in 0 ..< index {
				delete(output[cleanup_index].handler_name, allocator)
				delete(output[cleanup_index].wasm_bytes, allocator)
			}
			delete(output, allocator)
			return nil, "seção WASM_MODULES truncada ou inválida (wasm_bytes)"
		}
		wasm_slice := raw_bytes[offset : offset + int(wasm_len)]
		if wasm_slice[0] != WASM_MAGIC[0] || wasm_slice[1] != WASM_MAGIC[1] || wasm_slice[2] != WASM_MAGIC[2] || wasm_slice[3] != WASM_MAGIC[3] {
			delete(handler_name, allocator)
			for cleanup_index in 0 ..< index {
				delete(output[cleanup_index].handler_name, allocator)
				delete(output[cleanup_index].wasm_bytes, allocator)
			}
			delete(output, allocator)
			return nil, "seção WASM_MODULES contém binário com magic inválido"
		}
		output[index] = VpackWasmModule {
			handler_name = handler_name,
			wasm_bytes   = slice.clone(wasm_slice, allocator),
		}
		offset += int(wasm_len)
	}
	return output, ""
}

@(private="file")
encode_worldgen_modules :: proc(modules: []VpackWorldgenModule, allocator := context.allocator) -> []u8 {
	flattened := make([]string, len(modules) * 2, context.temp_allocator)
	for module, index in modules {
		flattened[index * 2] = module.module_name
		flattened[index * 2 + 1] = module.slang_source
	}
	return encode_string_table(flattened, allocator)
}

@(private="file")
decode_worldgen_modules :: proc(raw_bytes: []u8, module_count: int, allocator := context.allocator) -> ([]VpackWorldgenModule, string) {
	if module_count == 0 {
		return nil, ""
	}
	pairs, err := decode_string_table(raw_bytes, module_count * 2, allocator)
	if err != "" {
		return nil, err
	}
	defer delete(pairs, allocator)
	output := make([]VpackWorldgenModule, module_count, allocator)
	for index in 0 ..< module_count {
		output[index] = VpackWorldgenModule {
			module_name  = pairs[index * 2],
			slang_source = pairs[index * 2 + 1],
		}
	}
	return output, ""
}

@(private="file")
encode_worldgen_graphs :: proc(graphs: []VpackWorldgenGraph, allocator := context.allocator) -> []u8 {
	flattened := make([]string, len(graphs) * 2, context.temp_allocator)
	for graph, index in graphs {
		flattened[index * 2] = graph.graph_name
		flattened[index * 2 + 1] = graph.json_source
	}
	return encode_string_table(flattened, allocator)
}

@(private="file")
decode_worldgen_graphs :: proc(raw_bytes: []u8, graph_count: int, allocator := context.allocator) -> ([]VpackWorldgenGraph, string) {
	if graph_count == 0 {
		return nil, ""
	}
	pairs, err := decode_string_table(raw_bytes, graph_count * 2, allocator)
	if err != "" {
		return nil, err
	}
	defer delete(pairs, allocator)
	output := make([]VpackWorldgenGraph, graph_count, allocator)
	for index in 0 ..< graph_count {
		output[index] = VpackWorldgenGraph {
			graph_name  = pairs[index * 2],
			json_source = pairs[index * 2 + 1],
		}
	}
	return output, ""
}

encode_string_pairs :: proc(pairs: []VpackStringPair, allocator := context.allocator) -> []u8 {
	if len(pairs) == 0 {
		return nil
	}
	flat := make([]string, len(pairs) * 2, context.temp_allocator)
	for pair, index in pairs {
		flat[index * 2] = pair.key
		flat[index * 2 + 1] = pair.value
	}
	return encode_string_table(flat, allocator)
}

decode_string_pairs :: proc(raw_bytes: []u8, pair_count: int, allocator := context.allocator) -> ([]VpackStringPair, string) {
	if pair_count == 0 {
		return nil, ""
	}
	flat, err := decode_string_table(raw_bytes, pair_count * 2, allocator)
	if err != "" {
		return nil, err
	}
	defer delete(flat, allocator)
	output := make([]VpackStringPair, pair_count, allocator)
	for index in 0 ..< pair_count {
		output[index] = VpackStringPair {
			key   = flat[index * 2],
			value = flat[index * 2 + 1],
		}
	}
	return output, ""
}

@(private="file")
destroy_string_pairs :: proc(pairs: []VpackStringPair, allocator := context.allocator) {
	for pair in pairs {
		if pair.key != "" do delete(pair.key, allocator)
		if pair.value != "" do delete(pair.value, allocator)
	}
	if pairs != nil do delete(pairs, allocator)
}

encode_binary_entries :: proc(entries: []VpackBinaryEntry, allocator := context.allocator) -> []u8 {
	if len(entries) == 0 {
		return nil
	}
	total_bytes := 0
	for entry in entries {
		total_bytes += 4 + len(entry.name) + 4 + len(entry.data)
	}
	output := make([]u8, total_bytes, allocator)
	offset := 0
	for entry in entries {
		name_len := u32(len(entry.name))
		data_len := u32(len(entry.data))
		mem.copy(raw_data(output[offset:]), &name_len, 4)
		offset += 4
		if len(entry.name) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(entry.name), len(entry.name))
			offset += len(entry.name)
		}
		mem.copy(raw_data(output[offset:]), &data_len, 4)
		offset += 4
		if len(entry.data) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(entry.data), len(entry.data))
			offset += len(entry.data)
		}
	}
	return output
}

decode_binary_entries :: proc(raw_bytes: []u8, count: int, allocator := context.allocator) -> ([]VpackBinaryEntry, string) {
	if count == 0 {
		return nil, ""
	}
	output := make([]VpackBinaryEntry, count, allocator)
	offset := 0
	for index in 0 ..< count {
		if offset + 4 > len(raw_bytes) {
			delete(output, allocator)
			return nil, "seção binária truncada (name_len)"
		}
		name_len: u32
		mem.copy(&name_len, raw_data(raw_bytes[offset:]), 4)
		offset += 4
		if offset + int(name_len) + 4 > len(raw_bytes) {
			delete(output, allocator)
			return nil, "seção binária truncada (name)"
		}
		entry_name := strings.clone(string(raw_bytes[offset : offset + int(name_len)]), allocator)
		offset += int(name_len)
		data_len: u32
		mem.copy(&data_len, raw_data(raw_bytes[offset:]), 4)
		offset += 4
		if offset + int(data_len) > len(raw_bytes) {
			delete(entry_name, allocator)
			delete(output, allocator)
			return nil, "seção binária truncada (data)"
		}
		data_copy := slice.clone(raw_bytes[offset : offset + int(data_len)], allocator)
		offset += int(data_len)
		output[index] = VpackBinaryEntry {
			name = entry_name,
			data = data_copy,
		}
	}
	return output, ""
}

@(private="file")
destroy_binary_entries :: proc(entries: []VpackBinaryEntry, allocator := context.allocator) {
	for entry in entries {
		if entry.name != "" do delete(entry.name, allocator)
		if entry.data != nil do delete(entry.data, allocator)
	}
	if entries != nil do delete(entries, allocator)
}

encode_entity_prefabs :: proc(prefabs: []VpackEntityPrefab, allocator := context.allocator) -> []u8 {
	if len(prefabs) == 0 {
		return nil
	}
	total_bytes := 0
	for prefab in prefabs {
		total_bytes += 12 + len(prefab.component_name) + 4 + len(prefab.raw_bytes)
	}
	output := make([]u8, total_bytes, allocator)
	offset := 0
	for prefab in prefabs {
		output[offset] = prefab.target_kind
		target_id := prefab.target_id
		name_len := u32(len(prefab.component_name))
		data_len := u32(len(prefab.raw_bytes))
		mem.copy(raw_data(output[offset + 4:]), &target_id, 4)
		mem.copy(raw_data(output[offset + 8:]), &name_len, 4)
		offset += 12
		if len(prefab.component_name) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(prefab.component_name), len(prefab.component_name))
			offset += len(prefab.component_name)
		}
		mem.copy(raw_data(output[offset:]), &data_len, 4)
		offset += 4
		if len(prefab.raw_bytes) > 0 {
			mem.copy(raw_data(output[offset:]), raw_data(prefab.raw_bytes), len(prefab.raw_bytes))
			offset += len(prefab.raw_bytes)
		}
	}
	return output
}

decode_entity_prefabs :: proc(raw_bytes: []u8, count: int, allocator := context.allocator) -> ([]VpackEntityPrefab, string) {
	if count == 0 {
		return nil, ""
	}
	output := make([]VpackEntityPrefab, count, allocator)
	offset := 0
	for index in 0 ..< count {
		if offset + 12 > len(raw_bytes) {
			delete(output, allocator)
			return nil, "seção ENTITY_PREFABS truncada (header)"
		}
		target_kind := raw_bytes[offset]
		target_id: u32
		name_len: u32
		mem.copy(&target_id, raw_data(raw_bytes[offset + 4:]), 4)
		mem.copy(&name_len, raw_data(raw_bytes[offset + 8:]), 4)
		offset += 12
		if offset + int(name_len) + 4 > len(raw_bytes) {
			delete(output, allocator)
			return nil, "seção ENTITY_PREFABS truncada (component_name)"
		}
		comp_name := strings.clone(string(raw_bytes[offset : offset + int(name_len)]), allocator)
		offset += int(name_len)
		data_len: u32
		mem.copy(&data_len, raw_data(raw_bytes[offset:]), 4)
		offset += 4
		if offset + int(data_len) > len(raw_bytes) {
			delete(comp_name, allocator)
			delete(output, allocator)
			return nil, "seção ENTITY_PREFABS truncada (raw_bytes)"
		}
		raw_copy := slice.clone(raw_bytes[offset : offset + int(data_len)], allocator)
		offset += int(data_len)
		output[index] = VpackEntityPrefab {
			target_kind    = target_kind,
			target_id      = target_id,
			component_name = comp_name,
			raw_bytes      = raw_copy,
		}
	}
	return output, ""
}
