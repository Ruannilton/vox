package main

import "core:encoding/json"
import "core:fmt"
import "core:os"
import "core:slice"
import "core:strings"
import vpack "../../src/vpack"

ModWorldgenConfig :: struct {
	seed:                  Maybe(i64)    `json:"seed"`,
	distortion_strength:   Maybe(f64)    `json:"distortion_strength"`,
	transition_threshold:  Maybe(f64)    `json:"transition_threshold"`,
	temperature_frequency: Maybe(f64)    `json:"temperature_frequency"`,
	humidity_frequency:    Maybe(f64)    `json:"humidity_frequency"`,
	world_offset:          Maybe([2]f64) `json:"world_offset"`,
}

ModManifestFull :: struct {
	id:           string                   `json:"id"`,
	name:         string                   `json:"name"`,
	version:      string                   `json:"version"`,
	dependencies: []string                 `json:"dependencies"`,
	block_order:  []string                 `json:"block_order"`,
	worldgen:     Maybe(ModWorldgenConfig) `json:"worldgen"`,
}

LoadedMod :: struct {
	source_path: string,
	archive:     vpack.VmodArchive,
	manifest:    ModManifestFull,
}

ResolvedTextureEntry :: struct {
	canonical_name: string,
	png_bytes:      []u8,
	content_hash:   u64,
}

ResolvedMeshEntry :: struct {
	canonical_name: string,
	is_vmesh:       bool,
	raw_bytes:      []u8,
	content_hash:   u64,
}

ResolvedBlockEntry :: struct {
	canonical_name: string,
	owner_mod:      string,
	fields:         json.Object,
	assigned_id:    u32,
}

ResolvedBiomeEntry :: struct {
	canonical_name: string,
	owner_mod:      string,
	fields:         json.Object,
}

ResolvedEmitterEntry :: struct {
	canonical_name: string,
	owner_mod:      string,
	fields:         json.Object,
}

ResolvedPack :: struct {
	mods:           []vpack.VpackModInfo,
	worldgen:       vpack.BiomeGlobals,
	textures:       map[string]ResolvedTextureEntry,
	meshes:         map[string]ResolvedMeshEntry,
	emitters:       map[string]ResolvedEmitterEntry,
	blocks:         [dynamic]ResolvedBlockEntry,
	block_index:    map[string]int,
	biomes:         [dynamic]ResolvedBiomeEntry,
	biome_index:    map[string]int,
	block_id_order: [dynamic]int,
}

load_all_vmods :: proc(vmod_paths: []string) -> []LoadedMod {
	loaded := make([]LoadedMod, len(vmod_paths))
	seen_ids := make(map[string]string, len(vmod_paths), context.temp_allocator)

	for path, index in vmod_paths {
		file_bytes, read_error := os.read_entire_file_from_path(path, context.temp_allocator)
		if read_error != nil {
			fatal("não foi possível ler '{}': {}", path, read_error)
		}
		archive, decode_error := vpack.vmod_decode(file_bytes)
		if decode_error != "" {
			fatal("{}: {}", path, decode_error)
		}
		if previous_path, duplicate := seen_ids[archive.mod_id]; duplicate {
			fatal("mod '{}' carregado em duplicidade ('{}' e '{}')", archive.mod_id, previous_path, path)
		}
		seen_ids[archive.mod_id] = path

		manifest_found := false
		manifest: ModManifestFull
		for entry in archive.entries {
			if entry.kind == .MANIFEST {
				unmarshal_error := json.unmarshal(entry.data, &manifest, allocator = context.temp_allocator)
				if unmarshal_error != nil {
					fatal("{}: mod.json inválido: {}", path, unmarshal_error)
				}
				manifest_found = true
				break
			}
		}
		if !manifest_found {
			fatal("{}: mod.json ausente no arquivo .vmod", path)
		}

		loaded[index] = LoadedMod {
			source_path = path,
			archive     = archive,
			manifest    = manifest,
		}
	}

	for mod_entry in loaded {
		for dependency in mod_entry.manifest.dependencies {
			if !(dependency in seen_ids) {
				fatal("mod '{}' depende de '{}', que não foi fornecido na lista de mods", mod_entry.archive.mod_id, dependency)
			}
		}
	}

	return loaded
}

resolve_mods :: proc(loaded_mods: []LoadedMod, previous_idmap_path: string) -> ResolvedPack {
	resolved: ResolvedPack
	resolved.mods = make([]vpack.VpackModInfo, len(loaded_mods))
	resolved.textures = make(map[string]ResolvedTextureEntry, 64)
	resolved.meshes = make(map[string]ResolvedMeshEntry, 32)
	resolved.emitters = make(map[string]ResolvedEmitterEntry, 16)
	resolved.blocks = make([dynamic]ResolvedBlockEntry, 0, 64)
	resolved.block_index = make(map[string]int, 64)
	resolved.biomes = make([dynamic]ResolvedBiomeEntry, 0, 16)
	resolved.biome_index = make(map[string]int, 16)
	resolved.block_id_order = make([dynamic]int, 0, 64)

	resolved.worldgen = vpack.BiomeGlobals {
		semente                = vpack.BIOME_DEFAULT_SEED,
		forca_distorcao        = vpack.BIOME_DEFAULT_DISTORTION,
		limiar_transicao       = vpack.BIOME_DEFAULT_TRANSITION_THRESHOLD,
		frequencia_temperatura = vpack.BIOME_DEFAULT_TEMPERATURE_FREQUENCY,
		frequencia_umidade     = vpack.BIOME_DEFAULT_HUMIDITY_FREQUENCY,
	}

	for mod_entry, mod_index in loaded_mods {
		mod_id := mod_entry.archive.mod_id
		resolved.mods[mod_index] = vpack.VpackModInfo {
			mod_id      = strings.clone(mod_id),
			mod_version = strings.clone(mod_entry.archive.mod_version),
		}
		apply_worldgen_config(&resolved.worldgen, mod_entry.manifest.worldgen, mod_id)

		for entry in mod_entry.archive.entries {
			#partial switch entry.kind {
			case .TEXTURE_PNG:
				register_texture(&resolved, mod_id, entry)
			case .MESH_VMESH:
				register_vmesh(&resolved, mod_id, entry)
			case .MESH_JSON:
				register_json_mesh(&resolved, mod_id, entry)
			case .EMITTER_JSON:
				register_emitters(&resolved, mod_id, entry)
			}
		}
	}

	for mod_entry in loaded_mods {
		mod_id := mod_entry.archive.mod_id
		for entry in mod_entry.archive.entries {
			#partial switch entry.kind {
			case .BLOCK_JSON:
				register_blocks(&resolved, mod_id, entry)
			case .BIOME_JSON:
				register_biomes(&resolved, mod_id, entry)
			}
		}
		for entry in mod_entry.archive.entries {
			if entry.kind == .OVERRIDE_JSON {
				apply_override(&resolved, mod_id, entry)
			}
		}
	}

	assign_block_ids(&resolved, loaded_mods, previous_idmap_path)
	return resolved
}

resolved_pack_destroy :: proc(resolved: ^ResolvedPack) {
	for mod_info in resolved.mods {
		delete(mod_info.mod_id)
		delete(mod_info.mod_version)
	}
	delete(resolved.mods)
	delete(resolved.textures)
	delete(resolved.meshes)
	delete(resolved.emitters)
	delete(resolved.blocks)
	delete(resolved.block_index)
	delete(resolved.biomes)
	delete(resolved.biome_index)
	delete(resolved.block_id_order)
	resolved^ = {}
}

@(private="file")
apply_worldgen_config :: proc(globals: ^vpack.BiomeGlobals, config_maybe: Maybe(ModWorldgenConfig), mod_id: string) {
	if config_maybe == nil do return
	cfg := config_maybe.?
	if cfg.seed != nil {
		seed := cfg.seed.?
		if seed < 0 || seed > i64(max(u32)) do fatal("mod '{}': worldgen.seed fora de 0..u32", mod_id)
		globals.semente = u32(seed)
	}
	if cfg.distortion_strength != nil {
		value := f32(cfg.distortion_strength.?)
		if value < 0 do fatal("mod '{}': worldgen.distortion_strength deve ser >= 0", mod_id)
		globals.forca_distorcao = value
	}
	if cfg.transition_threshold != nil {
		value := f32(cfg.transition_threshold.?)
		if value <= 0 do fatal("mod '{}': worldgen.transition_threshold deve ser > 0", mod_id)
		globals.limiar_transicao = value
	}
	if cfg.temperature_frequency != nil {
		value := f32(cfg.temperature_frequency.?)
		if value <= 0 do fatal("mod '{}': worldgen.temperature_frequency deve ser > 0", mod_id)
		globals.frequencia_temperatura = value
	}
	if cfg.humidity_frequency != nil {
		value := f32(cfg.humidity_frequency.?)
		if value <= 0 do fatal("mod '{}': worldgen.humidity_frequency deve ser > 0", mod_id)
		globals.frequencia_umidade = value
	}
	if cfg.world_offset != nil {
		globals.offset_mundial = {f32(cfg.world_offset.?[0]), f32(cfg.world_offset.?[1])}
	}
}

@(private="file")
register_texture :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	relative := strings.trim_prefix(entry.path, "textures/")
	short_name := strings.trim_suffix(relative, ".png")
	canonical_short := vpack.canonicalize_resource_id(mod_id, short_name, context.temp_allocator)
	canonical_full := vpack.canonicalize_resource_id(mod_id, entry.path, context.temp_allocator)
	record := ResolvedTextureEntry {
		canonical_name = canonical_short,
		png_bytes      = entry.data,
		content_hash   = entry.content_hash,
	}
	resolved.textures[canonical_short] = record
	resolved.textures[canonical_full] = record
}

@(private="file")
register_vmesh :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	relative := strings.trim_prefix(entry.path, "meshes/")
	short_name := strings.trim_suffix(relative, ".vmesh")
	canonical_short := vpack.canonicalize_resource_id(mod_id, short_name, context.temp_allocator)
	canonical_path := vpack.canonicalize_resource_id(mod_id, entry.path, context.temp_allocator)
	record := ResolvedMeshEntry {
		canonical_name = canonical_path,
		is_vmesh       = true,
		raw_bytes      = entry.data,
		content_hash   = entry.content_hash,
	}
	resolved.meshes[canonical_short] = record
	resolved.meshes[canonical_path] = record
}

@(private="file")
register_json_mesh :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	parsed, parse_error := json.parse(entry.data, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}:{}: JSON inválido", mod_id, entry.path)
	}
	object, is_object := parsed.(json.Object)
	if !is_object {
		fatal("{}:{}: malha JSON deve ser um objeto", mod_id, entry.path)
	}
	name_value, has_name := object["name"]
	mesh_name, is_string := name_value.(string)
	if !has_name || !is_string || mesh_name == "" {
		relative := strings.trim_prefix(entry.path, "meshes/")
		mesh_name = strings.trim_suffix(relative, ".json")
	}
	canonical := vpack.canonicalize_resource_id(mod_id, mesh_name, context.temp_allocator)
	canonical_path := vpack.canonicalize_resource_id(mod_id, entry.path, context.temp_allocator)
	record := ResolvedMeshEntry {
		canonical_name = canonical,
		is_vmesh       = false,
		raw_bytes      = entry.data,
		content_hash   = entry.content_hash,
	}
	resolved.meshes[canonical] = record
	resolved.meshes[canonical_path] = record
}

@(private="file")
register_emitters :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	parsed, parse_error := json.parse(entry.data, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}:{}: JSON inválido", mod_id, entry.path)
	}
	if object, is_object := parsed.(json.Object); is_object {
		if list_value, has_list := object["emitters"]; has_list {
			array, is_array := list_value.(json.Array)
			if !is_array do fatal("{}:{}: 'emitters' deve ser um array", mod_id, entry.path)
			for item in array {
				item_object, ok := item.(json.Object)
				if !ok do fatal("{}:{}: item de 'emitters' deve ser objeto", mod_id, entry.path)
				register_single_emitter(resolved, mod_id, entry.path, item_object)
			}
			return
		}
		register_single_emitter(resolved, mod_id, entry.path, object)
	} else if array, is_array := parsed.(json.Array); is_array {
		for item in array {
			item_object, ok := item.(json.Object)
			if !ok do fatal("{}:{}: item de emissor deve ser objeto", mod_id, entry.path)
			register_single_emitter(resolved, mod_id, entry.path, item_object)
		}
	} else {
		fatal("{}:{}: emissor deve ser objeto ou array", mod_id, entry.path)
	}
}

@(private="file")
register_single_emitter :: proc(resolved: ^ResolvedPack, mod_id: string, entry_path: string, object: json.Object) {
	name_value, has_name := object["name"]
	emitter_name, is_string := name_value.(string)
	if !has_name || !is_string || emitter_name == "" {
		fatal("{}:{}: emissor sem campo 'name'", mod_id, entry_path)
	}
	canonical := vpack.canonicalize_resource_id(mod_id, emitter_name, context.temp_allocator)
	if existing, exists := resolved.emitters[canonical]; exists {
		fatal("colisão de emissor '{}': já definido por '{}' (e redeclarado por '{}')", canonical, existing.owner_mod, mod_id)
	}
	resolved.emitters[canonical] = ResolvedEmitterEntry {
		canonical_name = canonical,
		owner_mod      = mod_id,
		fields         = object,
	}
}

@(private="file")
register_blocks :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	parsed, parse_error := json.parse(entry.data, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}:{}: JSON inválido", mod_id, entry.path)
	}
	if object, is_object := parsed.(json.Object); is_object {
		if list_value, has_list := object["blocks"]; has_list {
			array, is_array := list_value.(json.Array)
			if !is_array do fatal("{}:{}: 'blocks' deve ser array", mod_id, entry.path)
			for item in array {
				item_object, ok := item.(json.Object)
				if !ok do fatal("{}:{}: item em 'blocks' deve ser objeto", mod_id, entry.path)
				register_single_block(resolved, mod_id, entry.path, item_object)
			}
			return
		}
		register_single_block(resolved, mod_id, entry.path, object)
	} else if array, is_array := parsed.(json.Array); is_array {
		for item in array {
			item_object, ok := item.(json.Object)
			if !ok do fatal("{}:{}: item de bloco deve ser objeto", mod_id, entry.path)
			register_single_block(resolved, mod_id, entry.path, item_object)
		}
	} else {
		fatal("{}:{}: bloco deve ser objeto ou array", mod_id, entry.path)
	}
}

@(private="file")
register_single_block :: proc(resolved: ^ResolvedPack, mod_id: string, entry_path: string, object: json.Object) {
	if _, has_id := object["id"]; has_id {
		fatal("{}:{}: campo manual 'id' não é permitido no formato .vmod (IDs são atribuídos automaticamente no .vpack)", mod_id, entry_path)
	}
	name_value, has_name := object["name"]
	block_name, is_string := name_value.(string)
	if !has_name || !is_string || block_name == "" {
		fatal("{}:{}: bloco sem campo 'name'", mod_id, entry_path)
	}
	if strings.contains_rune(block_name, ':') {
		fatal("{}:{}: nome de bloco '{}' não deve conter ':' (use pasta overrides/ para modificar outro mod)", mod_id, entry_path, block_name)
	}
	canonical := vpack.canonicalize_resource_id(mod_id, block_name, context.temp_allocator)
	if canonical == "core:air" {
		fatal("{}:{}: 'core:air' é reservado para o slot 0", mod_id, entry_path)
	}
	if existing_index, exists := resolved.block_index[canonical]; exists {
		existing := resolved.blocks[existing_index]
		fatal("colisão acidental de bloco '{}': definido por '{}' e novamente por '{}' (use override explícito em overrides/)", canonical, existing.owner_mod, mod_id)
	}

	normalized := qualify_block_object(mod_id, object)
	index := len(resolved.blocks)
	append(&resolved.blocks, ResolvedBlockEntry {
		canonical_name = canonical,
		owner_mod      = mod_id,
		fields         = normalized,
	})
	resolved.block_index[canonical] = index
}

@(private="file")
register_biomes :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	parsed, parse_error := json.parse(entry.data, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}:{}: JSON inválido", mod_id, entry.path)
	}
	object, is_object := parsed.(json.Object)
	if !is_object {
		fatal("{}:{}: bioma deve ser objeto JSON", mod_id, entry.path)
	}
	name_value, has_name := object["name"]
	biome_name, is_string := name_value.(string)
	if !has_name || !is_string || biome_name == "" {
		fatal("{}:{}: bioma sem campo 'name'", mod_id, entry.path)
	}
	canonical := vpack.canonicalize_resource_id(mod_id, biome_name, context.temp_allocator)
	if existing_index, exists := resolved.biome_index[canonical]; exists {
		existing := resolved.biomes[existing_index]
		fatal("colisão acidental de bioma '{}': definido por '{}' e novamente por '{}' (use override explícito)", canonical, existing.owner_mod, mod_id)
	}

	normalized := qualify_biome_object(mod_id, object)
	index := len(resolved.biomes)
	append(&resolved.biomes, ResolvedBiomeEntry {
		canonical_name = canonical,
		owner_mod      = mod_id,
		fields         = normalized,
	})
	resolved.biome_index[canonical] = index
}

@(private="file")
apply_override :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	parsed, parse_error := json.parse(entry.data, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}:{}: JSON inválido", mod_id, entry.path)
	}
	object, is_object := parsed.(json.Object)
	if !is_object {
		fatal("{}:{}: override deve ser um objeto JSON", mod_id, entry.path)
	}
	target_value, has_target := object["override"]
	target_name, is_target_string := target_value.(string)
	if !has_target || !is_target_string || !strings.contains_rune(target_name, ':') {
		fatal("{}:{}: override exige campo '\"override\": \"namespace:nome\"'", mod_id, entry.path)
	}

	mode := "patch"
	if mode_value, has_mode := object["mode"]; has_mode {
		mode_string, is_mode_string := mode_value.(string)
		if !is_mode_string || (mode_string != "patch" && mode_string != "replace") {
			fatal("{}:{}: 'mode' de override inválido (esperado 'patch' ou 'replace')", mod_id, entry.path)
		}
		mode = mode_string
	}

	if block_idx, is_block := resolved.block_index[target_name]; is_block {
		qualified_patch := qualify_block_object(mod_id, object)
		delete_key(&qualified_patch, "override")
		delete_key(&qualified_patch, "mode")
		if mode == "replace" {
			resolved.blocks[block_idx].fields = qualified_patch
		} else {
			resolved.blocks[block_idx].fields = merge_json_objects(resolved.blocks[block_idx].fields, qualified_patch)
		}
		return
	}

	if biome_idx, is_biome := resolved.biome_index[target_name]; is_biome {
		qualified_patch := qualify_biome_object(mod_id, object)
		delete_key(&qualified_patch, "override")
		delete_key(&qualified_patch, "mode")
		if mode == "replace" {
			resolved.biomes[biome_idx].fields = qualified_patch
		} else {
			resolved.biomes[biome_idx].fields = merge_json_objects(resolved.biomes[biome_idx].fields, qualified_patch)
		}
		return
	}

	fatal("{}:{}: alvo de override '{}' não encontrado em nenhum mod anterior", mod_id, entry.path, target_name)
}

@(private="file")
qualify_block_object :: proc(mod_id: string, source: json.Object) -> json.Object {
	result := make(json.Object, len(source), context.temp_allocator)
	for key, value in source {
		switch key {
		case "mesh":
			if mesh_string, is_string := value.(string); is_string {
				if strings.has_prefix(mesh_string, "builtin:") || strings.contains_rune(mesh_string, ':') {
					result[key] = mesh_string
				} else {
					result[key] = vpack.canonicalize_resource_id(mod_id, mesh_string, context.temp_allocator)
				}
			} else {
				result[key] = value
			}
		case "texture":
			if tex_string, is_string := value.(string); is_string {
				result[key] = vpack.canonicalize_resource_id(mod_id, tex_string, context.temp_allocator)
			} else if tex_object, is_object := value.(json.Object); is_object {
				qualified_tex := make(json.Object, len(tex_object), context.temp_allocator)
				for face_key, face_val in tex_object {
					if face_str, ok := face_val.(string); ok {
						qualified_tex[face_key] = vpack.canonicalize_resource_id(mod_id, face_str, context.temp_allocator)
					} else {
						qualified_tex[face_key] = face_val
					}
				}
				result[key] = qualified_tex
			} else {
				result[key] = value
			}
		case "light":
			if light_string, is_string := value.(string); is_string {
				result[key] = vpack.canonicalize_resource_id(mod_id, light_string, context.temp_allocator)
			} else {
				result[key] = value
			}
		case:
			result[key] = value
		}
	}
	return result
}

@(private="file")
qualify_biome_object :: proc(mod_id: string, source: json.Object) -> json.Object {
	result := make(json.Object, len(source), context.temp_allocator)
	for key, value in source {
		switch key {
		case "surface_block", "subsurface_block", "deep_block", "plant_block":
			if block_string, is_string := value.(string); is_string && block_string != "" {
				result[key] = vpack.canonicalize_resource_id(mod_id, block_string, context.temp_allocator)
			} else {
				result[key] = value
			}
		case:
			result[key] = value
		}
	}
	return result
}

@(private="file")
merge_json_objects :: proc(base_object: json.Object, patch_object: json.Object) -> json.Object {
	merged := make(json.Object, len(base_object) + len(patch_object), context.temp_allocator)
	for key, value in base_object {
		merged[key] = value
	}
	for key, patch_value in patch_object {
		if base_value, exists := merged[key]; exists {
			base_sub, base_is_obj := base_value.(json.Object)
			patch_sub, patch_is_obj := patch_value.(json.Object)
			if base_is_obj && patch_is_obj {
				merged[key] = merge_json_objects(base_sub, patch_sub)
				continue
			}
		}
		merged[key] = patch_value
	}
	return merged
}

@(private="file")
assign_block_ids :: proc(resolved: ^ResolvedPack, loaded_mods: []LoadedMod, previous_idmap_path: string) {
	used_ids := make(map[u32]string, len(resolved.blocks) + 1, context.temp_allocator)
	used_ids[0] = "core:air"

	if previous_idmap_path != "" {
		raw_bytes, read_error := os.read_entire_file_from_path(previous_idmap_path, context.temp_allocator)
		if read_error != nil {
			fatal("não foi possível ler --previous-idmap '{}': {}", previous_idmap_path, read_error)
		}
		parsed, parse_error := json.parse(raw_bytes, allocator = context.temp_allocator)
		if parse_error != .None {
			fatal("{}: JSON inválido no previous-idmap", previous_idmap_path)
		}
		idmap_object, is_object := parsed.(json.Object)
		if !is_object {
			fatal("{}: previous-idmap deve ser objeto JSON", previous_idmap_path)
		}
		for canonical_name, id_value in idmap_object {
			id_integer, ok := id_value.(i64)
			if !ok || id_integer <= 0 || id_integer > vpack.MAX_BLOCK_ID {
				continue
			}
			if block_idx, found := resolved.block_index[canonical_name]; found {
				resolved.blocks[block_idx].assigned_id = u32(id_integer)
				used_ids[u32(id_integer)] = canonical_name
			}
		}
	}

	next_free_id: u32 = 1
	allocate_next_id :: proc(used_ids: ^map[u32]string, next_free_id: ^u32, canonical_name: string) -> u32 {
		for (next_free_id^ in used_ids^) {
			next_free_id^ += 1
		}
		if next_free_id^ > vpack.MAX_BLOCK_ID {
			fatal("limite de formato de {} blocos excedido", vpack.MAX_BLOCK_ID)
		}
		allocated := next_free_id^
		used_ids^[allocated] = canonical_name
		next_free_id^ += 1
		return allocated
	}

	for mod_entry in loaded_mods {
		mod_id := mod_entry.archive.mod_id
		ordered_seen := make(map[string]bool, len(mod_entry.manifest.block_order), context.temp_allocator)

		for short_name in mod_entry.manifest.block_order {
			canonical := vpack.canonicalize_resource_id(mod_id, short_name, context.temp_allocator)
			ordered_seen[canonical] = true
			if block_idx, found := resolved.block_index[canonical]; found {
				if resolved.blocks[block_idx].assigned_id == 0 {
					resolved.blocks[block_idx].assigned_id = allocate_next_id(&used_ids, &next_free_id, canonical)
				}
			}
		}

		remaining := make([dynamic]string, 0, 16, context.temp_allocator)
		for block in resolved.blocks {
			if block.owner_mod == mod_id && block.assigned_id == 0 && !(block.canonical_name in ordered_seen) {
				append(&remaining, block.canonical_name)
			}
		}
		slice.sort(remaining[:])
		for canonical in remaining {
			block_idx := resolved.block_index[canonical]
			resolved.blocks[block_idx].assigned_id = allocate_next_id(&used_ids, &next_free_id, canonical)
		}
	}

	max_assigned_id: u32 = 0
	for block in resolved.blocks {
		if block.assigned_id > max_assigned_id {
			max_assigned_id = block.assigned_id
		}
	}

	resize(&resolved.block_id_order, int(max_assigned_id) + 1)
	for index in 0 ..< len(resolved.block_id_order) {
		resolved.block_id_order[index] = -1
	}
	for block, block_idx in resolved.blocks {
		resolved.block_id_order[block.assigned_id] = block_idx
	}
}
