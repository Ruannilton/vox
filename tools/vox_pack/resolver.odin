package main

import "core:encoding/json"
import "core:fmt"
import "core:os"
import "core:slice"
import "core:strings"
import vpack "../vpack"

BLOCK_COUNT_WARNING :: 3000

EMPTY_FLUID_NAME :: "core:empty"
WATER_FLUID_NAME :: "core:water"
WATER_FLUID_ID :: 1
FLUID_IDMAP_PREFIX :: "fluid/"

ModWorldgenConfig :: struct {
	pipeline:                Maybe(string)  `json:"pipeline"`,
	default_biome_generator: Maybe(string)  `json:"default_biome_generator"`,
	terrain_graph:           Maybe(string)  `json:"terrain_graph"`,
	erosion_graph:           Maybe(string)  `json:"erosion_graph"`,
	temperature_graph:       Maybe(string)  `json:"temperature_graph"`,
	humidity_graph:          Maybe(string)  `json:"humidity_graph"`,
	sea_level:               Maybe(f64)     `json:"sea_level"`,
	lapse_rate:              Maybe(f64)     `json:"lapse_rate"`,
	height_scale:            Maybe(f64)     `json:"height_scale"`,
	cliff_slope_threshold:   Maybe(f64)     `json:"cliff_slope_threshold"`,
	seed:                    Maybe(i64)     `json:"seed"`,
	distortion_strength:     Maybe(f64)     `json:"distortion_strength"`,
	transition_threshold:    Maybe(f64)     `json:"transition_threshold"`,
	temperature_frequency:   Maybe(f64)     `json:"temperature_frequency"`,
	humidity_frequency:      Maybe(f64)     `json:"humidity_frequency"`,
	world_offset:            Maybe([2]f64)  `json:"world_offset"`,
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

ResolvedStructureEntry :: struct {
	canonical_name: string,
	owner_mod:      string,
	fields:         json.Object,
}

ResolvedVegetationEntry :: struct {
	canonical_name: string,
	owner_mod:      string,
	fields:         json.Object,
}

ResolvedParticleEntry :: struct {
	canonical_name: string,
	owner_mod:      string,
	fields:         json.Object,
}

ResolvedWasmEntry :: struct {
	canonical_name: string,
	owner_mod:      string,
	wasm_bytes:     []u8,
	content_hash:   u64,
}

ResolvedEcsWasmEntry :: struct {
	mod_id:       string,
	module_name:  string,
	wasm_bytes:   []u8,
	content_hash: u64,
}

ResolvedWorldgenModuleEntry :: struct {
	module_name:  string,
	owner_mod:    string,
	slang_source: string,
	content_hash: u64,
}

ResolvedWorldgenGraphEntry :: struct {
	graph_name:   string,
	owner_mod:    string,
	json_source:  string,
	content_hash: u64,
}

ResolvedPack :: struct {
	mods:                            []vpack.VpackModInfo,
	worldgen:                        vpack.BiomeGlobals,
	worldgen_pipeline:               string,
	worldgen_default_biome_generator: string,
	worldgen_terrain_graph:          string,
	worldgen_erosion_graph:          string,
	worldgen_temperature_graph:      string,
	worldgen_humidity_graph:         string,
	textures:                        map[string]ResolvedTextureEntry,
	meshes:                          map[string]ResolvedMeshEntry,
	emitters:                        map[string]ResolvedEmitterEntry,
	fluids:                          map[string]ResolvedEmitterEntry,
	blocks:                          [dynamic]ResolvedBlockEntry,
	block_index:                     map[string]int,
	biomes:                          [dynamic]ResolvedBiomeEntry,
	biome_index:                     map[string]int,
	structures:                      [dynamic]ResolvedStructureEntry,
	structure_index:                 map[string]int,
	vegetation:                      [dynamic]ResolvedVegetationEntry,
	vegetation_index:                map[string]int,
	particles:                       [dynamic]ResolvedParticleEntry,
	particle_index:                  map[string]int,
	wasm_modules:                    [dynamic]ResolvedWasmEntry,
	wasm_index:                      map[string]int,
	ecs_wasm_modules:                [dynamic]ResolvedEcsWasmEntry,
	ecs_component_schemas:           [dynamic]vpack.VpackStringPair,
	ecs_component_schema_index:      map[string]int,
	worldgen_modules:                [dynamic]ResolvedWorldgenModuleEntry,
	worldgen_module_index:           map[string]int,
	worldgen_graphs:                 [dynamic]ResolvedWorldgenGraphEntry,
	worldgen_graph_index:            map[string]int,
	mob_species:                     [dynamic]vpack.VpackStringPair,
	mob_species_index:               map[string]int,
	mob_rigs:                        [dynamic]vpack.VpackStringPair,
	mob_rig_index:                   map[string]int,
	blockbench_models:               [dynamic]vpack.VpackStringPair,
	blockbench_model_index:          map[string]int,
	block_tags:                      [dynamic]vpack.VpackStringPair,
	mob_tags:                        [dynamic]vpack.VpackStringPair,
	structure_tags:                  [dynamic]vpack.VpackStringPair,
	block_rules:                     [dynamic]vpack.VpackStringPair,
	world_tickers:                   [dynamic]vpack.VpackStringPair,
	ui_screens:                      [dynamic]vpack.VpackStringPair,
	ui_styles:                       [dynamic]vpack.VpackStringPair,
	ui_patches:                      [dynamic]vpack.VpackStringPair,
	ui_textures:                     [dynamic]vpack.VpackBinaryEntry,
	ui_fonts:                        [dynamic]vpack.VpackBinaryEntry,
	block_id_order:                  [dynamic]int,
	absent_block_ids:                map[u32]string,
	fluid_id_order:                  [dynamic]string,
	absent_fluid_ids:                map[u32]string,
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
	resolved.fluids = make(map[string]ResolvedEmitterEntry, 8)
	resolved.blocks = make([dynamic]ResolvedBlockEntry, 0, 64)
	resolved.block_index = make(map[string]int, 64)
	resolved.biomes = make([dynamic]ResolvedBiomeEntry, 0, 16)
	resolved.biome_index = make(map[string]int, 16)
	resolved.structures = make([dynamic]ResolvedStructureEntry, 0, 16)
	resolved.structure_index = make(map[string]int, 16)
	resolved.vegetation = make([dynamic]ResolvedVegetationEntry, 0, 16)
	resolved.vegetation_index = make(map[string]int, 16)
	resolved.particles = make([dynamic]ResolvedParticleEntry, 0, 16)
	resolved.particle_index = make(map[string]int, 16)
	resolved.wasm_modules = make([dynamic]ResolvedWasmEntry, 0, 8)
	resolved.wasm_index = make(map[string]int, 8)
	resolved.ecs_wasm_modules = make([dynamic]ResolvedEcsWasmEntry, 0, 8)
	resolved.ecs_component_schemas = make([dynamic]vpack.VpackStringPair, 0, 16)
	resolved.ecs_component_schema_index = make(map[string]int, 16)
	resolved.worldgen_modules = make([dynamic]ResolvedWorldgenModuleEntry, 0, 8)
	resolved.worldgen_module_index = make(map[string]int, 8)
	resolved.worldgen_graphs = make([dynamic]ResolvedWorldgenGraphEntry, 0, 8)
	resolved.worldgen_graph_index = make(map[string]int, 8)
	resolved.mob_species = make([dynamic]vpack.VpackStringPair, 0, 8)
	resolved.mob_species_index = make(map[string]int, 8)
	resolved.mob_rigs = make([dynamic]vpack.VpackStringPair, 0, 8)
	resolved.mob_rig_index = make(map[string]int, 8)
	resolved.blockbench_models = make([dynamic]vpack.VpackStringPair, 0, 8)
	resolved.blockbench_model_index = make(map[string]int, 8)
	resolved.block_tags = make([dynamic]vpack.VpackStringPair, 0, 16)
	resolved.mob_tags = make([dynamic]vpack.VpackStringPair, 0, 8)
	resolved.structure_tags = make([dynamic]vpack.VpackStringPair, 0, 8)
	resolved.block_rules = make([dynamic]vpack.VpackStringPair, 0, 16)
	resolved.world_tickers = make([dynamic]vpack.VpackStringPair, 0, 8)
	resolved.block_id_order = make([dynamic]int, 0, 64)

	resolved.worldgen = vpack.BiomeGlobals {
		semente                = vpack.BIOME_DEFAULT_SEED,
		forca_distorcao        = vpack.BIOME_DEFAULT_DISTORTION,
		limiar_transicao       = vpack.BIOME_DEFAULT_TRANSITION_THRESHOLD,
		frequencia_temperatura = vpack.BIOME_DEFAULT_TEMPERATURE_FREQUENCY,
		frequencia_umidade     = vpack.BIOME_DEFAULT_HUMIDITY_FREQUENCY,
		terrain_graph_id       = vpack.NOISE_GRAPH_INVALID_ID,
		erosion_graph_id       = vpack.NOISE_GRAPH_INVALID_ID,
		temperature_graph_id   = vpack.NOISE_GRAPH_INVALID_ID,
		humidity_graph_id      = vpack.NOISE_GRAPH_INVALID_ID,
		sea_level              = vpack.BIOME_DEFAULT_SEA_LEVEL,
		lapse_rate             = vpack.BIOME_DEFAULT_LAPSE_RATE,
		height_scale           = vpack.BIOME_DEFAULT_HEIGHT_SCALE,
		cliff_slope_threshold  = vpack.BIOME_DEFAULT_CLIFF_SLOPE_THRESHOLD,
	}

	for mod_entry, mod_index in loaded_mods {
		mod_id := mod_entry.archive.mod_id
		resolved.mods[mod_index] = vpack.VpackModInfo {
			mod_id      = strings.clone(mod_id),
			mod_version = strings.clone(mod_entry.archive.mod_version),
		}
		apply_worldgen_config(&resolved, mod_entry.manifest.worldgen, mod_id)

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
			case .FLUID_JSON:
				register_fluid(&resolved, mod_id, entry)
			case .WASM_MODULE:
				register_wasm_module(&resolved, mod_id, entry)
			case .ECS_WASM_MODULE:
				register_ecs_wasm_module(&resolved, mod_id, entry)
			case .ECS_COMPONENT_JSON:
				register_string_pair_entry(&resolved.ecs_component_schemas, &resolved.ecs_component_schema_index, mod_id, entry.path, "ecs/components/", ".component.json", entry.data)
			case .WORLDGEN_SLANG:
				register_worldgen_module(&resolved, mod_id, entry)
			case .WORLDGEN_GRAPH:
				register_worldgen_graph(&resolved, mod_id, entry)
			case .MOB_JSON:
				register_string_pair_entry(&resolved.mob_species, &resolved.mob_species_index, mod_id, entry.path, "mobs/", ".json", qualify_mob_particles(mod_id, entry.data))
			case .MOB_RIG_JSON:
				register_string_pair_entry(&resolved.mob_rigs, &resolved.mob_rig_index, mod_id, entry.path, "mobs/rigs/", ".rig.json", entry.data)
			case .BLOCKBENCH_MODEL:
				register_blockbench_model_entry(&resolved.blockbench_models, &resolved.blockbench_model_index, mod_id, entry.path, entry.data)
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
			case .STRUCTURE_JSON:
				register_structures(&resolved, mod_id, entry)
			case .VEGETATION_JSON:
				register_vegetation(&resolved, mod_id, entry)
			case .PARTICLE_JSON:
				register_particle(&resolved, mod_id, entry)
			case .UI_SCREEN_JSON:
				append(&resolved.ui_screens, vpack.VpackStringPair{
					key   = strings.clone(fmt.tprintf("%s:%s", mod_id, entry.path)),
					value = strings.clone(string(entry.data)),
				})
			case .UI_STYLE_JSON:
				append(&resolved.ui_styles, vpack.VpackStringPair{
					key   = strings.clone(fmt.tprintf("%s:%s", mod_id, entry.path)),
					value = strings.clone(string(entry.data)),
				})
			case .UI_PATCH_JSON:
				append(&resolved.ui_patches, vpack.VpackStringPair{
					key   = strings.clone(fmt.tprintf("%s:%s", mod_id, entry.path)),
					value = strings.clone(string(entry.data)),
				})
			case .UI_TEXTURE_PNG:
				append(&resolved.ui_textures, vpack.VpackBinaryEntry{
					name = strings.clone(fmt.tprintf("%s:%s", mod_id, entry.path)),
					data = slice.clone(entry.data),
				})
			case .UI_FONT:
				append(&resolved.ui_fonts, vpack.VpackBinaryEntry{
					name = strings.clone(fmt.tprintf("%s:%s", mod_id, entry.path)),
					data = slice.clone(entry.data),
				})
			}
		}
		for entry in mod_entry.archive.entries {
			if entry.kind == .OVERRIDE_JSON {
				apply_override(&resolved, mod_id, entry)
			}
		}
	}

	move_underground_biomes_to_end(&resolved)

	previous_ids := read_previous_ids(previous_idmap_path)
	assign_block_ids(&resolved, loaded_mods, previous_ids)
	assign_fluid_ids(&resolved, previous_ids)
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
	delete(resolved.fluids)
	delete(resolved.fluid_id_order)
	delete(resolved.absent_fluid_ids)
	delete(resolved.blocks)
	delete(resolved.block_index)
	delete(resolved.biomes)
	delete(resolved.biome_index)
	delete(resolved.structures)
	delete(resolved.structure_index)
	delete(resolved.vegetation)
	delete(resolved.vegetation_index)
	delete(resolved.particles)
	delete(resolved.particle_index)
	delete(resolved.wasm_modules)
	delete(resolved.wasm_index)
	delete(resolved.ecs_wasm_modules)
	delete(resolved.worldgen_modules)
	delete(resolved.worldgen_module_index)
	delete(resolved.worldgen_graphs)
	delete(resolved.worldgen_graph_index)
	for pair in resolved.mob_species {
		if pair.key != "" do delete(pair.key)
		if pair.value != "" do delete(pair.value)
	}
	delete(resolved.mob_species)
	delete(resolved.mob_species_index)
	for pair in resolved.mob_rigs {
		if pair.key != "" do delete(pair.key)
		if pair.value != "" do delete(pair.value)
	}
	delete(resolved.mob_rigs)
	delete(resolved.mob_rig_index)
	for pair in resolved.blockbench_models {
		if pair.key != "" do delete(pair.key)
		if pair.value != "" do delete(pair.value)
	}
	delete(resolved.blockbench_models)
	delete(resolved.blockbench_model_index)
	for pair in resolved.block_tags {
		if pair.key != "" do delete(pair.key)
		if pair.value != "" do delete(pair.value)
	}
	delete(resolved.block_tags)
	for pair in resolved.mob_tags {
		if pair.key != "" do delete(pair.key)
		if pair.value != "" do delete(pair.value)
	}
	delete(resolved.mob_tags)
	for pair in resolved.structure_tags {
		if pair.key != "" do delete(pair.key)
		if pair.value != "" do delete(pair.value)
	}
	delete(resolved.structure_tags)
	for pair in resolved.block_rules {
		if pair.key != "" do delete(pair.key)
		if pair.value != "" do delete(pair.value)
	}
	delete(resolved.block_rules)
	for pair in resolved.world_tickers {
		if pair.key != "" do delete(pair.key)
		if pair.value != "" do delete(pair.value)
	}
	delete(resolved.world_tickers)
	delete(resolved.block_id_order)
	delete(resolved.absent_block_ids)
	resolved^ = {}
}

is_underground_biome :: proc(fields: json.Object) -> bool {
	is_underground, is_boolean := fields["underground"].(json.Boolean)
	return is_boolean && bool(is_underground)
}

@(private="file")
move_underground_biomes_to_end :: proc(resolved: ^ResolvedPack) {
	ordered := make([dynamic]ResolvedBiomeEntry, 0, len(resolved.biomes))
	for wants_underground in ([2]bool{false, true}) {
		for entry in resolved.biomes {
			if is_underground_biome(entry.fields) == wants_underground {
				resolved.biome_index[entry.canonical_name] = len(ordered)
				append(&ordered, entry)
			}
		}
	}
	delete(resolved.biomes)
	resolved.biomes = ordered
}

@(private="file")
apply_worldgen_config :: proc(resolved: ^ResolvedPack, config_maybe: Maybe(ModWorldgenConfig), mod_id: string) {
	if config_maybe == nil do return
	cfg := config_maybe.?
	globals := &resolved.worldgen
	if cfg.pipeline != nil {
		pipeline_name := strings.trim_space(cfg.pipeline.?)
		if pipeline_name != "" {
			resolved.worldgen_pipeline = pipeline_name
		}
	}
	if cfg.default_biome_generator != nil {
		gen_name := strings.trim_space(cfg.default_biome_generator.?)
		if gen_name != "" {
			resolved.worldgen_default_biome_generator = gen_name
		}
	}
	if cfg.terrain_graph != nil {
		graph_name := strings.trim_space(cfg.terrain_graph.?)
		if graph_name != "" {
			resolved.worldgen_terrain_graph = vpack.canonicalize_resource_id(mod_id, graph_name, context.temp_allocator)
		}
	}
	if cfg.erosion_graph != nil {
		graph_name := strings.trim_space(cfg.erosion_graph.?)
		if graph_name != "" {
			resolved.worldgen_erosion_graph = vpack.canonicalize_resource_id(mod_id, graph_name, context.temp_allocator)
		}
	}
	if cfg.temperature_graph != nil {
		graph_name := strings.trim_space(cfg.temperature_graph.?)
		if graph_name != "" {
			resolved.worldgen_temperature_graph = vpack.canonicalize_resource_id(mod_id, graph_name, context.temp_allocator)
		}
	}
	if cfg.humidity_graph != nil {
		graph_name := strings.trim_space(cfg.humidity_graph.?)
		if graph_name != "" {
			resolved.worldgen_humidity_graph = vpack.canonicalize_resource_id(mod_id, graph_name, context.temp_allocator)
		}
	}
	if cfg.sea_level != nil {
		globals.sea_level = f32(cfg.sea_level.?)
	}
	if cfg.lapse_rate != nil {
		globals.lapse_rate = f32(cfg.lapse_rate.?)
	}
	if cfg.height_scale != nil {
		value := f32(cfg.height_scale.?)
		if value <= 0 do fatal("mod '{}': worldgen.height_scale deve ser > 0", mod_id)
		globals.height_scale = value
	}
	if cfg.cliff_slope_threshold != nil {
		value := f32(cfg.cliff_slope_threshold.?)
		if value <= 0 do fatal("mod '{}': worldgen.cliff_slope_threshold deve ser > 0", mod_id)
		globals.cliff_slope_threshold = value
	}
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
register_wasm_module :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	if len(entry.data) < 8 ||
	   entry.data[0] != vpack.WASM_MAGIC[0] ||
	   entry.data[1] != vpack.WASM_MAGIC[1] ||
	   entry.data[2] != vpack.WASM_MAGIC[2] ||
	   entry.data[3] != vpack.WASM_MAGIC[3] {
		fatal("{}:{}: módulo .wasm inválido (magic \\0asm ausente)", mod_id, entry.path)
	}
	relative := entry.path
	if strings.has_prefix(relative, "scripts/") {
		relative = strings.trim_prefix(relative, "scripts/")
	} else if strings.has_prefix(relative, "wasm/") {
		relative = strings.trim_prefix(relative, "wasm/")
	}
	short_name := strings.trim_suffix(relative, ".wasm")
	canonical_name := vpack.canonicalize_resource_id(mod_id, short_name, context.temp_allocator)
	record := ResolvedWasmEntry {
		canonical_name = canonical_name,
		owner_mod      = mod_id,
		wasm_bytes     = entry.data,
		content_hash   = entry.content_hash,
	}
	if existing_index, exists := resolved.wasm_index[canonical_name]; exists {
		resolved.wasm_modules[existing_index] = record
	} else {
		new_index := len(resolved.wasm_modules)
		append(&resolved.wasm_modules, record)
		resolved.wasm_index[canonical_name] = new_index
	}
}

@(private="file")
register_ecs_wasm_module :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	relative := strings.trim_prefix(entry.path, "ecs/")
	stem := strings.trim_suffix(relative, ".wasm")
	append(&resolved.ecs_wasm_modules, ResolvedEcsWasmEntry {
		mod_id       = strings.clone(mod_id),
		module_name  = strings.clone(stem),
		wasm_bytes   = entry.data,
		content_hash = entry.content_hash,
	})
}

@(private="file")
register_string_pair_entry :: proc(
	list: ^[dynamic]vpack.VpackStringPair,
	index_map: ^map[string]int,
	mod_id: string,
	entry_path: string,
	prefix: string,
	suffix: string,
	data: []u8,
) {
	relative := strings.trim_prefix(entry_path, prefix)
	stem := strings.trim_suffix(relative, suffix)
	qualified := vpack.canonicalize_resource_id(mod_id, stem, context.temp_allocator)
	pair := vpack.VpackStringPair {
		key   = strings.clone(qualified),
		value = strings.clone(string(data)),
	}
	if existing_index, exists := index_map^[qualified]; exists {
		list^[existing_index] = pair
	} else {
		index_map^[strings.clone(qualified)] = len(list^)
		append(list, pair)
	}
}

@(private="file")
register_blockbench_model_entry :: proc(
	list: ^[dynamic]vpack.VpackStringPair,
	index_map: ^map[string]int,
	mod_id: string,
	entry_path: string,
	data: []u8,
) {
	relative := entry_path
	if strings.has_prefix(relative, "mobs/models/") {
		relative = strings.trim_prefix(relative, "mobs/models/")
	} else if strings.has_prefix(relative, "models/") {
		relative = strings.trim_prefix(relative, "models/")
	}
	stem := strings.trim_suffix(relative, ".bbmodel")
	qualified := vpack.canonicalize_resource_id(mod_id, stem, context.temp_allocator)
	pair := vpack.VpackStringPair {
		key   = strings.clone(qualified),
		value = strings.clone(string(data)),
	}
	if existing_index, exists := index_map^[qualified]; exists {
		list^[existing_index] = pair
	} else {
		index_map^[strings.clone(qualified)] = len(list^)
		append(list, pair)
	}
}

@(private="file")
register_worldgen_module :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	relative := strings.trim_prefix(entry.path, "worldgen/")
	stem := strings.trim_suffix(relative, ".slang")
	raw_name := fmt.tprintf("mod_{}_{}", mod_id, stem)
	builder := strings.builder_make(context.temp_allocator)
	for ch in raw_name {
		if (ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') || (ch >= '0' && ch <= '9') || ch == '_' {
			strings.write_rune(&builder, ch)
		} else {
			strings.write_byte(&builder, '_')
		}
	}
	module_name := strings.to_string(builder)
	record := ResolvedWorldgenModuleEntry {
		module_name  = module_name,
		owner_mod    = mod_id,
		slang_source = string(entry.data),
		content_hash = entry.content_hash,
	}
	if existing_index, exists := resolved.worldgen_module_index[module_name]; exists {
		resolved.worldgen_modules[existing_index] = record
	} else {
		new_index := len(resolved.worldgen_modules)
		append(&resolved.worldgen_modules, record)
		resolved.worldgen_module_index[module_name] = new_index
	}
}

@(private="file")
register_worldgen_graph :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	relative := strings.trim_prefix(entry.path, "worldgen/graphs/")
	stem := strings.trim_suffix(relative, ".vgraph.json")
	graph_name := vpack.canonicalize_resource_id(mod_id, stem, context.temp_allocator)
	record := ResolvedWorldgenGraphEntry {
		graph_name   = graph_name,
		owner_mod    = mod_id,
		json_source  = string(entry.data),
		content_hash = entry.content_hash,
	}
	if existing_index, exists := resolved.worldgen_graph_index[graph_name]; exists {
		resolved.worldgen_graphs[existing_index] = record
	} else {
		new_index := len(resolved.worldgen_graphs)
		append(&resolved.worldgen_graphs, record)
		resolved.worldgen_graph_index[graph_name] = new_index
	}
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
register_structures :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	parsed, parse_error := json.parse(entry.data, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}:{}: JSON inválido", mod_id, entry.path)
	}
	object, is_object := parsed.(json.Object)
	if !is_object {
		fatal("{}:{}: estrutura deve ser objeto JSON", mod_id, entry.path)
	}
	name_value, has_name := object["name"]
	structure_name, is_string := name_value.(string)
	if !has_name || !is_string || structure_name == "" {
		fatal("{}:{}: estrutura sem campo 'name'", mod_id, entry.path)
	}
	if strings.contains_rune(structure_name, ':') {
		fatal(
			"{}:{}: nome de estrutura '{}' não deve conter ':' (use pasta overrides/ para modificar outro mod)",
			mod_id, entry.path, structure_name,
		)
	}
	canonical := vpack.canonicalize_resource_id(mod_id, structure_name, context.temp_allocator)
	if existing_index, exists := resolved.structure_index[canonical]; exists {
		existing := resolved.structures[existing_index]
		fatal(
			"colisão acidental de estrutura '{}': definida por '{}' e novamente por '{}' (use override explícito em overrides/)",
			canonical, existing.owner_mod, mod_id,
		)
	}

	normalized := qualify_structure_object(mod_id, object, nil)
	index := len(resolved.structures)
	append(&resolved.structures, ResolvedStructureEntry {
		canonical_name = canonical,
		owner_mod      = mod_id,
		fields         = normalized,
	})
	resolved.structure_index[canonical] = index
}

@(private="file")
register_particle :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	parsed, parse_error := json.parse(entry.data, allocator = context.temp_allocator)
	if parse_error != .None do fatal("{}:{}: JSON inválido", mod_id, entry.path)
	object, is_object := parsed.(json.Object)
	if !is_object do fatal("{}:{}: partícula deve ser objeto JSON", mod_id, entry.path)
	stem := strings.trim_suffix(strings.trim_prefix(entry.path, "particles/"), ".json")
	canonical := strings.clone(vpack.canonicalize_resource_id(mod_id, stem, context.temp_allocator))
	if existing_index, exists := resolved.particle_index[canonical]; exists {
		fatal("colisão de partícula '{}': definida por '{}' e novamente por '{}'", canonical, resolved.particles[existing_index].owner_mod, mod_id)
	}
	fields := make(json.Object, len(object), context.temp_allocator)
	for key, value in object do fields[key] = value
	if texture_name, is_string := object["texture"].(string); is_string && texture_name != "" {
		fields["texture"] = vpack.canonicalize_resource_id(mod_id, texture_name, context.temp_allocator)
	}
	resolved.particle_index[canonical] = len(resolved.particles)
	append(&resolved.particles, ResolvedParticleEntry{canonical_name = canonical, owner_mod = mod_id, fields = fields})
}

@(private="file")
qualify_particle_emitters :: proc(mod_id: string, value: json.Value) -> json.Value {
	emitters, is_array := value.(json.Array)
	if !is_array do return value
	result := make(json.Array, len(emitters), context.temp_allocator)
	for emitter_value, emitter_index in emitters {
		emitter, is_object := emitter_value.(json.Object)
		if !is_object {
			result[emitter_index] = emitter_value
			continue
		}
		qualified := make(json.Object, len(emitter), context.temp_allocator)
		for key, field in emitter do qualified[key] = field
		if effect_name, is_string := emitter["effect"].(string); is_string && effect_name != "" {
			qualified["effect"] = vpack.canonicalize_resource_id(mod_id, effect_name, context.temp_allocator)
		}
		result[emitter_index] = qualified
	}
	return result
}

@(private="file")
qualify_mob_particles :: proc(mod_id: string, data: []u8) -> []u8 {
	parsed, parse_error := json.parse(data, allocator = context.temp_allocator)
	if parse_error != .None do return data
	object, is_object := parsed.(json.Object)
	if !is_object || !("particles" in object) do return data
	object["particles"] = qualify_particle_emitters(mod_id, object["particles"])
	encoded, marshal_error := json.marshal(object, allocator = context.temp_allocator)
	if marshal_error != nil do return data
	return encoded
}

@(private="file")
register_vegetation :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	parsed, parse_error := json.parse(entry.data, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}:{}: JSON inválido", mod_id, entry.path)
	}
	object, is_object := parsed.(json.Object)
	if !is_object {
		fatal("{}:{}: espécie de vegetação deve ser objeto JSON", mod_id, entry.path)
	}
	species_name, is_string := object["name"].(string)
	if !is_string || species_name == "" {
		fatal("{}:{}: espécie de vegetação sem campo 'name'", mod_id, entry.path)
	}
	if strings.contains_rune(species_name, ':') {
		fatal(
			"{}:{}: nome de espécie '{}' não deve conter ':' (use pasta overrides/ para modificar outro mod)",
			mod_id, entry.path, species_name,
		)
	}
	canonical := vpack.canonicalize_resource_id(mod_id, species_name, context.temp_allocator)
	if existing_index, exists := resolved.vegetation_index[canonical]; exists {
		existing := resolved.vegetation[existing_index]
		fatal(
			"colisão acidental de espécie de vegetação '{}': definida por '{}' e novamente por '{}' (use override explícito em overrides/)",
			canonical, existing.owner_mod, mod_id,
		)
	}

	index := len(resolved.vegetation)
	append(&resolved.vegetation, ResolvedVegetationEntry {
		canonical_name = canonical,
		owner_mod      = mod_id,
		fields         = qualify_vegetation_object(mod_id, object),
	})
	resolved.vegetation_index[canonical] = index
}

@(private="file")
apply_vegetation_override :: proc(
	resolved: ^ResolvedPack,
	mod_id: string,
	vegetation_index: int,
	mode: string,
	object: json.Object,
) {
	qualified_patch := qualify_vegetation_object(mod_id, object)
	delete_key(&qualified_patch, "override")
	delete_key(&qualified_patch, "mode")
	if mode == "replace" {
		resolved.vegetation[vegetation_index].fields = qualified_patch
		return
	}
	merged := merge_json_objects(resolved.vegetation[vegetation_index].fields, qualified_patch)
	if "block" in qualified_patch && !("structure" in qualified_patch) {
		delete_key(&merged, "structure")
	}
	if "structure" in qualified_patch && !("block" in qualified_patch) {
		delete_key(&merged, "block")
	}
	resolved.vegetation[vegetation_index].fields = merged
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

	vegetation_index, is_vegetation := resolved.vegetation_index[target_name]
	if strings.has_prefix(entry.path, "overrides/vegetation/") {
		if !is_vegetation {
			fatal("{}:{}: espécie de vegetação '{}' não encontrada em nenhum mod anterior", mod_id, entry.path, target_name)
		}
		apply_vegetation_override(resolved, mod_id, vegetation_index, mode, object)
		return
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

	if structure_index_found, is_structure := resolved.structure_index[target_name]; is_structure {
		fallback_palette: json.Object = nil
		if mode == "patch" {
			if base_palette_value, has_base_palette := resolved.structures[structure_index_found].fields["palette"]; has_base_palette {
				if base_palette_object, is_palette_object := base_palette_value.(json.Object); is_palette_object {
					fallback_palette = base_palette_object
				}
			}
		}
		qualified_patch := qualify_structure_object(mod_id, object, fallback_palette)
		delete_key(&qualified_patch, "override")
		delete_key(&qualified_patch, "mode")
		if mode == "replace" {
			resolved.structures[structure_index_found].fields = qualified_patch
		} else {
			resolved.structures[structure_index_found].fields = merge_json_objects(
				resolved.structures[structure_index_found].fields,
				qualified_patch,
			)
		}
		return
	}

	if is_vegetation {
		apply_vegetation_override(resolved, mod_id, vegetation_index, mode, object)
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
		case "particles":
			result[key] = qualify_particle_emitters(mod_id, value)
		case "biome_tint":
			if tint_object, is_object := value.(json.Object); is_object {
				qualified_tint := make(json.Object, len(tint_object), context.temp_allocator)
				for tint_key, tint_value in tint_object do qualified_tint[tint_key] = tint_value
				if mask_name, is_string := tint_object["mask"].(string); is_string && mask_name != "" {
					qualified_tint["mask"] = vpack.canonicalize_resource_id(mod_id, mask_name, context.temp_allocator)
				}
				result[key] = qualified_tint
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
		case "particles":
			result[key] = qualify_particle_emitters(mod_id, value)
		case "structures":
			if structures_array, is_array := value.(json.Array); is_array {
				qualified_structures := make(json.Array, len(structures_array), context.temp_allocator)
				for item, item_index in structures_array {
					if item_object, is_item_object := item.(json.Object); is_item_object {
						qualified_item := make(json.Object, len(item_object), context.temp_allocator)
						for item_key, item_value in item_object {
							if item_key == "structure" {
								if structure_string, is_string := item_value.(string); is_string && structure_string != "" {
									qualified_item[item_key] = vpack.canonicalize_resource_id(mod_id, structure_string, context.temp_allocator)
								} else {
									qualified_item[item_key] = item_value
								}
							} else {
								qualified_item[item_key] = item_value
							}
						}
						qualified_structures[item_index] = qualified_item
					} else {
						qualified_structures[item_index] = item
					}
				}
				result[key] = qualified_structures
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
qualify_vegetation_object :: proc(mod_id: string, source: json.Object) -> json.Object {
	result := make(json.Object, len(source), context.temp_allocator)
	for key, value in source {
		switch key {
		case "name", "block", "structure":
			result[key] = qualify_vegetation_reference(mod_id, value)
		case "biomes", "soil":
			if array, is_array := value.(json.Array); is_array {
				qualified_array := make(json.Array, len(array), context.temp_allocator)
				for item, item_index in array {
					qualified_array[item_index] = qualify_vegetation_reference(mod_id, item)
				}
				result[key] = qualified_array
			} else {
				result[key] = value
			}
		case "avoid", "near":
			if array, is_array := value.(json.Array); is_array {
				qualified_array := make(json.Array, len(array), context.temp_allocator)
				for item, item_index in array {
					qualified_array[item_index] = item
					if item_object, is_item_object := item.(json.Object); is_item_object {
						qualified_item := make(json.Object, len(item_object), context.temp_allocator)
						for item_key, item_value in item_object {
							qualified_item[item_key] = qualify_vegetation_reference(mod_id, item_value) if item_key == "species" else item_value
						}
						qualified_array[item_index] = qualified_item
					}
				}
				result[key] = qualified_array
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
qualify_vegetation_reference :: proc(mod_id: string, value: json.Value) -> json.Value {
	reference, is_string := value.(string)
	if !is_string || reference == "" || strings.has_prefix(reference, "#") {
		return value
	}
	return vpack.canonicalize_resource_id(mod_id, reference, context.temp_allocator)
}

@(private="file")
qualify_structure_block_reference :: proc(mod_id: string, raw_name: string) -> string {
	if raw_name == "" || raw_name == "." {
		return raw_name
	}
	if raw_name == "air" || raw_name == "core:air" {
		return "core:air"
	}
	return vpack.canonicalize_resource_id(mod_id, raw_name, context.temp_allocator)
}

@(private="file")
is_structure_palette_key :: proc(token: string, active_palette: json.Object, fallback_palette: json.Object) -> bool {
	if active_palette != nil && (token in active_palette) {
		return true
	}
	if fallback_palette != nil && (token in fallback_palette) {
		return true
	}
	return false
}

@(private="file")
qualify_structure_object :: proc(
	mod_id: string,
	source: json.Object,
	fallback_palette: json.Object,
) -> json.Object {
	active_palette: json.Object = nil
	if palette_value, has_palette := source["palette"]; has_palette {
		if palette_object, is_palette_object := palette_value.(json.Object); is_palette_object {
			active_palette = palette_object
		}
	}

	result := make(json.Object, len(source), context.temp_allocator)
	for key, value in source {
		switch key {
		case "handler":
			if handler_string, is_string := value.(string); is_string && handler_string != "" {
				result[key] = vpack.canonicalize_resource_id(mod_id, handler_string, context.temp_allocator)
			} else {
				result[key] = value
			}
		case "palette":
			if palette_object, is_palette_object := value.(json.Object); is_palette_object {
				qualified_palette := make(json.Object, len(palette_object), context.temp_allocator)
				for palette_key, palette_entry in palette_object {
					if block_string, is_string := palette_entry.(string); is_string {
						qualified_palette[palette_key] = qualify_structure_block_reference(mod_id, block_string)
					} else {
						qualified_palette[palette_key] = palette_entry
					}
				}
				result[key] = qualified_palette
			} else {
				result[key] = value
			}
		case "voxels":
			if voxels_array, is_voxels_array := value.(json.Array); is_voxels_array {
				qualified_voxels := make(json.Array, len(voxels_array), context.temp_allocator)
				for voxel_value, voxel_index in voxels_array {
					if voxel_object, is_voxel_object := voxel_value.(json.Object); is_voxel_object {
						qualified_voxel := make(json.Object, len(voxel_object), context.temp_allocator)
						for voxel_key, voxel_field in voxel_object {
							if voxel_key == "block" {
								if block_string, is_string := voxel_field.(string); is_string {
									if !is_structure_palette_key(block_string, active_palette, fallback_palette) {
										qualified_voxel[voxel_key] = qualify_structure_block_reference(mod_id, block_string)
									} else {
										qualified_voxel[voxel_key] = voxel_field
									}
								} else {
									qualified_voxel[voxel_key] = voxel_field
								}
							} else {
								qualified_voxel[voxel_key] = voxel_field
							}
						}
						qualified_voxels[voxel_index] = qualified_voxel
					} else {
						qualified_voxels[voxel_index] = voxel_value
					}
				}
				result[key] = qualified_voxels
			} else {
				result[key] = value
			}
		case "pieces":
			if pieces_array, is_pieces_array := value.(json.Array); is_pieces_array {
				qualified_pieces := make(json.Array, len(pieces_array), context.temp_allocator)
				for piece_value, piece_index in pieces_array {
					qualified_pieces[piece_index] = piece_value
					if piece_object, is_piece_object := piece_value.(json.Object); is_piece_object {
						qualified_piece := make(json.Object, len(piece_object), context.temp_allocator)
						for piece_key, piece_field in piece_object {
							structure_name, is_string := piece_field.(string)
							if piece_key == "structure" && is_string && structure_name != "" {
								qualified_piece[piece_key] = vpack.canonicalize_resource_id(mod_id, structure_name, context.temp_allocator)
							} else {
								qualified_piece[piece_key] = piece_field
							}
						}
						qualified_pieces[piece_index] = qualified_piece
					}
				}
				result[key] = qualified_pieces
			} else {
				result[key] = value
			}
		case "layers_y":
			if layers_array, is_layers_array := value.(json.Array); is_layers_array {
				qualified_layers := make(json.Array, len(layers_array), context.temp_allocator)
				for layer_value, layer_index in layers_array {
					if rows_array, is_rows_array := layer_value.(json.Array); is_rows_array {
						qualified_rows := make(json.Array, len(rows_array), context.temp_allocator)
						for row_value, row_index in rows_array {
							if cells_array, is_cells_array := row_value.(json.Array); is_cells_array {
								qualified_cells := make(json.Array, len(cells_array), context.temp_allocator)
								for cell_value, cell_index in cells_array {
									if cell_string, is_string := cell_value.(string); is_string {
										if !is_structure_palette_key(cell_string, active_palette, fallback_palette) {
											qualified_cells[cell_index] = qualify_structure_block_reference(mod_id, cell_string)
										} else {
											qualified_cells[cell_index] = cell_value
										}
									} else {
										qualified_cells[cell_index] = cell_value
									}
								}
								qualified_rows[row_index] = qualified_cells
							} else {
								qualified_rows[row_index] = row_value
							}
						}
						qualified_layers[layer_index] = qualified_rows
					} else {
						qualified_layers[layer_index] = layer_value
					}
				}
				result[key] = qualified_layers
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
assign_block_ids :: proc(resolved: ^ResolvedPack, loaded_mods: []LoadedMod, previous_ids: json.Object) {
	used_ids := make(map[u32]string, len(resolved.blocks) + 1, context.temp_allocator)
	used_ids[0] = "core:air"

	reserve_previous_block_ids(resolved, previous_ids, &used_ids)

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

	if len(resolved.blocks) > BLOCK_COUNT_WARNING {
		fmt.eprintfln(
			"vox-pack AVISO: {} blocos carregados; o formato aceita ate {}",
			len(resolved.blocks),
			vpack.MAX_BLOCK_ID,
		)
	}

	resize(&resolved.block_id_order, int(max_assigned_id) + 1)
	for index in 0 ..< len(resolved.block_id_order) {
		resolved.block_id_order[index] = -1
	}
	for block, block_idx in resolved.blocks {
		resolved.block_id_order[block.assigned_id] = block_idx
	}
}

@(private="file")
assign_fluid_ids :: proc(resolved: ^ResolvedPack, previous_ids: json.Object) {
	if len(resolved.fluids) == 0 do return

	used_ids := make(map[u32]string, len(resolved.fluids) + 2, context.temp_allocator)
	used_ids[0] = EMPTY_FLUID_NAME
	used_ids[WATER_FLUID_ID] = WATER_FLUID_NAME

	assigned := make(map[string]bool, len(resolved.fluids) + 1, context.temp_allocator)
	assigned[WATER_FLUID_NAME] = true

	previous_names := sorted_previous_names(previous_ids, is_fluid = true)
	for reserve_present in ([2]bool{true, false}) {
		for key in previous_names {
			canonical_name := key[len(FLUID_IDMAP_PREFIX):]
			if canonical_name == "" || canonical_name in assigned do continue
			if (canonical_name in resolved.fluids) != reserve_present do continue
			fluid_id, is_valid := previous_id(previous_ids, key, vpack.MAX_FLUID_ID)
			if !is_valid || fluid_id in used_ids do continue
			used_ids[fluid_id] = canonical_name
			assigned[canonical_name] = true
			if !reserve_present {
				resolved.absent_fluid_ids[fluid_id] = strings.clone(canonical_name)
			}
		}
	}

	remaining := make([dynamic]string, 0, len(resolved.fluids), context.temp_allocator)
	for canonical_name in resolved.fluids {
		if !(canonical_name in assigned) {
			append(&remaining, canonical_name)
		}
	}
	slice.sort(remaining[:])
	next_free_id: u32 = WATER_FLUID_ID + 1
	for canonical_name in remaining {
		for (next_free_id in used_ids) {
			next_free_id += 1
		}
		if next_free_id > vpack.MAX_FLUID_ID {
			fatal("limite de formato de {} fluidos excedido", vpack.MAX_FLUID_ID)
		}
		used_ids[next_free_id] = canonical_name
	}

	max_assigned_id: u32 = 0
	for fluid_id in used_ids {
		if !(fluid_id in resolved.absent_fluid_ids) {
			max_assigned_id = max(max_assigned_id, fluid_id)
		}
	}
	resize(&resolved.fluid_id_order, int(max_assigned_id) + 1)
	for fluid_id, canonical_name in used_ids {
		if fluid_id <= max_assigned_id && !(fluid_id in resolved.absent_fluid_ids) {
			resolved.fluid_id_order[fluid_id] = canonical_name
		}
	}
}

@(private="file")
read_previous_ids :: proc(previous_idmap_path: string) -> json.Object {
	if previous_idmap_path == "" do return nil
	raw_bytes, read_error := os.read_entire_file_from_path(previous_idmap_path, context.temp_allocator)
	if read_error != nil {
		fatal("não foi possível ler --previous-idmap '{}': {}", previous_idmap_path, read_error)
	}
	parsed, parse_error := json.parse(raw_bytes, parse_integers = true, allocator = context.temp_allocator)
	if parse_error != .None {
		fatal("{}: JSON inválido no previous-idmap", previous_idmap_path)
	}
	previous_ids, is_object := parsed.(json.Object)
	if !is_object {
		fatal("{}: previous-idmap deve ser objeto JSON", previous_idmap_path)
	}
	return previous_ids
}

@(private="file")
sorted_previous_names :: proc(previous_ids: json.Object, is_fluid: bool) -> []string {
	names := make([dynamic]string, 0, len(previous_ids), context.temp_allocator)
	for name in previous_ids {
		if name != "" && strings.has_prefix(name, FLUID_IDMAP_PREFIX) == is_fluid {
			append(&names, name)
		}
	}
	slice.sort(names[:])
	return names[:]
}

@(private="file")
previous_id :: proc(previous_ids: json.Object, name: string, highest_id: u32) -> (u32, bool) {
	id_integer, is_integer := previous_ids[name].(i64)
	if !is_integer || id_integer <= 0 || id_integer > i64(highest_id) do return 0, false
	return u32(id_integer), true
}

@(private="file")
reserve_previous_block_ids :: proc(resolved: ^ResolvedPack, previous_ids: json.Object, used_ids: ^map[u32]string) {
	canonical_names := sorted_previous_names(previous_ids, is_fluid = false)
	for reserve_present in ([2]bool{true, false}) {
		for canonical_name in canonical_names {
			if canonical_name == "core:air" do continue
			block_index, present := resolved.block_index[canonical_name]
			if present != reserve_present do continue
			block_id, is_valid := previous_id(previous_ids, canonical_name, vpack.MAX_BLOCK_ID)
			if !is_valid || block_id in used_ids^ do continue
			used_ids^[block_id] = canonical_name
			if present {
				resolved.blocks[block_index].assigned_id = block_id
			} else {
				resolved.absent_block_ids[block_id] = canonical_name
			}
		}
	}
}

register_fluid :: proc(resolved: ^ResolvedPack, mod_id: string, entry: vpack.VmodLoadedEntry) {
	parsed, err := json.parse(entry.data, allocator = context.allocator)
	if err != nil {
		fatal("fluido '{}': JSON inválido: {}", entry.path, err)
	}
	obj, ok := parsed.(json.Object)
	if !ok {
		fatal("fluido '{}': raiz deve ser um objeto JSON", entry.path)
	}
	name_val, has_name := obj["name"]
	name_str := ""
	if has_name {
		if s, ok_s := name_val.(string); ok_s {
			name_str = s
		}
	}
	if name_str == "" {
		fatal("fluido '{}': campo 'name' obrigatório", entry.path)
	}
	canonical := strings.concatenate({mod_id, ":", name_str})
	resolved.fluids[canonical] = ResolvedEmitterEntry{
		canonical_name = canonical,
		owner_mod      = strings.clone(mod_id),
		fields         = obj,
	}
}
