use std::collections::HashMap;
use std::f32::consts::PI;

use serde_json::{Map, Value};
use vox_vpack::noise_graph::{CompiledNoiseGraphs, NoiseGraphDocument, compile_noise_graphs};
use vox_vpack::ores::{CompiledOreRules, OreCatalog};
use vox_vpack::{
    BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME, BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER,
    BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT, BLOCK_DEFINITION_FLAG_CAST_SHADOWS,
    BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK, BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER,
    BLOCK_DEFINITION_FLAG_FOLIAGE_SCATTER, BLOCK_DEFINITION_FLAG_FOLIAGE_SOFT_LIGHT,
    BLOCK_DEFINITION_FLAG_FOLIAGE_TUFTS,
    BLOCK_DEFINITION_FLAG_NON_SOLID, BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL,
    BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES, BLOCK_DEFINITION_FLAG_SUBVOXEL,
    BLOCK_DEFINITION_FLAG_TRANSLUCENT, BLOCK_DEFINITION_FLAG_TRANSPARENT,
    BLOCK_WIND_STYLE_SHIFT, BlockBehaviorDefinition, BlockDefinition, FLUID_FLAG_DAMAGING,
    FLUID_FLAG_EXTINGUISH_FIRE, FLUID_FLAG_OCEAN_DEFAULT, FLUID_FLAG_WAVE_ANIMATION,
    FluidDefinition, LIGHT_FLAG_AURA_BOX, LIGHT_FLAG_CAST_SHADOWS, LIGHT_FLAG_FLICKER,
    LIGHT_FLAG_LOCAL_ROTATION, LIGHT_TYPE_AURA, LIGHT_TYPE_DIRECTIONAL, LIGHT_TYPE_POINT,
    LIGHT_TYPE_SPOT, LightEmitterDefinition, NOISE_GRAPH_INVALID_ID, PHYSICS_DEFAULT_FRICTION,
    PHYSICS_DEFAULT_RESTITUTION, PHYSICS_FLAG_BLOCKING, PHYSICS_FLAG_HITTABLE,
    PHYSICS_FLAG_SUBVOXEL_EXACT, PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB, PhysicsDefinition,
    StructureDefinition, StructurePaletteEntry, StructureParam, TEMPLATE_FLAG_FULL_CUBE,
    TEMPLATE_FLAG_VMESH, VpackBiomeProperties, VpackBlockRule, VpackBlockTag, VpackBlockbenchModel,
    VpackData, VpackEcsWasmModule, VpackMobRig, VpackMobSpecies, VpackMobTag, VpackModInfo,
    VpackOreRule, VpackParticleEffect, VpackStructureProperties, VpackStructureTag, VpackUiFont,
    VpackUiPatch, VpackUiScreen, VpackUiStyle, VpackUiTexture, VpackVegetationRule,
    VpackWasmModule, VpackWfcRules, VpackWorldTicker, VpackWorldgenConfig, VpackWorldgenGraph,
    VpackWorldgenModule,
};

use crate::audio::{AudioResourceNames, build_audio};
use crate::builder_assets::{
    BuilderState, TEXTURE_FACE_TO_SLOT, build_texture_mip_chain, resolve_and_append_mesh,
    resolve_and_decode_texture_layer, resolve_texture_faces,
};
use crate::builder_world::{
    MAX_STRUCTURE_EXTENT_XZ, STRUCTURE_KIND_WFC, build_biomes, build_cave_config_json,
    build_structures, build_underground_biomes_json, count_surface_biomes, json_number,
    validate_built_structures_and_biomes,
};
use crate::prefabs::build_entity_prefabs;
use crate::resolver::{EMPTY_FLUID_NAME, ResolvedPack, StringPair};

const BIOME_TINT_KIND_GRASS: u32 = 1;
const BIOME_TINT_KIND_FOLIAGE: u32 = 2;
const BIOME_TINT_FACE_SHIFT: u32 = 8;
const BLOCK_WIND_STYLE_BLADE: u32 = 1;
const BLOCK_WIND_STYLE_LEAVES: u32 = 2;
const BLOCK_WIND_STYLE_HANGING: u32 = 3;
const BLOCK_WIND_STRENGTH_SHIFT: u32 = 4;
const BLOCK_WIND_STRENGTH_MAXIMUM: u32 = 15;

pub(crate) struct BuiltStructures {
    pub(crate) definitions: Vec<StructureDefinition>,
    pub(crate) names: Vec<String>,
    pub(crate) handlers: Vec<String>,
    pub(crate) voxels: Vec<u32>,
    pub(crate) palette_entries: Vec<StructurePaletteEntry>,
    pub(crate) params: Vec<StructureParam>,
    pub(crate) index_by_name: HashMap<String, u32>,
    pub(crate) wfc_rules: Vec<VpackWfcRules>,
    pub(crate) properties: Vec<(String, String)>,
}

pub(crate) fn build_vpack_data(
    resolved: &mut ResolvedPack,
    max_mip_levels: u32,
) -> Result<VpackData, String> {
    let mut state = BuilderState::new();

    let mut fluid_names = Vec::with_capacity(resolved.fluids.len() + 1);
    let mut fluid_definitions = Vec::with_capacity(resolved.fluids.len() + 1);
    fluid_names.push(EMPTY_FLUID_NAME.to_string());
    fluid_definitions.push(FluidDefinition::default());
    for canonical_name in resolved.fluid_id_order.iter().skip(1) {
        fluid_names.push(canonical_name.clone());
        if canonical_name.is_empty() {
            fluid_definitions.push(FluidDefinition::default());
        } else {
            fluid_definitions.push(parse_fluid_definition(&resolved.fluids[canonical_name].fields));
        }
    }

    for (canonical_name, emitter_entry) in &resolved.emitters {
        let definition =
            parse_light_object(&format!("emitter '{canonical_name}'"), &emitter_entry.fields)?;
        let emitter_index = state.emitters.len() as u32;
        state.emitters.push(definition);
        state
            .emitter_cache
            .insert(canonical_name.clone(), emitter_index);
    }

    let block_count = resolved.block_id_order.len();
    let mut block_names = vec![String::new(); block_count];
    let mut block_registry = vec![BlockDefinition::default(); block_count];
    let mut block_physics = vec![PhysicsDefinition::default(); block_count];
    let mut block_behaviors = vec![BlockBehaviorDefinition::default(); block_count];
    if block_count > 0 {
        block_names[0] = "core:air".to_string();
    }

    for block_id in 1..block_count {
        let block_idx = resolved.block_id_order[block_id];
        if block_idx < 0 {
            continue;
        }
        let block_entry = resolved.blocks[block_idx as usize].clone();
        let context_label = format!("bloco '{}'", block_entry.canonical_name);
        let fields = &block_entry.fields;

        let is_subvoxel = match fields.get("subvoxel") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'subvoxel' deve ser booleano"))?,
            None => false,
        };

        let template_index = if is_subvoxel {
            if fields.contains_key("mesh") {
                return Err(format!(
                    "{context_label}: bloco subvoxel não usa 'mesh' estático"
                ));
            }
            0
        } else {
            let mesh_value = fields
                .get("mesh")
                .ok_or_else(|| format!("{context_label}: campo 'mesh' obrigatório"))?;
            resolve_and_append_mesh(&mut state, resolved, &context_label, mesh_value)?
        };

        let albedo_faces = if is_subvoxel && !fields.contains_key("texture") {
            [0; 6]
        } else {
            let texture_value = fields
                .get("texture")
                .ok_or_else(|| format!("{context_label}: campo 'texture' obrigatório"))?;
            resolve_texture_faces(&mut state, resolved, &context_label, texture_value)?
        };

        let mut transparent = match fields.get("transparent") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'transparent' deve ser booleano"))?,
            None => false,
        };
        let translucent = match fields.get("translucent") {
            Some(value) => value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'translucent' deve ser booleano"))?,
            None => false,
        };
        if translucent {
            transparent = true;
        }

        let mut flags = if transparent {
            BLOCK_DEFINITION_FLAG_TRANSPARENT
        } else {
            0
        };
        if translucent {
            flags |= BLOCK_DEFINITION_FLAG_TRANSLUCENT;
        }
        if let Some(value) = fields.get("cast_shadows") {
            let cast_shadows = value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'cast_shadows' deve ser booleano"))?;
            if cast_shadows {
                flags |= BLOCK_DEFINITION_FLAG_CAST_SHADOWS;
            }
        }

        let mut solid_explicit = false;
        let mut solid_value = true;
        if let Some(value) = fields.get("solid") {
            solid_value = value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'solid' deve ser booleano"))?;
            solid_explicit = true;
            if !solid_value {
                flags |= BLOCK_DEFINITION_FLAG_NON_SOLID;
            }
        }

        let mut cull_neighbors = !transparent && solid_value;
        if let Some(value) = fields.get("cull_neighbors") {
            cull_neighbors = value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'cull_neighbors' deve ser booleano"))?;
        }
        if transparent && !solid_value {
            cull_neighbors = false;
        }
        if !cull_neighbors && solid_value {
            flags |= BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL;
        }
        if let Some(value) = fields.get("render_inner_faces") {
            let inner = value.as_bool().ok_or_else(|| {
                format!("{context_label}: 'render_inner_faces' deve ser booleano")
            })?;
            if inner {
                flags |= BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES;
            }
        }
        if let Some(value) = fields.get("cull_same_block") {
            let same = value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'cull_same_block' deve ser booleano"))?;
            if same {
                flags |= BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK;
            }
        }

        let template_info = state.templates[template_index as usize];
        let is_vmesh = (template_info.flags & TEMPLATE_FLAG_VMESH) != 0;
        let is_full_cube = (template_info.flags & TEMPLATE_FLAG_FULL_CUBE) != 0;
        if is_subvoxel {
            flags |= BLOCK_DEFINITION_FLAG_SUBVOXEL | BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL;
            if !solid_explicit {
                flags |= BLOCK_DEFINITION_FLAG_NON_SOLID;
                solid_value = false;
            }
        } else if is_vmesh && !is_full_cube && !solid_explicit {
            flags |= BLOCK_DEFINITION_FLAG_NON_SOLID;
            solid_value = false;
        }

        flags |= parse_block_foliage(&context_label, fields, is_full_cube)?;

        let emission_color = parse_emission_color(&context_label, fields.get("emission"))?;

        let mut emitter_def_index = 0u32;
        let mut dynamic_light_requested = false;
        if let Some(dyn_val) = fields.get("dynamic_light").filter(|value| !value.is_null()) {
            dynamic_light_requested = dyn_val
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'dynamic_light' deve ser booleano"))?;
        }
        if let Some(light_val) = fields.get("light").filter(|value| !value.is_null()) {
            if let Some(light_name) = light_val.as_str() {
                emitter_def_index = *state.emitter_cache.get(light_name).ok_or_else(|| {
                    format!("{context_label}: emissor '{light_name}' não encontrado")
                })?;
            } else if let Some(light_object) = light_val.as_object() {
                if let Some(dyn_val) = light_object
                    .get("dynamic")
                    .filter(|value| !value.is_null())
                {
                    let flag = dyn_val.as_bool().ok_or_else(|| {
                        format!("{context_label}: 'light.dynamic' deve ser booleano")
                    })?;
                    if flag {
                        dynamic_light_requested = true;
                    }
                }
                let definition =
                    parse_light_object(&format!("{context_label}.light"), light_object)?;
                emitter_def_index = state.emitters.len() as u32;
                state.emitters.push(definition);
            } else {
                return Err(format!(
                    "{context_label}: campo 'light' deve ser string ou objeto"
                ));
            }
        }
        if dynamic_light_requested && emitter_def_index != 0 {
            flags |= BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER;
        }

        let mut behavior_def = BlockBehaviorDefinition {
            depleted_block_id: BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME,
            ..BlockBehaviorDefinition::default()
        };
        if let Some(fuel_val) = fields.get("fuel").filter(|value| !value.is_null()) {
            let fuel_object = fuel_val
                .as_object()
                .ok_or_else(|| format!("{context_label}: campo 'fuel' deve ser objeto"))?;
            let capacity = fuel_object
                .get("capacity")
                .and_then(json_number)
                .filter(|value| *value > 0.0)
                .ok_or_else(|| {
                    format!("{context_label}: 'fuel.capacity' deve ser numero positivo")
                })? as f32;
            let burn_rate = fuel_object
                .get("burn_rate_per_tick")
                .and_then(json_number)
                .filter(|value| *value > 0.0)
                .ok_or_else(|| {
                    format!("{context_label}: 'fuel.burn_rate_per_tick' deve ser numero positivo")
                })? as f32;
            let modulate_light = match fuel_object.get("modulate_light") {
                Some(value) => value.as_bool().ok_or_else(|| {
                    format!("{context_label}: 'fuel.modulate_light' deve ser booleano")
                })?,
                None => true,
            };
            let low_fuel_threshold = match fuel_object.get("low_fuel_threshold") {
                Some(value) => json_number(value).ok_or_else(|| {
                    format!("{context_label}: 'fuel.low_fuel_threshold' deve ser numero")
                })? as f32,
                None => 0.25,
            }
            .clamp(0.0, 1.0);
            let min_light_scale = match fuel_object.get("min_light_scale") {
                Some(value) => json_number(value).ok_or_else(|| {
                    format!("{context_label}: 'fuel.min_light_scale' deve ser numero")
                })? as f32,
                None => 0.2,
            }
            .clamp(0.0, 1.0);
            let mut tick_period = 30u32;
            if let Some(value) = fuel_object.get("tick_period") {
                let parsed = json_number(value).ok_or_else(|| {
                    format!("{context_label}: 'fuel.tick_period' deve ser numero")
                })?;
                if parsed >= 1.0 {
                    tick_period = parsed as u32;
                }
            }
            let mut depleted_block_id = BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME;
            if let Some(dep_val) = fuel_object
                .get("depleted_block")
                .filter(|value| !value.is_null())
            {
                let dep_str = dep_val.as_str().ok_or_else(|| {
                    format!("{context_label}: 'fuel.depleted_block' deve ser string")
                })?;
                if dep_str == "air" || dep_str == "core:air" {
                    depleted_block_id = 0;
                } else if !dep_str.is_empty() {
                    let target_name = if dep_str.contains(':') {
                        dep_str.to_string()
                    } else if let Some((namespace, _)) = block_entry.canonical_name.split_once(':')
                    {
                        format!("{namespace}:{dep_str}")
                    } else {
                        dep_str.to_string()
                    };
                    let &dep_idx = resolved.block_index.get(&target_name).ok_or_else(|| {
                        format!(
                            "{context_label}: fuel.depleted_block '{target_name}' não encontrado"
                        )
                    })?;
                    depleted_block_id = resolved.blocks[dep_idx].assigned_id;
                }
            }
            let mut behavior_flags = BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER;
            if modulate_light && emitter_def_index != 0 {
                behavior_flags |= BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT;
                flags |= BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER;
            }
            behavior_def = BlockBehaviorDefinition {
                flags: behavior_flags,
                fuel_capacity: capacity,
                fuel_burn_rate_per_tick: burn_rate,
                depleted_block_id,
                tick_period,
                min_light_scale,
                low_fuel_threshold,
                reserved: 0,
            };
        }
        block_behaviors[block_id] = behavior_def;

        let base_roughness = match fields.get("roughness") {
            Some(value) => json_number(value)
                .ok_or_else(|| format!("{context_label}: 'roughness' deve ser numero"))?
                as f32,
            None => 0.85,
        }
        .clamp(0.04, 1.0);
        let base_metallic = match fields.get("metallic") {
            Some(value) => json_number(value)
                .ok_or_else(|| format!("{context_label}: 'metallic' deve ser numero"))?
                as f32,
            None => 0.0,
        }
        .clamp(0.0, 1.0);
        let base_opacity = match fields.get("opacity") {
            Some(value) => json_number(value)
                .ok_or_else(|| format!("{context_label}: 'opacity' deve ser numero"))?
                as f32,
            None => 1.0,
        }
        .clamp(0.0, 1.0);
        let volume_absorption = match fields.get("absorption") {
            Some(value) => json_number(value)
                .ok_or_else(|| format!("{context_label}: 'absorption' deve ser numero"))?
                as f32,
            None => 0.0,
        }
        .clamp(0.0, 16.0);

        let (biome_tint, biome_tint_mask) =
            parse_block_biome_tint(&mut state, resolved, &context_label, fields)?;
        let wind_bits = parse_block_wind(&context_label, fields)?;

        block_registry[block_id] = BlockDefinition {
            mesh_template_index: template_index,
            pbr_texture_index: 0,
            flags,
            albedo_faces,
            rotation: 0,
            emitter_def_index,
            base_opacity,
            emission_color,
            base_roughness,
            base_metallic,
            volume_absorption,
            biome_tint: biome_tint | wind_bits,
            biome_tint_mask,
        };
        block_names[block_id] = block_entry.canonical_name.clone();

        if let Some(tags_arr) = fields.get("tags").and_then(Value::as_array) {
            for tag_item in tags_arr {
                if let Some(tag_str) = tag_item.as_str().filter(|value| !value.is_empty()) {
                    resolved.block_tags.push(StringPair {
                        key: tag_str.to_string(),
                        value: block_entry.canonical_name.clone(),
                    });
                }
            }
        }
        extract_block_rule_json(resolved, &block_entry.canonical_name, fields)?;

        let mut default_physics_flags = PHYSICS_FLAG_HITTABLE;
        if solid_value {
            default_physics_flags |= PHYSICS_FLAG_BLOCKING;
        }
        block_physics[block_id] =
            parse_physics_object(&context_label, fields.get("physics"), default_physics_flags)?;
    }

    let mut built_structures = build_structures(resolved)?;
    let built_biomes = build_biomes(resolved, &built_structures.index_by_name)?;
    let mut biome_globals = resolved.worldgen;
    biome_globals.num_biomas = count_surface_biomes(&built_biomes.definitions)?;
    biome_globals.num_camadas_total = built_biomes.layers.len() as u32;

    validate_built_structures_and_biomes(
        &built_structures.definitions,
        &built_structures.voxels,
        &built_structures.palette_entries,
        &built_structures.params,
        &built_biomes.definitions,
        &built_biomes.structures,
    )?;

    let vegetation_rules = build_vegetation_rules(resolved, &built_structures)?;
    let biome_properties = build_biome_properties(resolved)?;
    let particle_effects = build_particle_effects(&mut state, resolved)?;
    let texture_mip_chain = build_texture_mip_chain(&state, max_mip_levels)?;

    let mods = resolved
        .mods
        .iter()
        .map(|(mod_id, mod_version)| VpackModInfo {
            mod_id: mod_id.clone(),
            mod_version: mod_version.clone(),
        })
        .collect();

    let mut sorted_wasm_names: Vec<&str> = resolved
        .wasm_modules
        .iter()
        .map(|entry| entry.canonical_name.as_str())
        .collect();
    sorted_wasm_names.sort();
    let wasm_modules = sorted_wasm_names
        .into_iter()
        .map(|canonical_name| {
            let entry = &resolved.wasm_modules[resolved.wasm_index[canonical_name]];
            VpackWasmModule {
                handler_name: entry.canonical_name.clone(),
                wasm_bytes: entry.wasm_bytes.clone(),
            }
        })
        .collect();

    let mut sorted_wg_names: Vec<&str> = resolved
        .worldgen_modules
        .iter()
        .map(|entry| entry.module_name.as_str())
        .collect();
    sorted_wg_names.sort();
    let worldgen_modules = sorted_wg_names
        .into_iter()
        .map(|module_name| {
            let entry = &resolved.worldgen_modules[resolved.worldgen_module_index[module_name]];
            VpackWorldgenModule {
                module_name: entry.module_name.clone(),
                slang_source: entry.slang_source.clone(),
            }
        })
        .collect();

    let mut sorted_graph_names: Vec<&str> = resolved
        .worldgen_graphs
        .iter()
        .map(|entry| entry.graph_name.as_str())
        .collect();
    sorted_graph_names.sort();
    let mut graph_id_by_name = HashMap::new();
    let worldgen_graphs: Vec<VpackWorldgenGraph> = sorted_graph_names
        .into_iter()
        .enumerate()
        .map(|(index, graph_name)| {
            let entry = &resolved.worldgen_graphs[resolved.worldgen_graph_index[graph_name]];
            graph_id_by_name.insert(graph_name.to_string(), index as u32);
            VpackWorldgenGraph {
                graph_name: entry.graph_name.clone(),
                json_source: entry.json_source.clone(),
            }
        })
        .collect();

    biome_globals.num_graphs = worldgen_graphs.len() as u32;
    biome_globals.terrain_graph_id =
        resolve_graph_id(&graph_id_by_name, "terrain_graph", &resolved.worldgen_terrain_graph)?;
    biome_globals.erosion_graph_id =
        resolve_graph_id(&graph_id_by_name, "erosion_graph", &resolved.worldgen_erosion_graph)?;
    biome_globals.temperature_graph_id = resolve_graph_id(
        &graph_id_by_name,
        "temperature_graph",
        &resolved.worldgen_temperature_graph,
    )?;
    biome_globals.humidity_graph_id = resolve_graph_id(
        &graph_id_by_name,
        "humidity_graph",
        &resolved.worldgen_humidity_graph,
    )?;

    let ecs_wasm_modules = resolved
        .ecs_wasm_modules
        .iter()
        .map(|entry| VpackEcsWasmModule {
            mod_id: entry.mod_id.clone(),
            module_name: entry.module_name.clone(),
            wasm_bytes: entry.wasm_bytes.clone(),
        })
        .collect();

    let entity_prefabs =
        build_entity_prefabs(resolved, &mut block_registry, &mut built_structures)?;
    validate_and_normalize_mob_spawns(resolved)?;
    collect_mob_and_structure_tags_and_tickers(resolved)?;

    let block_tags: Vec<VpackBlockTag> = resolved
        .block_tags
        .iter()
        .map(|pair| VpackBlockTag {
            tag_name: pair.key.clone(),
            block_name: pair.value.clone(),
        })
        .collect();
    let compiled_graphs = compile_pack_noise_graphs(&worldgen_graphs)?;
    let cave_config_json = build_cave_config_json(resolved, &compiled_graphs)?;
    let underground_biomes_json = build_underground_biomes_json(
        resolved,
        &built_biomes,
        biome_globals.num_biomas,
        &compiled_graphs,
    )?;
    let ore_rules = build_ore_rules(resolved, &block_names, &block_tags, &built_biomes.names)?;

    let structure_properties: Vec<VpackStructureProperties> = built_structures
        .properties
        .into_iter()
        .map(|(name, json_source)| VpackStructureProperties { name, json_source })
        .collect();
    let audio = build_audio(
        resolved,
        &AudioResourceNames {
            blocks: &block_names,
            block_tags: &block_tags,
            fluids: &fluid_names,
            biomes: &built_biomes.names,
            structures: &built_structures.names,
        },
        &structure_properties,
    )?;

    Ok(VpackData {
        mods,
        block_names,
        block_registry,
        block_physics,
        block_behaviors,
        block_tags,
        mob_species: resolved
            .mob_species
            .iter()
            .map(|pair| VpackMobSpecies {
                species_name: pair.key.clone(),
                json_source: pair.value.clone(),
            })
            .collect(),
        mob_rigs: resolved
            .mob_rigs
            .iter()
            .map(|pair| VpackMobRig {
                rig_name: pair.key.clone(),
                json_source: pair.value.clone(),
            })
            .collect(),
        blockbench_models: resolved
            .blockbench_models
            .iter()
            .map(|pair| VpackBlockbenchModel {
                model_name: pair.key.clone(),
                json_source: pair.value.clone(),
            })
            .collect(),
        mesh_templates: state.templates,
        heavy_templates: state.heavy_templates,
        template_meshlets: state.meshlets,
        template_vertices: state.vertices,
        template_colors: state.colors,
        template_triangles: state.triangles,
        template_uvs: state.uvs,
        sparse_descriptors: state.sparse_descriptors,
        sparse_bitmasks: state.sparse_bitmasks,
        sparse_palettes: state.sparse_palettes,
        sparse_colors: state.sparse_colors,
        emitter_definitions: state.emitters,
        biome_globals,
        biome_definitions: built_biomes.definitions,
        biome_noise_layers: built_biomes.layers,
        texture_mip_chain,
        structure_definitions: built_structures.definitions,
        structure_names: built_structures.names,
        structure_handlers: built_structures.handlers,
        structure_voxels: built_structures.voxels,
        structure_palette_entries: built_structures.palette_entries,
        structure_params: built_structures.params,
        biome_structures: built_biomes.structures,
        wasm_modules,
        worldgen_modules,
        worldgen_config: VpackWorldgenConfig {
            pipeline_name: resolved.worldgen_pipeline.clone(),
            default_biome_generator: resolved.worldgen_default_biome_generator.clone(),
        },
        biome_generators: built_biomes.generators,
        biome_names: built_biomes.names,
        biome_custom_params: built_biomes.custom_params,
        worldgen_graphs,
        ecs_wasm_modules,
        entity_prefabs,
        mob_tags: resolved
            .mob_tags
            .iter()
            .map(|pair| VpackMobTag {
                tag_name: pair.key.clone(),
                species_name: pair.value.clone(),
            })
            .collect(),
        structure_tags: resolved
            .structure_tags
            .iter()
            .map(|pair| VpackStructureTag {
                tag_name: pair.key.clone(),
                structure_name: pair.value.clone(),
            })
            .collect(),
        block_rules: resolved
            .block_rules
            .iter()
            .map(|pair| VpackBlockRule {
                block_name: pair.key.clone(),
                json_source: pair.value.clone(),
            })
            .collect(),
        world_tickers: resolved
            .world_tickers
            .iter()
            .map(|pair| VpackWorldTicker {
                ticker_name: pair.key.clone(),
                json_source: pair.value.clone(),
            })
            .collect(),
        wfc_rules: built_structures.wfc_rules,
        vegetation_rules,
        biome_properties,
        particle_effects,
        structure_properties,
        ui_screens: resolved
            .ui_screens
            .iter()
            .map(|pair| VpackUiScreen {
                name: pair.key.clone(),
                json_source: pair.value.clone(),
            })
            .collect(),
        ui_styles: resolved
            .ui_styles
            .iter()
            .map(|pair| VpackUiStyle {
                name: pair.key.clone(),
                json_source: pair.value.clone(),
            })
            .collect(),
        ui_patches: resolved
            .ui_patches
            .iter()
            .map(|pair| VpackUiPatch {
                name: pair.key.clone(),
                json_source: pair.value.clone(),
            })
            .collect(),
        ui_textures: resolved
            .ui_textures
            .iter()
            .map(|entry| VpackUiTexture {
                name: entry.name.clone(),
                png_bytes: entry.data.clone(),
            })
            .collect(),
        ui_fonts: resolved
            .ui_fonts
            .iter()
            .map(|entry| VpackUiFont {
                name: entry.name.clone(),
                font_bytes: entry.data.clone(),
            })
            .collect(),
        fluid_names,
        fluid_definitions,
        cave_config_json,
        underground_biomes_json,
        ore_rules,
        audio,
    })
}

fn compile_pack_noise_graphs(
    worldgen_graphs: &[VpackWorldgenGraph],
) -> Result<CompiledNoiseGraphs, String> {
    if worldgen_graphs.is_empty() {
        return Ok(CompiledNoiseGraphs::default());
    }
    let mut documents = Vec::with_capacity(worldgen_graphs.len());
    for graph in worldgen_graphs {
        let mut document: NoiseGraphDocument =
            serde_json::from_str(&graph.json_source).map_err(|error| {
                format!(
                    "worldgen.graphs '{}': JSON inválido ({error})",
                    graph.graph_name
                )
            })?;
        document.id = graph.graph_name.clone();
        documents.push(document);
    }
    compile_noise_graphs(&documents).map_err(|error| format!("worldgen.graphs: {error}"))
}

fn build_ore_rules(
    resolved: &ResolvedPack,
    block_names: &[String],
    block_tags: &[VpackBlockTag],
    biome_names: &[String],
) -> Result<Vec<VpackOreRule>, String> {
    if resolved.ores.is_empty() {
        return Ok(Vec::new());
    }
    let mut ordered: Vec<(i32, &str)> = resolved
        .ores
        .iter()
        .map(|entry| {
            let priority = entry
                .fields
                .get("priority")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            (priority, entry.canonical_name.as_str())
        })
        .collect();
    ordered.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(right.1)));

    let mut rules = Vec::with_capacity(ordered.len());
    for (_, canonical_name) in ordered {
        let entry = &resolved.ores[resolved.ore_index[canonical_name]];
        let context_label = format!("regra de minério '{canonical_name}'");
        let mut fields = Map::new();
        for (key, value) in &entry.fields {
            if !value.is_null() {
                fields.insert(key.clone(), value.clone());
            }
        }
        fields.insert("name".to_string(), Value::String(canonical_name.to_string()));
        let encoded = serde_json::to_string(&Value::Object(fields))
            .map_err(|error| format!("{context_label}: falha ao gravar as regras ({error})"))?;
        rules.push(VpackOreRule {
            ore_name: canonical_name.to_string(),
            json_source: encoded,
        });
    }

    let catalog = OreCatalog {
        block_names,
        block_tags,
        biome_names,
    };
    CompiledOreRules::compile(&rules, &catalog).map_err(|error| error.to_string())?;
    Ok(rules)
}

fn resolve_graph_id(
    graph_id_by_name: &HashMap<String, u32>,
    label: &str,
    graph_name: &str,
) -> Result<u32, String> {
    if graph_name.is_empty() {
        return Ok(NOISE_GRAPH_INVALID_ID);
    }
    graph_id_by_name
        .get(graph_name)
        .copied()
        .ok_or_else(|| format!("worldgen.{label}: grafo '{graph_name}' não encontrado nos mods carregados"))
}

fn build_vegetation_rules(
    resolved: &ResolvedPack,
    built_structures: &BuiltStructures,
) -> Result<Vec<VpackVegetationRule>, String> {
    if resolved.vegetation.is_empty() {
        return Ok(Vec::new());
    }
    let mut sorted_names: Vec<&str> = resolved
        .vegetation
        .iter()
        .map(|entry| entry.canonical_name.as_str())
        .collect();
    sorted_names.sort();

    let mut rules = Vec::with_capacity(sorted_names.len());
    for canonical_name in sorted_names {
        let entry = &resolved.vegetation[resolved.vegetation_index[canonical_name]];
        let context_label = format!("espécie de vegetação '{canonical_name}'");
        let mut fields = Map::new();
        for (key, value) in &entry.fields {
            if !value.is_null() {
                fields.insert(key.clone(), value.clone());
            }
        }
        fields.insert("name".to_string(), Value::String(canonical_name.to_string()));

        validate_vegetation_target(resolved, built_structures, &context_label, &fields)?;
        validate_vegetation_layer(resolved, &context_label, &fields)?;
        if let Some(biomes_value) = fields.get("biomes").cloned() {
            fields.insert(
                "biomes".to_string(),
                resolve_vegetation_biomes(resolved, &context_label, &biomes_value)?,
            );
        }
        if let Some(soil_value) = fields.get("soil") {
            validate_vegetation_soil(resolved, &context_label, soil_value)?;
        }
        for relation_field in ["avoid", "near"] {
            if let Some(relation_value) = fields.get(relation_field) {
                validate_vegetation_relations(
                    resolved,
                    &context_label,
                    relation_field,
                    relation_value,
                )?;
            }
        }
        let encoded = serde_json::to_string(&Value::Object(fields))
            .map_err(|error| format!("{context_label}: falha ao gravar as regras ({error})"))?;
        rules.push(VpackVegetationRule {
            species_name: canonical_name.to_string(),
            json_source: encoded,
        });
    }
    Ok(rules)
}

fn validate_vegetation_target(
    resolved: &ResolvedPack,
    built_structures: &BuiltStructures,
    context_label: &str,
    fields: &Map<String, Value>,
) -> Result<(), String> {
    let block_value = fields.get("block");
    let structure_value = fields.get("structure");
    if block_value.is_some() == structure_value.is_some() {
        return Err(format!(
            "{context_label}: deve declarar exatamente um entre 'block' ou 'structure'"
        ));
    }
    if let Some(val) = block_value {
        let block_name = val
            .as_str()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| format!("{context_label}: campo 'block' deve ser string não vazia"))?;
        if !resolved.block_index.contains_key(block_name) {
            return Err(format!("{context_label}: bloco '{block_name}' não encontrado"));
        }
        return Ok(());
    }
    let structure_name = structure_value
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| format!("{context_label}: campo 'structure' deve ser string não vazia"))?;
    let &structure_index = built_structures
        .index_by_name
        .get(structure_name)
        .ok_or_else(|| format!("{context_label}: estrutura '{structure_name}' não encontrada"))?;
    let definition = &built_structures.definitions[structure_index as usize];
    if definition.kind == STRUCTURE_KIND_WFC {
        return Err(format!(
            "{context_label}: estrutura '{structure_name}' do tipo 'wfc' não pode ser usada como vegetação"
        ));
    }
    if definition.size[0] as i32 > MAX_STRUCTURE_EXTENT_XZ
        || definition.size[2] as i32 > MAX_STRUCTURE_EXTENT_XZ
    {
        return Err(format!(
            "{context_label}: estrutura '{structure_name}' tem dimensões {:?} acima do limite horizontal de {MAX_STRUCTURE_EXTENT_XZ}",
            definition.size
        ));
    }
    Ok(())
}

fn validate_vegetation_layer(
    resolved: &ResolvedPack,
    context_label: &str,
    fields: &Map<String, Value>,
) -> Result<(), String> {
    let Some(layer_value) = fields.get("layer") else {
        return Ok(());
    };
    let layer = layer_value.as_str().unwrap_or("");
    match layer {
        "surface" => Ok(()),
        "cave_floor" | "cave_ceiling" | "cave_wall" => {
            if layer != "cave_floor" && fields.contains_key("soil") {
                return Err(format!(
                    "{context_label}: 'soil' não vale para a camada '{layer}'"
                ));
            }
            if fields.contains_key("structure") {
                return Err(format!(
                    "{context_label}: camada '{layer}' aceita apenas 'block'"
                ));
            }
            let block_name = fields.get("block").and_then(Value::as_str).unwrap_or("");
            let is_solid = resolved.blocks[resolved.block_index[block_name]]
                .fields
                .get("solid")
                .and_then(Value::as_bool);
            if is_solid != Some(false) {
                return Err(format!(
                    "{context_label}: a camada '{layer}' exige um bloco com '\"solid\": false'"
                ));
            }
            for unsupported_field in [
                "spacing",
                "avoid",
                "near",
                "slope",
                "temperature",
                "humidity",
                "water_distance",
                "water_depth",
            ] {
                if fields.contains_key(unsupported_field) {
                    return Err(format!(
                        "{context_label}: '{unsupported_field}' não vale para a camada '{layer}'"
                    ));
                }
            }
            Ok(())
        }
        _ => Err(format!(
            "{context_label}: 'layer' deve ser 'surface', 'cave_floor', 'cave_ceiling' ou 'cave_wall'"
        )),
    }
}

fn resolve_vegetation_biomes(
    resolved: &ResolvedPack,
    context_label: &str,
    value: &Value,
) -> Result<Value, String> {
    let biomes_array = value
        .as_array()
        .ok_or_else(|| format!("{context_label}: 'biomes' deve ser array"))?;
    let mut biome_indices = Vec::with_capacity(biomes_array.len());
    for (item_index, item) in biomes_array.iter().enumerate() {
        let biome_name = item
            .as_str()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                format!("{context_label}: 'biomes[{item_index}]' deve ser string não vazia")
            })?;
        let &biome_index = resolved
            .biome_index
            .get(biome_name)
            .ok_or_else(|| format!("{context_label}: bioma '{biome_name}' não encontrado"))?;
        biome_indices.push(Value::from(biome_index as i64));
    }
    Ok(Value::Array(biome_indices))
}

fn validate_vegetation_soil(
    resolved: &ResolvedPack,
    context_label: &str,
    value: &Value,
) -> Result<(), String> {
    let soil_array = value
        .as_array()
        .ok_or_else(|| format!("{context_label}: 'soil' deve ser array"))?;
    for (item_index, item) in soil_array.iter().enumerate() {
        let soil_name = item
            .as_str()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                format!("{context_label}: 'soil[{item_index}]' deve ser string não vazia")
            })?;
        if !soil_name.starts_with('#') && !resolved.block_index.contains_key(soil_name) {
            return Err(format!(
                "{context_label}: bloco de solo '{soil_name}' não encontrado"
            ));
        }
    }
    Ok(())
}

fn validate_vegetation_relations(
    resolved: &ResolvedPack,
    context_label: &str,
    field_name: &str,
    value: &Value,
) -> Result<(), String> {
    let relations = value
        .as_array()
        .ok_or_else(|| format!("{context_label}: '{field_name}' deve ser array"))?;
    for (item_index, item) in relations.iter().enumerate() {
        let relation = item.as_object().ok_or_else(|| {
            format!("{context_label}: '{field_name}[{item_index}]' deve ser objeto")
        })?;
        let species_value = relation.get("species");
        let has_tag = relation.contains_key("tag");
        if species_value.is_some() == has_tag {
            return Err(format!(
                "{context_label}: '{field_name}[{item_index}]' deve declarar exatamente um entre 'species' ou 'tag'"
            ));
        }
        if let Some(value) = species_value {
            let species_name = value
                .as_str()
                .filter(|name| !name.is_empty())
                .ok_or_else(|| {
                    format!(
                        "{context_label}: '{field_name}[{item_index}].species' deve ser string não vazia"
                    )
                })?;
            if !resolved.vegetation_index.contains_key(species_name) {
                return Err(format!(
                    "{context_label}: espécie '{species_name}' citada em '{field_name}' não encontrada"
                ));
            }
        }
    }
    Ok(())
}

fn parse_block_biome_tint(
    state: &mut BuilderState,
    resolved: &ResolvedPack,
    context_label: &str,
    fields: &Map<String, Value>,
) -> Result<(u32, u32), String> {
    let Some(value) = fields.get("biome_tint").filter(|item| !item.is_null()) else {
        return Ok((0, 0));
    };
    let object = value
        .as_object()
        .ok_or_else(|| format!("{context_label}: 'biome_tint' deve ser objeto"))?;
    let kind = match object.get("kind").and_then(Value::as_str).unwrap_or("") {
        "grass" => BIOME_TINT_KIND_GRASS,
        "foliage" => BIOME_TINT_KIND_FOLIAGE,
        _ => {
            return Err(format!(
                "{context_label}: 'biome_tint.kind' deve ser 'grass' ou 'foliage'"
            ));
        }
    };

    let mut face_mask = 0x3Fu32;
    if let Some(faces_value) = object.get("faces").filter(|item| !item.is_null()) {
        let faces = faces_value
            .as_array()
            .filter(|items| !items.is_empty())
            .ok_or_else(|| {
                format!("{context_label}: 'biome_tint.faces' deve ser array não vazio")
            })?;
        face_mask = 0;
        let face_keys = ["top", "bottom", "front", "back", "left", "right"];
        for face_value in faces {
            let face_name = face_value.as_str().ok_or_else(|| {
                format!("{context_label}: 'biome_tint.faces' aceita apenas nomes de face")
            })?;
            match face_name {
                "all" => face_mask = 0x3F,
                "sides" => face_mask |= 0x33,
                _ => {
                    let Some(key_index) = face_keys.iter().position(|key| *key == face_name) else {
                        return Err(format!(
                            "{context_label}: face '{face_name}' desconhecida em 'biome_tint.faces'"
                        ));
                    };
                    face_mask |= 1u32 << TEXTURE_FACE_TO_SLOT[key_index];
                }
            }
        }
    }

    let mut mask = 0u32;
    if let Some(mask_value) = object.get("mask").filter(|item| !item.is_null()) {
        let mask_name = mask_value
            .as_str()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                format!("{context_label}: 'biome_tint.mask' deve ser o nome de uma textura")
            })?;
        mask = resolve_and_decode_texture_layer(state, resolved, context_label, mask_name)? + 1;
    }
    Ok((kind | (face_mask << BIOME_TINT_FACE_SHIFT), mask))
}

fn parse_block_wind(context_label: &str, fields: &Map<String, Value>) -> Result<u32, String> {
    let Some(value) = fields.get("wind").filter(|item| !item.is_null()) else {
        return Ok(pack_block_wind(inferred_wind_style(fields), 1.0));
    };
    let object = value
        .as_object()
        .ok_or_else(|| format!("{context_label}: 'wind' deve ser objeto"))?;
    let style = match object.get("style").and_then(Value::as_str).unwrap_or("") {
        "none" => return Ok(0),
        "blade" => BLOCK_WIND_STYLE_BLADE,
        "leaves" => BLOCK_WIND_STYLE_LEAVES,
        "hanging" => BLOCK_WIND_STYLE_HANGING,
        _ => {
            return Err(format!(
                "{context_label}: 'wind.style' deve ser 'none', 'blade', 'leaves' ou 'hanging'"
            ));
        }
    };
    let strength = if let Some(strength_value) =
        object.get("strength").filter(|item| !item.is_null())
    {
        json_number(strength_value)
            .filter(|number| (0.0..=1.0).contains(number))
            .ok_or_else(|| {
                format!("{context_label}: 'wind.strength' deve ser número entre 0 e 1")
            })?
    } else {
        1.0
    };
    Ok(pack_block_wind(style, strength))
}

fn parse_block_foliage(
    context_label: &str,
    fields: &Map<String, Value>,
    is_full_cube: bool,
) -> Result<u32, String> {
    let Some(value) = fields.get("foliage").filter(|item| !item.is_null()) else {
        return Ok(0);
    };
    let object = value
        .as_object()
        .ok_or_else(|| format!("{context_label}: 'foliage' deve ser objeto"))?;
    let mut flags = 0;
    for (key, item) in object {
        let flag = match key.as_str() {
            "tufts" => BLOCK_DEFINITION_FLAG_FOLIAGE_TUFTS,
            "scatter" => BLOCK_DEFINITION_FLAG_FOLIAGE_SCATTER,
            "soft_light" => BLOCK_DEFINITION_FLAG_FOLIAGE_SOFT_LIGHT,
            _ => {
                return Err(format!(
                    "{context_label}: chave desconhecida 'foliage.{key}' (use 'tufts', 'scatter' ou 'soft_light')"
                ));
            }
        };
        let enabled = item
            .as_bool()
            .ok_or_else(|| format!("{context_label}: 'foliage.{key}' deve ser booleano"))?;
        if enabled {
            flags |= flag;
        }
    }
    let has_tufts = flags & BLOCK_DEFINITION_FLAG_FOLIAGE_TUFTS != 0;
    let renders_inner_faces =
        fields.get("render_inner_faces").and_then(Value::as_bool) == Some(true);
    if has_tufts && (!is_full_cube || renders_inner_faces) {
        return Err(format!(
            "{context_label}: 'foliage.tufts' exige cubo inteiro sem 'render_inner_faces'"
        ));
    }
    if flags & BLOCK_DEFINITION_FLAG_FOLIAGE_SCATTER != 0 && is_full_cube {
        return Err(format!(
            "{context_label}: 'foliage.scatter' não vale para cubo inteiro"
        ));
    }
    Ok(flags)
}

fn inferred_wind_style(fields: &Map<String, Value>) -> u32 {
    let Some(tags) = fields.get("tags").and_then(Value::as_array) else {
        return 0;
    };
    let is_cube = fields.get("mesh").and_then(Value::as_str) == Some("builtin:cube");
    for tag_value in tags {
        match tag_value.as_str().unwrap_or("") {
            "leaves" => return BLOCK_WIND_STYLE_LEAVES,
            "vine" if !is_cube => return BLOCK_WIND_STYLE_HANGING,
            "crop" | "edible_grass" | "flower" | "sapling" | "shrub" | "sprout" if !is_cube => {
                return BLOCK_WIND_STYLE_BLADE;
            }
            _ => {}
        }
    }
    0
}

fn pack_block_wind(style: u32, strength: f64) -> u32 {
    let level = (strength * f64::from(BLOCK_WIND_STRENGTH_MAXIMUM) + 0.5) as u32;
    if style == 0 || level == 0 {
        return 0;
    }
    (style << BLOCK_WIND_STYLE_SHIFT) | (level << BLOCK_WIND_STRENGTH_SHIFT)
}

fn build_biome_properties(resolved: &ResolvedPack) -> Result<Vec<VpackBiomeProperties>, String> {
    let property_keys = ["atmosphere", "particles", "underground"];
    let mut pairs = Vec::with_capacity(resolved.biomes.len());
    for biome_entry in &resolved.biomes {
        let context_label = format!("bioma '{}'", biome_entry.canonical_name);
        validate_particle_emitters(
            resolved,
            &context_label,
            biome_entry.fields.get("particles"),
        )?;
        let mut properties = Map::new();
        for key in property_keys {
            if let Some(value) = biome_entry.fields.get(key).filter(|item| !item.is_null()) {
                properties.insert(key.to_string(), value.clone());
            }
        }
        let encoded = serde_json::to_string(&Value::Object(properties)).map_err(|error| {
            format!("{context_label}: falha ao codificar propriedades: {error}")
        })?;
        pairs.push(VpackBiomeProperties {
            name: biome_entry.canonical_name.clone(),
            json_source: encoded,
        });
    }
    Ok(pairs)
}

fn build_particle_effects(
    state: &mut BuilderState,
    resolved: &ResolvedPack,
) -> Result<Vec<VpackParticleEffect>, String> {
    let mut pairs = Vec::with_capacity(resolved.particles.len());
    for effect in &resolved.particles {
        let context_label = format!("partícula '{}'", effect.canonical_name);
        let texture_name = effect
            .fields
            .get("texture")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| format!("{context_label}: campo 'texture' obrigatório"))?;
        let mut properties = effect.fields.clone();
        let layer = resolve_and_decode_texture_layer(state, resolved, &context_label, texture_name)?;
        properties.insert("texture_layer".to_string(), Value::from(layer));
        let encoded = serde_json::to_string(&Value::Object(properties))
            .map_err(|error| format!("{context_label}: falha ao codificar: {error}"))?;
        pairs.push(VpackParticleEffect {
            name: effect.canonical_name.clone(),
            json_source: encoded,
        });
    }
    Ok(pairs)
}

fn validate_particle_emitters(
    resolved: &ResolvedPack,
    context_label: &str,
    value: Option<&Value>,
) -> Result<(), String> {
    let Some(value) = value.filter(|item| !item.is_null()) else {
        return Ok(());
    };
    let emitters = value
        .as_array()
        .ok_or_else(|| format!("{context_label}: 'particles' deve ser array"))?;
    for (emitter_index, emitter_value) in emitters.iter().enumerate() {
        let emitter = emitter_value
            .as_object()
            .ok_or_else(|| format!("{context_label}: particles[{emitter_index}] deve ser objeto"))?;
        let effect_name = emitter
            .get("effect")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                format!("{context_label}: particles[{emitter_index}] sem campo 'effect'")
            })?;
        if !resolved.particle_index.contains_key(effect_name) {
            return Err(format!(
                "{context_label}: efeito de partícula '{effect_name}' não encontrado"
            ));
        }
    }
    Ok(())
}

fn extract_block_rule_json(
    resolved: &mut ResolvedPack,
    canonical_name: &str,
    fields: &Map<String, Value>,
) -> Result<(), String> {
    let rule_keys = [
        "blast_resistance",
        "placement_rules",
        "support_rules",
        "explosive",
        "random_tickers",
        "particles",
        "overgrows",
    ];
    validate_particle_emitters(
        resolved,
        &format!("bloco '{canonical_name}'"),
        fields.get("particles"),
    )?;
    let mut rule_obj = Map::new();
    for key in rule_keys {
        if let Some(value) = fields.get(key).filter(|item| !item.is_null()) {
            rule_obj.insert(key.to_string(), value.clone());
        }
    }
    if rule_obj.is_empty() {
        return Ok(());
    }
    if let Ok(encoded) = serde_json::to_string(&Value::Object(rule_obj)) {
        resolved.block_rules.push(StringPair {
            key: canonical_name.to_string(),
            value: encoded,
        });
    }
    Ok(())
}

fn validate_and_normalize_mob_spawns(resolved: &mut ResolvedPack) -> Result<(), String> {
    for mob_index in 0..resolved.mob_species.len() {
        let mob_key = resolved.mob_species[mob_index].key.clone();
        let mob_value = resolved.mob_species[mob_index].value.clone();
        let parsed: Value = serde_json::from_str(&mob_value)
            .map_err(|error| format!("mob '{mob_key}': JSON inválido ({error})"))?;
        let mut root_obj = parsed
            .as_object()
            .cloned()
            .ok_or_else(|| format!("mob '{mob_key}': definição deve ser um objeto JSON"))?;
        let Some(spawn_val) = root_obj.get_mut("spawn").filter(|item| !item.is_null()) else {
            continue;
        };
        let spawn_arr = spawn_val
            .as_array_mut()
            .ok_or_else(|| format!("mob '{mob_key}': campo 'spawn' deve ser um array"))?;
        let mod_ns = mob_key.split_once(':').map(|(ns, _)| ns).unwrap_or("core");
        for (rule_idx, item) in spawn_arr.iter_mut().enumerate() {
            let rule_obj = item.as_object_mut().ok_or_else(|| {
                format!("mob '{mob_key}': spawn[{rule_idx}] deve ser um objeto JSON")
            })?;
            for key in rule_obj.keys() {
                if !matches!(
                    key.as_str(),
                    "layer"
                        | "biomes"
                        | "soil"
                        | "altitude"
                        | "water_distance"
                        | "time_of_day"
                        | "group"
                        | "weight"
                        | "max_per_area"
                        | "area_radius"
                ) {
                    return Err(format!(
                        "mob '{mob_key}': spawn[{rule_idx}] possui campo desconhecido '{key}'"
                    ));
                }
            }
            if let Some(layer_val) = rule_obj.get("layer") {
                let layer = layer_val.as_str().unwrap_or("");
                if !matches!(layer, "surface" | "cave" | "water") {
                    return Err(format!(
                        "mob '{mob_key}': spawn[{rule_idx}].layer deve ser 'surface', 'cave' ou 'water'"
                    ));
                }
            }
            if let Some(biomes_val) = rule_obj.get("biomes").filter(|item| !item.is_null()) {
                let biomes_arr = biomes_val.as_array().ok_or_else(|| {
                    format!("mob '{mob_key}': spawn[{rule_idx}].biomes deve ser um array")
                })?;
                let mut normalized = Vec::with_capacity(biomes_arr.len());
                for (b_idx, b_item) in biomes_arr.iter().enumerate() {
                    let b_name = b_item.as_str().filter(|s| !s.is_empty()).ok_or_else(|| {
                        format!(
                            "mob '{mob_key}': spawn[{rule_idx}].biomes[{b_idx}] deve ser string não vazia"
                        )
                    })?;
                    let canonical = if b_name.contains(':') {
                        b_name.to_string()
                    } else {
                        format!("{mod_ns}:{b_name}")
                    };
                    if !resolved.biome_index.contains_key(&canonical) {
                        return Err(format!(
                            "mob '{mob_key}': spawn[{rule_idx}].biomes[{b_idx}]: bioma '{canonical}' não encontrado"
                        ));
                    }
                    normalized.push(Value::String(canonical));
                }
                rule_obj.insert("biomes".to_string(), Value::Array(normalized));
            }
            if let Some(soil_val) = rule_obj.get("soil").filter(|item| !item.is_null()) {
                let soil_arr = soil_val.as_array().ok_or_else(|| {
                    format!("mob '{mob_key}': spawn[{rule_idx}].soil deve ser um array")
                })?;
                let mut normalized = Vec::with_capacity(soil_arr.len());
                for (s_idx, s_item) in soil_arr.iter().enumerate() {
                    let s_name = s_item.as_str().filter(|s| !s.is_empty()).ok_or_else(|| {
                        format!(
                            "mob '{mob_key}': spawn[{rule_idx}].soil[{s_idx}] deve ser string não vazia"
                        )
                    })?;
                    if s_name.starts_with('#') {
                        if s_name.len() == 1 {
                            return Err(format!(
                                "mob '{mob_key}': spawn[{rule_idx}].soil[{s_idx}]: tag vazia"
                            ));
                        }
                        normalized.push(Value::String(s_name.to_string()));
                    } else {
                        let canonical = if s_name.contains(':') {
                            s_name.to_string()
                        } else {
                            format!("{mod_ns}:{s_name}")
                        };
                        if !resolved.block_index.contains_key(&canonical) {
                            return Err(format!(
                                "mob '{mob_key}': spawn[{rule_idx}].soil[{s_idx}]: bloco '{canonical}' não encontrado"
                            ));
                        }
                        normalized.push(Value::String(canonical));
                    }
                }
                rule_obj.insert("soil".to_string(), Value::Array(normalized));
            }
        }
        let encoded = serde_json::to_string(&Value::Object(root_obj)).map_err(|error| {
            format!("mob '{mob_key}': falha ao gravar JSON normalizado ({error})")
        })?;
        resolved.mob_species[mob_index].value = encoded;
    }
    Ok(())
}

fn collect_mob_and_structure_tags_and_tickers(resolved: &mut ResolvedPack) -> Result<(), String> {
    for mob_entry in resolved.mob_species.clone() {
        let Ok(Value::Object(root_obj)) = serde_json::from_str::<Value>(&mob_entry.value) else {
            continue;
        };
        validate_particle_emitters(
            resolved,
            &format!("mob '{}'", mob_entry.key),
            root_obj.get("particles"),
        )?;
        if let Some(tags_arr) = root_obj.get("tags").and_then(Value::as_array) {
            for tag_item in tags_arr {
                if let Some(tag_str) = tag_item.as_str().filter(|value| !value.is_empty()) {
                    resolved.mob_tags.push(StringPair {
                        key: tag_str.to_string(),
                        value: mob_entry.key.clone(),
                    });
                }
            }
        }
        if let Some(tickers_val) = root_obj.get("random_tickers").filter(|item| !item.is_null())
            && let Ok(encoded) = serde_json::to_string(tickers_val)
        {
            resolved.world_tickers.push(StringPair {
                key: format!("mob:{}", mob_entry.key),
                value: encoded,
            });
        }
    }

    for structure_entry in resolved.structures.clone() {
        if let Some(tags_arr) = structure_entry.fields.get("tags").and_then(Value::as_array) {
            for tag_item in tags_arr {
                if let Some(tag_str) = tag_item.as_str().filter(|value| !value.is_empty()) {
                    resolved.structure_tags.push(StringPair {
                        key: tag_str.to_string(),
                        value: structure_entry.canonical_name.clone(),
                    });
                }
            }
        }
        if let Some(tickers_val) = structure_entry
            .fields
            .get("random_tickers")
            .filter(|item| !item.is_null())
            && let Ok(encoded) = serde_json::to_string(tickers_val)
        {
            resolved.world_tickers.push(StringPair {
                key: format!("structure:{}", structure_entry.canonical_name),
                value: encoded,
            });
        }
    }
    Ok(())
}

fn parse_physics_object(
    context_label: &str,
    value: Option<&Value>,
    default_flags: u32,
) -> Result<PhysicsDefinition, String> {
    let mut definition = PhysicsDefinition {
        flags: default_flags,
        friction: PHYSICS_DEFAULT_FRICTION,
        restitution: PHYSICS_DEFAULT_RESTITUTION,
    };
    let Some(value) = value.filter(|item| !item.is_null()) else {
        return Ok(definition);
    };
    let object = value
        .as_object()
        .ok_or_else(|| format!("{context_label}: 'physics' deve ser objeto"))?;
    for (key, field) in object {
        match key.as_str() {
            "blocking" => {
                let flag = field.as_bool().ok_or_else(|| {
                    format!("{context_label}: 'physics.blocking' deve ser booleano")
                })?;
                if flag {
                    definition.flags |= PHYSICS_FLAG_BLOCKING;
                } else {
                    definition.flags &= !PHYSICS_FLAG_BLOCKING;
                }
            }
            "hittable" => {
                let flag = field.as_bool().ok_or_else(|| {
                    format!("{context_label}: 'physics.hittable' deve ser booleano")
                })?;
                if flag {
                    definition.flags |= PHYSICS_FLAG_HITTABLE;
                } else {
                    definition.flags &= !PHYSICS_FLAG_HITTABLE;
                }
            }
            "friction" => {
                let number = json_number(field)
                    .filter(|number| *number >= 0.0)
                    .ok_or_else(|| {
                        format!("{context_label}: 'physics.friction' deve ser >= 0")
                    })?;
                definition.friction = number as f32;
            }
            "restitution" => {
                let number = json_number(field)
                    .filter(|number| (0.0..=1.0).contains(number))
                    .ok_or_else(|| {
                        format!("{context_label}: 'physics.restitution' deve estar em [0, 1]")
                    })?;
                definition.restitution = number as f32;
            }
            "collision_shape" => {
                let shape_str = field.as_str().ok_or_else(|| {
                    format!("{context_label}: 'physics.collision_shape' deve ser string")
                })?;
                match shape_str {
                    "none" => {
                        definition.flags &= !(PHYSICS_FLAG_BLOCKING
                            | PHYSICS_FLAG_SUBVOXEL_EXACT
                            | PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB);
                    }
                    "bounding_box" => {
                        definition.flags |= PHYSICS_FLAG_BLOCKING;
                        definition.flags &=
                            !(PHYSICS_FLAG_SUBVOXEL_EXACT | PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB);
                    }
                    "tight_aabb" => {
                        definition.flags |= PHYSICS_FLAG_BLOCKING | PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB;
                        definition.flags &= !PHYSICS_FLAG_SUBVOXEL_EXACT;
                    }
                    "exact" => {
                        definition.flags |= PHYSICS_FLAG_BLOCKING | PHYSICS_FLAG_SUBVOXEL_EXACT;
                        definition.flags &= !PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB;
                    }
                    _ => {
                        return Err(format!(
                            "{context_label}: 'physics.collision_shape' inválido '{shape_str}'"
                        ));
                    }
                }
            }
            _ => {
                return Err(format!(
                    "{context_label}: chave física desconhecida 'physics.{key}'"
                ));
            }
        }
    }
    Ok(definition)
}

fn parse_vec3(context_label: &str, field_name: &str, value: &Value) -> Result<[f32; 3], String> {
    let array = value
        .as_array()
        .filter(|items| items.len() == 3)
        .ok_or_else(|| format!("{context_label}: '{field_name}' deve ser [x, y, z]"))?;
    let mut result = [0.0f32; 3];
    for index in 0..3 {
        let parsed = json_number(&array[index]).ok_or_else(|| {
            format!("{context_label}: '{field_name}[{index}]' deve ser número")
        })?;
        result[index] = parsed as f32;
    }
    Ok(result)
}

fn parse_emission_color(context_label: &str, value: Option<&Value>) -> Result<[f32; 3], String> {
    let Some(value) = value.filter(|item| !item.is_null()) else {
        return Ok([0.0; 3]);
    };
    let color = parse_vec3(context_label, "emission", value)?;
    if color.iter().any(|component| *component < 0.0) {
        return Err(format!(
            "{context_label}: 'emission' deve ter componentes >= 0"
        ));
    }
    Ok(color)
}

fn parse_light_object(
    context_label: &str,
    object: &Map<String, Value>,
) -> Result<LightEmitterDefinition, String> {
    let type_name = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            format!("{context_label}: campo 'type' obrigatório (point|spot|directional|aura)")
        })?;
    let light_type = match type_name {
        "point" => LIGHT_TYPE_POINT,
        "spot" => LIGHT_TYPE_SPOT,
        "directional" => LIGHT_TYPE_DIRECTIONAL,
        "aura" => LIGHT_TYPE_AURA,
        _ => return Err(format!("{context_label}: tipo de luz inválido '{type_name}'")),
    };

    let mut definition = LightEmitterDefinition {
        color: [1.0, 1.0, 1.0],
        intensity: 1.0,
        local_offset: [0.5, 0.5, 0.5],
        range: 12.0,
        direction: [0.0, -1.0, 0.0],
        ..LightEmitterDefinition::default()
    };

    let mut cast_shadows = true;
    let mut local_rotation = true;
    let mut aura_box = true;
    let mut source_radius = 0.08f32;
    let mut softness = 0.4f32;
    let mut inner_angle_deg = 20.0f32;
    let mut outer_angle_deg = 40.0f32;
    let mut half_width = 1.0f32;
    let mut half_height = 1.0f32;
    let angular_radius = 0.05f32;
    let mut extents = [0.5f32, 0.5, 0.5];
    let mut flicker_amplitude = 0.0f32;
    let mut flicker_hz = 8.0f32;
    let mut pulse_amplitude = 0.0f32;
    let mut pulse_hz = 2.0f32;
    let mut has_direction = false;

    for (key, field) in object {
        match key.as_str() {
            "name" | "type" => {}
            "color" => definition.color = parse_vec3(context_label, "color", field)?,
            "intensity" => {
                let value = json_number(field)
                    .filter(|value| *value > 0.0)
                    .ok_or_else(|| format!("{context_label}: 'intensity' deve ser > 0"))?;
                definition.intensity = value as f32;
            }
            "range" => {
                let value = json_number(field)
                    .filter(|value| *value > 0.0 && *value <= 128.0)
                    .ok_or_else(|| format!("{context_label}: 'range' deve estar em (0, 128]"))?;
                definition.range = value as f32;
            }
            "offset" => definition.local_offset = parse_vec3(context_label, "offset", field)?,
            "direction" => {
                let raw = parse_vec3(context_label, "direction", field)?;
                let len_sq = raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2];
                if len_sq <= 1e-8 {
                    return Err(format!("{context_label}: 'direction' não pode ser nula"));
                }
                let inv_len = 1.0 / len_sq.sqrt();
                definition.direction = [raw[0] * inv_len, raw[1] * inv_len, raw[2] * inv_len];
                has_direction = true;
            }
            "inner_angle" => {
                inner_angle_deg = json_number(field)
                    .ok_or_else(|| format!("{context_label}: 'inner_angle' deve ser número"))?
                    as f32;
            }
            "outer_angle" => {
                outer_angle_deg = json_number(field)
                    .ok_or_else(|| format!("{context_label}: 'outer_angle' deve ser número"))?
                    as f32;
            }
            "source_radius" => {
                source_radius = json_number(field)
                    .filter(|value| (0.0..=16.0).contains(value))
                    .ok_or_else(|| format!("{context_label}: 'source_radius' fora de [0, 16]"))?
                    as f32;
            }
            "softness" => {
                softness = json_number(field)
                    .filter(|value| (0.05..=8.0).contains(value))
                    .ok_or_else(|| format!("{context_label}: 'softness' fora de [0.05, 8]"))?
                    as f32;
            }
            "half_width" => {
                half_width = json_number(field)
                    .filter(|value| (0.05..=32.0).contains(value))
                    .ok_or_else(|| format!("{context_label}: 'half_width' fora de [0.05, 32]"))?
                    as f32;
            }
            "half_height" => {
                half_height = json_number(field)
                    .filter(|value| (0.05..=32.0).contains(value))
                    .ok_or_else(|| format!("{context_label}: 'half_height' fora de [0.05, 32]"))?
                    as f32;
            }
            "extents" => extents = parse_vec3(context_label, "extents", field)?,
            "aura_shape" => match field.as_str() {
                Some("box") => aura_box = true,
                Some("ellipsoid") => aura_box = false,
                _ => {
                    return Err(format!(
                        "{context_label}: 'aura_shape' inválido"
                    ));
                }
            },
            "cast_shadows" => {
                cast_shadows = field
                    .as_bool()
                    .ok_or_else(|| format!("{context_label}: 'cast_shadows' deve ser booleano"))?;
            }
            "local_rotation" => {
                local_rotation = field
                    .as_bool()
                    .ok_or_else(|| format!("{context_label}: 'local_rotation' deve ser booleano"))?;
            }
            "flicker" => {
                flicker_amplitude = json_number(field)
                    .filter(|value| (0.0..=1.0).contains(value))
                    .ok_or_else(|| format!("{context_label}: 'flicker' fora de [0, 1]"))?
                    as f32;
            }
            "flicker_hz" => {
                flicker_hz = json_number(field)
                    .filter(|value| (0.0..=60.0).contains(value))
                    .ok_or_else(|| format!("{context_label}: 'flicker_hz' fora de [0, 60]"))?
                    as f32;
            }
            "pulse" => {
                pulse_amplitude = json_number(field)
                    .filter(|value| (0.0..=1.0).contains(value))
                    .ok_or_else(|| format!("{context_label}: 'pulse' fora de [0, 1]"))?
                    as f32;
            }
            "pulse_hz" => {
                pulse_hz = json_number(field)
                    .filter(|value| (0.0..=60.0).contains(value))
                    .ok_or_else(|| format!("{context_label}: 'pulse_hz' fora de [0, 60]"))?
                    as f32;
            }
            "dynamic" => {
                field
                    .as_bool()
                    .ok_or_else(|| format!("{context_label}: 'dynamic' deve ser booleano"))?;
            }
            _ => {
                return Err(format!(
                    "{context_label}: campo de luz desconhecido '{key}'"
                ));
            }
        }
    }

    if (light_type == LIGHT_TYPE_SPOT || light_type == LIGHT_TYPE_DIRECTIONAL) && !has_direction {
        return Err(format!(
            "{context_label}: 'direction' obrigatória para '{type_name}'"
        ));
    }

    let mut flags = light_type;
    if cast_shadows {
        flags |= LIGHT_FLAG_CAST_SHADOWS;
    }
    if local_rotation {
        flags |= LIGHT_FLAG_LOCAL_ROTATION;
    }
    if flicker_amplitude > 0.0 || pulse_amplitude > 0.0 {
        flags |= LIGHT_FLAG_FLICKER;
    }
    if light_type == LIGHT_TYPE_AURA && aura_box {
        flags |= LIGHT_FLAG_AURA_BOX;
    }
    definition.type_and_flags = flags;
    definition.shape_params = match light_type {
        LIGHT_TYPE_POINT => [source_radius, softness, 0.0, 0.0],
        LIGHT_TYPE_SPOT => [
            (inner_angle_deg * (PI / 180.0)).cos(),
            (outer_angle_deg * (PI / 180.0)).cos(),
            source_radius,
            softness,
        ],
        LIGHT_TYPE_DIRECTIONAL => [half_width, half_height, angular_radius, softness],
        LIGHT_TYPE_AURA => [extents[0], extents[1], extents[2], softness],
        _ => [0.0; 4],
    };
    definition.anim_params = [flicker_amplitude, flicker_hz, pulse_amplitude, pulse_hz];
    Ok(definition)
}

fn parse_fluid_definition(fields: &Map<String, Value>) -> FluidDefinition {
    let absorption_rgb = fluid_json_vec3(fields, "absorption_rgb", [0.42, 0.14, 0.06]);
    let tint = fluid_json_vec3(fields, "scattering_tint", [0.06, 0.24, 0.34]);
    let alpha = fluid_json_f32(fields, "alpha", 0.78);
    let mut flags = 0u32;
    if fluid_json_bool(fields, "ocean_default", false) {
        flags |= FLUID_FLAG_OCEAN_DEFAULT;
    }
    if fluid_json_bool(fields, "extinguish_fire", false) {
        flags |= FLUID_FLAG_EXTINGUISH_FIRE;
    }
    if fluid_json_bool(fields, "damaging", false) {
        flags |= FLUID_FLAG_DAMAGING;
    }
    if fluid_json_bool(fields, "wave_animation", false) {
        flags |= FLUID_FLAG_WAVE_ANIMATION;
    }
    FluidDefinition {
        absorption_rgb,
        viscosity: fluid_json_f32(fields, "viscosity", 0.05),
        scattering_tint_and_alpha: [tint[0], tint[1], tint[2], alpha],
        emission_rgb: fluid_json_vec3(fields, "emission_rgb", [0.0, 0.0, 0.0]),
        density: fluid_json_f32(fields, "density", 1000.0),
        flow_drag: fluid_json_f32(fields, "flow_drag", 0.35),
        roughness: fluid_json_f32(fields, "roughness", 0.04),
        ior: fluid_json_f32(fields, "ior", 1.333),
        flags,
    }
}

fn fluid_json_f32(fields: &Map<String, Value>, key: &str, default_val: f32) -> f32 {
    fields
        .get(key)
        .and_then(json_number)
        .map(|value| value as f32)
        .unwrap_or(default_val)
}

fn fluid_json_bool(fields: &Map<String, Value>, key: &str, default_val: bool) -> bool {
    fields
        .get(key)
        .and_then(Value::as_bool)
        .unwrap_or(default_val)
}

fn fluid_json_vec3(fields: &Map<String, Value>, key: &str, default_val: [f32; 3]) -> [f32; 3] {
    let Some(arr) = fields.get(key).and_then(Value::as_array) else {
        return default_val;
    };
    if arr.len() != 3 {
        return default_val;
    }
    let mut out = default_val;
    for index in 0..3 {
        if let Some(num) = json_number(&arr[index]) {
            out[index] = num as f32;
        }
    }
    out
}
