package main

import "core:c"
import "core:encoding/json"
import "core:fmt"
import "core:math"
import "core:mem"
import "core:slice"
import "core:strings"
import stbi "vendor:stb/image"
import vpack "../../src/vpack"

TEXTURE_FACE_TO_SLOT :: [6]int{2, 3, 4, 5, 1, 0}

BuilderState :: struct {
	templates:          [dynamic]vpack.MeshTemplate,
	sparse_descriptors: [dynamic]vpack.SparseTemplateDescriptor,
	heavy_templates:    [dynamic]vpack.HeavyTemplate,
	meshlets:           [dynamic]vpack.TemplateMeshlet,
	vertices:           [dynamic][4]f32,
	colors:             [dynamic]u32,
	triangles:          [dynamic]u32,
	uvs:                [dynamic][2]f32,
	sparse_bitmasks:    [dynamic]u32,
	sparse_palettes:    [dynamic]u32,
	sparse_colors:      [dynamic]u8,
	mesh_cache:         map[string]u32,
	mesh_hash_cache:    map[u64]u32,
	emitters:           [dynamic]vpack.LightEmitterDefinition,
	emitter_cache:      map[string]u32,
	texture_layers:     [dynamic]DecodedTextureLayer,
	texture_hash_cache: map[u64]u32,
	texture_width:      int,
	texture_height:     int,
}

DecodedTextureLayer :: struct {
	canonical_name: string,
	rgba_pixels:    []u8,
}

build_vpack_data :: proc(resolved: ^ResolvedPack, max_mip_levels: u32) -> vpack.VpackData {
	state: BuilderState
	state.templates = make([dynamic]vpack.MeshTemplate, 0, 32)
	state.sparse_descriptors = make([dynamic]vpack.SparseTemplateDescriptor, 0, 32)
	state.heavy_templates = make([dynamic]vpack.HeavyTemplate, 0, 16)
	state.meshlets = make([dynamic]vpack.TemplateMeshlet, 0, 64)
	state.vertices = make([dynamic][4]f32, 0, 1024)
	state.colors = make([dynamic]u32, 0, 1024)
	state.triangles = make([dynamic]u32, 0, 1024)
	state.uvs = make([dynamic][2]f32, 0, 256)
	state.sparse_bitmasks = make([dynamic]u32, 0, vpack.SPARSE_BITMASK_WORDS)
	state.sparse_palettes = make([dynamic]u32, 0, vpack.SPARSE_PALETTE_MAX)
	state.sparse_colors = make([dynamic]u8, 0, vpack.SPARSE_CELL_COUNT)
	state.mesh_cache = make(map[string]u32, 32)
	state.mesh_hash_cache = make(map[u64]u32, 32)
	state.emitters = make([dynamic]vpack.LightEmitterDefinition, 0, 16)
	state.emitter_cache = make(map[string]u32, 16)
	state.texture_layers = make([dynamic]DecodedTextureLayer, 0, 32)
	state.texture_hash_cache = make(map[u64]u32, 32)
	defer {
		delete(state.mesh_cache)
		delete(state.mesh_hash_cache)
		delete(state.emitter_cache)
		for layer in state.texture_layers do delete(layer.rgba_pixels)
		delete(state.texture_layers)
		delete(state.texture_hash_cache)
	}

	append(&state.templates, vpack.MeshTemplate{uv_offset = vpack.NO_TEMPLATE_UV_OFFSET})
	append(&state.sparse_descriptors, vpack.SparseTemplateDescriptor{})
	append(&state.emitters, vpack.LightEmitterDefinition{})

	for canonical_name, emitter_entry in resolved.emitters {
		definition := parse_light_object(fmt.tprintf("emitter '{}'", canonical_name), emitter_entry.fields)
		emitter_index := u32(len(state.emitters))
		append(&state.emitters, definition)
		state.emitter_cache[canonical_name] = emitter_index
	}

	block_count := len(resolved.block_id_order)
	block_names := make([]string, block_count)
	block_registry := make([]vpack.BlockDefinition, block_count)
	block_physics := make([]vpack.PhysicsDefinition, block_count)
	block_names[0] = strings.clone("core:air")

	for block_id in 1 ..< block_count {
		block_idx := resolved.block_id_order[block_id]
		if block_idx < 0 {
			block_names[block_id] = strings.clone("")
			continue
		}
		block_entry := resolved.blocks[block_idx]
		context_label := fmt.tprintf("bloco '{}'", block_entry.canonical_name)
		fields := block_entry.fields

		mesh_value, has_mesh := fields["mesh"]
		if !has_mesh {
			fatal("{}: campo 'mesh' obrigatório", context_label)
		}
		template_index := resolve_and_append_mesh(&state, resolved, context_label, mesh_value)

		texture_value, has_texture := fields["texture"]
		if !has_texture {
			fatal("{}: campo 'texture' obrigatório", context_label)
		}
		albedo_faces := resolve_texture_faces(&state, resolved, context_label, texture_value)

		transparent := false
		if transparent_val, has_transparent := fields["transparent"]; has_transparent {
			bool_val, ok := transparent_val.(bool)
			if !ok do fatal("{}: 'transparent' deve ser booleano", context_label)
			transparent = bool_val
		}

		flags: u32 = vpack.BLOCK_DEFINITION_FLAG_TRANSPARENT if transparent else 0
		if cast_val, has_cast := fields["cast_shadows"]; has_cast {
			bool_val, ok := cast_val.(bool)
			if !ok do fatal("{}: 'cast_shadows' deve ser booleano", context_label)
			if bool_val do flags |= vpack.BLOCK_DEFINITION_FLAG_CAST_SHADOWS
		}

		solid_explicit := false
		solid_value := true
		if solid_val, has_solid := fields["solid"]; has_solid {
			bool_val, ok := solid_val.(bool)
			if !ok do fatal("{}: 'solid' deve ser booleano", context_label)
			solid_explicit = true
			solid_value = bool_val
			if !bool_val do flags |= vpack.BLOCK_DEFINITION_FLAG_NON_SOLID
		}

		template_info := state.templates[template_index]
		is_vmesh := (template_info.flags & vpack.TEMPLATE_FLAG_VMESH) != 0
		is_full_cube := (template_info.flags & vpack.TEMPLATE_FLAG_FULL_CUBE) != 0
		if is_vmesh && !is_full_cube && !solid_explicit {
			flags |= vpack.BLOCK_DEFINITION_FLAG_NON_SOLID
			solid_value = false
		}

		emission_color: [3]f32
		if emission_val, has_emission := fields["emission"]; has_emission {
			emission_color = parse_emission_color(context_label, emission_val)
		}

		emitter_def_index: u32 = 0
		if light_val, has_light := fields["light"]; has_light && light_val != nil {
			if light_name, is_string := light_val.(string); is_string {
				resolved_idx, found := state.emitter_cache[light_name]
				if !found do fatal("{}: emissor '{}' não encontrado", context_label, light_name)
				emitter_def_index = resolved_idx
			} else if light_object, is_object := light_val.(json.Object); is_object {
				definition := parse_light_object(fmt.tprintf("{}.light", context_label), light_object)
				emitter_def_index = u32(len(state.emitters))
				append(&state.emitters, definition)
			} else {
				fatal("{}: campo 'light' deve ser string ou objeto", context_label)
			}
		}

		block_registry[block_id] = vpack.BlockDefinition {
			mesh_template_index = template_index,
			pbr_texture_index   = 0,
			flags               = flags,
			albedo_faces        = albedo_faces,
			emitter_def_index   = emitter_def_index,
			emission_color      = emission_color,
		}
		block_names[block_id] = strings.clone(block_entry.canonical_name)

		default_physics_flags: u32 = vpack.PHYSICS_FLAG_HITTABLE
		if solid_value {
			default_physics_flags |= vpack.PHYSICS_FLAG_BLOCKING
		}
		physics_val, _ := fields["physics"]
		block_physics[block_id] = parse_physics_object(context_label, physics_val, default_physics_flags)
	}

	biomes, biome_layers := build_biomes(resolved)
	biome_globals := resolved.worldgen
	biome_globals.num_biomas = u32(len(biomes))
	biome_globals.num_camadas_total = u32(len(biome_layers))

	texture_mip_chain := build_texture_mip_chain(&state, max_mip_levels)

	mods_copy := make([]vpack.VpackModInfo, len(resolved.mods))
	for mod_info, index in resolved.mods {
		mods_copy[index] = vpack.VpackModInfo {
			mod_id      = strings.clone(mod_info.mod_id),
			mod_version = strings.clone(mod_info.mod_version),
		}
	}

	return vpack.VpackData {
		mods                = mods_copy,
		block_names         = block_names,
		block_registry      = block_registry,
		block_physics       = block_physics,
		mesh_templates      = state.templates[:],
		heavy_templates     = state.heavy_templates[:],
		template_meshlets   = state.meshlets[:],
		template_vertices   = state.vertices[:],
		template_colors     = state.colors[:],
		template_triangles  = state.triangles[:],
		template_uvs        = state.uvs[:],
		sparse_descriptors  = state.sparse_descriptors[:],
		sparse_bitmasks     = state.sparse_bitmasks[:],
		sparse_palettes     = state.sparse_palettes[:],
		sparse_colors       = state.sparse_colors[:],
		emitter_definitions = state.emitters[:],
		biome_globals       = biome_globals,
		biome_definitions   = biomes,
		biome_noise_layers  = biome_layers,
		texture_mip_chain   = texture_mip_chain,
	}
}

@(private="file")
resolve_and_append_mesh :: proc(
	state: ^BuilderState,
	resolved: ^ResolvedPack,
	context_label: string,
	mesh_value: json.Value,
) -> u32 {
	if mesh_string, is_string := mesh_value.(string); is_string {
		if cached, ok := state.mesh_cache[mesh_string]; ok {
			return cached
		}
		if mesh_string == "builtin:cube" {
			data := vpack.build_builtin_cube(context.temp_allocator)
			index := append_inline_mesh_data(state, context_label, data.vertices, data.triangles, data.cull_tags, data.uvs)
			state.mesh_cache[mesh_string] = index
			return index
		}
		if mesh_string == "builtin:cross" {
			data := vpack.build_builtin_cross(context.temp_allocator)
			index := append_inline_mesh_data(state, context_label, data.vertices, data.triangles, data.cull_tags, data.uvs)
			state.mesh_cache[mesh_string] = index
			return index
		}

		mesh_entry, found := resolved.meshes[mesh_string]
		if !found {
			fatal("{}: malha '{}' não encontrada", context_label, mesh_string)
		}
		if cached_by_hash, ok := state.mesh_hash_cache[mesh_entry.content_hash]; ok {
			state.mesh_cache[mesh_string] = cached_by_hash
			return cached_by_hash
		}

		index: u32
		if mesh_entry.is_vmesh {
			index = append_vmesh_bytes(state, context_label, mesh_entry.raw_bytes)
		} else {
			index = append_json_mesh_bytes(state, context_label, mesh_entry.raw_bytes)
		}
		state.mesh_cache[mesh_string] = index
		state.mesh_hash_cache[mesh_entry.content_hash] = index
		return index
	}

	if mesh_object, is_object := mesh_value.(json.Object); is_object {
		builtin_val, has_builtin := mesh_object["builtin"]
		builtin_name, is_builtin_str := builtin_val.(string)
		if !has_builtin || !is_builtin_str {
			fatal("{}: objeto 'mesh' deve declarar 'builtin'", context_label)
		}
		if builtin_name == "inset_cube" {
			inset: f64 = 0.0625
			if inset_val, has_inset := mesh_object["inset"]; has_inset {
				parsed_inset, ok := json_number(inset_val)
				if !ok || parsed_inset < 0 || parsed_inset >= 0.5 {
					fatal("{}: 'mesh.inset' deve estar em [0, 0.5)", context_label)
				}
				inset = parsed_inset
			}
			cache_key := fmt.tprintf("builtin:inset_cube:%.6f", inset)
			if cached, ok := state.mesh_cache[cache_key]; ok {
				return cached
			}
			data := vpack.build_builtin_inset_cube(inset, context.temp_allocator)
			index := append_inline_mesh_data(state, context_label, data.vertices, data.triangles, data.cull_tags, data.uvs)
			state.mesh_cache[strings.clone(cache_key, context.temp_allocator)] = index
			return index
		}
		fatal("{}: malha builtin desconhecida '{}'", context_label, builtin_name)
	}

	fatal("{}: campo 'mesh' deve ser string ou objeto builtin", context_label)
}

@(private="file")
append_vmesh_bytes :: proc(state: ^BuilderState, context_label: string, raw_bytes: []u8) -> u32 {
	source, parse_error := vpack.vmesh_parse_bytes(context_label, raw_bytes)
	if parse_error != "" {
		fatal("{}", parse_error)
	}

	flags := (source.file_flags & ~u32(vpack.TEMPLATE_FLAG_HEAVY)) | vpack.TEMPLATE_FLAG_VMESH
	if !source.sparse_present {
		flags &= ~u32(vpack.TEMPLATE_FLAG_SPARSE_PRESENT)
	}

	template_index := u32(len(state.templates))
	sparse_descriptor := vpack.SparseTemplateDescriptor{}
	if source.sparse_present {
		sparse_descriptor = vpack.SparseTemplateDescriptor {
			bitmask_word_offset = u32(len(state.sparse_bitmasks)),
			palette_offset      = u32(len(state.sparse_palettes)),
			color_offset        = u32(len(state.sparse_colors)),
			palette_count       = source.sparse_header.palette_count,
			source_size_x       = source.sparse_header.source_size_x,
			source_size_y       = source.sparse_header.source_size_y,
			source_size_z       = source.sparse_header.source_size_z,
		}
		append(&state.sparse_bitmasks, ..source.sparse_bitmask)
		append(&state.sparse_palettes, ..source.sparse_palette)
		append(&state.sparse_colors, ..source.sparse_color)
	}
	append(&state.sparse_descriptors, sparse_descriptor)

	vertex_base := u32(len(state.vertices))
	triangle_base := u32(len(state.triangles))

	if len(source.meshlets) == 1 {
		meshlet := source.meshlets[0]
		worst := vpack.compute_worst_case_tris(source.tris)
		if meshlet.vertex_count <= vpack.MAX_TEMPLATE_VERTICES &&
		   meshlet.triangle_count <= vpack.MAX_TEMPLATE_TRIANGLES &&
		   worst <= vpack.MAX_TEMPLATE_TRIANGLES {
			append(&state.vertices, ..source.verts)
			append(&state.colors, ..source.cols)
			append(&state.triangles, ..source.tris)
			append(&state.templates, vpack.MeshTemplate {
				vertex_offset   = vertex_base,
				vertex_count    = meshlet.vertex_count,
				triangle_offset = triangle_base,
				triangle_count  = meshlet.triangle_count,
				worst_case_tris = worst,
				flags           = flags,
				uv_offset       = vpack.NO_TEMPLATE_UV_OFFSET,
				heavy_index     = 0,
			})
			return template_index
		}
	}

	heavy_index := u32(len(state.heavy_templates))
	meshlet_base := u32(len(state.meshlets))

	append(&state.vertices, ..source.verts)
	append(&state.colors, ..source.cols)
	append(&state.triangles, ..source.tris)

	for meshlet in source.meshlets {
		emitted := meshlet
		emitted.vertex_offset += vertex_base
		emitted.triangle_offset += triangle_base
		emitted.uv_offset = vpack.NO_TEMPLATE_UV_OFFSET
		append(&state.meshlets, emitted)
	}

	append(&state.heavy_templates, vpack.HeavyTemplate {
		meshlet_base  = meshlet_base,
		meshlet_count = u32(len(source.meshlets)),
		lod_info      = 1 << 16,
		lod_error     = 0.0,
	})

	append(&state.templates, vpack.MeshTemplate {
		flags       = flags | vpack.TEMPLATE_FLAG_HEAVY,
		uv_offset   = vpack.NO_TEMPLATE_UV_OFFSET,
		heavy_index = heavy_index,
	})
	return template_index
}

JsonCustomMesh :: struct {
	name:      string     `json:"name"`,
	vertices:  [][3]f64   `json:"vertices"`,
	triangles: [][3]i64   `json:"triangles"`,
	cull_tags: []i64      `json:"cull_tags"`,
	uvs:       [][2]f64   `json:"uvs"`,
}

@(private="file")
append_json_mesh_bytes :: proc(state: ^BuilderState, context_label: string, raw_bytes: []u8) -> u32 {
	mesh: JsonCustomMesh
	unmarshal_error := json.unmarshal(raw_bytes, &mesh, allocator = context.temp_allocator)
	if unmarshal_error != nil {
		fatal("{}: malha JSON inválida: {}", context_label, unmarshal_error)
	}
	return append_inline_mesh_data(state, context_label, mesh.vertices, mesh.triangles, mesh.cull_tags, mesh.uvs)
}

@(private="file")
append_inline_mesh_data :: proc(
	state: ^BuilderState,
	context_label: string,
	mesh_vertices: [][3]f64,
	mesh_triangles: [][3]i64,
	cull_tags: []i64,
	mesh_uvs: [][2]f64,
) -> u32 {
	if len(mesh_vertices) == 0 || len(mesh_vertices) > vpack.MAX_TEMPLATE_VERTICES {
		fatal("{}: quantidade de vértices inválida ({}, máximo {})", context_label, len(mesh_vertices), vpack.MAX_TEMPLATE_VERTICES)
	}
	if len(mesh_triangles) == 0 || len(mesh_triangles) > vpack.MAX_TEMPLATE_TRIANGLES {
		fatal("{}: quantidade de triângulos inválida ({}, máximo {})", context_label, len(mesh_triangles), vpack.MAX_TEMPLATE_TRIANGLES)
	}
	for vertex, vertex_index in mesh_vertices {
		if vertex.x < 0 || vertex.x > 1 || vertex.y < 0 || vertex.y > 1 || vertex.z < 0 || vertex.z > 1 {
			fatal("{}: vértice {} fora de [0,1]³", context_label, vertex_index)
		}
	}
	has_uvs := mesh_uvs != nil
	if has_uvs && len(mesh_uvs) != len(mesh_vertices) {
		fatal("{}: {} UVs para {} vértices", context_label, len(mesh_uvs), len(mesh_vertices))
	}

	packed_triangles := make([]u32, len(mesh_triangles), context.temp_allocator)
	has_flush_faces := false
	for triangle, triangle_index in mesh_triangles {
		for idx in triangle {
			if idx < 0 || idx >= i64(len(mesh_vertices)) {
				fatal("{}: triângulo {} índice {} fora do range", context_label, triangle_index, idx)
			}
		}
		tag := vpack.CULL_FACE_NEVER
		if cull_tags != nil {
			if len(cull_tags) != len(mesh_triangles) {
				fatal("{}: {} cull_tags para {} triângulos", context_label, len(cull_tags), len(mesh_triangles))
			}
			raw_tag := cull_tags[triangle_index]
			if (raw_tag >= 0 && raw_tag <= 5) || raw_tag == i64(vpack.CULL_FACE_NEVER) {
				tag = u32(raw_tag)
			} else {
				fatal("{}: cull_tag inválido {}", context_label, raw_tag)
			}
		}
		if tag <= 5 do has_flush_faces = true
		packed_triangles[triangle_index] = vpack.pack_template_triangle(u32(triangle.x), u32(triangle.y), u32(triangle.z), tag)
	}

	worst := vpack.compute_worst_case_tris(packed_triangles)
	if worst > vpack.MAX_TEMPLATE_TRIANGLES {
		fatal("{}: pior caso de {} triângulos excede {}", context_label, worst, vpack.MAX_TEMPLATE_TRIANGLES)
	}

	uv_offset := vpack.NO_TEMPLATE_UV_OFFSET
	if has_uvs {
		uv_offset = u32(len(state.uvs))
		for uv, uv_index in mesh_uvs {
			if uv.x < 0 || uv.x > 1 || uv.y < 0 || uv.y > 1 {
				fatal("{}: UV {} fora de [0,1]²", context_label, uv_index)
			}
			append(&state.uvs, [2]f32{f32(uv.x), f32(uv.y)})
		}
	}

	flags := u32(0)
	if has_flush_faces do flags |= vpack.TEMPLATE_FLAG_HAS_FLUSH_FACES
	if vpack.mesh_is_unit_full_cube(mesh_vertices, mesh_triangles, cull_tags) {
		flags |= vpack.TEMPLATE_FLAG_FULL_CUBE
	}

	template_index := u32(len(state.templates))
	append(&state.templates, vpack.MeshTemplate {
		vertex_offset   = u32(len(state.vertices)),
		vertex_count    = u32(len(mesh_vertices)),
		triangle_offset = u32(len(state.triangles)),
		triangle_count  = u32(len(packed_triangles)),
		worst_case_tris = worst,
		flags           = flags,
		uv_offset       = uv_offset,
	})
	append(&state.sparse_descriptors, vpack.SparseTemplateDescriptor{})

	for vertex in mesh_vertices {
		append(&state.vertices, [4]f32{f32(vertex.x), f32(vertex.y), f32(vertex.z), 0})
		append(&state.colors, 0)
	}
	for triangle in packed_triangles {
		append(&state.triangles, triangle)
	}

	return template_index
}

@(private="file")
resolve_texture_faces :: proc(
	state: ^BuilderState,
	resolved: ^ResolvedPack,
	context_label: string,
	texture_value: json.Value,
) -> [6]u32 {
	face_names: [6]string

	if string_value, is_string := texture_value.(string); is_string {
		if string_value == "" do fatal("{}: campo 'texture' vazio", context_label)
		for index in 0 ..< 6 do face_names[index] = string_value
	} else if object, is_object := texture_value.(json.Object); is_object {
		if all_val, has_all := object["all"]; has_all {
			all_str, ok := all_val.(string)
			if !ok || all_str == "" do fatal("{}: 'texture.all' deve ser string não vazia", context_label)
			for index in 0 ..< 6 do face_names[index] = all_str
		}
		if sides_val, has_sides := object["sides"]; has_sides {
			sides_str, ok := sides_val.(string)
			if !ok || sides_str == "" do fatal("{}: 'texture.sides' deve ser string não vazia", context_label)
			face_names[0] = sides_str
			face_names[1] = sides_str
			face_names[4] = sides_str
			face_names[5] = sides_str
		}
		face_keys := [6]string{"top", "bottom", "front", "back", "left", "right"}
		face_to_slot := TEXTURE_FACE_TO_SLOT
		for key, key_index in face_keys {
			if face_val, has_face := object[key]; has_face {
				face_str, ok := face_val.(string)
				if !ok || face_str == "" do fatal("{}: 'texture.{}' deve ser string não vazia", context_label, key)
				face_names[face_to_slot[key_index]] = face_str
			}
		}
		for key, key_index in face_keys {
			if face_names[face_to_slot[key_index]] == "" {
				fatal("{}: face '{}' sem textura definida (use 'all', 'sides' ou especifique a face)", context_label, key)
			}
		}
		for key in object {
			switch key {
			case "all", "sides", "top", "bottom", "front", "back", "left", "right":
			case:
				fatal("{}: chave de textura desconhecida 'texture.{}'", context_label, key)
			}
		}
	} else {
		fatal("{}: campo 'texture' deve ser string ou objeto", context_label)
	}

	face_layers: [6]u32
	for slot in 0 ..< 6 {
		face_layers[slot] = resolve_and_decode_texture_layer(state, resolved, context_label, face_names[slot])
	}
	return face_layers
}

@(private="file")
resolve_and_decode_texture_layer :: proc(
	state: ^BuilderState,
	resolved: ^ResolvedPack,
	context_label: string,
	texture_name: string,
) -> u32 {
	entry, found := resolved.textures[texture_name]
	if !found {
		fatal("{}: textura '{}' não encontrada", context_label, texture_name)
	}
	if cached_layer, ok := state.texture_hash_cache[entry.content_hash]; ok {
		return cached_layer
	}

	width, height, channels: c.int
	decoded := stbi.load_from_memory(raw_data(entry.png_bytes), c.int(len(entry.png_bytes)), &width, &height, &channels, 4)
	if decoded == nil {
		fatal("{}: falha ao decodificar textura '{}': {}", context_label, texture_name, stbi.failure_reason())
	}
	defer stbi.image_free(decoded)

	if width <= 0 || height <= 0 || width > vpack.MAX_ASSET_TEXTURE_DIM || height > vpack.MAX_ASSET_TEXTURE_DIM {
		fatal("{}: dimensões inválidas em '{}' ({}x{})", context_label, texture_name, width, height)
	}

	if state.texture_width == 0 {
		state.texture_width = int(width)
		state.texture_height = int(height)
	} else if int(width) != state.texture_width || int(height) != state.texture_height {
		fatal(
			"{}: textura '{}' tem dimensões {}x{}, divergente de {}x{}",
			context_label, texture_name, width, height, state.texture_width, state.texture_height,
		)
	}

	layer_byte_count := int(width) * int(height) * 4
	rgba_pixels := make([]u8, layer_byte_count)
	mem.copy(raw_data(rgba_pixels), decoded, layer_byte_count)
	vpack.flip_rows_rgba(rgba_pixels, int(width), int(height))

	layer_index := u32(len(state.texture_layers))
	append(&state.texture_layers, DecodedTextureLayer {
		canonical_name = entry.canonical_name,
		rgba_pixels    = rgba_pixels,
	})
	state.texture_hash_cache[entry.content_hash] = layer_index
	return layer_index
}

@(private="file")
build_texture_mip_chain :: proc(state: ^BuilderState, max_mip_levels: u32) -> vpack.Texture_Mip_Chain {
	layer_count := u32(len(state.texture_layers))
	if layer_count == 0 {
		fatal("nenhuma textura referenciada pelos blocos do pack")
	}
	width := u32(state.texture_width)
	height := u32(state.texture_height)
	layer_bytes := int(width) * int(height) * 4
	mip0 := make([]u8, layer_bytes * int(layer_count), context.temp_allocator)
	for layer, layer_index in state.texture_layers {
		mem.copy(raw_data(mip0[layer_index * layer_bytes:]), raw_data(layer.rgba_pixels), layer_bytes)
	}
	return vpack.texture_mip_chain_generate(mip0, width, height, layer_count, max_mip_levels, true)
}

@(private="file")
build_biomes :: proc(resolved: ^ResolvedPack) -> ([]vpack.BiomeDefinition, []vpack.BiomeNoiseLayer) {
	if len(resolved.biomes) == 0 {
		fatal("nenhum bioma definido nos mods carregados")
	}

	biomes := make([]vpack.BiomeDefinition, len(resolved.biomes))
	layers := make([dynamic]vpack.BiomeNoiseLayer, 0, len(resolved.biomes) * 2)

	for biome_entry, biome_index in resolved.biomes {
		context_label := fmt.tprintf("bioma '{}'", biome_entry.canonical_name)
		fields := biome_entry.fields

		climate_val, has_climate := fields["climate"]
		climate_obj, is_climate_obj := climate_val.(json.Object)
		if !has_climate || !is_climate_obj {
			fatal("{}: campo 'climate' obrigatório ({{\"temperature\": ..., \"humidity\": ...}})", context_label)
		}
		temperature, ok_t := json_number(climate_obj["temperature"])
		humidity, ok_h := json_number(climate_obj["humidity"])
		if !ok_t || !ok_h {
			fatal("{}: 'climate.temperature' e 'climate.humidity' devem ser números", context_label)
		}
		if temperature < -1 || temperature > 1 || humidity < -1 || humidity > 1 {
			fatal("{}: centro climático ({}, {}) fora de [-1, 1]²", context_label, temperature, humidity)
		}

		base_height_val, ok_bh := json_number(fields["base_height"])
		if !ok_bh do fatal("{}: campo 'base_height' obrigatório", context_label)

		surface_id := resolve_biome_block_id(resolved, context_label, "surface_block", fields["surface_block"], true)
		subsurface_id := resolve_biome_block_id(resolved, context_label, "subsurface_block", fields["subsurface_block"], true)
		deep_id := subsurface_id
		if deep_val, has_deep := fields["deep_block"]; has_deep && deep_val != nil {
			deep_id = resolve_biome_block_id(resolved, context_label, "deep_block", deep_val, false)
		}

		subsurface_depth := vpack.BIOME_DEFAULT_SUBSURFACE_DEPTH
		if depth_val, has_depth := fields["subsurface_depth"]; has_depth {
			depth_num, ok_depth := json_number(depth_val)
			if !ok_depth || depth_num < 0 || depth_num > f64(max(u32)) {
				fatal("{}: 'subsurface_depth' inválido", context_label)
			}
			subsurface_depth = u32(depth_num)
		}

		flags := u32(0)
		plant_block_id := u32(0)
		if plant_val, has_plant := fields["plant_block"]; has_plant && plant_val != nil {
			plant_block_id = resolve_biome_block_id(resolved, context_label, "plant_block", plant_val, false)
			if plant_block_id != 0 {
				flags |= vpack.BIOME_FLAG_PERMITE_PLANTAS
			}
		}

		layer_start := u32(len(layers))
		layer_count := u32(0)
		if layers_val, has_layers := fields["layers"]; has_layers {
			layers_array, is_array := layers_val.(json.Array)
			if !is_array do fatal("{}: 'layers' deve ser array", context_label)
			for layer_val, layer_idx in layers_array {
				layer_obj, is_obj := layer_val.(json.Object)
				if !is_obj do fatal("{}: layer[{}] deve ser objeto", context_label, layer_idx)
				append(&layers, parse_biome_layer(fmt.tprintf("{}: layer[{}]", context_label, layer_idx), layer_obj))
				layer_count += 1
			}
		}

		biomes[biome_index] = vpack.BiomeDefinition {
			centro_climatico           = {f32(temperature), f32(humidity)},
			altura_base                = clamp(f32(base_height_val), vpack.BIOME_MIN_HEIGHT, vpack.BIOME_MAX_HEIGHT),
			bloco_superficie           = surface_id,
			bloco_subsuperficie        = subsurface_id,
			bloco_profundo             = deep_id,
			profundidade_subsuperficie = subsurface_depth,
			layer_start                = layer_start,
			layer_count                = layer_count,
			flags                      = flags,
			plant_block_id             = plant_block_id,
		}
	}

	return biomes, layers[:]
}

@(private="file")
resolve_biome_block_id :: proc(
	resolved: ^ResolvedPack,
	context_label: string,
	field_name: string,
	value: json.Value,
	required: bool,
) -> u32 {
	if value == nil {
		if required do fatal("{}: campo '{}' obrigatório", context_label, field_name)
		return 0
	}
	block_name, is_string := value.(string)
	if !is_string || block_name == "" {
		if required do fatal("{}: campo '{}' deve ser string não vazia", context_label, field_name)
		return 0
	}
	block_idx, found := resolved.block_index[block_name]
	if !found {
		fatal("{}: bloco '{}' referenciado em '{}' não encontrado", context_label, block_name, field_name)
	}
	return resolved.blocks[block_idx].assigned_id
}

@(private="file")
parse_biome_layer :: proc(context_label: string, layer_object: json.Object) -> vpack.BiomeNoiseLayer {
	amplitude, ok_a := json_number(layer_object["amplitude"])
	frequency, ok_f := json_number(layer_object["frequency"])
	octaves, ok_o := json_number(layer_object["octaves"])
	if !ok_a || !ok_f || !ok_o {
		fatal("{}: campos 'amplitude', 'frequency' e 'octaves' obrigatórios", context_label)
	}
	if octaves < 1 || octaves > 8 {
		fatal("{}: 'octaves' = {} fora de 1..8", context_label, octaves)
	}

	noise_type := vpack.BIOME_NOISE_TYPE_SIMPLEX
	if type_str, ok := layer_object["type"].(string); ok {
		switch type_str {
		case "simplex":  noise_type = vpack.BIOME_NOISE_TYPE_SIMPLEX
		case "perlin":   noise_type = vpack.BIOME_NOISE_TYPE_PERLIN
		case "cellular": noise_type = vpack.BIOME_NOISE_TYPE_CELLULAR
		case:            fatal("{}: 'type' desconhecido '{}' (simplex|perlin|cellular)", context_label, type_str)
		}
	} else {
		fatal("{}: campo 'type' obrigatório", context_label)
	}

	operation := vpack.BIOME_NOISE_OP_ADD
	if op_val, has_op := layer_object["op"]; has_op {
		op_str, ok := op_val.(string)
		if !ok do fatal("{}: 'op' deve ser string", context_label)
		switch op_str {
		case "add", "adicao":           operation = vpack.BIOME_NOISE_OP_ADD
		case "subtract", "subtracao":   operation = vpack.BIOME_NOISE_OP_SUBTRACT
		case:                           fatal("{}: 'op' desconhecido '{}' (add|subtract)", context_label, op_str)
		}
	}

	return vpack.BiomeNoiseLayer {
		amplitude  = f32(amplitude),
		frequencia = f32(frequency),
		oitavas    = u32(octaves),
		tipo       = noise_type,
		operacao   = operation,
	}
}

@(private="file")
parse_physics_object :: proc(context_label: string, value: json.Value, default_flags: u32) -> vpack.PhysicsDefinition {
	definition := vpack.PhysicsDefinition {
		flags       = default_flags,
		friction    = vpack.PHYSICS_DEFAULT_FRICTION,
		restitution = vpack.PHYSICS_DEFAULT_RESTITUTION,
	}
	if value == nil do return definition
	object, is_object := value.(json.Object)
	if !is_object do fatal("{}: 'physics' deve ser objeto", context_label)

	for key, field in object {
		switch key {
		case "blocking":
			v, ok := field.(bool)
			if !ok do fatal("{}: 'physics.blocking' deve ser booleano", context_label)
			if v do definition.flags |= vpack.PHYSICS_FLAG_BLOCKING
			else do definition.flags &= ~u32(vpack.PHYSICS_FLAG_BLOCKING)
		case "hittable":
			v, ok := field.(bool)
			if !ok do fatal("{}: 'physics.hittable' deve ser booleano", context_label)
			if v do definition.flags |= vpack.PHYSICS_FLAG_HITTABLE
			else do definition.flags &= ~u32(vpack.PHYSICS_FLAG_HITTABLE)
		case "friction":
			v, ok := json_number(field)
			if !ok || v < 0 do fatal("{}: 'physics.friction' deve ser >= 0", context_label)
			definition.friction = f32(v)
		case "restitution":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 1 do fatal("{}: 'physics.restitution' deve estar em [0, 1]", context_label)
			definition.restitution = f32(v)
		case:
			fatal("{}: chave física desconhecida 'physics.{}'", context_label, key)
		}
	}
	return definition
}

@(private="file")
parse_vec3 :: proc(context_label: string, field_name: string, value: json.Value) -> [3]f32 {
	array, is_array := value.(json.Array)
	if !is_array || len(array) != 3 {
		fatal("{}: '{}' deve ser [x, y, z]", context_label, field_name)
	}
	result: [3]f32
	for index in 0 ..< 3 {
		parsed, ok := json_number(array[index])
		if !ok do fatal("{}: '{}[{}]' deve ser número", context_label, field_name, index)
		result[index] = f32(parsed)
	}
	return result
}

@(private="file")
parse_emission_color :: proc(context_label: string, value: json.Value) -> [3]f32 {
	if value == nil do return {}
	color := parse_vec3(context_label, "emission", value)
	for index in 0 ..< 3 {
		if color[index] < 0 do fatal("{}: 'emission' deve ter componentes >= 0", context_label)
	}
	return color
}

@(private="file")
parse_light_object :: proc(context_label: string, object: json.Object) -> vpack.LightEmitterDefinition {
	type_value, has_type := object["type"]
	type_name, is_type_string := type_value.(string)
	if !has_type || !is_type_string {
		fatal("{}: campo 'type' obrigatório (point|spot|directional|aura)", context_label)
	}

	light_type: u32
	switch type_name {
	case "point":       light_type = vpack.LIGHT_TYPE_POINT
	case "spot":        light_type = vpack.LIGHT_TYPE_SPOT
	case "directional": light_type = vpack.LIGHT_TYPE_DIRECTIONAL
	case "aura":        light_type = vpack.LIGHT_TYPE_AURA
	case:               fatal("{}: tipo de luz inválido '{}'", context_label, type_name)
	}

	definition := vpack.LightEmitterDefinition {
		color        = {1.0, 1.0, 1.0},
		intensity    = 1.0,
		local_offset = {0.5, 0.5, 0.5},
		range        = 12.0,
		direction    = {0.0, -1.0, 0.0},
	}

	cast_shadows := true
	local_rotation := true
	aura_box := true
	source_radius: f32 = 0.08
	softness: f32 = 0.4
	inner_angle_deg: f32 = 20.0
	outer_angle_deg: f32 = 40.0
	half_width: f32 = 1.0
	half_height: f32 = 1.0
	angular_radius: f32 = 0.05
	extents := [3]f32{0.5, 0.5, 0.5}
	flicker_amplitude: f32 = 0.0
	flicker_hz: f32 = 8.0
	pulse_amplitude: f32 = 0.0
	pulse_hz: f32 = 2.0
	has_direction := false

	for key, field in object {
		switch key {
		case "name", "type":
		case "color":
			definition.color = parse_vec3(context_label, "color", field)
		case "intensity":
			v, ok := json_number(field)
			if !ok || v <= 0 do fatal("{}: 'intensity' deve ser > 0", context_label)
			definition.intensity = f32(v)
		case "range":
			v, ok := json_number(field)
			if !ok || v <= 0 || v > 128.0 do fatal("{}: 'range' deve estar em (0, 128]", context_label)
			definition.range = f32(v)
		case "offset":
			definition.local_offset = parse_vec3(context_label, "offset", field)
		case "direction":
			raw_direction := parse_vec3(context_label, "direction", field)
			length_sq := raw_direction.x * raw_direction.x + raw_direction.y * raw_direction.y + raw_direction.z * raw_direction.z
			if length_sq <= 1e-8 do fatal("{}: 'direction' não pode ser nula", context_label)
			definition.direction = raw_direction * (1.0 / math.sqrt(length_sq))
			has_direction = true
		case "inner_angle":
			v, ok := json_number(field)
			if !ok do fatal("{}: 'inner_angle' deve ser número", context_label)
			inner_angle_deg = f32(v)
		case "outer_angle":
			v, ok := json_number(field)
			if !ok do fatal("{}: 'outer_angle' deve ser número", context_label)
			outer_angle_deg = f32(v)
		case "source_radius":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 16.0 do fatal("{}: 'source_radius' fora de [0, 16]", context_label)
			source_radius = f32(v)
		case "softness":
			v, ok := json_number(field)
			if !ok || v < 0.05 || v > 8.0 do fatal("{}: 'softness' fora de [0.05, 8]", context_label)
			softness = f32(v)
		case "half_width":
			v, ok := json_number(field)
			if !ok || v < 0.05 || v > 32.0 do fatal("{}: 'half_width' fora de [0.05, 32]", context_label)
			half_width = f32(v)
		case "half_height":
			v, ok := json_number(field)
			if !ok || v < 0.05 || v > 32.0 do fatal("{}: 'half_height' fora de [0.05, 32]", context_label)
			half_height = f32(v)
		case "extents":
			extents = parse_vec3(context_label, "extents", field)
		case "aura_shape":
			shape_str, ok := field.(string)
			if !ok do fatal("{}: 'aura_shape' deve ser string", context_label)
			if shape_str == "box" do aura_box = true
			else if shape_str == "ellipsoid" do aura_box = false
			else do fatal("{}: 'aura_shape' inválido '{}'", context_label, shape_str)
		case "cast_shadows":
			b, ok := field.(bool)
			if !ok do fatal("{}: 'cast_shadows' deve ser booleano", context_label)
			cast_shadows = b
		case "local_rotation":
			b, ok := field.(bool)
			if !ok do fatal("{}: 'local_rotation' deve ser booleano", context_label)
			local_rotation = b
		case "flicker":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 1.0 do fatal("{}: 'flicker' fora de [0, 1]", context_label)
			flicker_amplitude = f32(v)
		case "flicker_hz":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 60.0 do fatal("{}: 'flicker_hz' fora de [0, 60]", context_label)
			flicker_hz = f32(v)
		case "pulse":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 1.0 do fatal("{}: 'pulse' fora de [0, 1]", context_label)
			pulse_amplitude = f32(v)
		case "pulse_hz":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 60.0 do fatal("{}: 'pulse_hz' fora de [0, 60]", context_label)
			pulse_hz = f32(v)
		case:
			fatal("{}: campo de luz desconhecido '{}'", context_label, key)
		}
	}

	if (light_type == vpack.LIGHT_TYPE_SPOT || light_type == vpack.LIGHT_TYPE_DIRECTIONAL) && !has_direction {
		fatal("{}: 'direction' obrigatória para '{}'", context_label, type_name)
	}

	flags := light_type
	if cast_shadows do flags |= vpack.LIGHT_FLAG_CAST_SHADOWS
	if local_rotation do flags |= vpack.LIGHT_FLAG_LOCAL_ROTATION
	if flicker_amplitude > 0 || pulse_amplitude > 0 do flags |= vpack.LIGHT_FLAG_FLICKER
	if light_type == vpack.LIGHT_TYPE_AURA && aura_box do flags |= vpack.LIGHT_FLAG_AURA_BOX
	definition.type_and_flags = flags

	switch light_type {
	case vpack.LIGHT_TYPE_POINT:
		definition.shape_params = {source_radius, softness, 0, 0}
	case vpack.LIGHT_TYPE_SPOT:
		definition.shape_params = {
			math.cos(inner_angle_deg * (math.PI / 180.0)),
			math.cos(outer_angle_deg * (math.PI / 180.0)),
			source_radius,
			softness,
		}
	case vpack.LIGHT_TYPE_DIRECTIONAL:
		definition.shape_params = {half_width, half_height, angular_radius, softness}
	case vpack.LIGHT_TYPE_AURA:
		definition.shape_params = {extents.x, extents.y, extents.z, softness}
	}
	definition.anim_params = {flicker_amplitude, flicker_hz, pulse_amplitude, pulse_hz}
	return definition
}

@(private="file")
json_number :: proc(value: json.Value) -> (f64, bool) {
	if f, ok := value.(f64); ok do return f, true
	if i, ok := value.(i64); ok do return f64(i), true
	return 0, false
}
