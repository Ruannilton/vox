package vpack

import "core:fmt"
import "core:math"
import "core:testing"

@(test)
test_vmod_roundtrip_and_crc :: proc(test_context: ^testing.T) {
	sample_json := transmute([]u8)string(`{"name":"grass","mesh":"builtin:cube"}`)
	sample_png := []u8{0x89, 'P', 'N', 'G', 1, 2, 3, 4}
	entries := []VmodInputEntry {
		{kind = .BLOCK_JSON, path = "blocks/grass.json", data = sample_json},
		{kind = .TEXTURE_PNG, path = "textures/grass.png", data = sample_png},
	}

	encoded, encode_error := vmod_encode("core", "1.0.0", entries)
	testing.expect_value(test_context, encode_error, "")
	defer delete(encoded)

	decoded, decode_error := vmod_decode(encoded)
	testing.expect_value(test_context, decode_error, "")
	defer vmod_archive_destroy(&decoded)

	testing.expect_value(test_context, decoded.mod_id, "core")
	testing.expect_value(test_context, decoded.mod_version, "1.0.0")
	testing.expect_value(test_context, len(decoded.entries), 2)
	testing.expect_value(test_context, decoded.entries[0].path, "blocks/grass.json")
	testing.expect_value(test_context, decoded.entries[1].kind, VmodEntryKind.TEXTURE_PNG)
	testing.expect_value(test_context, len(decoded.entries[1].data), len(sample_png))

	encoded[len(encoded) - 1] ~= 0xFF
	_, corrupt_error := vmod_decode(encoded)
	testing.expect(test_context, corrupt_error != "", "esperado erro de CRC32 em .vmod corrompido")
}

@(test)
test_vpack_roundtrip_over_300_blocks :: proc(test_context: ^testing.T) {
	block_count :: 320
	block_names := make([]string, block_count)
	block_registry := make([]BlockDefinition, block_count)
	block_physics := make([]PhysicsDefinition, block_count)
	defer {
		for name in block_names do delete(name)
		delete(block_names)
		delete(block_registry)
		delete(block_physics)
	}

	block_names[0] = fmt.aprintf("core:air")
	for id in 1 ..< block_count {
		block_names[id] = fmt.aprintf("extra:block_%d", id)
		block_registry[id] = BlockDefinition {
			mesh_template_index = 1,
			albedo_faces        = {0, 0, 0, 0, 0, 0},
		}
		block_physics[id] = PhysicsDefinition {
			flags       = PHYSICS_FLAG_BLOCKING | PHYSICS_FLAG_HITTABLE,
			friction    = PHYSICS_DEFAULT_FRICTION,
			restitution = PHYSICS_DEFAULT_RESTITUTION,
		}
	}

	mip0 := make([]u8, 4 * 4 * 4)
	defer delete(mip0)
	for pixel_index in 0 ..< 16 {
		mip0[pixel_index * 4 + 0] = 80
		mip0[pixel_index * 4 + 1] = 160
		mip0[pixel_index * 4 + 2] = 40
		mip0[pixel_index * 4 + 3] = 255
	}
	mip_chain := texture_mip_chain_generate(mip0, 4, 4, 1, 0, true)
	defer texture_mip_chain_destroy(&mip_chain)

	templates := []MeshTemplate{{uv_offset = NO_TEMPLATE_UV_OFFSET}, {vertex_count = 24, triangle_count = 12, flags = TEMPLATE_FLAG_FULL_CUBE}}
	sparse_descriptors := []SparseTemplateDescriptor{{}, {}}
	emitters := []LightEmitterDefinition{{}}
	biomes := []BiomeDefinition{{altura_base = 32, bloco_superficie = 1, bloco_subsuperficie = 2, bloco_profundo = 3, plant_block_id = 319}}
	layers := []BiomeNoiseLayer{{amplitude = 10, frequencia = 0.01, oitavas = 1}}
	mods := []VpackModInfo{{mod_id = "core", mod_version = "1.0.0"}, {mod_id = "extra", mod_version = "0.1.0"}}

	source := VpackData {
		mods                = mods,
		block_names         = block_names,
		block_registry      = block_registry,
		block_physics       = block_physics,
		mesh_templates      = templates,
		sparse_descriptors  = sparse_descriptors,
		emitter_definitions = emitters,
		biome_globals       = BiomeGlobals{semente = 1337, num_biomas = 1, num_camadas_total = 1},
		biome_definitions   = biomes,
		biome_noise_layers  = layers,
		texture_mip_chain   = mip_chain,
	}

	encoded, encode_error := vpack_encode(&source)
	testing.expect_value(test_context, encode_error, "")
	defer delete(encoded)

	decoded, decode_error := vpack_decode(encoded)
	testing.expect_value(test_context, decode_error, "")
	defer vpack_data_destroy(&decoded)

	testing.expect_value(test_context, len(decoded.block_registry), block_count)
	testing.expect_value(test_context, len(decoded.block_names), block_count)
	testing.expect_value(test_context, decoded.block_names[319], "extra:block_319")
	testing.expect_value(test_context, decoded.biome_definitions[0].plant_block_id, u32(319))
	testing.expect_value(test_context, decoded.texture_mip_chain.level_count, u32(3))
	testing.expect_value(test_context, len(decoded.mods), 2)

	encoded[len(encoded) - 1] ~= 0x55
	_, corrupt_error := vpack_decode(encoded)
	testing.expect(test_context, corrupt_error != "", "esperado erro de CRC32 em .vpack corrompido")
}

@(test)
test_builtin_meshes :: proc(test_context: ^testing.T) {
	cube := build_builtin_cube(context.temp_allocator)
	testing.expect_value(test_context, len(cube.vertices), 24)
	testing.expect_value(test_context, len(cube.triangles), 12)
	testing.expect(test_context, mesh_is_unit_full_cube(cube.vertices, cube.triangles, cube.cull_tags), "builtin:cube deve ser full cube")

	inset := build_builtin_inset_cube(0.0625, context.temp_allocator)
	testing.expect_value(test_context, len(inset.vertices), 24)
	testing.expect(test_context, !mesh_is_unit_full_cube(inset.vertices, inset.triangles, inset.cull_tags), "builtin:inset_cube não deve ser full cube")

	cross := build_builtin_cross(context.temp_allocator)
	testing.expect_value(test_context, len(cross.vertices), 8)
	testing.expect_value(test_context, len(cross.triangles), 4)
}

@(test)
test_vmod_structure_json_roundtrip :: proc(test_context: ^testing.T) {
	structure_json := transmute([]u8)string(`{"name":"stone_monolith","kind":"static"}`)
	entries := []VmodInputEntry {
		{kind = .STRUCTURE_JSON, path = "structures/stone_monolith.json", data = structure_json},
	}

	encoded, encode_error := vmod_encode("core", "1.0.0", entries)
	testing.expect_value(test_context, encode_error, "")
	defer delete(encoded)

	decoded, decode_error := vmod_decode(encoded)
	testing.expect_value(test_context, decode_error, "")
	defer vmod_archive_destroy(&decoded)

	testing.expect_value(test_context, len(decoded.entries), 1)
	testing.expect_value(test_context, decoded.entries[0].kind, VmodEntryKind.STRUCTURE_JSON)
	testing.expect_value(test_context, decoded.entries[0].path, "structures/stone_monolith.json")
	testing.expect_value(test_context, string(decoded.entries[0].data), `{"name":"stone_monolith","kind":"static"}`)
}

@(test)
test_vpack_struct_layout_contracts :: proc(test_context: ^testing.T) {
	testing.expect_value(test_context, int(VPCK_VERSION), 17)
	testing.expect_value(test_context, VPACK_SECTION_COUNT, 57)
	testing.expect_value(test_context, size_of(VpackHeader), 1340)
	testing.expect_value(test_context, size_of(BlockRotationEntry), 40)
	testing.expect_value(test_context, size_of(BiomeDefinition), 80)
	testing.expect_value(test_context, int(offset_of(BiomeDefinition, packed_structures)), 44)
	testing.expect_value(test_context, size_of(StructureDefinition), 64)
	testing.expect_value(test_context, size_of(BiomeStructureEntry), 16)
	testing.expect_value(test_context, size_of(StampChunkJob), 16)
	testing.expect_value(test_context, size_of(CoarseStampJob), 16)
	testing.expect_value(test_context, size_of(StructurePaletteEntry), 64)
	testing.expect_value(test_context, size_of(StructureParam), 64)
}

@(test)
test_vpack_v2_structures_roundtrip :: proc(test_context: ^testing.T) {
	block_names := []string{"core:air", "core:stone", "core:crystal"}
	block_registry := []BlockDefinition{{}, {mesh_template_index = 1}, {mesh_template_index = 1}}
	block_physics := []PhysicsDefinition{
		{},
		{flags = PHYSICS_FLAG_BLOCKING | PHYSICS_FLAG_HITTABLE},
		{flags = PHYSICS_FLAG_BLOCKING | PHYSICS_FLAG_HITTABLE},
	}

	mip0 := make([]u8, 4 * 4 * 4)
	defer delete(mip0)
	for pixel_index in 0 ..< 16 {
		mip0[pixel_index * 4 + 3] = 255
	}
	mip_chain := texture_mip_chain_generate(mip0, 4, 4, 1, 0, true)
	defer texture_mip_chain_destroy(&mip_chain)

	stone_key_bytes, stone_key_length, stone_key_ok := structure_key_encode("stone")
	crystal_key_bytes, crystal_key_length, crystal_key_ok := structure_key_encode("crystal")
	height_key_bytes, height_key_length, height_key_ok := structure_key_encode("max_height")
	testing.expect(test_context, stone_key_ok && crystal_key_ok && height_key_ok, "encode de chaves deve suceder")

	_, _, empty_key_ok := structure_key_encode("")
	testing.expect(test_context, !empty_key_ok, "chave vazia deve falhar")

	structure_definitions := []StructureDefinition {
		{
			kind             = STRUCTURE_KIND_STATIC,
			flags            = STRUCTURE_FLAG_RANDOM_YAW,
			event_mask       = STRUCTURE_EVENT_NONE,
			tick_interval_ms = 0,
			size             = {1, 3, 1},
			anchor_offset    = {0, 0, 0},
			voxel_offset     = 0,
			palette_offset   = 0,
			palette_count    = 0,
			param_offset     = 0,
			param_count      = 0,
		},
		{
			kind             = STRUCTURE_KIND_PROCEDURAL,
			flags            = 0,
			event_mask       = STRUCTURE_EVENT_ON_SPAWN | STRUCTURE_EVENT_ON_BROKEN | STRUCTURE_EVENT_ON_TICK,
			tick_interval_ms = 250,
			size             = {16, 24, 16},
			anchor_offset    = {-8, 0, -8},
			voxel_offset     = 3,
			palette_offset   = 0,
			palette_count    = 2,
			param_offset     = 0,
			param_count      = 1,
		},
	}
	structure_names := []string{"core:stone_monolith", "core:test_labyrinth"}
	structure_handlers := []string{"", "core:labyrinth_handler"}
	structure_voxels := []u32{1, 1, 2}
	structure_palette_entries := []StructurePaletteEntry {
		{key = stone_key_bytes, key_length = stone_key_length, block_id = 1},
		{key = crystal_key_bytes, key_length = crystal_key_length, block_id = 2},
	}
	structure_params := []StructureParam {
		{key = height_key_bytes, key_length = height_key_length, value = 18.5},
	}
	biome_structures := []BiomeStructureEntry {
		{structure_index = 0, spawn_chance_per_mille = 15, min_terrain_y = 20, max_terrain_y = 80},
		{structure_index = 1, spawn_chance_per_mille = 5, min_terrain_y = 10, max_terrain_y = 120},
	}

	packed_biome_structures := u32(0) | (u32(2) << 16)
	biomes := []BiomeDefinition {
		{
			altura_base                = 32,
			bloco_superficie           = 1,
			bloco_subsuperficie        = 1,
			bloco_profundo             = 1,
			profundidade_subsuperficie = 4,
			packed_structures          = packed_biome_structures,
		},
	}

	source := VpackData {
		mods                      = []VpackModInfo{{mod_id = "core", mod_version = "1.0.0"}},
		block_names               = block_names,
		block_registry            = block_registry,
		block_physics             = block_physics,
		mesh_templates            = []MeshTemplate{{}, {flags = TEMPLATE_FLAG_FULL_CUBE}},
		sparse_descriptors        = []SparseTemplateDescriptor{{}, {}},
		biome_globals             = BiomeGlobals{semente = 1337, num_biomas = 1},
		biome_definitions         = biomes,
		texture_mip_chain         = mip_chain,
		structure_definitions     = structure_definitions,
		structure_names           = structure_names,
		structure_handlers        = structure_handlers,
		structure_voxels          = structure_voxels,
		structure_palette_entries = structure_palette_entries,
		structure_params          = structure_params,
		biome_structures          = biome_structures,
	}

	encoded, encode_error := vpack_encode(&source)
	testing.expect_value(test_context, encode_error, "")
	defer delete(encoded)

	decoded, decode_error := vpack_decode(encoded)
	testing.expect_value(test_context, decode_error, "")
	defer vpack_data_destroy(&decoded)

	testing.expect_value(test_context, len(decoded.structure_definitions), 2)
	testing.expect_value(test_context, len(decoded.structure_names), 2)
	testing.expect_value(test_context, len(decoded.structure_handlers), 2)
	testing.expect_value(test_context, decoded.structure_names[0], "core:stone_monolith")
	testing.expect_value(test_context, decoded.structure_names[1], "core:test_labyrinth")
	testing.expect_value(test_context, decoded.structure_handlers[0], "")
	testing.expect_value(test_context, decoded.structure_handlers[1], "core:labyrinth_handler")
	testing.expect_value(test_context, decoded.structure_definitions[1].event_mask, STRUCTURE_EVENT_ON_SPAWN | STRUCTURE_EVENT_ON_BROKEN | STRUCTURE_EVENT_ON_TICK)
	testing.expect_value(test_context, decoded.structure_definitions[1].tick_interval_ms, u32(250))
	testing.expect_value(test_context, len(decoded.structure_voxels), 3)
	testing.expect_value(test_context, decoded.structure_voxels[2], u32(2))
	testing.expect_value(test_context, len(decoded.biome_structures), 2)
	testing.expect_value(test_context, decoded.biome_structures[0].spawn_chance_per_mille, u32(15))
	testing.expect_value(test_context, decoded.biome_definitions[0].packed_structures, packed_biome_structures)

	found_crystal, crystal_ok := structure_palette_lookup(decoded.structure_palette_entries, "crystal")
	testing.expect(test_context, crystal_ok, "palette lookup deve encontrar 'crystal'")
	testing.expect_value(test_context, found_crystal, u32(2))

	_, missing_ok := structure_palette_lookup(decoded.structure_palette_entries, "missing")
	testing.expect(test_context, !missing_ok, "palette lookup inexistente deve retornar false")

	param_value := structure_param_lookup(decoded.structure_params, "max_height", 1.0)
	testing.expect(test_context, math.abs(param_value - 18.5) < 1e-6, "param lookup deve retornar 18.5")
	default_param := structure_param_lookup(decoded.structure_params, "absent", 42.0)
	testing.expect(test_context, math.abs(default_param - 42.0) < 1e-6, "param ausente deve retornar default")

	encoded[len(encoded) - 1] ~= 0x3C
	_, corrupt_error := vpack_decode(encoded)
	testing.expect(test_context, corrupt_error != "", "esperado erro de CRC32 em .vpack v2 corrompido")
}

@(test)
test_worldgen_cpu_determinism_and_biomes :: proc(test_context: ^testing.T) {
	globals := BiomeGlobals {
		offset_mundial         = {0, 0},
		semente                = 1337,
		num_biomas             = 3,
		num_camadas_total      = 5,
		forca_distorcao        = 16,
		limiar_transicao       = 0.10,
		frequencia_temperatura = 0.0005,
		frequencia_umidade     = 0.001,
	}

	biomes := []BiomeDefinition {
		{centro_climatico = {0.3, 0.2}, altura_base = 32, layer_start = 0, layer_count = 2},
		{centro_climatico = {-0.8, 0.0}, altura_base = 36, layer_start = 2, layer_count = 2},
		{centro_climatico = {0.7, -0.5}, altura_base = 44, layer_start = 4, layer_count = 1},
	}

	layers := []BiomeNoiseLayer {
		{amplitude = 10, frequencia = 0.01, oitavas = 1, tipo = BIOME_NOISE_TYPE_SIMPLEX, operacao = BIOME_NOISE_OP_ADD},
		{amplitude = 5, frequencia = 0.01, oitavas = 1, tipo = BIOME_NOISE_TYPE_PERLIN, operacao = BIOME_NOISE_OP_ADD},
		{amplitude = 8, frequencia = 0.012, oitavas = 3, tipo = BIOME_NOISE_TYPE_PERLIN, operacao = BIOME_NOISE_OP_ADD},
		{amplitude = 3, frequencia = 0.03, oitavas = 1, tipo = BIOME_NOISE_TYPE_SIMPLEX, operacao = BIOME_NOISE_OP_ADD},
		{amplitude = 6, frequencia = 0.015, oitavas = 4, tipo = BIOME_NOISE_TYPE_CELLULAR, operacao = BIOME_NOISE_OP_SUBTRACT},
	}

	sample_coordinates := [][2]i32{
		{0, 0},
		{-100, -200},
		{-1024, 512},
		{2048, -4096},
		{17, 93},
		{-3000, -3000},
		{-3000, 3000},
	}
	expected_heights := []u32{32, 33, 26, 38, 37, 49, 46}
	expected_biomes := []u32{0, 1, 0, 1, 0, 2, 2}

	for coordinate, sample_index in sample_coordinates {
		height_a, biome_a := worldgen_column_cpu(globals, biomes, layers, coordinate[0], coordinate[1])
		height_b, biome_b := worldgen_column_cpu(globals, biomes, layers, coordinate[0], coordinate[1])
		testing.expect_value(test_context, height_a, height_b)
		testing.expect_value(test_context, biome_a, biome_b)
		testing.expect_value(test_context, height_a, expected_heights[sample_index])
		testing.expect_value(test_context, biome_a, expected_biomes[sample_index])
	}

	layers_octaves_one := make([]BiomeNoiseLayer, len(layers))
	defer delete(layers_octaves_one)
	copy(layers_octaves_one, layers)
	layers_octaves_one[2].oitavas = 1
	layers_octaves_one[4].oitavas = 1
	for coordinate in sample_coordinates {
		height_multi, biome_multi := worldgen_column_cpu(globals, biomes, layers, coordinate[0], coordinate[1])
		height_single, biome_single := worldgen_column_cpu(globals, biomes, layers_octaves_one, coordinate[0], coordinate[1])
		testing.expect_value(test_context, height_multi, height_single)
		testing.expect_value(test_context, biome_multi, biome_single)
	}

	perlin_state := fnl_create_state(1337)
	perlin_state.noise_type = FNL_NOISE_PERLIN
	perlin_state.frequency = 1.0
	exact_neg_noise := fnl_get_noise_2d(perlin_state, -2.0, -3.0)
	testing.expect(test_context, !math.is_nan(exact_neg_noise), "noise em inteiros negativos não pode ser NaN")

	cellular_state := fnl_create_state(42)
	cellular_state.noise_type = FNL_NOISE_CELLULAR
	cellular_state.frequency = 0.05
	cellular_value := fnl_get_noise_2d(cellular_state, -37.5, 19.25)
	testing.expect(test_context, math.abs(cellular_value - f32(-0.9058933258056641)) < 1e-6, "cellular parity deve bater")
}

@(test)
test_structure_cell_candidate_and_rotation :: proc(test_context: ^testing.T) {
	first := structure_cell_candidate(1337, -7, 13)
	second := structure_cell_candidate(1337, -7, 13)
	testing.expect_value(test_context, first, second)

	for cell_x := i32(-16); cell_x <= 16; cell_x += 1 {
		for cell_z := i32(-16); cell_z <= 16; cell_z += 1 {
			candidate := structure_cell_candidate(1337, cell_x, cell_z)
			testing.expect(test_context, candidate.roll_per_mille < 1000, "roll_per_mille deve estar em [0, 999]")
			testing.expect(test_context, candidate.rotation_steps < 4, "rotation_steps deve estar em [0, 3]")
			testing.expect(test_context, candidate.local_x >= 0 && candidate.local_x < STRUCTURE_CELL_SIZE, "local_x fora de [0, 15]")
			testing.expect(test_context, candidate.local_z >= 0 && candidate.local_z < STRUCTURE_CELL_SIZE, "local_z fora de [0, 15]")
		}
	}

	size := [3]u32{3, 5, 2}
	point := [3]u32{1, 2, 0}

	testing.expect_value(test_context, structure_rotated_size(size, 0), [3]u32{3, 5, 2})
	testing.expect_value(test_context, structure_rotated_size(size, 1), [3]u32{2, 5, 3})
	testing.expect_value(test_context, structure_rotated_size(size, 2), [3]u32{3, 5, 2})
	testing.expect_value(test_context, structure_rotated_size(size, 3), [3]u32{2, 5, 3})

	testing.expect_value(test_context, structure_rotate_local_coordinate(point, size, 0), [3]u32{1, 2, 0})
	testing.expect_value(test_context, structure_rotate_local_coordinate(point, size, 1), [3]u32{0, 2, 1})
	testing.expect_value(test_context, structure_rotate_local_coordinate(point, size, 2), [3]u32{1, 2, 1})
	testing.expect_value(test_context, structure_rotate_local_coordinate(point, size, 3), [3]u32{1, 2, 1})

	current_point := point
	current_size := size
	for _ in 0 ..< 4 {
		current_point = structure_rotate_local_coordinate(current_point, current_size, 1)
		current_size = structure_rotated_size(current_size, 1)
	}
	testing.expect_value(test_context, current_size, size)
	testing.expect_value(test_context, current_point, point)
}

@(test)
test_vpack_v10_tags_rules_and_tickers_roundtrip :: proc(test_context: ^testing.T) {
	block_names := []string{"core:air", "core:stone"}
	block_registry := []BlockDefinition{{}, {mesh_template_index = 1}}
	block_physics := []PhysicsDefinition{{}, {flags = PHYSICS_FLAG_BLOCKING | PHYSICS_FLAG_HITTABLE}}

	mip0 := make([]u8, 4 * 4 * 4)
	defer delete(mip0)
	for pixel_index in 0 ..< 16 {
		mip0[pixel_index * 4 + 3] = 255
	}
	mip_chain := texture_mip_chain_generate(mip0, 4, 4, 1, 0, true)
	defer texture_mip_chain_destroy(&mip_chain)

	source := VpackData {
		mods                = []VpackModInfo{{mod_id = "core", mod_version = "1.0.0"}},
		block_names         = block_names,
		block_registry      = block_registry,
		block_physics       = block_physics,
		mesh_templates      = []MeshTemplate{{}, {flags = TEMPLATE_FLAG_FULL_CUBE}},
		sparse_descriptors  = []SparseTemplateDescriptor{{}, {}},
		biome_globals       = BiomeGlobals{semente = 1337},
		texture_mip_chain   = mip_chain,
		mob_tags            = []VpackStringPair{{key = "predator", value = "core:wolf"}},
		structure_tags      = []VpackStringPair{{key = "tree", value = "core:oak"}},
		block_rules         = []VpackStringPair{{key = "core:stone", value = `{"blast_resistance":6.0}`}},
		world_tickers       = []VpackStringPair{{key = "mob:core:wolf", value = `[]`}},
	}

	encoded, encode_error := vpack_encode(&source)
	testing.expect_value(test_context, encode_error, "")
	defer delete(encoded)

	decoded, decode_error := vpack_decode(encoded)
	testing.expect_value(test_context, decode_error, "")
	defer vpack_data_destroy(&decoded)

	testing.expect_value(test_context, len(decoded.mob_tags), 1)
	testing.expect_value(test_context, decoded.mob_tags[0].key, "predator")
	testing.expect_value(test_context, decoded.mob_tags[0].value, "core:wolf")
	testing.expect_value(test_context, len(decoded.structure_tags), 1)
	testing.expect_value(test_context, decoded.structure_tags[0].key, "tree")
	testing.expect_value(test_context, len(decoded.block_rules), 1)
	testing.expect_value(test_context, decoded.block_rules[0].key, "core:stone")
	testing.expect_value(test_context, len(decoded.world_tickers), 1)
	testing.expect_value(test_context, decoded.world_tickers[0].key, "mob:core:wolf")
}

@(test)
test_vpack_text_rules_roundtrip :: proc(test_context: ^testing.T) {
	mip0 := make([]u8, 4 * 4 * 4)
	defer delete(mip0)
	mip_chain := texture_mip_chain_generate(mip0, 4, 4, 1, 0, true)
	defer texture_mip_chain_destroy(&mip_chain)

	source := VpackData {
		block_names         = []string{"core:air"},
		block_registry      = []BlockDefinition{{}},
		block_physics       = []PhysicsDefinition{{}},
		mesh_templates      = []MeshTemplate{{}},
		sparse_descriptors  = []SparseTemplateDescriptor{{}},
		emitter_definitions = []LightEmitterDefinition{{}},
		texture_mip_chain   = mip_chain,
		vegetation_rules    = []VpackStringPair {
			{key = "core:oak", value = `{"name":"core:oak","structure":"core:oak_tree"}`},
			{key = "core:rose", value = `{"block":"core:rose","name":"core:rose"}`},
		},
		biome_definitions   = []BiomeDefinition{{}},
		biome_properties    = []VpackStringPair{{key = "core:prado", value = `{"atmosphere":{}}`}},
		particle_effects    = []VpackStringPair{{key = "core:petalas", value = `{"size":0.1}`}},
	}

	encoded, encode_error := vpack_encode(&source)
	testing.expect_value(test_context, encode_error, "")
	defer delete(encoded)

	decoded, decode_error := vpack_decode(encoded)
	testing.expect_value(test_context, decode_error, "")
	defer vpack_data_destroy(&decoded)

	testing.expect_value(test_context, len(decoded.vegetation_rules), 2)
	testing.expect_value(test_context, decoded.vegetation_rules[0].key, "core:oak")
	testing.expect_value(test_context, decoded.vegetation_rules[1].value, `{"block":"core:rose","name":"core:rose"}`)
	testing.expect_value(test_context, decoded.biome_properties[0].key, "core:prado")
	testing.expect_value(test_context, decoded.particle_effects[0].value, `{"size":0.1}`)
}

@(test)
test_vpack_v14_biome_names_roundtrip :: proc(test_context: ^testing.T) {
	mip0 := make([]u8, 4 * 4 * 4)
	defer delete(mip0)
	mip_chain := texture_mip_chain_generate(mip0, 4, 4, 1, 0, true)
	defer texture_mip_chain_destroy(&mip_chain)

	source := VpackData {
		block_names         = []string{"core:air"},
		block_registry      = []BlockDefinition{{}},
		block_physics       = []PhysicsDefinition{{}},
		mesh_templates      = []MeshTemplate{{}},
		sparse_descriptors  = []SparseTemplateDescriptor{{}},
		emitter_definitions = []LightEmitterDefinition{{}},
		biome_definitions   = []BiomeDefinition{{}, {}},
		biome_names         = []string{"core:planicies", "core:planicies 2"},
		texture_mip_chain   = mip_chain,
	}

	encoded, encode_error := vpack_encode(&source)
	testing.expect_value(test_context, encode_error, "")
	defer delete(encoded)

	decoded, decode_error := vpack_decode(encoded)
	testing.expect_value(test_context, decode_error, "")
	defer vpack_data_destroy(&decoded)

	testing.expect_value(test_context, len(decoded.biome_names), 2)
	testing.expect_value(test_context, decoded.biome_names[0], "core:planicies")
	testing.expect_value(test_context, decoded.biome_names[1], "core:planicies 2")
}
