package main

import "core:c"
import "core:encoding/json"
import "core:fmt"
import "core:math"
import "core:mem"
import "core:slice"
import "core:strings"
import stbi "vendor:stb/image"
import vpack "../vpack"

TEXTURE_FACE_TO_SLOT :: [6]int{2, 3, 4, 5, 1, 0}
DEFAULT_CAVE_BIOME_MINIMUM_DEPTH :: 0
DEFAULT_CAVE_BIOME_MAXIMUM_DEPTH :: 160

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

JsonCustomMesh :: struct {
	name:      string   `json:"name"`,
	vertices:  [][3]f64 `json:"vertices"`,
	triangles: [][3]i64 `json:"triangles"`,
	cull_tags: []i64    `json:"cull_tags"`,
	uvs:       [][2]f64 `json:"uvs"`,
}

BuiltStructures :: struct {
	definitions:     []vpack.StructureDefinition,
	names:           []string,
	handlers:        []string,
	voxels:          []u32,
	palette_entries: []vpack.StructurePaletteEntry,
	params:          []vpack.StructureParam,
	index_by_name:   map[string]u32,
	wfc_rules:       []vpack.VpackStringPair,
	properties:      []vpack.VpackStringPair,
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

	fluid_names_dyn := make([dynamic]string, 0, len(resolved.fluids) + 1)
	fluid_defs_dyn := make([dynamic]vpack.FluidDefinition, 0, len(resolved.fluids) + 1)
	append(&fluid_names_dyn, strings.clone(EMPTY_FLUID_NAME))
	append(&fluid_defs_dyn, vpack.FluidDefinition{})
	for fluid_id in 1 ..< len(resolved.fluid_id_order) {
		canonical_name := resolved.fluid_id_order[fluid_id]
		append(&fluid_names_dyn, strings.clone(canonical_name))
		if canonical_name == "" {
			append(&fluid_defs_dyn, vpack.FluidDefinition{})
		} else {
			append(&fluid_defs_dyn, parse_fluid_definition(resolved.fluids[canonical_name].fields))
		}
	}
	fluid_names := fluid_names_dyn[:]
	fluid_definitions := fluid_defs_dyn[:]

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
	block_behaviors := make([]vpack.BlockBehaviorDefinition, block_count)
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

		is_subvoxel := false
		if subvoxel_val, has_subvoxel := fields["subvoxel"]; has_subvoxel {
			bool_val, ok := subvoxel_val.(bool)
			if !ok do fatal("{}: 'subvoxel' deve ser booleano", context_label)
			is_subvoxel = bool_val
		}

		mesh_value, has_mesh := fields["mesh"]
		template_index: u32 = 0
		if is_subvoxel {
			if has_mesh do fatal("{}: bloco subvoxel não usa 'mesh' estático", context_label)
		} else {
			if !has_mesh {
				fatal("{}: campo 'mesh' obrigatório", context_label)
			}
			template_index = resolve_and_append_mesh(&state, resolved, context_label, mesh_value)
		}

		texture_value, has_texture := fields["texture"]
		albedo_faces: [6]u32
		if is_subvoxel && !has_texture {
			albedo_faces = {0, 0, 0, 0, 0, 0}
		} else {
			if !has_texture {
				fatal("{}: campo 'texture' obrigatório", context_label)
			}
			albedo_faces = resolve_texture_faces(&state, resolved, context_label, texture_value)
		}

		transparent := false
		if transparent_val, has_transparent := fields["transparent"]; has_transparent {
			bool_val, ok := transparent_val.(bool)
			if !ok do fatal("{}: 'transparent' deve ser booleano", context_label)
			transparent = bool_val
		}

		translucent := false
		if translucent_val, has_translucent := fields["translucent"]; has_translucent {
			bool_val, ok := translucent_val.(bool)
			if !ok do fatal("{}: 'translucent' deve ser booleano", context_label)
			translucent = bool_val
			if translucent {
				transparent = true
			}
		}

		flags: u32 = vpack.BLOCK_DEFINITION_FLAG_TRANSPARENT if transparent else 0
		if translucent {
			flags |= vpack.BLOCK_DEFINITION_FLAG_TRANSLUCENT
		}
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

		cull_neighbors := !transparent && solid_value
		if cull_val, has_cull := fields["cull_neighbors"]; has_cull {
			bool_val, ok := cull_val.(bool)
			if !ok do fatal("{}: 'cull_neighbors' deve ser booleano", context_label)
			cull_neighbors = bool_val
		}
		if transparent && !solid_value {
			cull_neighbors = false
		}
		if !cull_neighbors && solid_value do flags |= vpack.BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL
		if inner_val, has_inner := fields["render_inner_faces"]; has_inner {
			bool_val, ok := inner_val.(bool)
			if !ok do fatal("{}: 'render_inner_faces' deve ser booleano", context_label)
			if bool_val do flags |= vpack.BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES
		}
		if same_val, has_same := fields["cull_same_block"]; has_same {
			bool_val, ok := same_val.(bool)
			if !ok do fatal("{}: 'cull_same_block' deve ser booleano", context_label)
			if bool_val do flags |= vpack.BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK
		}

		template_info := state.templates[template_index]
		is_vmesh := (template_info.flags & vpack.TEMPLATE_FLAG_VMESH) != 0
		is_full_cube := (template_info.flags & vpack.TEMPLATE_FLAG_FULL_CUBE) != 0
		if is_subvoxel {
			flags |= vpack.BLOCK_DEFINITION_FLAG_SUBVOXEL | vpack.BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL
			if !solid_explicit {
				flags |= vpack.BLOCK_DEFINITION_FLAG_NON_SOLID
				solid_value = false
			}
		} else if is_vmesh && !is_full_cube && !solid_explicit {
			flags |= vpack.BLOCK_DEFINITION_FLAG_NON_SOLID
			solid_value = false
		}

		emission_color: [3]f32
		if emission_val, has_emission := fields["emission"]; has_emission {
			emission_color = parse_emission_color(context_label, emission_val)
		}

		emitter_def_index: u32 = 0
		dynamic_light_requested := false
		if dyn_val, has_dyn := fields["dynamic_light"]; has_dyn && dyn_val != nil {
			bool_val, ok := dyn_val.(bool)
			if !ok do fatal("{}: 'dynamic_light' deve ser booleano", context_label)
			dynamic_light_requested = bool_val
		}
		if light_val, has_light := fields["light"]; has_light && light_val != nil {
			if light_name, is_string := light_val.(string); is_string {
				resolved_idx, found := state.emitter_cache[light_name]
				if !found do fatal("{}: emissor '{}' não encontrado", context_label, light_name)
				emitter_def_index = resolved_idx
			} else if light_object, is_object := light_val.(json.Object); is_object {
				if dyn_val, has_dyn := light_object["dynamic"]; has_dyn && dyn_val != nil {
					bool_val, ok := dyn_val.(bool)
					if !ok do fatal("{}: 'light.dynamic' deve ser booleano", context_label)
					if bool_val do dynamic_light_requested = true
				}
				definition := parse_light_object(fmt.tprintf("{}.light", context_label), light_object)
				emitter_def_index = u32(len(state.emitters))
				append(&state.emitters, definition)
			} else {
				fatal("{}: campo 'light' deve ser string ou objeto", context_label)
			}
		}
		if dynamic_light_requested && emitter_def_index != 0 {
			flags |= vpack.BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER
		}

		behavior_def := vpack.BlockBehaviorDefinition {
			depleted_block_id = vpack.BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME,
		}
		if fuel_val, has_fuel := fields["fuel"]; has_fuel && fuel_val != nil {
			fuel_object, is_obj := fuel_val.(json.Object)
			if !is_obj do fatal("{}: campo 'fuel' deve ser objeto", context_label)
			cap_num, ok_cap := json_number(fuel_object["capacity"])
			if !ok_cap || cap_num <= 0.0 do fatal("{}: 'fuel.capacity' deve ser numero positivo", context_label)
			capacity := f32(cap_num)
			burn_num, ok_burn := json_number(fuel_object["burn_rate_per_tick"])
			if !ok_burn || burn_num <= 0.0 do fatal("{}: 'fuel.burn_rate_per_tick' deve ser numero positivo", context_label)
			burn_rate := f32(burn_num)
			modulate_light := true
			if mod_val, has_mod := fuel_object["modulate_light"]; has_mod {
				bool_val, ok := mod_val.(bool)
				if !ok do fatal("{}: 'fuel.modulate_light' deve ser booleano", context_label)
				modulate_light = bool_val
			}
			low_fuel_threshold: f32 = 0.25
			if thr_val, has_thr := fuel_object["low_fuel_threshold"]; has_thr {
				thr_num, ok_thr := json_number(thr_val)
				if !ok_thr do fatal("{}: 'fuel.low_fuel_threshold' deve ser numero", context_label)
				low_fuel_threshold = clamp(f32(thr_num), 0.0, 1.0)
			}
			min_light_scale: f32 = 0.2
			if min_val, has_min := fuel_object["min_light_scale"]; has_min {
				min_num, ok_min := json_number(min_val)
				if !ok_min do fatal("{}: 'fuel.min_light_scale' deve ser numero", context_label)
				min_light_scale = clamp(f32(min_num), 0.0, 1.0)
			}
			tick_period: u32 = 30
			if tp_val, has_tp := fuel_object["tick_period"]; has_tp {
				tp_num, ok_tp := json_number(tp_val)
				if !ok_tp do fatal("{}: 'fuel.tick_period' deve ser numero", context_label)
				if tp_num >= 1.0 {
					tick_period = u32(tp_num)
				}
			}
			depleted_block_id: u32 = vpack.BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME
			if dep_val, has_dep := fuel_object["depleted_block"]; has_dep && dep_val != nil {
				dep_str, ok := dep_val.(string)
				if !ok do fatal("{}: 'fuel.depleted_block' deve ser string", context_label)
				if dep_str == "air" || dep_str == "core:air" {
					depleted_block_id = 0
				} else if dep_str != "" {
					target_name := dep_str
					if !strings.contains_rune(target_name, ':') {
						colon_idx := strings.index_byte(block_entry.canonical_name, ':')
						if colon_idx > 0 {
							target_name = fmt.tprintf("{}:{}", block_entry.canonical_name[:colon_idx], dep_str)
						}
					}
					dep_idx, found := resolved.block_index[target_name]
					if !found do fatal("{}: fuel.depleted_block '{}' não encontrado", context_label, target_name)
					depleted_block_id = resolved.blocks[dep_idx].assigned_id
				}
			}
			behavior_flags: u32 = vpack.BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER
			if modulate_light && emitter_def_index != 0 {
				behavior_flags |= vpack.BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT
				flags |= vpack.BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER
			}
			behavior_def = vpack.BlockBehaviorDefinition {
				flags                   = behavior_flags,
				fuel_capacity           = capacity,
				fuel_burn_rate_per_tick = burn_rate,
				depleted_block_id       = depleted_block_id,
				tick_period             = tick_period,
				min_light_scale         = min_light_scale,
				low_fuel_threshold      = low_fuel_threshold,
				reserved                = 0,
			}
		}
		block_behaviors[block_id] = behavior_def

		base_roughness: f32 = 0.85
		if rough_val, has_rough := fields["roughness"]; has_rough {
			rough_num, ok_rough := json_number(rough_val)
			if !ok_rough do fatal("{}: 'roughness' deve ser numero", context_label)
			base_roughness = clamp(f32(rough_num), 0.04, 1.0)
		}

		base_metallic: f32 = 0.0
		if metal_val, has_metal := fields["metallic"]; has_metal {
			metal_num, ok_metal := json_number(metal_val)
			if !ok_metal do fatal("{}: 'metallic' deve ser numero", context_label)
			base_metallic = clamp(f32(metal_num), 0.0, 1.0)
		}

		base_opacity: f32 = 1.0
		if opacity_val, has_opacity := fields["opacity"]; has_opacity {
			opacity_num, ok_opacity := json_number(opacity_val)
			if !ok_opacity do fatal("{}: 'opacity' deve ser numero", context_label)
			base_opacity = clamp(f32(opacity_num), 0.0, 1.0)
		}

		volume_absorption: f32 = 0.0
		if absorption_val, has_absorption := fields["absorption"]; has_absorption {
			absorption_num, ok_absorption := json_number(absorption_val)
			if !ok_absorption do fatal("{}: 'absorption' deve ser numero", context_label)
			volume_absorption = clamp(f32(absorption_num), 0.0, 16.0)
		}

		biome_tint, biome_tint_mask := parse_block_biome_tint(&state, resolved, context_label, fields)

		block_registry[block_id] = vpack.BlockDefinition {
			mesh_template_index = template_index,
			pbr_texture_index   = 0,
			flags               = flags,
			albedo_faces        = albedo_faces,
			emitter_def_index   = emitter_def_index,
			base_opacity        = base_opacity,
			emission_color      = emission_color,
			base_roughness      = base_roughness,
			base_metallic       = base_metallic,
			volume_absorption   = volume_absorption,
			biome_tint          = biome_tint | parse_block_wind(context_label, fields),
			biome_tint_mask     = biome_tint_mask,
		}
		block_names[block_id] = strings.clone(block_entry.canonical_name)

		if tags_val, has_tags := fields["tags"]; has_tags && tags_val != nil {
			if tags_arr, ok := tags_val.(json.Array); ok {
				for tag_item in tags_arr {
					if tag_str, is_str := tag_item.(string); is_str && tag_str != "" {
						append(&resolved.block_tags, vpack.VpackStringPair {
							key   = strings.clone(tag_str),
							value = strings.clone(block_entry.canonical_name),
						})
					}
				}
			}
		}

		extract_block_rule_json(resolved, block_entry.canonical_name, fields)

		default_physics_flags: u32 = vpack.PHYSICS_FLAG_HITTABLE
		if solid_value {
			default_physics_flags |= vpack.PHYSICS_FLAG_BLOCKING
		}
		physics_val, _ := fields["physics"]
		block_physics[block_id] = parse_physics_object(context_label, physics_val, default_physics_flags)
	}

	built_structures := build_structures(resolved)

	biomes, biome_layers, biome_structures, biome_generators, biome_custom_params, biome_names := build_biomes(resolved, built_structures.index_by_name)
	biome_globals := resolved.worldgen
	biome_globals.num_biomas = count_surface_biomes(biomes)
	biome_globals.num_camadas_total = u32(len(biome_layers))

	validate_built_structures_and_biomes(
		built_structures.definitions,
		built_structures.voxels,
		built_structures.palette_entries,
		built_structures.params,
		biomes,
		biome_structures,
	)

	vegetation_rules := build_vegetation_rules(resolved, built_structures)

	biome_properties := build_biome_properties(resolved)
	particle_effects := build_particle_effects(&state, resolved)

	texture_mip_chain := build_texture_mip_chain(&state, max_mip_levels)

	mods_copy := make([]vpack.VpackModInfo, len(resolved.mods))
	for mod_info, index in resolved.mods {
		mods_copy[index] = vpack.VpackModInfo {
			mod_id      = strings.clone(mod_info.mod_id),
			mod_version = strings.clone(mod_info.mod_version),
		}
	}

	wasm_modules_slice: []vpack.VpackWasmModule = nil
	if len(resolved.wasm_modules) > 0 {
		sorted_wasm_names := make([]string, len(resolved.wasm_modules), context.temp_allocator)
		for module_entry, index in resolved.wasm_modules {
			sorted_wasm_names[index] = module_entry.canonical_name
		}
		slice.sort(sorted_wasm_names)
		wasm_modules_slice = make([]vpack.VpackWasmModule, len(sorted_wasm_names))
		for canonical_name, index in sorted_wasm_names {
			module_index := resolved.wasm_index[canonical_name]
			module_entry := resolved.wasm_modules[module_index]
			wasm_modules_slice[index] = vpack.VpackWasmModule {
				handler_name = strings.clone(module_entry.canonical_name),
				wasm_bytes   = slice.clone(module_entry.wasm_bytes),
			}
		}
	}

	worldgen_modules_slice: []vpack.VpackWorldgenModule = nil
	if len(resolved.worldgen_modules) > 0 {
		sorted_wg_names := make([]string, len(resolved.worldgen_modules), context.temp_allocator)
		for module_entry, index in resolved.worldgen_modules {
			sorted_wg_names[index] = module_entry.module_name
		}
		slice.sort(sorted_wg_names)
		worldgen_modules_slice = make([]vpack.VpackWorldgenModule, len(sorted_wg_names))
		for module_name, index in sorted_wg_names {
			module_index := resolved.worldgen_module_index[module_name]
			module_entry := resolved.worldgen_modules[module_index]
			worldgen_modules_slice[index] = vpack.VpackWorldgenModule {
				module_name  = strings.clone(module_entry.module_name),
				slang_source = strings.clone(module_entry.slang_source),
			}
		}
	}

	worldgen_graphs_slice: []vpack.VpackWorldgenGraph = nil
	graph_id_by_name := make(map[string]u32, len(resolved.worldgen_graphs), context.temp_allocator)
	if len(resolved.worldgen_graphs) > 0 {
		sorted_graph_names := make([]string, len(resolved.worldgen_graphs), context.temp_allocator)
		for graph_entry, index in resolved.worldgen_graphs {
			sorted_graph_names[index] = graph_entry.graph_name
		}
		slice.sort(sorted_graph_names)
		worldgen_graphs_slice = make([]vpack.VpackWorldgenGraph, len(sorted_graph_names))
		for graph_name, index in sorted_graph_names {
			graph_index := resolved.worldgen_graph_index[graph_name]
			graph_entry := resolved.worldgen_graphs[graph_index]
			worldgen_graphs_slice[index] = vpack.VpackWorldgenGraph {
				graph_name  = strings.clone(graph_entry.graph_name),
				json_source = strings.clone(graph_entry.json_source),
			}
			graph_id_by_name[graph_name] = u32(index)
		}
	}

	resolve_graph_id :: proc(graph_id_by_name: map[string]u32, label: string, graph_name: string) -> u32 {
		if graph_name == "" {
			return vpack.NOISE_GRAPH_INVALID_ID
		}
		resolved_id, found := graph_id_by_name[graph_name]
		if !found {
			fatal("worldgen.{}: grafo '{}' não encontrado nos mods carregados", label, graph_name)
		}
		return resolved_id
	}

	biome_globals.num_graphs = u32(len(worldgen_graphs_slice))
	biome_globals.terrain_graph_id = resolve_graph_id(graph_id_by_name, "terrain_graph", resolved.worldgen_terrain_graph)
	biome_globals.erosion_graph_id = resolve_graph_id(graph_id_by_name, "erosion_graph", resolved.worldgen_erosion_graph)
	biome_globals.temperature_graph_id = resolve_graph_id(graph_id_by_name, "temperature_graph", resolved.worldgen_temperature_graph)
	biome_globals.humidity_graph_id = resolve_graph_id(graph_id_by_name, "humidity_graph", resolved.worldgen_humidity_graph)

	ecs_wasm_modules_slice: []vpack.VpackEcsWasmModule = nil
	if len(resolved.ecs_wasm_modules) > 0 {
		ecs_wasm_modules_slice = make([]vpack.VpackEcsWasmModule, len(resolved.ecs_wasm_modules))
		for module_entry, index in resolved.ecs_wasm_modules {
			ecs_wasm_modules_slice[index] = vpack.VpackEcsWasmModule {
				mod_id      = strings.clone(module_entry.mod_id),
				module_name = strings.clone(module_entry.module_name),
				wasm_bytes  = slice.clone(module_entry.wasm_bytes),
			}
		}
	}

	entity_prefabs := build_entity_prefabs(resolved, block_registry, &built_structures)
	validate_and_normalize_mob_spawns(resolved)
	collect_mob_and_structure_tags_and_tickers(resolved)

	return vpack.VpackData {
		mods                      = mods_copy,
		block_names               = block_names,
		block_registry            = block_registry,
		block_physics             = block_physics,
		block_behaviors           = block_behaviors,
		mesh_templates            = state.templates[:],
		heavy_templates           = state.heavy_templates[:],
		template_meshlets         = state.meshlets[:],
		template_vertices         = state.vertices[:],
		template_colors           = state.colors[:],
		template_triangles        = state.triangles[:],
		template_uvs              = state.uvs[:],
		sparse_descriptors        = state.sparse_descriptors[:],
		sparse_bitmasks           = state.sparse_bitmasks[:],
		sparse_palettes           = state.sparse_palettes[:],
		sparse_colors             = state.sparse_colors[:],
		emitter_definitions       = state.emitters[:],
		biome_globals             = biome_globals,
		biome_definitions         = biomes,
		biome_noise_layers        = biome_layers,
		texture_mip_chain         = texture_mip_chain,
		structure_definitions     = built_structures.definitions,
		structure_names           = built_structures.names,
		structure_handlers        = built_structures.handlers,
		structure_voxels          = built_structures.voxels,
		structure_palette_entries = built_structures.palette_entries,
		structure_params          = built_structures.params,
		biome_structures          = biome_structures,
		wfc_rules                 = built_structures.wfc_rules,
		vegetation_rules          = vegetation_rules,
		biome_properties          = biome_properties,
		particle_effects          = particle_effects,
		structure_properties      = built_structures.properties,
		ui_screens                = clone_string_pairs(resolved.ui_screens[:]),
		ui_styles                 = clone_string_pairs(resolved.ui_styles[:]),
		ui_patches                = clone_string_pairs(resolved.ui_patches[:]),
		ui_textures               = resolved.ui_textures[:],
		ui_fonts                  = resolved.ui_fonts[:],
		wasm_modules              = wasm_modules_slice,
		ecs_wasm_modules          = ecs_wasm_modules_slice,
		worldgen_modules          = worldgen_modules_slice,
		worldgen_config           = vpack.VpackWorldgenConfig {
			pipeline_name           = strings.clone(resolved.worldgen_pipeline),
			default_biome_generator = strings.clone(resolved.worldgen_default_biome_generator),
		},
		biome_generators          = biome_generators,
		biome_names               = biome_names,
		biome_custom_params       = biome_custom_params,
		worldgen_graphs           = worldgen_graphs_slice,
		block_tags                = clone_string_pairs(resolved.block_tags[:]),
		mob_species               = clone_string_pairs(resolved.mob_species[:]),
		mob_rigs                  = clone_string_pairs(resolved.mob_rigs[:]),
		blockbench_models         = clone_string_pairs(resolved.blockbench_models[:]),
		entity_prefabs            = entity_prefabs,
		mob_tags                  = clone_string_pairs(resolved.mob_tags[:]),
		structure_tags            = clone_string_pairs(resolved.structure_tags[:]),
		block_rules               = clone_string_pairs(resolved.block_rules[:]),
		world_tickers             = clone_string_pairs(resolved.world_tickers[:]),
		fluid_names               = fluid_names,
		fluid_definitions         = fluid_definitions,
	}
}

@(private="file")
build_vegetation_rules :: proc(resolved: ^ResolvedPack, built_structures: BuiltStructures) -> []vpack.VpackStringPair {
	if len(resolved.vegetation) == 0 {
		return nil
	}

	sorted_names := make([]string, len(resolved.vegetation), context.temp_allocator)
	for entry, index in resolved.vegetation {
		sorted_names[index] = entry.canonical_name
	}
	slice.sort(sorted_names)

	rules := make([]vpack.VpackStringPair, len(sorted_names))
	for canonical_name, index in sorted_names {
		entry := resolved.vegetation[resolved.vegetation_index[canonical_name]]
		context_label := fmt.tprintf("espécie de vegetação '{}'", canonical_name)

		fields := make(json.Object, len(entry.fields) + 1, context.temp_allocator)
		for key, value in entry.fields {
			if _, is_null := value.(json.Null); is_null || value == nil {
				continue
			}
			fields[key] = value
		}
		fields["name"] = canonical_name

		validate_vegetation_target(resolved, built_structures, context_label, fields)
		validate_vegetation_layer(resolved, context_label, fields)
		if biomes_value, has_biomes := fields["biomes"]; has_biomes {
			fields["biomes"] = resolve_vegetation_biomes(resolved, context_label, biomes_value)
		}
		if soil_value, has_soil := fields["soil"]; has_soil {
			validate_vegetation_soil(resolved, context_label, soil_value)
		}
		for relation_field in ([2]string{"avoid", "near"}) {
			if relation_value, has_relation := fields[relation_field]; has_relation {
				validate_vegetation_relations(resolved, context_label, relation_field, relation_value)
			}
		}

		encoded, marshal_error := json.marshal(
			vpack.json_integral_numbers(fields),
			{sort_maps_by_key = true},
			context.temp_allocator,
		)
		if marshal_error != nil {
			fatal("{}: falha ao gravar as regras ({})", context_label, marshal_error)
		}
		rules[index] = vpack.VpackStringPair {
			key   = strings.clone(canonical_name),
			value = strings.clone(string(encoded)),
		}
	}
	return rules
}

@(private="file")
validate_vegetation_target :: proc(
	resolved: ^ResolvedPack,
	built_structures: BuiltStructures,
	context_label: string,
	fields: json.Object,
) {
	block_value, has_block := fields["block"]
	structure_value, has_structure := fields["structure"]
	if has_block == has_structure {
		fatal("{}: deve declarar exatamente um entre 'block' ou 'structure'", context_label)
	}

	if has_block {
		block_name, is_string := block_value.(string)
		if !is_string || block_name == "" {
			fatal("{}: campo 'block' deve ser string não vazia", context_label)
		}
		if !(block_name in resolved.block_index) {
			fatal("{}: bloco '{}' não encontrado", context_label, block_name)
		}
		return
	}

	structure_name, is_string := structure_value.(string)
	if !is_string || structure_name == "" {
		fatal("{}: campo 'structure' deve ser string não vazia", context_label)
	}
	structure_index, found := built_structures.index_by_name[structure_name]
	if !found {
		fatal("{}: estrutura '{}' não encontrada", context_label, structure_name)
	}
	definition := built_structures.definitions[structure_index]
	if definition.kind == vpack.STRUCTURE_KIND_WFC {
		fatal("{}: estrutura '{}' do tipo 'wfc' não pode ser usada como vegetação", context_label, structure_name)
	}
	if definition.size[0] > vpack.MAX_STRUCTURE_EXTENT_XZ || definition.size[2] > vpack.MAX_STRUCTURE_EXTENT_XZ {
		fatal(
			"{}: estrutura '{}' tem dimensões {} acima do limite horizontal de {}",
			context_label, structure_name, definition.size, vpack.MAX_STRUCTURE_EXTENT_XZ,
		)
	}
}

@(private="file")
validate_vegetation_layer :: proc(resolved: ^ResolvedPack, context_label: string, fields: json.Object) {
	layer_value, has_layer := fields["layer"]
	if !has_layer do return
	layer, is_string := layer_value.(string)
	switch layer {
	case "surface":
	case "cave_floor", "cave_ceiling", "cave_wall":
		if layer != "cave_floor" && "soil" in fields do fatal("{}: 'soil' não vale para a camada '{}'", context_label, layer)
		if "structure" in fields do fatal("{}: camada '{}' aceita apenas 'block'", context_label, layer)
		block_name, _ := fields["block"].(string)
		is_solid, has_solid := resolved.blocks[resolved.block_index[block_name]].fields["solid"].(json.Boolean)
		if !has_solid || bool(is_solid) {
			fatal("{}: a camada '{}' exige um bloco com '\"solid\": false'", context_label, layer)
		}
		for unsupported_field in ([8]string{
			"spacing", "avoid", "near", "slope", "temperature", "humidity", "water_distance", "water_depth",
		}) {
			if unsupported_field in fields {
				fatal("{}: '{}' não vale para a camada '{}'", context_label, unsupported_field, layer)
			}
		}
	case:
		fatal("{}: 'layer' deve ser 'surface', 'cave_floor', 'cave_ceiling' ou 'cave_wall'", context_label)
	}
}

@(private="file")
resolve_vegetation_biomes :: proc(resolved: ^ResolvedPack, context_label: string, value: json.Value) -> json.Array {
	biomes_array, is_array := value.(json.Array)
	if !is_array {
		fatal("{}: 'biomes' deve ser array", context_label)
	}
	biome_indices := make(json.Array, len(biomes_array), context.temp_allocator)
	for item, item_index in biomes_array {
		biome_name, is_string := item.(string)
		if !is_string || biome_name == "" {
			fatal("{}: 'biomes[{}]' deve ser string não vazia", context_label, item_index)
		}
		biome_index, found := resolved.biome_index[biome_name]
		if !found {
			fatal("{}: bioma '{}' não encontrado", context_label, biome_name)
		}
		biome_indices[item_index] = i64(biome_index)
	}
	return biome_indices
}

@(private="file")
validate_vegetation_soil :: proc(resolved: ^ResolvedPack, context_label: string, value: json.Value) {
	soil_array, is_array := value.(json.Array)
	if !is_array {
		fatal("{}: 'soil' deve ser array", context_label)
	}
	for item, item_index in soil_array {
		soil_name, is_string := item.(string)
		if !is_string || soil_name == "" {
			fatal("{}: 'soil[{}]' deve ser string não vazia", context_label, item_index)
		}
		if !strings.has_prefix(soil_name, "#") && !(soil_name in resolved.block_index) {
			fatal("{}: bloco de solo '{}' não encontrado", context_label, soil_name)
		}
	}
}

@(private="file")
validate_vegetation_relations :: proc(
	resolved: ^ResolvedPack,
	context_label: string,
	field_name: string,
	value: json.Value,
) {
	relations, is_array := value.(json.Array)
	if !is_array {
		fatal("{}: '{}' deve ser array", context_label, field_name)
	}
	for item, item_index in relations {
		relation, is_object := item.(json.Object)
		if !is_object {
			fatal("{}: '{}[{}]' deve ser objeto", context_label, field_name, item_index)
		}
		species_value, has_species := relation["species"]
		_, has_tag := relation["tag"]
		if has_species == has_tag {
			fatal("{}: '{}[{}]' deve declarar exatamente um entre 'species' ou 'tag'", context_label, field_name, item_index)
		}
		if !has_species {
			continue
		}
		species_name, is_string := species_value.(string)
		if !is_string || species_name == "" {
			fatal("{}: '{}[{}].species' deve ser string não vazia", context_label, field_name, item_index)
		}
		if !(species_name in resolved.vegetation_index) {
			fatal("{}: espécie '{}' citada em '{}' não encontrada", context_label, species_name, field_name)
		}
	}
}

@(private="file")
parse_block_biome_tint :: proc(
	state: ^BuilderState,
	resolved: ^ResolvedPack,
	context_label: string,
	fields: json.Object,
) -> (tint: u32, mask: u32) {
	value, exists := fields["biome_tint"]
	if !exists || value == nil do return 0, 0
	object, is_object := value.(json.Object)
	if !is_object do fatal("{}: 'biome_tint' deve ser objeto", context_label)

	kind_name, _ := object["kind"].(string)
	kind: u32
	switch kind_name {
	case "grass":
		kind = vpack.BIOME_TINT_KIND_GRASS
	case "foliage":
		kind = vpack.BIOME_TINT_KIND_FOLIAGE
	case:
		fatal("{}: 'biome_tint.kind' deve ser 'grass' ou 'foliage'", context_label)
	}

	face_mask := u32(0x3F)
	if faces_value, has_faces := object["faces"]; has_faces && faces_value != nil {
		faces, is_array := faces_value.(json.Array)
		if !is_array || len(faces) == 0 do fatal("{}: 'biome_tint.faces' deve ser array não vazio", context_label)
		face_mask = 0
		face_keys := [6]string{"top", "bottom", "front", "back", "left", "right"}
		face_to_slot := TEXTURE_FACE_TO_SLOT
		for face_value in faces {
			face_name, is_string := face_value.(string)
			if !is_string do fatal("{}: 'biome_tint.faces' aceita apenas nomes de face", context_label)
			switch face_name {
			case "all":
				face_mask = 0x3F
				continue
			case "sides":
				face_mask |= 0x33
				continue
			}
			found := false
			for key, key_index in face_keys {
				if key == face_name {
					face_mask |= u32(1) << u32(face_to_slot[key_index])
					found = true
				}
			}
			if !found do fatal("{}: face '{}' desconhecida em 'biome_tint.faces'", context_label, face_name)
		}
	}

	if mask_value, has_mask := object["mask"]; has_mask && mask_value != nil {
		mask_name, is_string := mask_value.(string)
		if !is_string || mask_name == "" do fatal("{}: 'biome_tint.mask' deve ser o nome de uma textura", context_label)
		mask = resolve_and_decode_texture_layer(state, resolved, context_label, mask_name) + 1
	}
	return kind | (face_mask << vpack.BIOME_TINT_FACE_SHIFT), mask
}

@(private="file")
parse_block_wind :: proc(context_label: string, fields: json.Object) -> u32 {
	value, exists := fields["wind"]
	if !exists || value == nil do return pack_block_wind(inferred_wind_style(fields), 1.0)
	object, is_object := value.(json.Object)
	if !is_object do fatal("{}: 'wind' deve ser objeto", context_label)

	style_name, _ := object["style"].(string)
	style: u32
	switch style_name {
	case "none":
		return 0
	case "blade":
		style = vpack.BLOCK_WIND_STYLE_BLADE
	case "leaves":
		style = vpack.BLOCK_WIND_STYLE_LEAVES
	case "hanging":
		style = vpack.BLOCK_WIND_STYLE_HANGING
	case:
		fatal("{}: 'wind.style' deve ser 'none', 'blade', 'leaves' ou 'hanging'", context_label)
	}

	strength := 1.0
	if strength_value, has_strength := object["strength"]; has_strength && strength_value != nil {
		number, is_number := json_number(strength_value)
		if !is_number || number < 0.0 || number > 1.0 {
			fatal("{}: 'wind.strength' deve ser número entre 0 e 1", context_label)
		}
		strength = f64(number)
	}
	return pack_block_wind(style, strength)
}

@(private="file")
inferred_wind_style :: proc(fields: json.Object) -> u32 {
	tags, has_tags := fields["tags"].(json.Array)
	if !has_tags do return 0
	mesh_name, _ := fields["mesh"].(string)
	is_cube := mesh_name == "builtin:cube"
	for tag_value in tags {
		tag, _ := tag_value.(string)
		switch tag {
		case "leaves":
			return vpack.BLOCK_WIND_STYLE_LEAVES
		case "vine":
			if !is_cube do return vpack.BLOCK_WIND_STYLE_HANGING
		case "crop", "edible_grass", "flower", "sapling", "shrub", "sprout":
			if !is_cube do return vpack.BLOCK_WIND_STYLE_BLADE
		}
	}
	return 0
}

@(private="file")
pack_block_wind :: proc(style: u32, strength: f64) -> u32 {
	level := u32(strength * f64(vpack.BLOCK_WIND_STRENGTH_MAXIMUM) + 0.5)
	if style == 0 || level == 0 do return 0
	return (style << vpack.BLOCK_WIND_STYLE_SHIFT) | (level << vpack.BLOCK_WIND_STRENGTH_SHIFT)
}

@(private="file")
build_biome_properties :: proc(resolved: ^ResolvedPack) -> []vpack.VpackStringPair {
	property_keys := [3]string{"atmosphere", "particles", "underground"}
	pairs := make([]vpack.VpackStringPair, len(resolved.biomes))
	for biome_entry, biome_index in resolved.biomes {
		context_label := fmt.tprintf("bioma '{}'", biome_entry.canonical_name)
		validate_particle_emitters(resolved, context_label, biome_entry.fields["particles"])
		properties := make(json.Object, len(property_keys), context.temp_allocator)
		for key in property_keys {
			if value, exists := biome_entry.fields[key]; exists && value != nil {
				properties[key] = value
			}
		}
		encoded, marshal_error := json.marshal(properties, allocator = context.temp_allocator)
		if marshal_error != nil do fatal("{}: falha ao codificar propriedades: {}", context_label, marshal_error)
		pairs[biome_index] = vpack.VpackStringPair {
			key   = strings.clone(biome_entry.canonical_name),
			value = strings.clone(string(encoded)),
		}
	}
	return pairs
}

@(private="file")
build_particle_effects :: proc(state: ^BuilderState, resolved: ^ResolvedPack) -> []vpack.VpackStringPair {
	pairs := make([]vpack.VpackStringPair, len(resolved.particles))
	for effect, effect_index in resolved.particles {
		context_label := fmt.tprintf("partícula '{}'", effect.canonical_name)
		texture_name, is_string := effect.fields["texture"].(string)
		if !is_string || texture_name == "" do fatal("{}: campo 'texture' obrigatório", context_label)
		properties := make(json.Object, len(effect.fields) + 1, context.temp_allocator)
		for key, value in effect.fields do properties[key] = value
		properties["texture_layer"] = json.Integer(resolve_and_decode_texture_layer(state, resolved, context_label, texture_name))
		encoded, marshal_error := json.marshal(properties, allocator = context.temp_allocator)
		if marshal_error != nil do fatal("{}: falha ao codificar: {}", context_label, marshal_error)
		pairs[effect_index] = vpack.VpackStringPair {
			key   = strings.clone(effect.canonical_name),
			value = strings.clone(string(encoded)),
		}
	}
	return pairs
}

@(private="file")
validate_particle_emitters :: proc(resolved: ^ResolvedPack, context_label: string, value: json.Value) {
	if value == nil do return
	emitters, is_array := value.(json.Array)
	if !is_array do fatal("{}: 'particles' deve ser array", context_label)
	for emitter_value, emitter_index in emitters {
		emitter, is_object := emitter_value.(json.Object)
		if !is_object do fatal("{}: particles[{}] deve ser objeto", context_label, emitter_index)
		effect_name, is_string := emitter["effect"].(string)
		if !is_string do fatal("{}: particles[{}] sem campo 'effect'", context_label, emitter_index)
		if !(effect_name in resolved.particle_index) {
			fatal("{}: efeito de partícula '{}' não encontrado", context_label, effect_name)
		}
	}
}

@(private="file")
extract_block_rule_json :: proc(resolved: ^ResolvedPack, canonical_name: string, fields: json.Object) {
	rule_keys := [7]string{"blast_resistance", "placement_rules", "support_rules", "explosive", "random_tickers", "particles", "overgrows"}
	rule_obj := make(json.Object, 7, context.temp_allocator)
	validate_particle_emitters(resolved, fmt.tprintf("bloco '{}'", canonical_name), fields["particles"])
	for key in rule_keys {
		if value, exists := fields[key]; exists && value != nil {
			rule_obj[key] = value
		}
	}
	if len(rule_obj) == 0 {
		return
	}
	encoded, err := json.marshal(rule_obj, allocator = context.temp_allocator)
	if err != nil {
		return
	}
	append(&resolved.block_rules, vpack.VpackStringPair {
		key   = strings.clone(canonical_name),
		value = strings.clone(string(encoded)),
	})
}

@(private="file")
validate_and_normalize_mob_spawns :: proc(resolved: ^ResolvedPack) {
	for mob_index in 0 ..< len(resolved.mob_species) {
		mob_entry := &resolved.mob_species[mob_index]
		parsed, err := json.parse_string(mob_entry.value, allocator = context.temp_allocator)
		if err != .None {
			fatal("mob '{}': JSON inválido ({})", mob_entry.key, err)
		}
		root_obj, is_obj := parsed.(json.Object)
		if !is_obj {
			fatal("mob '{}': definição deve ser um objeto JSON", mob_entry.key)
		}
		spawn_val, has_spawn := root_obj["spawn"]
		if !has_spawn || spawn_val == nil {
			continue
		}
		spawn_arr, is_arr := spawn_val.(json.Array)
		if !is_arr {
			fatal("mob '{}': campo 'spawn' deve ser um array", mob_entry.key)
		}
		mod_ns := "core"
		if colon := strings.index_byte(mob_entry.key, ':'); colon > 0 {
			mod_ns = mob_entry.key[:colon]
		}
		for item, rule_idx in spawn_arr {
			rule_obj, is_rule_obj := item.(json.Object)
			if !is_rule_obj {
				fatal("mob '{}': spawn[{}] deve ser um objeto JSON", mob_entry.key, rule_idx)
			}
			for key in rule_obj {
				switch key {
				case "layer", "biomes", "soil", "altitude", "water_distance", "time_of_day", "group", "weight", "max_per_area", "area_radius":
				case:
					fatal("mob '{}': spawn[{}] possui campo desconhecido '{}'", mob_entry.key, rule_idx, key)
				}
			}
			if layer_val, has_layer := rule_obj["layer"]; has_layer {
				layer, is_str := layer_val.(string)
				if !is_str || (layer != "surface" && layer != "cave" && layer != "water") {
					fatal("mob '{}': spawn[{}].layer deve ser 'surface', 'cave' ou 'water'", mob_entry.key, rule_idx)
				}
			}
			if biomes_val, has_biomes := rule_obj["biomes"]; has_biomes && biomes_val != nil {
				biomes_arr, ok := biomes_val.(json.Array)
				if !ok {
					fatal("mob '{}': spawn[{}].biomes deve ser um array", mob_entry.key, rule_idx)
				}
				normalized := make(json.Array, len(biomes_arr), context.temp_allocator)
				for b_item, b_idx in biomes_arr {
					b_name, is_str := b_item.(string)
					if !is_str || b_name == "" {
						fatal("mob '{}': spawn[{}].biomes[{}] deve ser string não vazia", mob_entry.key, rule_idx, b_idx)
					}
					canonical := b_name
					if !strings.contains_rune(canonical, ':') {
						canonical = fmt.tprintf("{}:{}", mod_ns, b_name)
					}
					if !(canonical in resolved.biome_index) {
						fatal("mob '{}': spawn[{}].biomes[{}]: bioma '{}' não encontrado", mob_entry.key, rule_idx, b_idx, canonical)
					}
					normalized[b_idx] = canonical
				}
				rule_obj["biomes"] = normalized
			}
			if soil_val, has_soil := rule_obj["soil"]; has_soil && soil_val != nil {
				soil_arr, ok := soil_val.(json.Array)
				if !ok {
					fatal("mob '{}': spawn[{}].soil deve ser um array", mob_entry.key, rule_idx)
				}
				normalized := make(json.Array, len(soil_arr), context.temp_allocator)
				for s_item, s_idx in soil_arr {
					s_name, is_str := s_item.(string)
					if !is_str || s_name == "" {
						fatal("mob '{}': spawn[{}].soil[{}] deve ser string não vazia", mob_entry.key, rule_idx, s_idx)
					}
					if strings.has_prefix(s_name, "#") {
						if len(s_name) == 1 {
							fatal("mob '{}': spawn[{}].soil[{}]: tag vazia", mob_entry.key, rule_idx, s_idx)
						}
						normalized[s_idx] = s_name
					} else {
						canonical := s_name
						if !strings.contains_rune(canonical, ':') {
							canonical = fmt.tprintf("{}:{}", mod_ns, s_name)
						}
						if !(canonical in resolved.block_index) {
							fatal("mob '{}': spawn[{}].soil[{}]: bloco '{}' não encontrado", mob_entry.key, rule_idx, s_idx, canonical)
						}
						normalized[s_idx] = canonical
					}
				}
				rule_obj["soil"] = normalized
			}
			if alt_val, has_alt := rule_obj["altitude"]; has_alt && alt_val != nil {
				alt_obj, ok := alt_val.(json.Object)
				if !ok {
					fatal("mob '{}': spawn[{}].altitude deve ser objeto", mob_entry.key, rule_idx)
				}
				has_min, has_max := false, false
				min_v, max_v: i64
				for k, v in alt_obj {
					switch k {
					case "min":
						n, is_int := json_integer(v)
						if !is_int do fatal("mob '{}': spawn[{}].altitude.min deve ser inteiro", mob_entry.key, rule_idx)
						has_min, min_v = true, n
					case "max":
						n, is_int := json_integer(v)
						if !is_int do fatal("mob '{}': spawn[{}].altitude.max deve ser inteiro", mob_entry.key, rule_idx)
						has_max, max_v = true, n
					case:
						fatal("mob '{}': spawn[{}].altitude possui chave desconhecida '{}'", mob_entry.key, rule_idx, k)
					}
				}
				if has_min && has_max && min_v > max_v {
					fatal("mob '{}': spawn[{}].altitude.min > max", mob_entry.key, rule_idx)
				}
			}
			if wd_val, has_wd := rule_obj["water_distance"]; has_wd && wd_val != nil {
				wd_obj, ok := wd_val.(json.Object)
				if !ok {
					fatal("mob '{}': spawn[{}].water_distance deve ser objeto", mob_entry.key, rule_idx)
				}
				has_min, has_max := false, false
				min_v, max_v: f64
				for k, v in wd_obj {
					switch k {
					case "min":
						n, is_num := json_number(v)
						if !is_num || n < 0 do fatal("mob '{}': spawn[{}].water_distance.min deve ser número >= 0", mob_entry.key, rule_idx)
						has_min, min_v = true, n
					case "max":
						n, is_num := json_number(v)
						if !is_num || n < 0 do fatal("mob '{}': spawn[{}].water_distance.max deve ser número >= 0", mob_entry.key, rule_idx)
						has_max, max_v = true, n
					case:
						fatal("mob '{}': spawn[{}].water_distance possui chave desconhecida '{}'", mob_entry.key, rule_idx, k)
					}
				}
				if has_min && has_max && min_v > max_v {
					fatal("mob '{}': spawn[{}].water_distance.min > max", mob_entry.key, rule_idx)
				}
			}
			if tod_val, has_tod := rule_obj["time_of_day"]; has_tod && tod_val != nil {
				tod_obj, ok := tod_val.(json.Object)
				if !ok {
					fatal("mob '{}': spawn[{}].time_of_day deve ser objeto", mob_entry.key, rule_idx)
				}
				has_from, has_to := false, false
				for k, v in tod_obj {
					switch k {
					case "from":
						n, is_num := json_number(v)
						if !is_num || n < 0 || n > 1 do fatal("mob '{}': spawn[{}].time_of_day.from deve estar em [0, 1]", mob_entry.key, rule_idx)
						has_from = true
					case "to":
						n, is_num := json_number(v)
						if !is_num || n < 0 || n > 1 do fatal("mob '{}': spawn[{}].time_of_day.to deve estar em [0, 1]", mob_entry.key, rule_idx)
						has_to = true
					case:
						fatal("mob '{}': spawn[{}].time_of_day possui chave desconhecida '{}'", mob_entry.key, rule_idx, k)
					}
				}
				if !has_from || !has_to {
					fatal("mob '{}': spawn[{}].time_of_day exige 'from' e 'to'", mob_entry.key, rule_idx)
				}
			}
			if grp_val, has_grp := rule_obj["group"]; has_grp && grp_val != nil {
				grp_obj, ok := grp_val.(json.Object)
				if !ok {
					fatal("mob '{}': spawn[{}].group deve ser objeto", mob_entry.key, rule_idx)
				}
				min_v, max_v: i64 = 1, 1
				for k, v in grp_obj {
					switch k {
					case "min":
						n, is_int := json_integer(v)
						if !is_int || n < 1 || n > 32 do fatal("mob '{}': spawn[{}].group.min deve ser inteiro em [1, 32]", mob_entry.key, rule_idx)
						min_v = n
					case "max":
						n, is_int := json_integer(v)
						if !is_int || n < 1 || n > 32 do fatal("mob '{}': spawn[{}].group.max deve ser inteiro em [1, 32]", mob_entry.key, rule_idx)
						max_v = n
					case:
						fatal("mob '{}': spawn[{}].group possui chave desconhecida '{}'", mob_entry.key, rule_idx, k)
					}
				}
				if min_v > max_v {
					fatal("mob '{}': spawn[{}].group.min > max", mob_entry.key, rule_idx)
				}
			}
			if weight_val, has_weight := rule_obj["weight"]; has_weight && weight_val != nil {
				n, is_num := json_number(weight_val)
				if !is_num || n <= 0 {
					fatal("mob '{}': spawn[{}].weight deve ser número > 0", mob_entry.key, rule_idx)
				}
			}
			if mpa_val, has_mpa := rule_obj["max_per_area"]; has_mpa && mpa_val != nil {
				n, is_int := json_integer(mpa_val)
				if !is_int || n < 1 || n > 256 {
					fatal("mob '{}': spawn[{}].max_per_area deve ser inteiro em [1, 256]", mob_entry.key, rule_idx)
				}
			}
			if ar_val, has_ar := rule_obj["area_radius"]; has_ar && ar_val != nil {
				n, is_num := json_number(ar_val)
				if !is_num || n <= 0 {
					fatal("mob '{}': spawn[{}].area_radius deve ser número > 0", mob_entry.key, rule_idx)
				}
			}
		}
		encoded, marshal_err := json.marshal(vpack.json_integral_numbers(root_obj), allocator = context.temp_allocator)
		if marshal_err != nil {
			fatal("mob '{}': falha ao gravar JSON normalizado ({})", mob_entry.key, marshal_err)
		}
		if mob_entry.value != "" do delete(mob_entry.value)
		mob_entry.value = strings.clone(string(encoded))
	}
}

@(private="file")
collect_mob_and_structure_tags_and_tickers :: proc(resolved: ^ResolvedPack) {
	for mob_entry in resolved.mob_species {
		parsed, err := json.parse_string(mob_entry.value, allocator = context.temp_allocator)
		if err != .None {
			continue
		}
		root_obj, is_obj := parsed.(json.Object)
		if !is_obj {
			continue
		}
		validate_particle_emitters(resolved, fmt.tprintf("mob '{}'", mob_entry.key), root_obj["particles"])
		if tags_val, has_tags := root_obj["tags"]; has_tags && tags_val != nil {
			if tags_arr, ok := tags_val.(json.Array); ok {
				for tag_item in tags_arr {
					if tag_str, is_str := tag_item.(string); is_str && tag_str != "" {
						append(&resolved.mob_tags, vpack.VpackStringPair {
							key   = strings.clone(tag_str),
							value = strings.clone(mob_entry.key),
						})
					}
				}
			}
		}
		if tickers_val, has_tickers := root_obj["random_tickers"]; has_tickers && tickers_val != nil {
			encoded, marshal_err := json.marshal(tickers_val, allocator = context.temp_allocator)
			if marshal_err == nil {
				append(&resolved.world_tickers, vpack.VpackStringPair {
					key   = fmt.aprintf("mob:{}", mob_entry.key),
					value = strings.clone(string(encoded)),
				})
			}
		}
	}

	for structure_entry in resolved.structures {
		if tags_val, has_tags := structure_entry.fields["tags"]; has_tags && tags_val != nil {
			if tags_arr, ok := tags_val.(json.Array); ok {
				for tag_item in tags_arr {
					if tag_str, is_str := tag_item.(string); is_str && tag_str != "" {
						append(&resolved.structure_tags, vpack.VpackStringPair {
							key   = strings.clone(tag_str),
							value = strings.clone(structure_entry.canonical_name),
						})
					}
				}
			}
		}
		if tickers_val, has_tickers := structure_entry.fields["random_tickers"]; has_tickers && tickers_val != nil {
			encoded, marshal_err := json.marshal(tickers_val, allocator = context.temp_allocator)
			if marshal_err == nil {
				append(&resolved.world_tickers, vpack.VpackStringPair {
					key   = fmt.aprintf("structure:{}", structure_entry.canonical_name),
					value = strings.clone(string(encoded)),
				})
			}
		}
	}
}

@(private="file")
clone_string_pairs :: proc(pairs: []vpack.VpackStringPair) -> []vpack.VpackStringPair {
	if len(pairs) == 0 {
		return nil
	}
	cloned := make([]vpack.VpackStringPair, len(pairs))
	for pair, index in pairs {
		cloned[index] = vpack.VpackStringPair {
			key   = strings.clone(pair.key),
			value = strings.clone(pair.value),
		}
	}
	return cloned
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
build_structures :: proc(resolved: ^ResolvedPack) -> BuiltStructures {
	structure_count := len(resolved.structures)
	index_by_name := make(map[string]u32, max(structure_count, 1), context.temp_allocator)
	if structure_count == 0 {
		return BuiltStructures{index_by_name = index_by_name}
	}

	definitions := make([]vpack.StructureDefinition, structure_count)
	names := make([]string, structure_count)
	handlers := make([]string, structure_count)
	voxel_list := make([dynamic]u32)
	palette_list := make([dynamic]vpack.StructurePaletteEntry)
	param_list := make([dynamic]vpack.StructureParam)
	wfc_rules_list := make([dynamic]vpack.VpackStringPair)
	properties := make([]vpack.VpackStringPair, structure_count)

	for entry, structure_index in resolved.structures {
		context_label := fmt.tprintf("estrutura '{}'", entry.canonical_name)
		fields := entry.fields
		index_by_name[entry.canonical_name] = u32(structure_index)

		kind_value, has_kind := fields["kind"]
		kind_string, is_kind_string := kind_value.(string)
		if !has_kind || !is_kind_string {
			fatal("{}: campo 'kind' obrigatório", context_label)
		}

		kind_code: u32
		switch kind_string {
		case "static":
			kind_code = vpack.STRUCTURE_KIND_STATIC
		case "procedural":
			kind_code = vpack.STRUCTURE_KIND_PROCEDURAL
		case "wfc":
			kind_code = vpack.STRUCTURE_KIND_WFC
		case:
			fatal("{}: 'kind' inválido '{}' (esperado 'static', 'procedural' ou 'wfc')", context_label, kind_string)
		}

		flags: u32 = 0
		if random_yaw_value, has_random_yaw := fields["random_yaw"]; has_random_yaw {
			random_yaw, is_bool := random_yaw_value.(bool)
			if !is_bool {
				fatal("{}: 'random_yaw' deve ser booleano", context_label)
			}
			if random_yaw {
				flags |= vpack.STRUCTURE_FLAG_RANDOM_YAW
			}
		}
		if kind_code == vpack.STRUCTURE_KIND_STATIC {
			if carve_value, has_carve := fields["carve_air"]; has_carve {
				carve_air, is_bool := carve_value.(bool)
				if !is_bool {
					fatal("{}: 'carve_air' deve ser booleano", context_label)
				}
				if carve_air {
					flags |= vpack.STRUCTURE_FLAG_CARVE_AIR
				}
			}
		}
		weathering_enabled := false
		if weathering_value, has_weathering := fields["weathering"]; has_weathering {
			weathering, is_bool := weathering_value.(bool)
			if !is_bool {
				fatal("{}: 'weathering' deve ser booleano", context_label)
			}
			weathering_enabled = weathering
			if weathering {
				flags |= vpack.STRUCTURE_FLAG_WEATHERING
			}
		}
		props_obj := make(json.Object, 3, context.temp_allocator)
		if weathering_enabled {
			props_obj["weathering"] = json.Boolean(true)
		}
		if terrain_fit_val, has_fit := fields["terrain_fit"]; has_fit && terrain_fit_val != nil {
			props_obj["terrain_fit"] = parse_structure_terrain_fit(resolved, entry.owner_mod, context_label, terrain_fit_val)
		}
		if roads_val, has_roads := fields["roads"]; has_roads && roads_val != nil {
			props_obj["roads"] = parse_structure_roads(resolved, entry.owner_mod, context_label, roads_val)
		}
		props_json := ""
		if len(props_obj) > 0 {
			encoded_props, marshal_err := json.marshal(props_obj, allocator = context.temp_allocator)
			if marshal_err != nil {
				fatal("{}: falha ao codificar propriedades: {}", context_label, marshal_err)
			}
			props_json = strings.clone(string(encoded_props))
		}
		properties[structure_index] = vpack.VpackStringPair {
			key   = strings.clone(entry.canonical_name),
			value = props_json,
		}

		event_mask := vpack.STRUCTURE_EVENT_NONE
		if events_value, has_events := fields["events"]; has_events {
			events_array, is_events_array := events_value.(json.Array)
			if !is_events_array {
				fatal("{}: 'events' deve ser array", context_label)
			}
			for event_value, event_index in events_array {
				event_name, is_event_string := event_value.(string)
				if !is_event_string {
					fatal("{}: events[{}] deve ser string", context_label, event_index)
				}
				switch event_name {
				case "on_spawn":
					event_mask |= vpack.STRUCTURE_EVENT_ON_SPAWN
				case "on_broken":
					event_mask |= vpack.STRUCTURE_EVENT_ON_BROKEN
				case "on_replaced":
					event_mask |= vpack.STRUCTURE_EVENT_ON_REPLACED
				case "on_tick":
					event_mask |= vpack.STRUCTURE_EVENT_ON_TICK
				case:
					fatal("{}: evento desconhecido '{}'", context_label, event_name)
				}
			}
		}

		tick_interval_ms: u32 = 0
		if tick_value, has_tick := fields["tick_interval_ms"]; has_tick {
			tick_integer, is_int := json_integer(tick_value)
			if !is_int || tick_integer < 0 || tick_integer > i64(max(u32)) {
				fatal("{}: 'tick_interval_ms' inválido", context_label)
			}
			tick_interval_ms = u32(tick_integer)
		}
		if (event_mask & vpack.STRUCTURE_EVENT_ON_TICK) != 0 && tick_interval_ms == 0 {
			fatal("{}: evento 'on_tick' exige 'tick_interval_ms' > 0", context_label)
		}

		anchor_offset := [3]i32{0, 0, 0}
		if anchor_value, has_anchor := fields["anchor_offset"]; has_anchor {
			anchor_offset = parse_structure_builder_ivec3(context_label, "anchor_offset", anchor_value)
		}

		palette_offset := u32(len(palette_list))
		palette_count: u32 = 0
		local_palette := make(map[string]u32, 16, context.temp_allocator)
		if palette_value, has_palette := fields["palette"]; has_palette && palette_value != nil {
			palette_object, is_palette_object := palette_value.(json.Object)
			if !is_palette_object {
				fatal("{}: 'palette' deve ser objeto JSON", context_label)
			}
			sorted_keys := make([dynamic]string, 0, len(palette_object), context.temp_allocator)
			for palette_key in palette_object {
				append(&sorted_keys, palette_key)
			}
			slice.sort(sorted_keys[:])

			for palette_key in sorted_keys {
				encoded_key, encoded_length, key_ok := vpack.structure_key_encode(palette_key)
				if !key_ok {
					fatal("{}: chave de 'palette' '{}' inválida (1..{} bytes)", context_label, palette_key, vpack.STRUCTURE_KEY_CAPACITY)
				}
				block_value := palette_object[palette_key]
				block_name, is_block_string := block_value.(string)
				if !is_block_string || block_name == "" {
					fatal("{}: 'palette[\"{}\"]' deve ser string não vazia", context_label, palette_key)
				}
				resolved_block_id := resolve_structure_block_id(
					resolved,
					context_label,
					fmt.tprintf("palette[\"{}\"]", palette_key),
					block_name,
				)
				local_palette[palette_key] = resolved_block_id
				append(&palette_list, vpack.StructurePaletteEntry {
					key        = encoded_key,
					key_length = encoded_length,
					block_id   = resolved_block_id,
				})
				palette_count += 1
			}
		}

		param_offset := u32(len(param_list))
		param_count: u32 = 0
		if params_value, has_params := fields["params"]; has_params && params_value != nil {
			params_object, is_params_object := params_value.(json.Object)
			if !is_params_object {
				fatal("{}: 'params' deve ser objeto JSON", context_label)
			}
			sorted_keys := make([dynamic]string, 0, len(params_object), context.temp_allocator)
			for param_key in params_object {
				append(&sorted_keys, param_key)
			}
			slice.sort(sorted_keys[:])

			for param_key in sorted_keys {
				encoded_key, encoded_length, key_ok := vpack.structure_key_encode(param_key)
				if !key_ok {
					fatal("{}: chave de 'params' '{}' inválida (1..{} bytes)", context_label, param_key, vpack.STRUCTURE_KEY_CAPACITY)
				}
				param_number, ok_number := json_number(params_object[param_key])
				if !ok_number {
					fatal("{}: 'params[\"{}\"]' deve ser numérico", context_label, param_key)
				}
				append(&param_list, vpack.StructureParam {
					key        = encoded_key,
					key_length = encoded_length,
					value      = f32(param_number),
				})
				param_count += 1
			}
		}

		size := [3]u32{0, 0, 0}
		voxel_offset: u32 = 0
		handler_name := ""

		if kind_code == vpack.STRUCTURE_KIND_STATIC {
			if handler_value, has_handler := fields["handler"]; has_handler && handler_value != nil {
				parsed_handler, is_handler_string := handler_value.(string)
				if !is_handler_string || parsed_handler == "" {
					fatal("{}: campo 'handler' em estrutura 'static' deve ser string não vazia", context_label)
				}
				if !strings.contains_rune(parsed_handler, ':') {
					candidate_wasm := fmt.tprintf("{}:{}", entry.owner_mod, parsed_handler)
					if _, has_wasm := resolved.wasm_index[candidate_wasm]; has_wasm {
						handler_name = strings.clone(candidate_wasm)
					} else {
						handler_name = strings.clone(parsed_handler)
					}
				} else {
					handler_name = strings.clone(parsed_handler)
				}
			}
			if _, has_max_extents := fields["max_extents"]; has_max_extents {
				fatal("{}: estrutura 'static' não deve declarar 'max_extents'", context_label)
			}

			size_value, has_size := fields["size"]
			if !has_size {
				fatal("{}: estrutura 'static' exige campo 'size'", context_label)
			}
			raw_size := parse_structure_builder_ivec3(context_label, "size", size_value)
			if raw_size[0] <= 0 || raw_size[1] <= 0 || raw_size[2] <= 0 {
				fatal("{}: 'size' {} deve ter dimensões positivas", context_label, raw_size)
			}
			if raw_size[0] > vpack.MAX_STRUCTURE_EXTENT_XZ ||
			   raw_size[2] > vpack.MAX_STRUCTURE_EXTENT_XZ ||
			   raw_size[1] > vpack.MAX_STRUCTURE_EXTENT_Y {
				fatal("{}: 'size' {} excede limites máximos", context_label, raw_size)
			}
			size = {u32(raw_size[0]), u32(raw_size[1]), u32(raw_size[2])}

			layers_value, has_layers := fields["layers_y"]
			voxels_value, has_voxels := fields["voxels"]
			if has_layers == has_voxels {
				fatal("{}: estrutura 'static' deve declarar exatamente um entre 'layers_y' ou 'voxels'", context_label)
			}

			voxel_offset = u32(len(voxel_list))
			voxel_total := int(size[0]) * int(size[1]) * int(size[2])
			voxel_grid := make([]u32, voxel_total, context.temp_allocator)

			if has_layers {
				fill_static_grid_from_layers_y(resolved, local_palette, context_label, size, layers_value, voxel_grid)
			} else {
				fill_static_grid_from_voxels(resolved, local_palette, context_label, size, voxels_value, voxel_grid)
			}

			append(&voxel_list, ..voxel_grid)
		} else if kind_code == vpack.STRUCTURE_KIND_WFC {
			layout, wfc_error := vpack.wfc_validate(fields)
			if message, failed := wfc_error.?; failed {
				fatal("{}: {}", context_label, message)
			}
			rules_source, rules_error := vpack.wfc_rules_json(fields)
			if message, failed := rules_error.?; failed {
				fatal("{}: {}", context_label, message)
			}
			size = layout.extents
			append(&wfc_rules_list, vpack.VpackStringPair {
				key   = strings.clone(entry.canonical_name),
				value = rules_source,
			})
		} else {
			if _, has_layers := fields["layers_y"]; has_layers {
				fatal("{}: estrutura 'procedural' não deve declarar 'layers_y'", context_label)
			}
			if _, has_voxels := fields["voxels"]; has_voxels {
				fatal("{}: estrutura 'procedural' não deve declarar 'voxels'", context_label)
			}
			if _, has_size := fields["size"]; has_size {
				fatal("{}: estrutura 'procedural' não deve declarar 'size'", context_label)
			}

			handler_value, has_handler := fields["handler"]
			parsed_handler, is_handler_string := handler_value.(string)
			if !has_handler || !is_handler_string || parsed_handler == "" {
				fatal("{}: estrutura 'procedural' exige campo 'handler'", context_label)
			}
			if !strings.contains_rune(parsed_handler, ':') {
				candidate_wasm := fmt.tprintf("{}:{}", entry.owner_mod, parsed_handler)
				if _, has_wasm := resolved.wasm_index[candidate_wasm]; has_wasm {
					handler_name = strings.clone(candidate_wasm)
				} else {
					handler_name = strings.clone(parsed_handler)
				}
			} else {
				handler_name = strings.clone(parsed_handler)
			}

			extents_value, has_extents := fields["max_extents"]
			if !has_extents {
				fatal("{}: estrutura 'procedural' exige campo 'max_extents'", context_label)
			}
			raw_extents := parse_structure_builder_ivec3(context_label, "max_extents", extents_value)
			if raw_extents[0] <= 0 || raw_extents[1] <= 0 || raw_extents[2] <= 0 {
				fatal("{}: 'max_extents' {} deve ter dimensões positivas", context_label, raw_extents)
			}
			if raw_extents[0] > vpack.MAX_STRUCTURE_EXTENT_XZ ||
			   raw_extents[2] > vpack.MAX_STRUCTURE_EXTENT_XZ ||
			   raw_extents[1] > vpack.MAX_STRUCTURE_EXTENT_Y {
				fatal("{}: 'max_extents' {} excede limites máximos", context_label, raw_extents)
			}
			size = {u32(raw_extents[0]), u32(raw_extents[1]), u32(raw_extents[2])}
		}

		definitions[structure_index] = vpack.StructureDefinition {
			kind             = kind_code,
			flags            = flags,
			event_mask       = event_mask,
			tick_interval_ms = tick_interval_ms,
			size             = size,
			anchor_offset    = anchor_offset,
			voxel_offset     = voxel_offset,
			palette_offset   = palette_offset,
			palette_count    = palette_count,
			param_offset     = param_offset,
			param_count      = param_count,
		}
		names[structure_index] = strings.clone(entry.canonical_name)
		handlers[structure_index] = handler_name
	}

	validate_wfc_pieces(resolved, definitions, index_by_name)

	voxels_slice: []u32 = nil
	if len(voxel_list) > 0 {
		voxels_slice = voxel_list[:]
	} else {
		delete(voxel_list)
	}

	palette_slice: []vpack.StructurePaletteEntry = nil
	if len(palette_list) > 0 {
		palette_slice = palette_list[:]
	} else {
		delete(palette_list)
	}

	params_slice: []vpack.StructureParam = nil
	if len(param_list) > 0 {
		params_slice = param_list[:]
	} else {
		delete(param_list)
	}

	return BuiltStructures {
		definitions     = definitions,
		names           = names,
		handlers        = handlers,
		voxels          = voxels_slice,
		palette_entries = palette_slice,
		params          = params_slice,
		index_by_name   = index_by_name,
		wfc_rules       = wfc_rules_list[:],
		properties      = properties,
	}
}

@(private="file")
parse_structure_terrain_fit :: proc(
	resolved: ^ResolvedPack,
	owner_mod: string,
	context_label: string,
	value: json.Value,
) -> json.Value {
	fit_obj, is_obj := value.(json.Object)
	if !is_obj do fatal("{}: 'terrain_fit' deve ser objeto JSON", context_label)
	out := make(json.Object, 5, context.temp_allocator)
	if mode_val, has_mode := fit_obj["mode"]; has_mode && mode_val != nil {
		mode_str, is_str := mode_val.(string)
		if !is_str || (mode_str != "none" && mode_str != "foundation" && mode_str != "level") {
			fatal("{}: 'terrain_fit.mode' deve ser 'none', 'foundation' ou 'level'", context_label)
		}
		out["mode"] = json.String(mode_str)
	}
	if val, ok := fit_obj["max_fill"]; ok && val != nil {
		n, is_int := json_integer(val)
		if !is_int || n < 0 || n > 32 do fatal("{}: 'terrain_fit.max_fill' deve estar em 0..=32", context_label)
		out["max_fill"] = json.Integer(n)
	}
	if val, ok := fit_obj["max_cut"]; ok && val != nil {
		n, is_int := json_integer(val)
		if !is_int || n < 0 || n > 32 do fatal("{}: 'terrain_fit.max_cut' deve estar em 0..=32", context_label)
		out["max_cut"] = json.Integer(n)
	}
	if val, ok := fit_obj["margin"]; ok && val != nil {
		n, is_int := json_integer(val)
		if !is_int || n < 0 || n > 16 do fatal("{}: 'terrain_fit.margin' deve estar em 0..=16", context_label)
		out["margin"] = json.Integer(n)
	}
	if val, ok := fit_obj["foundation_block"]; ok && val != nil {
		block_name, is_str := val.(string)
		if !is_str || block_name == "" do fatal("{}: 'terrain_fit.foundation_block' deve ser string não vazia", context_label)
		canonical := vpack.canonicalize_resource_id(owner_mod, block_name, context.temp_allocator)
		if !(canonical in resolved.block_index) {
			fatal("{}: 'terrain_fit.foundation_block' '{}' não encontrado", context_label, canonical)
		}
		out["foundation_block"] = json.String(canonical)
	}
	return out
}

@(private="file")
parse_structure_roads :: proc(
	resolved: ^ResolvedPack,
	owner_mod: string,
	context_label: string,
	value: json.Value,
) -> json.Value {
	road_obj, is_obj := value.(json.Object)
	if !is_obj do fatal("{}: 'roads' deve ser objeto JSON", context_label)
	out := make(json.Object, 7, context.temp_allocator)
	if val, ok := road_obj["enabled"]; ok && val != nil {
		enabled, is_bool := val.(bool)
		if !is_bool do fatal("{}: 'roads.enabled' deve ser booleano", context_label)
		out["enabled"] = json.Boolean(enabled)
	}
	if val, ok := road_obj["width"]; ok && val != nil {
		n, is_int := json_integer(val)
		if !is_int || n < 1 || n > 9 do fatal("{}: 'roads.width' deve estar em 1..=9", context_label)
		out["width"] = json.Integer(n)
	}
	if val, ok := road_obj["max_slope"]; ok && val != nil {
		n, is_int := json_integer(val)
		if !is_int || n < 1 || n > 4 do fatal("{}: 'roads.max_slope' deve estar em 1..=4", context_label)
		out["max_slope"] = json.Integer(n)
	}
	if val, ok := road_obj["exits"]; ok && val != nil {
		arr, is_arr := val.(json.Array)
		if !is_arr do fatal("{}: 'roads.exits' deve ser array", context_label)
		exits := make(json.Array, len(arr), context.temp_allocator)
		for item, idx in arr {
			dir_str, is_str := item.(string)
			if !is_str || (dir_str != "north" && dir_str != "south" && dir_str != "east" && dir_str != "west") {
				fatal("{}: 'roads.exits[{}]' inválido", context_label, idx)
			}
			exits[idx] = json.String(dir_str)
		}
		out["exits"] = exits
	}
	if val, ok := road_obj["block"]; ok && val != nil {
		block_name, is_str := val.(string)
		if !is_str || block_name == "" do fatal("{}: 'roads.block' deve ser string não vazia", context_label)
		canonical := vpack.canonicalize_resource_id(owner_mod, block_name, context.temp_allocator)
		if !(canonical in resolved.block_index) do fatal("{}: 'roads.block' '{}' não encontrado", context_label, canonical)
		out["block"] = json.String(canonical)
	}
	if val, ok := road_obj["bridge_block"]; ok && val != nil {
		block_name, is_str := val.(string)
		if !is_str || block_name == "" do fatal("{}: 'roads.bridge_block' deve ser string não vazia", context_label)
		canonical := vpack.canonicalize_resource_id(owner_mod, block_name, context.temp_allocator)
		if !(canonical in resolved.block_index) do fatal("{}: 'roads.bridge_block' '{}' não encontrado", context_label, canonical)
		out["bridge_block"] = json.String(canonical)
	}
	if val, ok := road_obj["biome_blocks"]; ok && val != nil {
		map_obj, is_map := val.(json.Object)
		if !is_map do fatal("{}: 'roads.biome_blocks' deve ser objeto JSON", context_label)
		normalized := make(json.Object, len(map_obj), context.temp_allocator)
		for biome_name, block_val in map_obj {
			block_name, is_str := block_val.(string)
			if !is_str || block_name == "" do fatal("{}: 'roads.biome_blocks[\"{}\"]' inválido", context_label, biome_name)
			canonical_biome := vpack.canonicalize_resource_id(owner_mod, biome_name, context.temp_allocator)
			canonical_block := vpack.canonicalize_resource_id(owner_mod, block_name, context.temp_allocator)
			if !(canonical_block in resolved.block_index) {
				fatal("{}: 'roads.biome_blocks' bloco '{}' não encontrado", context_label, canonical_block)
			}
			normalized[canonical_biome] = json.String(canonical_block)
		}
		out["biome_blocks"] = normalized
	}
	return out
}

@(private="file")
validate_wfc_pieces :: proc(
	resolved: ^ResolvedPack,
	definitions: []vpack.StructureDefinition,
	index_by_name: map[string]u32,
) {
	for entry, structure_index in resolved.structures {
		if definitions[structure_index].kind != vpack.STRUCTURE_KIND_WFC {
			continue
		}
		layout, _ := vpack.wfc_validate(entry.fields)
		for piece_value in entry.fields["pieces"].(json.Array) {
			piece_name, has_piece_name := piece_value.(json.Object)["structure"].(json.String)
			if !has_piece_name {
				continue
			}
			piece_index, piece_found := index_by_name[piece_name]
			if !piece_found || definitions[piece_index].kind != vpack.STRUCTURE_KIND_STATIC {
				fatal("estrutura '{}': a peça '{}' não é uma estrutura estática do pacote", entry.canonical_name, piece_name)
			}
			if definitions[piece_index].size != layout.piece_size {
				fatal(
					"estrutura '{}': a peça '{}' mede {}; 'piece_size' pede {}",
					entry.canonical_name, piece_name, definitions[piece_index].size, layout.piece_size,
				)
			}
		}
	}
}

@(private="file")
parse_structure_builder_ivec3 :: proc(context_label: string, field_name: string, value: json.Value) -> [3]i32 {
	array, is_array := value.(json.Array)
	if !is_array || len(array) != 3 {
		fatal("{}: '{}' deve ser array [x, y, z]", context_label, field_name)
	}
	result: [3]i32
	for component_index in 0 ..< 3 {
		integer_value, is_int := json_integer(array[component_index])
		if !is_int || integer_value < i64(min(i32)) || integer_value > i64(max(i32)) {
			fatal("{}: '{}[{}]' deve ser inteiro válido", context_label, field_name, component_index)
		}
		result[component_index] = i32(integer_value)
	}
	return result
}

@(private="file")
resolve_structure_block_id :: proc(
	resolved: ^ResolvedPack,
	context_label: string,
	field_label: string,
	block_name: string,
) -> u32 {
	if block_name == "" || block_name == "." || block_name == "air" || block_name == "core:air" {
		return 0
	}
	block_index_found, found := resolved.block_index[block_name]
	if !found {
		fatal("{}: bloco '{}' referenciado em '{}' não encontrado", context_label, block_name, field_label)
	}
	return resolved.blocks[block_index_found].assigned_id
}

@(private="file")
resolve_structure_voxel_token :: proc(
	resolved: ^ResolvedPack,
	local_palette: map[string]u32,
	context_label: string,
	field_label: string,
	token: string,
) -> u32 {
	if block_id, in_palette := local_palette[token]; in_palette {
		return block_id
	}
	return resolve_structure_block_id(resolved, context_label, field_label, token)
}

@(private="file")
fill_static_grid_from_layers_y :: proc(
	resolved: ^ResolvedPack,
	local_palette: map[string]u32,
	context_label: string,
	size: [3]u32,
	layers_value: json.Value,
	voxel_grid: []u32,
) {
	layers_array, is_layers_array := layers_value.(json.Array)
	if !is_layers_array || len(layers_array) != int(size[1]) {
		fatal("{}: 'layers_y' deve ter comprimento {} (size.y)", context_label, size[1])
	}
	for layer_y_index in 0 ..< int(size[1]) {
		rows_array, is_rows_array := layers_array[layer_y_index].(json.Array)
		if !is_rows_array || len(rows_array) != int(size[2]) {
			fatal("{}: 'layers_y[{}]' deve ter comprimento {} (size.z)", context_label, layer_y_index, size[2])
		}
		for row_z_index in 0 ..< int(size[2]) {
			row_value := rows_array[row_z_index]
			if row_string, is_row_string := row_value.(string); is_row_string {
				if len(row_string) != int(size[0]) {
					fatal("{}: 'layers_y[{}][{}]' tem comprimento {} (esperado {})", context_label, layer_y_index, row_z_index, len(row_string), size[0])
				}
				for column_x_index in 0 ..< int(size[0]) {
					symbol := row_string[column_x_index : column_x_index + 1]
					block_id: u32 = 0
					if palette_block_id, in_palette := local_palette[symbol]; in_palette {
						block_id = palette_block_id
					} else if symbol != " " && symbol != "." {
						fatal(
							"{}: símbolo '{}' em 'layers_y[{}][{}][{}]' não encontrado em 'palette'",
							context_label, symbol, layer_y_index, row_z_index, column_x_index,
						)
					}
					linear_index := (layer_y_index * int(size[2]) + row_z_index) * int(size[0]) + column_x_index
					voxel_grid[linear_index] = block_id
				}
			} else if row_cells, is_row_array := row_value.(json.Array); is_row_array {
				if len(row_cells) != int(size[0]) {
					fatal("{}: 'layers_y[{}][{}]' tem {} células (esperado {})", context_label, layer_y_index, row_z_index, len(row_cells), size[0])
				}
				for column_x_index in 0 ..< int(size[0]) {
					cell_token, is_string := row_cells[column_x_index].(string)
					if !is_string {
						fatal("{}: 'layers_y[{}][{}][{}]' deve ser string", context_label, layer_y_index, row_z_index, column_x_index)
					}
					block_id := resolve_structure_voxel_token(
						resolved,
						local_palette,
						context_label,
						fmt.tprintf("layers_y[{}][{}][{}]", layer_y_index, row_z_index, column_x_index),
						cell_token,
					)
					linear_index := (layer_y_index * int(size[2]) + row_z_index) * int(size[0]) + column_x_index
					voxel_grid[linear_index] = block_id
				}
			} else {
				fatal("{}: 'layers_y[{}][{}]' deve ser string ou array de strings", context_label, layer_y_index, row_z_index)
			}
		}
	}
}

@(private="file")
fill_static_grid_from_voxels :: proc(
	resolved: ^ResolvedPack,
	local_palette: map[string]u32,
	context_label: string,
	size: [3]u32,
	voxels_value: json.Value,
	voxel_grid: []u32,
) {
	voxels_array, is_array := voxels_value.(json.Array)
	if !is_array {
		fatal("{}: 'voxels' deve ser array", context_label)
	}
	for voxel_entry, voxel_index in voxels_array {
		voxel_object, is_object := voxel_entry.(json.Object)
		if !is_object {
			fatal("{}: 'voxels[{}]' deve ser objeto JSON", context_label, voxel_index)
		}

		coordinate: [3]i32
		if pos_value, has_pos := voxel_object["pos"]; has_pos {
			coordinate = parse_structure_builder_ivec3(context_label, fmt.tprintf("voxels[{}].pos", voxel_index), pos_value)
		} else {
			x_value, has_x := voxel_object["x"]
			y_value, has_y := voxel_object["y"]
			z_value, has_z := voxel_object["z"]
			if !has_x || !has_y || !has_z {
				fatal("{}: 'voxels[{}]' deve declarar 'pos' ou ('x', 'y', 'z')", context_label, voxel_index)
			}
			coord_x, ok_x := json_integer(x_value)
			coord_y, ok_y := json_integer(y_value)
			coord_z, ok_z := json_integer(z_value)
			if !ok_x || !ok_y || !ok_z ||
			   coord_x < i64(min(i32)) || coord_x > i64(max(i32)) ||
			   coord_y < i64(min(i32)) || coord_y > i64(max(i32)) ||
			   coord_z < i64(min(i32)) || coord_z > i64(max(i32)) {
				fatal("{}: coordenadas em 'voxels[{}]' devem ser inteiros", context_label, voxel_index)
			}
			coordinate = {i32(coord_x), i32(coord_y), i32(coord_z)}
		}

		if coordinate[0] < 0 || coordinate[0] >= i32(size[0]) ||
		   coordinate[1] < 0 || coordinate[1] >= i32(size[1]) ||
		   coordinate[2] < 0 || coordinate[2] >= i32(size[2]) {
			fatal("{}: coordenada {} em 'voxels[{}]' fora dos limites {}", context_label, coordinate, voxel_index, size)
		}

		block_value, has_block := voxel_object["block"]
		block_token, is_string := block_value.(string)
		if !has_block || !is_string || block_token == "" {
			fatal("{}: 'voxels[{}]' exige campo 'block' string não vazio", context_label, voxel_index)
		}

		block_id := resolve_structure_voxel_token(
			resolved,
			local_palette,
			context_label,
			fmt.tprintf("voxels[{}].block", voxel_index),
			block_token,
		)
		linear_index := (int(coordinate[1]) * int(size[2]) + int(coordinate[2])) * int(size[0]) + int(coordinate[0])
		voxel_grid[linear_index] = block_id
	}
}

@(private="file")
validate_built_structures_and_biomes :: proc(
	structure_definitions: []vpack.StructureDefinition,
	structure_voxels: []u32,
	structure_palette_entries: []vpack.StructurePaletteEntry,
	structure_params: []vpack.StructureParam,
	biomes: []vpack.BiomeDefinition,
	biome_structures: []vpack.BiomeStructureEntry,
) {
	for definition, structure_index in structure_definitions {
		if definition.kind == vpack.STRUCTURE_KIND_STATIC {
			if definition.size[0] == 0 || definition.size[1] == 0 || definition.size[2] == 0 {
				fatal("estrutura [{}] estática possui dimensão nula {}", structure_index, definition.size)
			}
			voxel_count := u64(definition.size[0]) * u64(definition.size[1]) * u64(definition.size[2])
			if u64(definition.voxel_offset) + voxel_count > u64(len(structure_voxels)) {
				fatal("estrutura [{}]: intervalo de voxels fora dos limites", structure_index)
			}
		}
		if u64(definition.palette_offset) + u64(definition.palette_count) > u64(len(structure_palette_entries)) {
			fatal("estrutura [{}]: intervalo de palette fora dos limites", structure_index)
		}
		if u64(definition.param_offset) + u64(definition.param_count) > u64(len(structure_params)) {
			fatal("estrutura [{}]: intervalo de params fora dos limites", structure_index)
		}
	}

	for entry, entry_index in biome_structures {
		if int(entry.structure_index) >= len(structure_definitions) {
			fatal("biome_structures[{}]: structure_index {} fora dos limites ({})", entry_index, entry.structure_index, len(structure_definitions))
		}
	}

	for biome, biome_index in biomes {
		first_entry := u64(biome.packed_structures & 0xFFFF)
		entry_count := u64(biome.packed_structures >> 16)
		if first_entry + entry_count > u64(len(biome_structures)) {
			fatal("bioma [{}]: intervalo packed_structures ({}+{}) fora de biome_structures ({})", biome_index, first_entry, entry_count, len(biome_structures))
		}
	}
}

@(private="file")
count_surface_biomes :: proc(biomes: []vpack.BiomeDefinition) -> u32 {
	surface_count := u32(0)
	for biome in biomes {
		if biome.flags & vpack.BIOME_FLAG_UNDERGROUND == 0 do surface_count += 1
	}
	if surface_count == 0 do fatal("nenhum bioma de superfície definido nos mods carregados")
	return surface_count
}

@(private="file")
parse_cave_depth_range :: proc(context_label: string, value: json.Value) -> [2]u32 {
	depth_range := [2]u32{DEFAULT_CAVE_BIOME_MINIMUM_DEPTH, DEFAULT_CAVE_BIOME_MAXIMUM_DEPTH}
	if value == nil do return depth_range
	range_object, is_object := value.(json.Object)
	if !is_object do fatal("{}: 'depth' deve ser objeto com 'min' e 'max'", context_label)
	for key, index in ([2]string{"min", "max"}) {
		limit, exists := range_object[key]
		if !exists || limit == nil do continue
		depth, is_integer := json_integer(limit)
		if !is_integer || depth < 0 || depth > DEFAULT_CAVE_BIOME_MAXIMUM_DEPTH {
			fatal("{}: 'depth.{}' deve ser inteiro entre 0 e {}", context_label, key, DEFAULT_CAVE_BIOME_MAXIMUM_DEPTH)
		}
		depth_range[index] = u32(depth)
	}
	if depth_range[0] > depth_range[1] do fatal("{}: 'depth.min' maior que 'depth.max'", context_label)
	return depth_range
}

@(private="file")
build_biomes :: proc(
	resolved: ^ResolvedPack,
	structure_index_by_name: map[string]u32,
) -> ([]vpack.BiomeDefinition, []vpack.BiomeNoiseLayer, []vpack.BiomeStructureEntry, []string, []u8, []string) {
	if len(resolved.biomes) == 0 {
		fatal("nenhum bioma definido nos mods carregados")
	}

	biomes := make([]vpack.BiomeDefinition, len(resolved.biomes))
	layers := make([dynamic]vpack.BiomeNoiseLayer, 0, len(resolved.biomes) * 2)
	biome_structures := make([dynamic]vpack.BiomeStructureEntry)
	biome_generators := make([]string, len(resolved.biomes))
	biome_names := make([]string, len(resolved.biomes))
	biome_custom_params := make([dynamic]u8)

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

		is_underground := is_underground_biome(fields)
		base_height_val, ok_bh := json_number(fields["base_height"])
		if !ok_bh && !is_underground do fatal("{}: campo 'base_height' obrigatório", context_label)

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
		cave_depth_range := [2]u32{0, 0}
		if is_underground {
			flags |= vpack.BIOME_FLAG_UNDERGROUND
			cave_depth_range = parse_cave_depth_range(context_label, fields["depth"])
		}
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

		first_structure_entry := u32(len(biome_structures))
		structure_entry_count: u32 = 0
		if structures_value, has_structures := fields["structures"]; has_structures && structures_value != nil {
			structures_array, is_structures_array := structures_value.(json.Array)
			if !is_structures_array {
				fatal("{}: 'structures' deve ser array", context_label)
			}
			for structure_entry_value, structure_entry_index in structures_array {
				structure_object, is_object := structure_entry_value.(json.Object)
				if !is_object {
					fatal("{}: structures[{}] deve ser objeto", context_label, structure_entry_index)
				}
				entry_label := fmt.tprintf("{}: structures[{}]", context_label, structure_entry_index)

				name_value, has_name := structure_object["structure"]
				structure_name, is_name_string := name_value.(string)
				if !has_name || !is_name_string || structure_name == "" {
					fatal("{}: campo 'structure' obrigatório", entry_label)
				}
				resolved_structure_index, structure_found := structure_index_by_name[structure_name]
				if !structure_found {
					fatal("{}: estrutura '{}' não encontrada", entry_label, structure_name)
				}

				chance_value, has_chance := structure_object["chance_per_mille"]
				chance_integer, is_chance_int := json_integer(chance_value)
				if !has_chance || !is_chance_int || chance_integer < 0 || chance_integer > 1000 {
					fatal("{}: 'chance_per_mille' deve ser inteiro em [0, 1000]", entry_label)
				}

				min_terrain_y: i32 = 1
				if min_value, has_min := structure_object["min_terrain_y"]; has_min {
					min_integer, is_min_int := json_integer(min_value)
					if !is_min_int || min_integer < i64(min(i32)) || min_integer > i64(max(i32)) {
						fatal("{}: 'min_terrain_y' deve ser inteiro válido", entry_label)
					}
					min_terrain_y = i32(min_integer)
				}

				max_terrain_y: i32 = 32767
				if max_value, has_max := structure_object["max_terrain_y"]; has_max {
					max_integer, is_max_int := json_integer(max_value)
					if !is_max_int || max_integer < i64(min(i32)) || max_integer > i64(max(i32)) {
						fatal("{}: 'max_terrain_y' deve ser inteiro válido", entry_label)
					}
					max_terrain_y = i32(max_integer)
				}

				if min_terrain_y > max_terrain_y {
					fatal("{}: min_terrain_y ({}) > max_terrain_y ({})", entry_label, min_terrain_y, max_terrain_y)
				}

				append(&biome_structures, vpack.BiomeStructureEntry {
					structure_index        = resolved_structure_index,
					spawn_chance_per_mille = u32(chance_integer),
					min_terrain_y          = min_terrain_y,
					max_terrain_y          = max_terrain_y,
				})
				structure_entry_count += 1
			}
		}

		if first_structure_entry > 0xFFFF || structure_entry_count > 0xFFFF {
			fatal("{}: quantidade de entradas em 'structures' excede 16 bits", context_label)
		}
		packed_structures := (first_structure_entry & 0xFFFF) | ((structure_entry_count & 0xFFFF) << 16)

		generator_name := resolved.worldgen_default_biome_generator
		if gen_value, has_gen := fields["generator"]; has_gen && gen_value != nil {
			parsed_gen, is_gen_str := gen_value.(string)
			if !is_gen_str || strings.trim_space(parsed_gen) == "" {
				fatal("{}: 'generator' deve ser string não vazia", context_label)
			}
			generator_name = strings.trim_space(parsed_gen)
		}
		biome_generators[biome_index] = strings.clone(generator_name)
		biome_names[biome_index] = strings.clone(biome_entry.canonical_name)

		custom_params_offset := u64(0)
		custom_params_size := u32(0)
		if params_value, has_params := fields["custom_params"]; has_params && params_value != nil {
			params_array, is_params_array := params_value.(json.Array)
			if !is_params_array {
				fatal("{}: 'custom_params' deve ser array numérico", context_label)
			}
			if len(params_array) > 0 {
				for len(biome_custom_params) % 16 != 0 {
					append(&biome_custom_params, 0)
				}
				custom_params_offset = u64(len(biome_custom_params))
				for param_val, param_idx in params_array {
					num_val, is_num := json_number(param_val)
					if !is_num {
						fatal("{}: custom_params[{}] deve ser numérico", context_label, param_idx)
					}
					f32_val := f32(num_val)
					f32_bytes := transmute([4]u8)f32_val
					for b in f32_bytes {
						append(&biome_custom_params, b)
					}
				}
				custom_params_size = u32(len(params_array) * 4)
				for len(biome_custom_params) % 16 != 0 {
					append(&biome_custom_params, 0)
				}
			}
		}

		ideal_height := f32(0.0)
		if ideal_val, has_ideal := fields["ideal_height"]; has_ideal && ideal_val != nil {
			ideal_num, ok_ideal := json_number(ideal_val)
			if !ok_ideal {
				fatal("{}: 'ideal_height' deve ser numérico", context_label)
			}
			ideal_height = f32(ideal_num)
		}

		height_weight := f32(0.0)
		if weight_val, has_weight := fields["height_weight"]; has_weight && weight_val != nil {
			weight_num, ok_weight := json_number(weight_val)
			if !ok_weight || weight_num < 0 {
				fatal("{}: 'height_weight' deve ser numérico >= 0", context_label)
			}
			height_weight = f32(weight_num)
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
			packed_structures          = packed_structures,
			generator_type_id          = 0,
			custom_params_size         = custom_params_size,
			custom_params_address      = custom_params_offset,
			altura_ideal               = ideal_height,
			peso_altura                = height_weight,
			cave_depth_range           = cave_depth_range,
		}
	}

	biome_structures_slice: []vpack.BiomeStructureEntry = nil
	if len(biome_structures) > 0 {
		biome_structures_slice = biome_structures[:]
	} else {
		delete(biome_structures)
	}

	biome_custom_params_slice: []u8 = nil
	if len(biome_custom_params) > 0 {
		biome_custom_params_slice = biome_custom_params[:]
	} else {
		delete(biome_custom_params)
	}

	return biomes, layers[:], biome_structures_slice, biome_generators, biome_custom_params_slice, biome_names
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
		case "collision_shape":
			shape_str, ok := field.(string)
			if !ok do fatal("{}: 'physics.collision_shape' deve ser string", context_label)
			switch shape_str {
			case "none":
				definition.flags &= ~u32(vpack.PHYSICS_FLAG_BLOCKING | vpack.PHYSICS_FLAG_SUBVOXEL_EXACT | vpack.PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB)
			case "bounding_box":
				definition.flags |= vpack.PHYSICS_FLAG_BLOCKING
				definition.flags &= ~u32(vpack.PHYSICS_FLAG_SUBVOXEL_EXACT | vpack.PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB)
			case "tight_aabb":
				definition.flags |= vpack.PHYSICS_FLAG_BLOCKING | vpack.PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB
				definition.flags &= ~u32(vpack.PHYSICS_FLAG_SUBVOXEL_EXACT)
			case "exact":
				definition.flags |= vpack.PHYSICS_FLAG_BLOCKING | vpack.PHYSICS_FLAG_SUBVOXEL_EXACT
				definition.flags &= ~u32(vpack.PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB)
			case:
				fatal("{}: 'physics.collision_shape' inválido '{}'", context_label, shape_str)
			}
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
		case "dynamic":
			_, ok := field.(bool)
			if !ok do fatal("{}: 'dynamic' deve ser booleano", context_label)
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

parse_fluid_definition :: proc(fields: json.Object) -> vpack.FluidDefinition {
	def: vpack.FluidDefinition
	def.absorption_rgb = fluid_json_vec3(fields, "absorption_rgb", [3]f32{0.42, 0.14, 0.06})
	tint := fluid_json_vec3(fields, "scattering_tint", [3]f32{0.06, 0.24, 0.34})
	alpha := fluid_json_f32(fields, "alpha", 0.78)
	def.scattering_tint_and_alpha = [4]f32{tint[0], tint[1], tint[2], alpha}
	def.viscosity = fluid_json_f32(fields, "viscosity", 0.05)
	def.density = fluid_json_f32(fields, "density", 1000.0)
	def.flow_drag = fluid_json_f32(fields, "flow_drag", 0.35)
	def.roughness = fluid_json_f32(fields, "roughness", 0.04)
	def.ior = fluid_json_f32(fields, "ior", 1.333)
	def.emission_rgb = fluid_json_vec3(fields, "emission_rgb", [3]f32{0.0, 0.0, 0.0})
	flags: u32 = 0
	if fluid_json_bool(fields, "ocean_default", false) do flags |= vpack.FLUID_FLAG_OCEAN_DEFAULT
	if fluid_json_bool(fields, "extinguish_fire", false) do flags |= vpack.FLUID_FLAG_EXTINGUISH_FIRE
	if fluid_json_bool(fields, "damaging", false) do flags |= vpack.FLUID_FLAG_DAMAGING
	if fluid_json_bool(fields, "wave_animation", false) do flags |= vpack.FLUID_FLAG_WAVE_ANIMATION
	def.flags = flags
	return def
}

@(private="file")
fluid_json_f32 :: proc(fields: json.Object, key: string, default_val: f32) -> f32 {
	if val, ok := fields[key]; ok {
		if num, ok_num := val.(json.Float); ok_num do return f32(num)
		if num, ok_num := val.(json.Integer); ok_num do return f32(num)
	}
	return default_val
}

@(private="file")
fluid_json_bool :: proc(fields: json.Object, key: string, default_val: bool) -> bool {
	if val, ok := fields[key]; ok {
		if b, ok_b := val.(bool); ok_b do return b
	}
	return default_val
}

@(private="file")
fluid_json_vec3 :: proc(fields: json.Object, key: string, default_val: [3]f32) -> [3]f32 {
	if val, ok := fields[key]; ok {
		if arr, ok_arr := val.(json.Array); ok_arr && len(arr) == 3 {
			out := default_val
			for i in 0 ..< 3 {
				if num, ok_num := arr[i].(json.Float); ok_num do out[i] = f32(num)
				if num, ok_num := arr[i].(json.Integer); ok_num do out[i] = f32(num)
			}
			return out
		}
	}
	return default_val
}
