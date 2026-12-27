package main

import "core:encoding/json"
import "core:fmt"
import "core:os"
import "core:path/filepath"
import "core:strings"
import vpack "../vpack"

ModsListFile :: struct {
	mods: []string `json:"mods"`,
}

PackOptions :: struct {
	vmod_paths:         [dynamic]string,
	output_path:        string,
	previous_idmap:     string,
	idmap_output_path:  string,
	max_mip_levels:     u32,
}

main :: proc() {
	options := parse_arguments(os.args[1:])
	defer delete(options.vmod_paths)

	if len(options.vmod_paths) == 0 || options.output_path == "" {
		print_usage()
		os.exit(1)
	}

	loaded_mods := load_all_vmods(options.vmod_paths[:])
	defer {
		for &mod_entry in loaded_mods {
			vpack.vmod_archive_destroy(&mod_entry.archive)
		}
		delete(loaded_mods)
	}

	resolved := resolve_mods(loaded_mods[:], options.previous_idmap)
	defer resolved_pack_destroy(&resolved)

	pack_data := build_vpack_data(&resolved, options.max_mip_levels)
	defer vpack.vpack_data_destroy(&pack_data)

	encoded_bytes, encode_error := vpack.vpack_encode(&pack_data)
	if encode_error != "" {
		fatal("falha ao codificar .vpack: {}", encode_error)
	}
	defer delete(encoded_bytes)

	parent_directory := filepath.dir(options.output_path)
	if parent_directory != "" && parent_directory != "." {
		_ = os.make_directory_all(parent_directory)
	}
	write_error := os.write_entire_file_from_bytes(options.output_path, encoded_bytes)
	if write_error != nil {
		fatal("falha ao gravar '{}': {}", options.output_path, write_error)
	}

	if options.idmap_output_path != "" {
		write_idmap_file(options.idmap_output_path, pack_data.block_names, &resolved)
	}

	fmt.printfln(
		"vox-pack: gerado '{}' ({} bytes) — {} mods, {} blocos, {} malhas, {} texturas ({}x{}x{}, {} mips), {} emissores, {} biomas, {} estruturas ({} vínculos), {} espécies de vegetação",
		options.output_path,
		len(encoded_bytes),
		len(pack_data.mods),
		len(pack_data.block_registry) - 1,
		len(pack_data.mesh_templates) - 1,
		pack_data.texture_mip_chain.layers,
		pack_data.texture_mip_chain.width,
		pack_data.texture_mip_chain.height,
		pack_data.texture_mip_chain.layers,
		pack_data.texture_mip_chain.level_count,
		len(pack_data.emitter_definitions) - 1,
		len(pack_data.biome_definitions),
		len(pack_data.structure_definitions),
		len(pack_data.biome_structures),
		len(pack_data.vegetation_rules),
	)
}

@(private="file")
print_usage :: proc() {
	fmt.println("Uso:")
	fmt.println("  vox-pack <mod1.vmod> [mod2.vmod ...] -o <saida.vpack> [opções]")
	fmt.println("  vox-pack --mods <mods.json> -o <saida.vpack> [opções]")
	fmt.println("Opções:")
	fmt.println("  --previous-idmap <arquivo.json>  Preserva IDs de blocos existentes")
	fmt.println("  --idmap-out <arquivo.json>       Grava mapa canônico nome -> id")
	fmt.println("  --max-mip-levels <N>             Limita níveis de mipmap (0 = cadeia completa)")
}

@(private)
fatal :: proc(format: string, args: ..any) -> ! {
	fmt.eprint("vox-pack ERRO: ")
	fmt.eprintfln(format, ..args)
	os.exit(1)
}

@(private="file")
parse_arguments :: proc(arguments: []string) -> PackOptions {
	options: PackOptions
	options.vmod_paths = make([dynamic]string, 0, 8)

	index := 0
	for index < len(arguments) {
		argument := arguments[index]
		switch argument {
		case "-o", "--output":
			if index + 1 >= len(arguments) do fatal("opção '{}' exige caminho", argument)
			options.output_path = arguments[index + 1]
			index += 2
		case "--mods":
			if index + 1 >= len(arguments) do fatal("opção '--mods' exige arquivo JSON")
			load_mods_list_json(arguments[index + 1], &options.vmod_paths)
			index += 2
		case "--previous-idmap":
			if index + 1 >= len(arguments) do fatal("opção '--previous-idmap' exige caminho")
			options.previous_idmap = arguments[index + 1]
			index += 2
		case "--idmap-out":
			if index + 1 >= len(arguments) do fatal("opção '--idmap-out' exige caminho")
			options.idmap_output_path = arguments[index + 1]
			index += 2
		case "--max-mip-levels":
			if index + 1 >= len(arguments) do fatal("opção '--max-mip-levels' exige inteiro")
			parsed_value, ok := parse_u32_simple(arguments[index + 1])
			if !ok || parsed_value > vpack.TEXTURE_MIP_LEVELS_CAP {
				fatal("--max-mip-levels inválido '{}' (esperado 0..{})", arguments[index + 1], vpack.TEXTURE_MIP_LEVELS_CAP)
			}
			options.max_mip_levels = parsed_value
			index += 2
		case:
			if strings.has_prefix(argument, "-") {
				fatal("opção desconhecida '{}'", argument)
			}
			append(&options.vmod_paths, argument)
			index += 1
		}
	}
	return options
}

@(private="file")
load_mods_list_json :: proc(list_path: string, destination: ^[dynamic]string) {
	file_bytes, read_error := os.read_entire_file_from_path(list_path, context.temp_allocator)
	if read_error != nil {
		fatal("não foi possível ler '{}': {}", list_path, read_error)
	}
	doc: ModsListFile
	unmarshal_error := json.unmarshal(file_bytes, &doc, allocator = context.temp_allocator)
	if unmarshal_error != nil {
		fatal("{}: JSON inválido: {}", list_path, unmarshal_error)
	}
	for mod_path in doc.mods {
		append(destination, mod_path)
	}
}

@(private="file")
parse_u32_simple :: proc(text: string) -> (u32, bool) {
	if len(text) == 0 do return 0, false
	value: u64 = 0
	for character in text {
		if character < '0' || character > '9' do return 0, false
		value = value * 10 + u64(character - '0')
		if value > u64(max(u32)) do return 0, false
	}
	return u32(value), true
}

@(private="file")
write_idmap_file :: proc(output_path: string, block_names: []string, resolved: ^ResolvedPack) {
	builder := strings.builder_make(context.temp_allocator)
	strings.write_string(&builder, "{")
	separator := "\n"
	write_id_entries(&builder, &separator, "", block_names, resolved.absent_block_ids, first_id = 0)
	write_id_entries(
		&builder,
		&separator,
		FLUID_IDMAP_PREFIX,
		resolved.fluid_id_order[:],
		resolved.absent_fluid_ids,
		first_id = WATER_FLUID_ID,
	)
	strings.write_string(&builder, "\n}\n")

	parent_directory := filepath.dir(output_path)
	if parent_directory != "" && parent_directory != "." {
		_ = os.make_directory_all(parent_directory)
	}
	write_error := os.write_entire_file_from_bytes(output_path, transmute([]u8)strings.to_string(builder))
	if write_error != nil {
		fatal("falha ao gravar idmap '{}': {}", output_path, write_error)
	}
}

@(private="file")
write_id_entries :: proc(
	builder: ^strings.Builder,
	separator: ^string,
	key_prefix: string,
	names: []string,
	absent_ids: map[u32]string,
	first_id: u32,
) {
	id_count := u32(len(names))
	for absent_id in absent_ids {
		id_count = max(id_count, absent_id + 1)
	}
	for entry_id in first_id ..< id_count {
		name := names[entry_id] if int(entry_id) < len(names) else ""
		if name == "" {
			name = absent_ids[entry_id]
		}
		if name == "" do continue
		fmt.sbprintf(builder, "%s  \"%s%s\": %d", separator^, key_prefix, name, entry_id)
		separator^ = ",\n"
	}
}
