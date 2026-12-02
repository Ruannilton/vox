package main

import "core:c"
import "core:encoding/json"
import "core:fmt"
import "core:os"
import "core:path/filepath"
import "core:slice"
import "core:strings"
import stbi "vendor:stb/image"
import vpack "../../src/vpack"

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
		fmt.printfln("  [%-13v] %-40s %8d B  hash=0x%016X", entry.kind, entry.path, len(entry.data), entry.content_hash)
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
	collect_category(source_directory, "meshes", ".json", .MESH_JSON, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "meshes", ".vmesh", .MESH_VMESH, &entries, &owned_buffers, &owned_paths)
	collect_category(source_directory, "textures", ".png", .TEXTURE_PNG, &entries, &owned_buffers, &owned_paths)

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
	case .BLOCK_JSON, .OVERRIDE_JSON, .BIOME_JSON, .EMITTER_JSON, .MESH_JSON:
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
	}
}
