package vpack

import "core:fmt"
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
