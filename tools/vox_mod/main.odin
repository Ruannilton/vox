package main

import "core:c"
import "core:encoding/json"
import "core:fmt"
import "core:math"
import "core:os"
import "core:path/filepath"
import "core:slice"
import "core:strings"
import stbi "vendor:stb/image"
import vpack "../vpack"

ModManifest :: struct {
	id:           string   `json:"id"`,
	name:         string   `json:"name"`,
	version:      string   `json:"version"`,
	dependencies: []string `json:"dependencies"`,
}

main :: proc() {
	arguments := os.args[1:]
	if len(arguments) == 0 {
		print_usage()
		os.exit(1)
	}

	if arguments[0] == "--inspect" {
		if len(arguments) < 2 {
			fmt.eprintln("Erro: --inspect exige o caminho de um arquivo .vmod")
			os.exit(1)
		}
		inspect_vmod(arguments[1])
		return
	}

	source_directory := ""
	output_path := ""

	argument_index := 0
	for argument_index < len(arguments) {
		argument := arguments[argument_index]
		if argument == "-o" || argument == "--output" {
			if argument_index + 1 >= len(arguments) {
				fatal("opção '{}' exige um caminho de saída", argument)
			}
			output_path = arguments[argument_index + 1]
			argument_index += 2
		} else if strings.has_prefix(argument, "-") {
			fatal("opção desconhecida '{}'", argument)
		} else if source_directory == "" {
			source_directory = argument
			argument_index += 1
		} else {
			fatal("argumento posicional inesperado '{}'", argument)
		}
	}

	if source_directory == "" || output_path == "" {
		print_usage()
		os.exit(1)
	}

	compile_mod_directory(source_directory, output_path)
}

@(private="file")
print_usage :: proc() {
	fmt.println("Uso:")
	fmt.println("  vox-mod <diretorio_mod> -o <saida.vmod>")
	fmt.println("  vox-mod --inspect <arquivo.vmod>")
}

@(private="file")
fatal :: proc(format: string, args: ..any) -> ! {
	fmt.eprint("vox-mod ERRO: ")
	fmt.eprintfln(format, ..args)
	os.exit(1)
}

@(private="file")
inspect_vmod :: proc(file_path: string) {
	raw_bytes, read_error := os.read_entire_file_from_path(file_path, context.allocator)
	if read_error != nil {
		fatal("não foi possível ler '{}': {}", file_path, read_error)
	}
	defer delete(raw_bytes)

	archive, decode_error := vpack.vmod_decode(raw_bytes)
	if decode_error != "" {
		fatal("{}: {}", file_path, decode_error)
	}
	defer vpack.vmod_archive_destroy(&archive)

	fmt.printfln("VMOD '{}' v{} ({} entradas, {} bytes)", archive.mod_id, archive.mod_version, len(archive.entries), len(raw_bytes))
	for entry in archive.entries {
		fmt.printfln("  [%-14v] %-40s %8d B  hash=0x%016X", entry.kind, entry.path, len(entry.data), entry.content_hash)
	}
}

@(private="file")
compile_mod_directory :: proc(source_directory: string, output_path: string) {
	manifest_path, _ := filepath.join({source_directory, "mod.json"}, context.temp_allocator)
	manifest_bytes, manifest_read_error := os.read_entire_file_from_path(manifest_path, context.allocator)
	if manifest_read_error != nil {
		fatal("mod.json não encontrado em '{}'", source_directory)
	}
	defer delete(manifest_bytes)

	manifest: ModManifest
	unmarshal_error := json.unmarshal(manifest_bytes, &manifest, allocator = context.temp_allocator)
	if unmarshal_error != nil {
		fatal("{}: JSON inválido: {}", manifest_path, unmarshal_error)
	}
	if !vpack.is_valid_mod_id(manifest.id) {
		fatal("{}: 'id' inválido '{}' (use apenas [a-z0-9_], 1..64 caracteres, diferente de 'builtin')", manifest_path, manifest.id)
	}
	if manifest.version == "" {
		fatal("{}: campo 'version' obrigatório", manifest_path)
	}
	for dependency in manifest.dependencies {
		if !vpack.is_valid_mod_id(dependency) {
			fatal("{}: dependência inválida '{}'", manifest_path, dependency)
		}
		if dependency == manifest.id {
			fatal("{}: mod não pode depender de si mesmo ('{}')", manifest_path, dependency)
		}
	}

	entries := make([dynamic]vpack.VmodInputEntry, 0, 64, context.allocator)
	owned_buffers := make([dynamic][]u8, 0, 64, context.allocator)
	owned_paths := make([dynamic]string, 0, 64, context.allocator)
	defer {
		for buffer in owned_buffers do delete(buffer)
		delete(owned_buffers)
		for path_str in owned_paths do delete(path_str)
		delete(owned_paths)
		delete(entries)
	}

	append(&entries, vpack.VmodInputEntry {
		kind = .MANIFEST,
		path = "mod.json",
		data = manifest_bytes,
	})

	collect_category(source_directory, "blocks", ".json", .BLOCK_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "overrides", ".json", .OVERRIDE_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "biomes", ".json", .BIOME_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "emitters", ".json", .EMITTER_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "fluids", ".json", .FLUID_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "structures", ".json", .STRUCTURE_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "vegetation", ".json", .VEGETATION_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "particles", ".json", .PARTICLE_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "meshes", ".json", .MESH_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "meshes", ".vmesh", .MESH_VMESH, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "textures", ".png", .TEXTURE_PNG, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "scripts", ".wasm", .WASM_MODULE, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "wasm", ".wasm", .WASM_MODULE, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "scripts", ".rs", .SCRIPT_SOURCE, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "scripts", ".c", .SCRIPT_SOURCE, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "scripts", ".h", .SCRIPT_SOURCE, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "worldgen", ".slang", .WORLDGEN_SLANG, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "worldgen/graphs", ".vgraph.json", .WORLDGEN_GRAPH, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ecs", ".wasm", .ECS_WASM_MODULE, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ecs", ".rs", .ECS_SCRIPT_SOURCE, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ecs", ".c", .ECS_SCRIPT_SOURCE, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ecs", ".h", .ECS_SCRIPT_SOURCE, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ecs/components", ".component.json", .ECS_COMPONENT_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ecs/systems", ".system.json", .ECS_SYSTEM_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "mobs", ".json", .MOB_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "mobs/rigs", ".rig.json", .MOB_RIG_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "mobs/models", ".bbmodel", .BLOCKBENCH_MODEL, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "models", ".bbmodel", .BLOCKBENCH_MODEL, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ui/screens", ".json", .UI_SCREEN_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ui/styles", ".json", .UI_STYLE_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ui/patches", ".json", .UI_PATCH_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ui/textures", ".png", .UI_TEXTURE_PNG, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ui/fonts", ".ttf", .UI_FONT, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "ui/fonts", ".otf", .UI_FONT, &entries, &owned_buffers, &owned_paths)

	encoded_bytes, encode_error := vpack.vmod_encode(manifest.id, manifest.version, entries[:])
	if encode_error != "" {
		fatal("falha ao codificar .vmod: {}", encode_error)
	}
	defer delete(encoded_bytes)

	parent_directory := filepath.dir(output_path)
	if parent_directory != "" && parent_directory != "." {
		_ = os.make_directory_all(parent_directory)
	}

	write_error := os.write_entire_file_from_bytes(output_path, encoded_bytes)
	if write_error != nil {
		fatal("falha ao gravar '{}': {}", output_path, write_error)
	}

	fmt.printfln("vox-mod: '{}' v{} compilado -> {} ({} entradas, {} bytes)", manifest.id, manifest.version, output_path, len(entries), len(encoded_bytes))
}

@(private="file")
collect_category :: proc(
	root_directory: string,
	subdirectory: string,
	extension: string,
	kind: vpack.VmodEntryKind,
	entries: ^[dynamic]vpack.VmodInputEntry,
	owned_buffers: ^[dynamic][]u8,
	owned_paths: ^[dynamic]string,
) {
	category_directory, _ := filepath.join({root_directory, subdirectory}, context.temp_allocator)
	if !os.exists(category_directory) {
		return
	}

	relative_paths := make([dynamic]string, 0, 32, context.temp_allocator)
	walk_files_recursive(category_directory, subdirectory, extension, &relative_paths)
	slice.sort(relative_paths[:])

	for relative_path in relative_paths {
		disk_path, _ := filepath.join({root_directory, relative_path}, context.temp_allocator)
		file_bytes, read_error := os.read_entire_file_from_path(disk_path, context.allocator)
		if read_error != nil {
			fatal("não foi possível ler '{}': {}", disk_path, read_error)
		}

		validate_entry(relative_path, kind, file_bytes)

		stored_path := strings.clone(relative_path)
		append(owned_paths, stored_path)
		append(owned_buffers, file_bytes)
		append(entries, vpack.VmodInputEntry {
			kind = kind,
			path = stored_path,
			data = file_bytes,
		})
	}
}

@(private="file")
walk_files_recursive :: proc(
	disk_directory: string,
	logical_prefix: string,
	extension: string,
	results: ^[dynamic]string,
) {
	file_infos, read_dir_error := os.read_all_directory_by_path(disk_directory, context.temp_allocator)
	if read_dir_error != nil {
		fatal("falha ao listar diretório '{}': {}", disk_directory, read_dir_error)
	}

	for info in file_infos {
		child_logical := strings.concatenate({logical_prefix, "/", info.name}, context.temp_allocator)
		if info.type == .Directory {
			walk_files_recursive(info.fullpath, child_logical, extension, results)
		} else if strings.has_suffix(strings.to_lower(info.name, context.temp_allocator), extension) {
			append(results, child_logical)
		}
	}
}

@(private="file")
validate_entry :: proc(logical_path: string, kind: vpack.VmodEntryKind, data: []u8) {
	#partial switch kind {
	case .BLOCK_JSON, .OVERRIDE_JSON, .BIOME_JSON, .EMITTER_JSON, .FLUID_JSON, .MESH_JSON, .WORLDGEN_GRAPH, .PARTICLE_JSON:
		parsed_value, parse_error := json.parse(data, allocator = context.temp_allocator)
		if parse_error != .None {
			fatal("{}: JSON inválido ({})", logical_path, parse_error)
		}
		if kind == .OVERRIDE_JSON {
			object, is_object := parsed_value.(json.Object)
			if !is_object {
				fatal("{}: override deve ser um objeto JSON", logical_path)
			}
			target_value, has_override := object["override"]
			target_string, is_string := target_value.(string)
			if !has_override || !is_string || !strings.contains_rune(target_string, ':') {
				fatal("{}: override deve declarar '\"override\": \"namespace:nome\"'", logical_path)
			}
		}
	case .STRUCTURE_JSON:
		validate_structure_json(logical_path, data)
	case .VEGETATION_JSON:
		validate_vegetation_json(logical_path, data)
	case .MESH_VMESH:
		_, parse_error := vpack.vmesh_parse_bytes(logical_path, data)
		if parse_error != "" {
			fatal("{}", parse_error)
		}
	case .TEXTURE_PNG:
		width, height, channels: c.int
		if stbi.info_from_memory(raw_data(data), c.int(len(data)), &width, &height, &channels) == 0 {
			fatal("{}: PNG inválido ou corrompido", logical_path)
		}
		if width <= 0 || height <= 0 || width > vpack.MAX_ASSET_TEXTURE_DIM || height > vpack.MAX_ASSET_TEXTURE_DIM {
			fatal("{}: dimensões inválidas {}x{} (máximo {}x{})", logical_path, width, height, vpack.MAX_ASSET_TEXTURE_DIM, vpack.MAX_ASSET_TEXTURE_DIM)
		}
	case .WASM_MODULE, .ECS_WASM_MODULE:
		if len(data) < 8 || data[0] != 0x00 || data[1] != 0x61 || data[2] != 0x73 || data[3] != 0x6D {
			fatal("{}: binário .wasm inválido (magic \\0asm ausente ou truncado)", logical_path)
		}
	case .SCRIPT_SOURCE:
	}
}

@(private="file")
validate_structure_json :: proc(logical_path: string, data: []u8) {
	parsed_value, parse_error := json.parse(data, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}: JSON inválido ({})", logical_path, parse_error)
	}
	object, is_object := parsed_value.(json.Object)
	if !is_object {
		fatal("{}: estrutura deve ser um objeto JSON", logical_path)
	}

	name_value, has_name := object["name"]
	structure_name, is_name_string := name_value.(string)
	if !has_name || !is_name_string || structure_name == "" {
		fatal("{}: estrutura deve declarar campo 'name' não vazio", logical_path)
	}
	if strings.contains_rune(structure_name, ':') {
		fatal("{}: 'name' de estrutura ('{}') não pode conter ':' (use overrides/)", logical_path, structure_name)
	}

	kind_value, has_kind := object["kind"]
	kind_name, is_kind_string := kind_value.(string)
	if !has_kind || !is_kind_string || (kind_name != "static" && kind_name != "procedural" && kind_name != "wfc") {
		fatal("{}: campo 'kind' deve ser 'static', 'procedural' ou 'wfc'", logical_path)
	}

	if anchor_value, has_anchor := object["anchor_offset"]; has_anchor {
		_ = parse_structure_ivec3(logical_path, "anchor_offset", anchor_value)
	}

	if random_yaw_value, has_random_yaw := object["random_yaw"]; has_random_yaw {
		_, is_bool := random_yaw_value.(bool)
		if !is_bool {
			fatal("{}: campo 'random_yaw' deve ser booleano", logical_path)
		}
	}

	has_on_tick := false
	if events_value, has_events := object["events"]; has_events {
		events_array, is_array := events_value.(json.Array)
		if !is_array {
			fatal("{}: campo 'events' deve ser array", logical_path)
		}
		for event_entry, event_index in events_array {
			event_name, is_string := event_entry.(string)
			if !is_string {
				fatal("{}: events[{}] deve ser string", logical_path, event_index)
			}
			switch event_name {
			case "on_spawn", "on_broken", "on_replaced":
			case "on_tick":
				has_on_tick = true
			case:
				fatal("{}: evento desconhecido '{}' em 'events'", logical_path, event_name)
			}
		}
	}

	tick_interval_ms: i64 = 0
	has_tick_interval := false
	if tick_value, has_tick := object["tick_interval_ms"]; has_tick {
		parsed_tick, is_int := json_integer(tick_value)
		if !is_int || parsed_tick < 0 || parsed_tick > i64(max(u32)) {
			fatal("{}: 'tick_interval_ms' deve ser inteiro em [0, {}]", logical_path, max(u32))
		}
		tick_interval_ms = parsed_tick
		has_tick_interval = true
	}
	if has_on_tick && (!has_tick_interval || tick_interval_ms <= 0) {
		fatal("{}: evento 'on_tick' exige 'tick_interval_ms' > 0", logical_path)
	}

	palette_object: json.Object = nil
	if palette_value, has_palette := object["palette"]; has_palette {
		parsed_palette, is_palette_object := palette_value.(json.Object)
		if !is_palette_object {
			fatal("{}: campo 'palette' deve ser objeto JSON", logical_path)
		}
		for palette_key, palette_entry in parsed_palette {
			if len(palette_key) == 0 || len(palette_key) > vpack.STRUCTURE_KEY_CAPACITY {
				fatal("{}: chave de 'palette' '{}' deve ter entre 1 e {} bytes", logical_path, palette_key, vpack.STRUCTURE_KEY_CAPACITY)
			}
			block_name, is_string := palette_entry.(string)
			if !is_string || block_name == "" {
				fatal("{}: 'palette[\"{}\"]' deve ser string não vazia", logical_path, palette_key)
			}
		}
		palette_object = parsed_palette
	}

	if params_value, has_params := object["params"]; has_params {
		params_object, is_params_object := params_value.(json.Object)
		if !is_params_object {
			fatal("{}: campo 'params' deve ser objeto JSON", logical_path)
		}
		for param_key, param_entry in params_object {
			if len(param_key) == 0 || len(param_key) > vpack.STRUCTURE_KEY_CAPACITY {
				fatal("{}: chave de 'params' '{}' deve ter entre 1 e {} bytes", logical_path, param_key, vpack.STRUCTURE_KEY_CAPACITY)
			}
			_, is_float := param_entry.(f64)
			_, is_int := param_entry.(i64)
			if !is_float && !is_int {
				fatal("{}: 'params[\"{}\"]' deve ser numérico", logical_path, param_key)
			}
		}
	}

	if kind_name == "wfc" {
		_, wfc_error := vpack.wfc_validate(object)
		if message, failed := wfc_error.?; failed {
			fatal("{}: {}", logical_path, message)
		}
		return
	}

	if kind_name == "static" {
		if handler_value, has_handler := object["handler"]; has_handler && handler_value != nil {
			handler_string, is_handler_string := handler_value.(string)
			if !is_handler_string || handler_string == "" {
				fatal("{}: campo 'handler' em estrutura 'static' deve ser string não vazia", logical_path)
			}
		}
		if _, has_max_extents := object["max_extents"]; has_max_extents {
			fatal("{}: estrutura 'static' não deve declarar 'max_extents'", logical_path)
		}

		size_value, has_size := object["size"]
		if !has_size {
			fatal("{}: estrutura 'static' exige campo 'size'", logical_path)
		}
		size := parse_structure_ivec3(logical_path, "size", size_value)
		if size[0] <= 0 || size[1] <= 0 || size[2] <= 0 {
			fatal("{}: 'size' {} deve ter dimensões positivas", logical_path, size)
		}
		if size[0] > vpack.MAX_STRUCTURE_EXTENT_XZ || size[2] > vpack.MAX_STRUCTURE_EXTENT_XZ || size[1] > vpack.MAX_STRUCTURE_EXTENT_Y {
			fatal(
				"{}: 'size' {} excede limite máximo [{}, {}, {}]",
				logical_path, size, vpack.MAX_STRUCTURE_EXTENT_XZ, vpack.MAX_STRUCTURE_EXTENT_Y, vpack.MAX_STRUCTURE_EXTENT_XZ,
			)
		}

		layers_value, has_layers := object["layers_y"]
		voxels_value, has_voxels := object["voxels"]
		if has_layers == has_voxels {
			fatal("{}: estrutura 'static' deve declarar exatamente um entre 'layers_y' ou 'voxels'", logical_path)
		}

		if has_layers {
			validate_structure_layers_y(logical_path, size, layers_value, palette_object)
		} else {
			validate_structure_voxels(logical_path, size, voxels_value)
		}
	} else {
		if _, has_layers := object["layers_y"]; has_layers {
			fatal("{}: estrutura 'procedural' não deve declarar 'layers_y'", logical_path)
		}
		if _, has_voxels := object["voxels"]; has_voxels {
			fatal("{}: estrutura 'procedural' não deve declarar 'voxels'", logical_path)
		}
		if _, has_size := object["size"]; has_size {
			fatal("{}: estrutura 'procedural' não deve declarar 'size' (use 'max_extents')", logical_path)
		}

		handler_value, has_handler := object["handler"]
		handler_name, is_handler_string := handler_value.(string)
		if !has_handler || !is_handler_string || handler_name == "" {
			fatal("{}: estrutura 'procedural' exige campo 'handler' não vazio", logical_path)
		}

		extents_value, has_extents := object["max_extents"]
		if !has_extents {
			fatal("{}: estrutura 'procedural' exige campo 'max_extents'", logical_path)
		}
		max_extents := parse_structure_ivec3(logical_path, "max_extents", extents_value)
		if max_extents[0] <= 0 || max_extents[1] <= 0 || max_extents[2] <= 0 {
			fatal("{}: 'max_extents' {} deve ter dimensões positivas", logical_path, max_extents)
		}
		if max_extents[0] > vpack.MAX_STRUCTURE_EXTENT_XZ || max_extents[2] > vpack.MAX_STRUCTURE_EXTENT_XZ || max_extents[1] > vpack.MAX_STRUCTURE_EXTENT_Y {
			fatal(
				"{}: 'max_extents' {} excede limite máximo [{}, {}, {}]",
				logical_path, max_extents, vpack.MAX_STRUCTURE_EXTENT_XZ, vpack.MAX_STRUCTURE_EXTENT_Y, vpack.MAX_STRUCTURE_EXTENT_XZ,
			)
		}
	}
}

@(private="file")
validate_vegetation_json :: proc(logical_path: string, data: []u8) {
	parsed_value, parse_error := json.parse(data, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}: JSON inválido ({})", logical_path, parse_error)
	}
	object, is_object := parsed_value.(json.Object)
	if !is_object {
		fatal("{}: espécie de vegetação deve ser um objeto JSON", logical_path)
	}

	species_name, is_name_string := object["name"].(string)
	if !is_name_string || species_name == "" {
		fatal("{}: espécie de vegetação deve declarar campo 'name' não vazio", logical_path)
	}
	if strings.contains_rune(species_name, ':') {
		fatal("{}: 'name' de espécie ('{}') não pode conter ':' (use overrides/)", logical_path, species_name)
	}

	_, has_block := object["block"]
	_, has_structure := object["structure"]
	if has_block == has_structure {
		fatal("{}: espécie deve declarar exatamente um entre 'block' ou 'structure'", logical_path)
	}
	target_field := "block" if has_block else "structure"
	target_name, is_target_string := object[target_field].(string)
	if !is_target_string || target_name == "" {
		fatal("{}: campo '{}' deve ser string não vazia", logical_path, target_field)
	}
}

@(private="file")
parse_structure_ivec3 :: proc(logical_path: string, field_name: string, value: json.Value) -> [3]i32 {
	array, is_array := value.(json.Array)
	if !is_array || len(array) != 3 {
		fatal("{}: campo '{}' deve ser array [x, y, z] de 3 inteiros", logical_path, field_name)
	}
	result: [3]i32
	for component_index in 0 ..< 3 {
		integer_value, is_int := json_integer(array[component_index])
		if !is_int || integer_value < i64(min(i32)) || integer_value > i64(max(i32)) {
			fatal("{}: '{}[{}]' deve ser inteiro válido", logical_path, field_name, component_index)
		}
		result[component_index] = i32(integer_value)
	}
	return result
}

@(private="file")
validate_structure_layers_y :: proc(
	logical_path: string,
	size: [3]i32,
	layers_value: json.Value,
	palette_object: json.Object,
) {
	layers_array, is_layers_array := layers_value.(json.Array)
	if !is_layers_array || len(layers_array) != int(size[1]) {
		fatal("{}: 'layers_y' deve ser array com comprimento {} (size.y)", logical_path, size[1])
	}
	for layer_value, layer_y_index in layers_array {
		rows_array, is_rows_array := layer_value.(json.Array)
		if !is_rows_array || len(rows_array) != int(size[2]) {
			fatal("{}: 'layers_y[{}]' deve ser array com comprimento {} (size.z)", logical_path, layer_y_index, size[2])
		}
		for row_value, row_z_index in rows_array {
			if row_string, is_row_string := row_value.(string); is_row_string {
				if len(row_string) != int(size[0]) {
					fatal(
						"{}: 'layers_y[{}][{}]' tem comprimento {} (esperado size.x = {})",
						logical_path, layer_y_index, row_z_index, len(row_string), size[0],
					)
				}
				for column_x_index in 0 ..< int(size[0]) {
					symbol := row_string[column_x_index : column_x_index + 1]
					if symbol == " " || symbol == "." {
						continue
					}
					if palette_object == nil || !(symbol in palette_object) {
						fatal(
							"{}: símbolo '{}' em 'layers_y[{}][{}][{}]' não declarado em 'palette'",
							logical_path, symbol, layer_y_index, row_z_index, column_x_index,
						)
					}
				}
			} else if row_cells, is_row_array := row_value.(json.Array); is_row_array {
				if len(row_cells) != int(size[0]) {
					fatal(
						"{}: 'layers_y[{}][{}]' tem {} células (esperado size.x = {})",
						logical_path, layer_y_index, row_z_index, len(row_cells), size[0],
					)
				}
				for cell_value, column_x_index in row_cells {
					_, is_cell_string := cell_value.(string)
					if !is_cell_string {
						fatal(
							"{}: 'layers_y[{}][{}][{}]' deve ser string",
							logical_path, layer_y_index, row_z_index, column_x_index,
						)
					}
				}
			} else {
				fatal("{}: 'layers_y[{}][{}]' deve ser string ou array de strings", logical_path, layer_y_index, row_z_index)
			}
		}
	}
}

@(private="file")
validate_structure_voxels :: proc(logical_path: string, size: [3]i32, voxels_value: json.Value) {
	voxels_array, is_array := voxels_value.(json.Array)
	if !is_array {
		fatal("{}: campo 'voxels' deve ser array", logical_path)
	}
	for voxel_entry, voxel_index in voxels_array {
		voxel_object, is_object := voxel_entry.(json.Object)
		if !is_object {
			fatal("{}: 'voxels[{}]' deve ser objeto JSON", logical_path, voxel_index)
		}

		coordinate: [3]i32
		if pos_value, has_pos := voxel_object["pos"]; has_pos {
			coordinate = parse_structure_ivec3(logical_path, fmt.tprintf("voxels[{}].pos", voxel_index), pos_value)
		} else {
			x_value, has_x := voxel_object["x"]
			y_value, has_y := voxel_object["y"]
			z_value, has_z := voxel_object["z"]
			if !has_x || !has_y || !has_z {
				fatal("{}: 'voxels[{}]' deve declarar 'pos' ou ('x', 'y', 'z')", logical_path, voxel_index)
			}
			coord_x, ok_x := json_integer(x_value)
			coord_y, ok_y := json_integer(y_value)
			coord_z, ok_z := json_integer(z_value)
			if !ok_x || !ok_y || !ok_z ||
			   coord_x < i64(min(i32)) || coord_x > i64(max(i32)) ||
			   coord_y < i64(min(i32)) || coord_y > i64(max(i32)) ||
			   coord_z < i64(min(i32)) || coord_z > i64(max(i32)) {
				fatal("{}: coordenadas em 'voxels[{}]' devem ser inteiros", logical_path, voxel_index)
			}
			coordinate = {i32(coord_x), i32(coord_y), i32(coord_z)}
		}

		if coordinate[0] < 0 || coordinate[0] >= size[0] ||
		   coordinate[1] < 0 || coordinate[1] >= size[1] ||
		   coordinate[2] < 0 || coordinate[2] >= size[2] {
			fatal("{}: coordenada {} em 'voxels[{}]' fora dos limites de 'size' {}", logical_path, coordinate, voxel_index, size)
		}

		block_value, has_block := voxel_object["block"]
		block_name, is_block_string := block_value.(string)
		if !has_block || !is_block_string || block_name == "" {
			fatal("{}: 'voxels[{}]' exige campo 'block' string não vazio", logical_path, voxel_index)
		}
	}
}

@(private="file")
json_integer :: proc(value: json.Value) -> (i64, bool) {
	if integer_value, is_int := value.(i64); is_int {
		return integer_value, true
	}
	if float_value, is_float := value.(f64); is_float {
		if float_value >= -9007199254740992.0 && float_value <= 9007199254740992.0 && math.trunc(float_value) == float_value {
			return i64(float_value), true
		}
	}
	return 0, false
}
