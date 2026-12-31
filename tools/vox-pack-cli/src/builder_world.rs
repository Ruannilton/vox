use std::collections::HashMap;

use serde_json::{Map, Value};
use vox_vpack::caves::CompiledCaveConfig;
use vox_vpack::noise_graph::CompiledNoiseGraphs;
use vox_vpack::underground::{
    CompiledUndergroundBiomes, UndergroundBiomeDocument, UndergroundBiomesPayload,
    UndergroundClimateDocument,
};
use vox_vpack::wfc::WfcRules;
use vox_vpack::{
    BIOME_DEFAULT_SUBSURFACE_DEPTH, BIOME_FLAG_PERMITE_PLANTAS, BIOME_FLAG_UNDERGROUND,
    BIOME_MAX_HEIGHT, BIOME_MIN_HEIGHT, BIOME_NOISE_OP_ADD, BIOME_NOISE_OP_SUBTRACT,
    BIOME_NOISE_TYPE_CELLULAR, BIOME_NOISE_TYPE_PERLIN, BIOME_NOISE_TYPE_SIMPLEX,
    BiomeDefinition, BiomeNoiseLayer, BiomeStructureEntry, STRUCTURE_KEY_CAPACITY,
    StructureDefinition, StructurePaletteEntry, StructureParam, VpackWfcRules,
};

use crate::audio::qualify_trigger_boxes;
use crate::builder::BuiltStructures;
use crate::resolver::{ResolvedPack, canonicalize_resource_id, is_underground_biome};

pub(crate) const MAX_STRUCTURE_EXTENT_XZ: i32 = 256;
pub(crate) const MAX_STRUCTURE_EXTENT_Y: i32 = 512;
pub(crate) const STRUCTURE_KIND_STATIC: u32 = 0;
pub(crate) const STRUCTURE_KIND_PROCEDURAL: u32 = 1;
pub(crate) const STRUCTURE_KIND_WFC: u32 = 2;

const STRUCTURE_FLAG_RANDOM_YAW: u32 = 1;
const STRUCTURE_FLAG_CARVE_AIR: u32 = 2;
const STRUCTURE_FLAG_WEATHERING: u32 = 4;

const STRUCTURE_EVENT_NONE: u32 = 0;
const STRUCTURE_EVENT_ON_SPAWN: u32 = 1;
const STRUCTURE_EVENT_ON_BROKEN: u32 = 2;
const STRUCTURE_EVENT_ON_REPLACED: u32 = 4;
const STRUCTURE_EVENT_ON_TICK: u32 = 8;

const DEFAULT_CAVE_BIOME_MINIMUM_DEPTH: u32 = 0;
const DEFAULT_CAVE_BIOME_MAXIMUM_DEPTH: u32 = 160;
const MAX_UNDERGROUND_ALTITUDE: i32 = 32_767;

pub(crate) struct BuiltBiomes {
    pub(crate) definitions: Vec<BiomeDefinition>,
    pub(crate) layers: Vec<BiomeNoiseLayer>,
    pub(crate) structures: Vec<BiomeStructureEntry>,
    pub(crate) generators: Vec<String>,
    pub(crate) custom_params: Vec<u8>,
    pub(crate) names: Vec<String>,
}

pub(crate) fn json_number(value: &Value) -> Option<f64> {
    value.as_f64()
}

pub(crate) fn json_integer(value: &Value) -> Option<i64> {
    if let Some(integer_value) = value.as_i64() {
        return Some(integer_value);
    }
    if let Some(float_value) = value.as_f64()
        && (-9_007_199_254_740_992.0..=9_007_199_254_740_992.0).contains(&float_value)
        && float_value.trunc() == float_value
    {
        return Some(float_value as i64);
    }
    None
}

pub(crate) fn build_structures(resolved: &ResolvedPack) -> Result<BuiltStructures, String> {
    let structure_count = resolved.structures.len();
    let mut index_by_name = HashMap::with_capacity(structure_count.max(1));
    if structure_count == 0 {
        return Ok(BuiltStructures {
            definitions: Vec::new(),
            names: Vec::new(),
            handlers: Vec::new(),
            voxels: Vec::new(),
            palette_entries: Vec::new(),
            params: Vec::new(),
            index_by_name,
            wfc_rules: Vec::new(),
            properties: Vec::new(),
        });
    }

    let mut definitions = Vec::with_capacity(structure_count);
    let mut names = Vec::with_capacity(structure_count);
    let mut handlers = Vec::with_capacity(structure_count);
    let mut voxel_list = Vec::new();
    let mut palette_list = Vec::new();
    let mut param_list = Vec::new();
    let mut wfc_rules_list = Vec::new();
    let mut properties = Vec::with_capacity(structure_count);

    for (structure_index, entry) in resolved.structures.iter().enumerate() {
        let context_label = format!("estrutura '{}'", entry.canonical_name);
        let fields = &entry.fields;
        index_by_name.insert(entry.canonical_name.clone(), structure_index as u32);

        let kind_string = fields
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{context_label}: campo 'kind' obrigatório"))?;
        let kind_code = match kind_string {
            "static" => STRUCTURE_KIND_STATIC,
            "procedural" => STRUCTURE_KIND_PROCEDURAL,
            "wfc" => STRUCTURE_KIND_WFC,
            _ => {
                return Err(format!(
                    "{context_label}: 'kind' inválido '{kind_string}' (esperado 'static', 'procedural' ou 'wfc')"
                ));
            }
        };

        let mut flags = 0u32;
        if let Some(random_yaw_value) = fields.get("random_yaw") {
            let random_yaw = random_yaw_value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'random_yaw' deve ser booleano"))?;
            if random_yaw {
                flags |= STRUCTURE_FLAG_RANDOM_YAW;
            }
        }
        if kind_code == STRUCTURE_KIND_STATIC
            && let Some(carve_value) = fields.get("carve_air")
        {
            let carve_air = carve_value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'carve_air' deve ser booleano"))?;
            if carve_air {
                flags |= STRUCTURE_FLAG_CARVE_AIR;
            }
        }
        let mut weathering_enabled = false;
        if let Some(weathering_value) = fields.get("weathering") {
            let weathering = weathering_value
                .as_bool()
                .ok_or_else(|| format!("{context_label}: 'weathering' deve ser booleano"))?;
            weathering_enabled = weathering;
            if weathering {
                flags |= STRUCTURE_FLAG_WEATHERING;
            }
        }

        let mut props_obj = Map::new();
        if weathering_enabled {
            props_obj.insert("weathering".to_string(), Value::Bool(true));
        }
        if let Some(terrain_fit_val) = fields.get("terrain_fit").filter(|value| !value.is_null()) {
            props_obj.insert(
                "terrain_fit".to_string(),
                parse_structure_terrain_fit(resolved, &entry.owner_mod, &context_label, terrain_fit_val)?,
            );
        }
        if let Some(roads_val) = fields.get("roads").filter(|value| !value.is_null()) {
            props_obj.insert(
                "roads".to_string(),
                parse_structure_roads(resolved, &entry.owner_mod, &context_label, roads_val)?,
            );
        }
        if let Some(trigger_boxes) = fields.get("trigger_boxes") {
            props_obj.insert(
                "trigger_boxes".to_string(),
                qualify_trigger_boxes(&entry.owner_mod, trigger_boxes),
            );
        }
        let props_json = if props_obj.is_empty() {
            String::new()
        } else {
            serde_json::to_string(&Value::Object(props_obj))
                .map_err(|error| format!("{context_label}: falha ao codificar propriedades: {error}"))?
        };
        properties.push((entry.canonical_name.clone(), props_json));

        let mut event_mask = STRUCTURE_EVENT_NONE;
        if let Some(events_value) = fields.get("events") {
            let events_array = events_value
                .as_array()
                .ok_or_else(|| format!("{context_label}: 'events' deve ser array"))?;
            for (event_index, event_value) in events_array.iter().enumerate() {
                let event_name = event_value
                    .as_str()
                    .ok_or_else(|| format!("{context_label}: events[{event_index}] deve ser string"))?;
                match event_name {
                    "on_spawn" => event_mask |= STRUCTURE_EVENT_ON_SPAWN,
                    "on_broken" => event_mask |= STRUCTURE_EVENT_ON_BROKEN,
                    "on_replaced" => event_mask |= STRUCTURE_EVENT_ON_REPLACED,
                    "on_tick" => event_mask |= STRUCTURE_EVENT_ON_TICK,
                    _ => return Err(format!("{context_label}: evento desconhecido '{event_name}'")),
                }
            }
        }

        let mut tick_interval_ms = 0u32;
        if let Some(tick_value) = fields.get("tick_interval_ms") {
            let tick_integer = json_integer(tick_value)
                .ok_or_else(|| format!("{context_label}: 'tick_interval_ms' inválido"))?;
            if tick_integer < 0 || tick_integer > i64::from(u32::MAX) {
                return Err(format!("{context_label}: 'tick_interval_ms' inválido"));
            }
            tick_interval_ms = tick_integer as u32;
        }
        if (event_mask & STRUCTURE_EVENT_ON_TICK) != 0 && tick_interval_ms == 0 {
            return Err(format!(
                "{context_label}: evento 'on_tick' exige 'tick_interval_ms' > 0"
            ));
        }

        let anchor_offset = if let Some(anchor_value) = fields.get("anchor_offset") {
            parse_structure_builder_ivec3(&context_label, "anchor_offset", anchor_value)?
        } else {
            [0, 0, 0]
        };

        let palette_offset = palette_list.len() as u32;
        let mut palette_count = 0u32;
        let mut local_palette = HashMap::new();
        if let Some(palette_value) = fields.get("palette").filter(|value| !value.is_null()) {
            let palette_object = palette_value
                .as_object()
                .ok_or_else(|| format!("{context_label}: 'palette' deve ser objeto JSON"))?;
            let mut sorted_keys: Vec<&String> = palette_object.keys().collect();
            sorted_keys.sort();
            for palette_key in sorted_keys {
                let (encoded_key, encoded_length) = encode_structure_key(palette_key).ok_or_else(|| {
                    format!(
                        "{context_label}: chave de 'palette' '{palette_key}' inválida (1..{STRUCTURE_KEY_CAPACITY} bytes)"
                    )
                })?;
                let block_name = palette_object[palette_key]
                    .as_str()
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        format!("{context_label}: 'palette[\"{palette_key}\"]' deve ser string não vazia")
                    })?;
                let resolved_block_id = resolve_structure_block_id(
                    resolved,
                    &context_label,
                    &format!("palette[\"{palette_key}\"]"),
                    block_name,
                )?;
                local_palette.insert(palette_key.clone(), resolved_block_id);
                palette_list.push(StructurePaletteEntry {
                    key: encoded_key,
                    key_length: encoded_length,
                    block_id: resolved_block_id,
                });
                palette_count += 1;
            }
        }

        let param_offset = param_list.len() as u32;
        let mut param_count = 0u32;
        if let Some(params_value) = fields.get("params").filter(|value| !value.is_null()) {
            let params_object = params_value
                .as_object()
                .ok_or_else(|| format!("{context_label}: 'params' deve ser objeto JSON"))?;
            let mut sorted_keys: Vec<&String> = params_object.keys().collect();
            sorted_keys.sort();
            for param_key in sorted_keys {
                let (encoded_key, encoded_length) = encode_structure_key(param_key).ok_or_else(|| {
                    format!(
                        "{context_label}: chave de 'params' '{param_key}' inválida (1..{STRUCTURE_KEY_CAPACITY} bytes)"
                    )
                })?;
                let param_number = json_number(&params_object[param_key]).ok_or_else(|| {
                    format!("{context_label}: 'params[\"{param_key}\"]' deve ser numérico")
                })?;
                param_list.push(StructureParam {
                    key: encoded_key,
                    key_length: encoded_length,
                    value: param_number as f32,
                });
                param_count += 1;
            }
        }

        let size;
        let mut voxel_offset = 0u32;
        let mut handler_name = String::new();

        if kind_code == STRUCTURE_KIND_STATIC {
            if let Some(handler_value) = fields.get("handler").filter(|value| !value.is_null()) {
                let parsed_handler = handler_value
                    .as_str()
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        format!(
                            "{context_label}: campo 'handler' em estrutura 'static' deve ser string não vazia"
                        )
                    })?;
                handler_name = resolve_handler_name(resolved, &entry.owner_mod, parsed_handler);
            }
            if fields.contains_key("max_extents") {
                return Err(format!(
                    "{context_label}: estrutura 'static' não deve declarar 'max_extents'"
                ));
            }
            let size_value = fields
                .get("size")
                .ok_or_else(|| format!("{context_label}: estrutura 'static' exige campo 'size'"))?;
            let raw_size = parse_structure_builder_ivec3(&context_label, "size", size_value)?;
            validate_positive_extents(&context_label, "size", raw_size)?;
            size = [raw_size[0] as u32, raw_size[1] as u32, raw_size[2] as u32];

            let layers_value = fields.get("layers_y");
            let voxels_value = fields.get("voxels");
            if layers_value.is_some() == voxels_value.is_some() {
                return Err(format!(
                    "{context_label}: estrutura 'static' deve declarar exatamente um entre 'layers_y' ou 'voxels'"
                ));
            }

            voxel_offset = voxel_list.len() as u32;
            let voxel_total = (size[0] as usize) * (size[1] as usize) * (size[2] as usize);
            let mut voxel_grid = vec![0u32; voxel_total];
            if let Some(layers) = layers_value {
                fill_static_grid_from_layers_y(
                    resolved,
                    &local_palette,
                    &context_label,
                    size,
                    layers,
                    &mut voxel_grid,
                )?;
            } else if let Some(voxels) = voxels_value {
                fill_static_grid_from_voxels(
                    resolved,
                    &local_palette,
                    &context_label,
                    size,
                    voxels,
                    &mut voxel_grid,
                )?;
            }
            voxel_list.extend_from_slice(&voxel_grid);
        } else if kind_code == STRUCTURE_KIND_WFC {
            let rules_value = Value::Object(fields.clone());
            let rules: WfcRules = serde_json::from_value(rules_value)
                .map_err(|error| format!("{context_label}: {error}"))?;
            rules
                .validate()
                .map_err(|error| format!("{context_label}: {error}"))?;
            size = [
                rules.piece_size[0] * rules.grid[0],
                rules.piece_size[1] * rules.grid[1],
                rules.piece_size[2] * rules.grid[2],
            ];
            let rules_source = serde_json::to_string(&rules)
                .map_err(|error| format!("{context_label}: {error}"))?;
            wfc_rules_list.push(VpackWfcRules {
                structure_name: entry.canonical_name.clone(),
                json_source: rules_source,
            });
        } else {
            if fields.contains_key("layers_y") {
                return Err(format!(
                    "{context_label}: estrutura 'procedural' não deve declarar 'layers_y'"
                ));
            }
            if fields.contains_key("voxels") {
                return Err(format!(
                    "{context_label}: estrutura 'procedural' não deve declarar 'voxels'"
                ));
            }
            if fields.contains_key("size") {
                return Err(format!(
                    "{context_label}: estrutura 'procedural' não deve declarar 'size'"
                ));
            }
            let parsed_handler = fields
                .get("handler")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    format!("{context_label}: estrutura 'procedural' exige campo 'handler'")
                })?;
            handler_name = resolve_handler_name(resolved, &entry.owner_mod, parsed_handler);
            let extents_value = fields.get("max_extents").ok_or_else(|| {
                format!("{context_label}: estrutura 'procedural' exige campo 'max_extents'")
            })?;
            let raw_extents =
                parse_structure_builder_ivec3(&context_label, "max_extents", extents_value)?;
            validate_positive_extents(&context_label, "max_extents", raw_extents)?;
            size = [
                raw_extents[0] as u32,
                raw_extents[1] as u32,
                raw_extents[2] as u32,
            ];
        }

        definitions.push(StructureDefinition {
            kind: kind_code,
            flags,
            event_mask,
            tick_interval_ms,
            size,
            anchor_offset,
            voxel_offset,
            palette_offset,
            palette_count,
            param_offset,
            param_count,
            reserved: 0,
        });
        names.push(entry.canonical_name.clone());
        handlers.push(handler_name);
    }

    validate_wfc_pieces(resolved, &definitions, &index_by_name)?;

    Ok(BuiltStructures {
        definitions,
        names,
        handlers,
        voxels: voxel_list,
        palette_entries: palette_list,
        params: param_list,
        index_by_name,
        wfc_rules: wfc_rules_list,
        properties,
    })
}

pub(crate) fn validate_built_structures_and_biomes(
    structure_definitions: &[StructureDefinition],
    structure_voxels: &[u32],
    structure_palette_entries: &[StructurePaletteEntry],
    structure_params: &[StructureParam],
    biomes: &[BiomeDefinition],
    biome_structures: &[BiomeStructureEntry],
) -> Result<(), String> {
    for (structure_index, definition) in structure_definitions.iter().enumerate() {
        if definition.kind == STRUCTURE_KIND_STATIC {
            if definition.size[0] == 0 || definition.size[1] == 0 || definition.size[2] == 0 {
                return Err(format!(
                    "estrutura [{structure_index}] estática possui dimensão nula {:?}",
                    definition.size
                ));
            }
            let voxel_count = u64::from(definition.size[0])
                * u64::from(definition.size[1])
                * u64::from(definition.size[2]);
            if u64::from(definition.voxel_offset) + voxel_count > structure_voxels.len() as u64 {
                return Err(format!(
                    "estrutura [{structure_index}]: intervalo de voxels fora dos limites"
                ));
            }
        }
        if u64::from(definition.palette_offset) + u64::from(definition.palette_count)
            > structure_palette_entries.len() as u64
        {
            return Err(format!(
                "estrutura [{structure_index}]: intervalo de palette fora dos limites"
            ));
        }
        if u64::from(definition.param_offset) + u64::from(definition.param_count)
            > structure_params.len() as u64
        {
            return Err(format!(
                "estrutura [{structure_index}]: intervalo de params fora dos limites"
            ));
        }
    }

    for (entry_index, entry) in biome_structures.iter().enumerate() {
        if entry.structure_index as usize >= structure_definitions.len() {
            return Err(format!(
                "biome_structures[{entry_index}]: structure_index {} fora dos limites ({})",
                entry.structure_index,
                structure_definitions.len()
            ));
        }
    }

    for (biome_index, biome) in biomes.iter().enumerate() {
        let first_entry = u64::from(biome.packed_structures & 0xFFFF);
        let entry_count = u64::from(biome.packed_structures >> 16);
        if first_entry + entry_count > biome_structures.len() as u64 {
            return Err(format!(
                "bioma [{biome_index}]: intervalo packed_structures ({first_entry}+{entry_count}) fora de biome_structures ({})",
                biome_structures.len()
            ));
        }
    }
    Ok(())
}

pub(crate) fn count_surface_biomes(biomes: &[BiomeDefinition]) -> Result<u32, String> {
    let surface_count = biomes
        .iter()
        .filter(|biome| (biome.flags & BIOME_FLAG_UNDERGROUND) == 0)
        .count() as u32;
    if surface_count == 0 {
        return Err("nenhum bioma de superfície definido nos mods carregados".to_string());
    }
    Ok(surface_count)
}

pub(crate) fn build_cave_config_json(
    resolved: &ResolvedPack,
    compiled_graphs: &CompiledNoiseGraphs,
) -> Result<String, String> {
    let Some(ref caves_map) = resolved.worldgen_caves else {
        return Ok(String::new());
    };
    let encoded = serde_json::to_string(&Value::Object(caves_map.clone()))
        .map_err(|error| format!("worldgen.caves: falha ao codificar JSON ({error})"))?;
    CompiledCaveConfig::from_json_or_default(&encoded, compiled_graphs)
        .map_err(|error| format!("worldgen.caves: {error}"))?;
    Ok(encoded)
}

pub(crate) fn build_underground_biomes_json(
    resolved: &ResolvedPack,
    built_biomes: &BuiltBiomes,
    surface_biome_count: u32,
    compiled_graphs: &CompiledNoiseGraphs,
) -> Result<String, String> {
    let climate = parse_underground_climate_document(resolved.worldgen_underground_biomes.as_ref())?;
    let mut biomes = Vec::new();
    for (biome_index, biome_entry) in resolved.biomes.iter().enumerate() {
        if !is_underground_biome(&biome_entry.fields) {
            continue;
        }
        let context_label = format!("bioma subterrâneo '{}'", biome_entry.canonical_name);
        let fields = &biome_entry.fields;
        let definition = &built_biomes.definitions[biome_index];

        let (altitude_min, altitude_max) =
            parse_underground_altitude_range(&context_label, fields.get("altitude"))?;
        let weirdness = fields
            .get("climate")
            .and_then(Value::as_object)
            .and_then(|climate_obj| climate_obj.get("weirdness"))
            .filter(|value| !value.is_null())
            .map(|value| {
                json_number(value)
                    .filter(|number| (-1.0..=1.0).contains(number))
                    .ok_or_else(|| {
                        format!("{context_label}: 'climate.weirdness' deve estar em [-1, 1]")
                    })
            })
            .transpose()?
            .unwrap_or(0.0) as f32;
        let climate_weight = fields
            .get("climate_weight")
            .filter(|value| !value.is_null())
            .map(|value| {
                json_number(value).filter(|number| *number > 0.0).ok_or_else(|| {
                    format!("{context_label}: 'climate_weight' deve ser > 0")
                })
            })
            .transpose()?
            .unwrap_or(1.0) as f32;

        let floor_block = if fields
            .get("floor_block")
            .is_some_and(|value| !value.is_null())
        {
            resolve_biome_block_id(
                resolved,
                &context_label,
                "floor_block",
                fields.get("floor_block"),
                false,
            )?
        } else {
            definition.bloco_superficie
        };
        let wall_block = if fields
            .get("wall_block")
            .is_some_and(|value| !value.is_null())
        {
            resolve_biome_block_id(
                resolved,
                &context_label,
                "wall_block",
                fields.get("wall_block"),
                false,
            )?
        } else {
            definition.bloco_profundo
        };
        let ceiling_block = if fields
            .get("ceiling_block")
            .is_some_and(|value| !value.is_null())
        {
            resolve_biome_block_id(
                resolved,
                &context_label,
                "ceiling_block",
                fields.get("ceiling_block"),
                false,
            )?
        } else {
            definition.bloco_profundo
        };
        let floor_depth = fields
            .get("floor_depth")
            .filter(|value| !value.is_null())
            .map(|value| {
                json_integer(value)
                    .filter(|number| (1..=4).contains(number))
                    .ok_or_else(|| {
                        format!("{context_label}: 'floor_depth' deve ficar entre 1 e 4")
                    })
            })
            .transpose()?
            .unwrap_or(1) as u32;

        let mut cave_width_scale = 1.0f32;
        let mut cave_carving = true;
        if let Some(modifier_value) = fields
            .get("cave_modifier")
            .filter(|value| !value.is_null())
        {
            let modifier_obj = modifier_value.as_object().ok_or_else(|| {
                format!("{context_label}: 'cave_modifier' deve ser objeto JSON")
            })?;
            if let Some(scale_val) = modifier_obj
                .get("width_scale")
                .filter(|value| !value.is_null())
            {
                cave_width_scale = json_number(scale_val)
                    .filter(|number| (0.25..=2.5).contains(number))
                    .ok_or_else(|| {
                        format!("{context_label}: 'cave_modifier.width_scale' deve ficar entre 0.25 e 2.5")
                    })? as f32;
            }
            if let Some(carving_val) = modifier_obj
                .get("carving")
                .filter(|value| !value.is_null())
            {
                cave_carving = carving_val.as_bool().ok_or_else(|| {
                    format!("{context_label}: 'cave_modifier.carving' deve ser booleano")
                })?;
            }
        }

        let mut surface_biomes = Vec::new();
        if let Some(surface_value) = fields
            .get("surface_biomes")
            .filter(|value| !value.is_null())
        {
            let surface_array = surface_value.as_array().ok_or_else(|| {
                format!("{context_label}: 'surface_biomes' deve ser array")
            })?;
            for (item_index, item) in surface_array.iter().enumerate() {
                let biome_name = item
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .ok_or_else(|| {
                        format!("{context_label}: 'surface_biomes[{item_index}]' deve ser string não vazia")
                    })?;
                let &target_index = resolved.biome_index.get(biome_name).ok_or_else(|| {
                    format!("{context_label}: bioma de superfície '{biome_name}' não encontrado")
                })?;
                if target_index >= surface_biome_count as usize {
                    return Err(format!(
                        "{context_label}: 'surface_biomes[{item_index}]' ('{biome_name}') não é um bioma de superfície"
                    ));
                }
                surface_biomes.push(target_index as u32);
            }
        }

        biomes.push(UndergroundBiomeDocument {
            biome_index: biome_index as u32,
            depth_min: definition.cave_depth_range[0] as i32,
            depth_max: definition.cave_depth_range[1] as i32,
            altitude_min,
            altitude_max,
            climate_target: [
                definition.centro_climatico[0],
                definition.centro_climatico[1],
                weirdness,
            ],
            climate_weight,
            deep_block: definition.bloco_profundo,
            floor_block,
            subsurface_block: definition.bloco_subsuperficie,
            wall_block,
            ceiling_block,
            floor_depth,
            cave_width_scale,
            cave_carving,
            surface_biomes,
        });
    }

    if resolved.worldgen_underground_biomes.is_none() && biomes.is_empty() {
        return Ok(String::new());
    }

    let payload = UndergroundBiomesPayload { climate, biomes };
    CompiledUndergroundBiomes::compile(&payload, compiled_graphs)
        .map_err(|error| format!("worldgen.underground_biomes: {error}"))?;
    serde_json::to_string(&payload)
        .map_err(|error| format!("worldgen.underground_biomes: falha ao codificar JSON ({error})"))
}

pub(crate) fn build_biomes(
    resolved: &ResolvedPack,
    structure_index_by_name: &HashMap<String, u32>,
) -> Result<BuiltBiomes, String> {
    if resolved.biomes.is_empty() {
        return Err("nenhum bioma definido nos mods carregados".to_string());
    }

    let mut definitions = Vec::with_capacity(resolved.biomes.len());
    let mut layers = Vec::with_capacity(resolved.biomes.len() * 2);
    let mut structures = Vec::new();
    let mut generators = Vec::with_capacity(resolved.biomes.len());
    let mut names = Vec::with_capacity(resolved.biomes.len());
    let mut custom_params = Vec::new();

    for biome_entry in &resolved.biomes {
        let context_label = format!("bioma '{}'", biome_entry.canonical_name);
        let fields = &biome_entry.fields;
        let climate_obj = fields
            .get("climate")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                format!(
                    "{context_label}: campo 'climate' obrigatório ({{\"temperature\": ..., \"humidity\": ...}})"
                )
            })?;
        let temperature = climate_obj
            .get("temperature")
            .and_then(json_number)
            .ok_or_else(|| {
                format!("{context_label}: 'climate.temperature' e 'climate.humidity' devem ser números")
            })?;
        let humidity = climate_obj
            .get("humidity")
            .and_then(json_number)
            .ok_or_else(|| {
                format!("{context_label}: 'climate.temperature' e 'climate.humidity' devem ser números")
            })?;
        if !(-1.0..=1.0).contains(&temperature) || !(-1.0..=1.0).contains(&humidity) {
            return Err(format!(
                "{context_label}: centro climático ({temperature}, {humidity}) fora de [-1, 1]²"
            ));
        }

        let is_underground = is_underground_biome(fields);
        let base_height_val = match fields.get("base_height").and_then(json_number) {
            Some(value) => value,
            None if is_underground => 0.0,
            None => return Err(format!("{context_label}: campo 'base_height' obrigatório")),
        };

        let surface_id = resolve_biome_block_id(
            resolved,
            &context_label,
            "surface_block",
            fields.get("surface_block"),
            true,
        )?;
        let subsurface_id = resolve_biome_block_id(
            resolved,
            &context_label,
            "subsurface_block",
            fields.get("subsurface_block"),
            true,
        )?;
        let deep_id = if let Some(deep_val) = fields.get("deep_block").filter(|value| !value.is_null()) {
            resolve_biome_block_id(resolved, &context_label, "deep_block", Some(deep_val), false)?
        } else {
            subsurface_id
        };

        let mut subsurface_depth = BIOME_DEFAULT_SUBSURFACE_DEPTH;
        if let Some(depth_val) = fields.get("subsurface_depth") {
            let depth_num = json_number(depth_val)
                .ok_or_else(|| format!("{context_label}: 'subsurface_depth' inválido"))?;
            if depth_num < 0.0 || depth_num > f64::from(u32::MAX) {
                return Err(format!("{context_label}: 'subsurface_depth' inválido"));
            }
            subsurface_depth = depth_num as u32;
        }

        let mut flags = 0u32;
        let mut cave_depth_range = [0u32; 2];
        if is_underground {
            flags |= BIOME_FLAG_UNDERGROUND;
            cave_depth_range = parse_cave_depth_range(&context_label, fields.get("depth"))?;
        }
        let mut plant_block_id = 0u32;
        if let Some(plant_val) = fields.get("plant_block").filter(|value| !value.is_null()) {
            plant_block_id = resolve_biome_block_id(
                resolved,
                &context_label,
                "plant_block",
                Some(plant_val),
                false,
            )?;
            if plant_block_id != 0 {
                flags |= BIOME_FLAG_PERMITE_PLANTAS;
            }
        }

        let layer_start = layers.len() as u32;
        let mut layer_count = 0u32;
        if let Some(layers_val) = fields.get("layers") {
            let layers_array = layers_val
                .as_array()
                .ok_or_else(|| format!("{context_label}: 'layers' deve ser array"))?;
            for (layer_idx, layer_val) in layers_array.iter().enumerate() {
                let layer_obj = layer_val
                    .as_object()
                    .ok_or_else(|| format!("{context_label}: layer[{layer_idx}] deve ser objeto"))?;
                layers.push(parse_biome_layer(
                    &format!("{context_label}: layer[{layer_idx}]"),
                    layer_obj,
                )?);
                layer_count += 1;
            }
        }

        let first_structure_entry = structures.len() as u32;
        let mut structure_entry_count = 0u32;
        if let Some(structures_value) = fields.get("structures").filter(|value| !value.is_null()) {
            let structures_array = structures_value
                .as_array()
                .ok_or_else(|| format!("{context_label}: 'structures' deve ser array"))?;
            for (entry_index, structure_entry_value) in structures_array.iter().enumerate() {
                let entry_label = format!("{context_label}: structures[{entry_index}]");
                let structure_object = structure_entry_value
                    .as_object()
                    .ok_or_else(|| format!("{entry_label} deve ser objeto"))?;
                let structure_name = structure_object
                    .get("structure")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| format!("{entry_label}: campo 'structure' obrigatório"))?;
                let &resolved_structure_index = structure_index_by_name
                    .get(structure_name)
                    .ok_or_else(|| {
                        format!("{entry_label}: estrutura '{structure_name}' não encontrada")
                    })?;
                let chance_integer = structure_object
                    .get("chance_per_mille")
                    .and_then(json_integer)
                    .filter(|value| (0..=1000).contains(value))
                    .ok_or_else(|| {
                        format!("{entry_label}: 'chance_per_mille' deve ser inteiro em [0, 1000]")
                    })?;
                let min_terrain_y = if let Some(min_value) = structure_object.get("min_terrain_y") {
                    let parsed = json_integer(min_value).ok_or_else(|| {
                        format!("{entry_label}: 'min_terrain_y' deve ser inteiro válido")
                    })?;
                    if parsed < i64::from(i32::MIN) || parsed > i64::from(i32::MAX) {
                        return Err(format!(
                            "{entry_label}: 'min_terrain_y' deve ser inteiro válido"
                        ));
                    }
                    parsed as i32
                } else {
                    1
                };
                let max_terrain_y = if let Some(max_value) = structure_object.get("max_terrain_y") {
                    let parsed = json_integer(max_value).ok_or_else(|| {
                        format!("{entry_label}: 'max_terrain_y' deve ser inteiro válido")
                    })?;
                    if parsed < i64::from(i32::MIN) || parsed > i64::from(i32::MAX) {
                        return Err(format!(
                            "{entry_label}: 'max_terrain_y' deve ser inteiro válido"
                        ));
                    }
                    parsed as i32
                } else {
                    32767
                };
                if min_terrain_y > max_terrain_y {
                    return Err(format!(
                        "{entry_label}: min_terrain_y ({min_terrain_y}) > max_terrain_y ({max_terrain_y})"
                    ));
                }
                structures.push(BiomeStructureEntry {
                    structure_index: resolved_structure_index,
                    spawn_chance_per_mille: chance_integer as u32,
                    min_terrain_y,
                    max_terrain_y,
                });
                structure_entry_count += 1;
            }
        }
        if first_structure_entry > 0xFFFF || structure_entry_count > 0xFFFF {
            return Err(format!(
                "{context_label}: quantidade de entradas em 'structures' excede 16 bits"
            ));
        }
        let packed_structures =
            (first_structure_entry & 0xFFFF) | ((structure_entry_count & 0xFFFF) << 16);

        let generator_name = if let Some(gen_value) =
            fields.get("generator").filter(|value| !value.is_null())
        {
            let parsed_gen = gen_value
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    format!("{context_label}: 'generator' deve ser string não vazia")
                })?;
            parsed_gen.to_string()
        } else {
            resolved.worldgen_default_biome_generator.clone()
        };
        generators.push(generator_name);
        names.push(biome_entry.canonical_name.clone());

        let mut custom_params_offset = 0u64;
        let mut custom_params_size = 0u32;
        if let Some(params_value) = fields.get("custom_params").filter(|value| !value.is_null()) {
            let params_array = params_value
                .as_array()
                .ok_or_else(|| format!("{context_label}: 'custom_params' deve ser array numérico"))?;
            if !params_array.is_empty() {
                while !custom_params.len().is_multiple_of(16) {
                    custom_params.push(0);
                }
                custom_params_offset = custom_params.len() as u64;
                for (param_idx, param_val) in params_array.iter().enumerate() {
                    let num_val = json_number(param_val).ok_or_else(|| {
                        format!("{context_label}: custom_params[{param_idx}] deve ser numérico")
                    })?;
                    custom_params.extend_from_slice(&(num_val as f32).to_le_bytes());
                }
                custom_params_size = (params_array.len() * 4) as u32;
                while !custom_params.len().is_multiple_of(16) {
                    custom_params.push(0);
                }
            }
        }

        let ideal_height = if let Some(ideal_val) =
            fields.get("ideal_height").filter(|value| !value.is_null())
        {
            json_number(ideal_val)
                .ok_or_else(|| format!("{context_label}: 'ideal_height' deve ser numérico"))?
                as f32
        } else {
            0.0
        };
        let height_weight = if let Some(weight_val) =
            fields.get("height_weight").filter(|value| !value.is_null())
        {
            let value = json_number(weight_val)
                .ok_or_else(|| format!("{context_label}: 'height_weight' deve ser numérico >= 0"))?;
            if value < 0.0 {
                return Err(format!(
                    "{context_label}: 'height_weight' deve ser numérico >= 0"
                ));
            }
            value as f32
        } else {
            0.0
        };

        definitions.push(BiomeDefinition {
            centro_climatico: [temperature as f32, humidity as f32],
            altura_base: (base_height_val as f32).clamp(BIOME_MIN_HEIGHT, BIOME_MAX_HEIGHT),
            bloco_superficie: surface_id,
            bloco_subsuperficie: subsurface_id,
            bloco_profundo: deep_id,
            profundidade_subsuperficie: subsurface_depth,
            layer_start,
            layer_count,
            flags,
            plant_block_id,
            packed_structures,
            generator_type_id: 0,
            custom_params_size,
            custom_params_address: custom_params_offset,
            altura_ideal: ideal_height,
            peso_altura: height_weight,
            cave_depth_range,
        });
    }

    Ok(BuiltBiomes {
        definitions,
        layers,
        structures,
        generators,
        custom_params,
        names,
    })
}

fn encode_structure_key(key: &str) -> Option<([u8; STRUCTURE_KEY_CAPACITY], u32)> {
    if key.is_empty() || key.len() > STRUCTURE_KEY_CAPACITY {
        return None;
    }
    let mut buffer = [0u8; STRUCTURE_KEY_CAPACITY];
    buffer[..key.len()].copy_from_slice(key.as_bytes());
    Some((buffer, key.len() as u32))
}

fn resolve_handler_name(resolved: &ResolvedPack, owner_mod: &str, parsed_handler: &str) -> String {
    if !parsed_handler.contains(':') {
        let candidate_wasm = format!("{owner_mod}:{parsed_handler}");
        if resolved.wasm_index.contains_key(&candidate_wasm) {
            return candidate_wasm;
        }
    }
    parsed_handler.to_string()
}

fn validate_positive_extents(
    context_label: &str,
    field_name: &str,
    raw_size: [i32; 3],
) -> Result<(), String> {
    if raw_size[0] <= 0 || raw_size[1] <= 0 || raw_size[2] <= 0 {
        return Err(format!(
            "{context_label}: '{field_name}' {raw_size:?} deve ter dimensões positivas"
        ));
    }
    if raw_size[0] > MAX_STRUCTURE_EXTENT_XZ
        || raw_size[2] > MAX_STRUCTURE_EXTENT_XZ
        || raw_size[1] > MAX_STRUCTURE_EXTENT_Y
    {
        return Err(format!(
            "{context_label}: '{field_name}' {raw_size:?} excede limites máximos"
        ));
    }
    Ok(())
}

fn parse_structure_terrain_fit(
    resolved: &ResolvedPack,
    owner_mod: &str,
    context_label: &str,
    value: &Value,
) -> Result<Value, String> {
    let fit_obj = value
        .as_object()
        .ok_or_else(|| format!("{context_label}: 'terrain_fit' deve ser objeto JSON"))?;
    let mut out = Map::new();
    if let Some(mode_val) = fit_obj.get("mode").filter(|item| !item.is_null()) {
        let mode_str = mode_val.as_str().unwrap_or("");
        if !matches!(mode_str, "none" | "foundation" | "level") {
            return Err(format!(
                "{context_label}: 'terrain_fit.mode' deve ser 'none', 'foundation' ou 'level'"
            ));
        }
        out.insert("mode".to_string(), Value::String(mode_str.to_string()));
    }
    for (key, max_value) in [("max_fill", 32i64), ("max_cut", 32), ("margin", 16)] {
        if let Some(val) = fit_obj.get(key).filter(|item| !item.is_null()) {
            let number = json_integer(val)
                .filter(|number| (0..=max_value).contains(number))
                .ok_or_else(|| {
                    format!("{context_label}: 'terrain_fit.{key}' deve estar em 0..={max_value}")
                })?;
            out.insert(key.to_string(), Value::from(number));
        }
    }
    if let Some(val) = fit_obj.get("foundation_block").filter(|item| !item.is_null()) {
        let block_name = val
            .as_str()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                format!("{context_label}: 'terrain_fit.foundation_block' deve ser string não vazia")
            })?;
        let canonical = canonicalize_resource_id(owner_mod, block_name);
        if !resolved.block_index.contains_key(&canonical) {
            return Err(format!(
                "{context_label}: 'terrain_fit.foundation_block' '{canonical}' não encontrado"
            ));
        }
        out.insert("foundation_block".to_string(), Value::String(canonical));
    }
    Ok(Value::Object(out))
}

fn parse_structure_roads(
    resolved: &ResolvedPack,
    owner_mod: &str,
    context_label: &str,
    value: &Value,
) -> Result<Value, String> {
    let road_obj = value
        .as_object()
        .ok_or_else(|| format!("{context_label}: 'roads' deve ser objeto JSON"))?;
    let mut out = Map::new();
    if let Some(val) = road_obj.get("enabled").filter(|item| !item.is_null()) {
        let enabled = val
            .as_bool()
            .ok_or_else(|| format!("{context_label}: 'roads.enabled' deve ser booleano"))?;
        out.insert("enabled".to_string(), Value::Bool(enabled));
    }
    if let Some(val) = road_obj.get("width").filter(|item| !item.is_null()) {
        let number = json_integer(val)
            .filter(|number| (1..=9).contains(number))
            .ok_or_else(|| format!("{context_label}: 'roads.width' deve estar em 1..=9"))?;
        out.insert("width".to_string(), Value::from(number));
    }
    if let Some(val) = road_obj.get("max_slope").filter(|item| !item.is_null()) {
        let number = json_integer(val)
            .filter(|number| (1..=4).contains(number))
            .ok_or_else(|| format!("{context_label}: 'roads.max_slope' deve estar em 1..=4"))?;
        out.insert("max_slope".to_string(), Value::from(number));
    }
    if let Some(val) = road_obj.get("exits").filter(|item| !item.is_null()) {
        let arr = val
            .as_array()
            .ok_or_else(|| format!("{context_label}: 'roads.exits' deve ser array"))?;
        let mut exits = Vec::with_capacity(arr.len());
        for (idx, item) in arr.iter().enumerate() {
            let dir_str = item.as_str().unwrap_or("");
            if !matches!(dir_str, "north" | "south" | "east" | "west") {
                return Err(format!("{context_label}: 'roads.exits[{idx}]' inválido"));
            }
            exits.push(Value::String(dir_str.to_string()));
        }
        out.insert("exits".to_string(), Value::Array(exits));
    }
    for key in ["block", "bridge_block"] {
        if let Some(val) = road_obj.get(key).filter(|item| !item.is_null()) {
            let block_name = val
                .as_str()
                .filter(|name| !name.is_empty())
                .ok_or_else(|| {
                    format!("{context_label}: 'roads.{key}' deve ser string não vazia")
                })?;
            let canonical = canonicalize_resource_id(owner_mod, block_name);
            if !resolved.block_index.contains_key(&canonical) {
                return Err(format!(
                    "{context_label}: 'roads.{key}' '{canonical}' não encontrado"
                ));
            }
            out.insert(key.to_string(), Value::String(canonical));
        }
    }
    if let Some(val) = road_obj.get("biome_blocks").filter(|item| !item.is_null()) {
        let map_obj = val
            .as_object()
            .ok_or_else(|| format!("{context_label}: 'roads.biome_blocks' deve ser objeto JSON"))?;
        let mut normalized = Map::new();
        for (biome_name, block_val) in map_obj {
            let block_name = block_val
                .as_str()
                .filter(|name| !name.is_empty())
                .ok_or_else(|| {
                    format!("{context_label}: 'roads.biome_blocks[\"{biome_name}\"]' inválido")
                })?;
            let canonical_biome = canonicalize_resource_id(owner_mod, biome_name);
            let canonical_block = canonicalize_resource_id(owner_mod, block_name);
            if !resolved.block_index.contains_key(&canonical_block) {
                return Err(format!(
                    "{context_label}: 'roads.biome_blocks' bloco '{canonical_block}' não encontrado"
                ));
            }
            normalized.insert(canonical_biome, Value::String(canonical_block));
        }
        out.insert("biome_blocks".to_string(), Value::Object(normalized));
    }
    Ok(Value::Object(out))
}

fn validate_wfc_pieces(
    resolved: &ResolvedPack,
    definitions: &[StructureDefinition],
    index_by_name: &HashMap<String, u32>,
) -> Result<(), String> {
    for (structure_index, entry) in resolved.structures.iter().enumerate() {
        if definitions[structure_index].kind != STRUCTURE_KIND_WFC {
            continue;
        }
        let rules: WfcRules = serde_json::from_value(Value::Object(entry.fields.clone()))
            .map_err(|error| format!("estrutura '{}': {error}", entry.canonical_name))?;
        let Some(pieces) = entry.fields.get("pieces").and_then(Value::as_array) else {
            continue;
        };
        for piece_value in pieces {
            let Some(piece_name) = piece_value
                .as_object()
                .and_then(|object| object.get("structure"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let Some(&piece_index) = index_by_name.get(piece_name) else {
                return Err(format!(
                    "estrutura '{}': a peça '{piece_name}' não é uma estrutura estática do pacote",
                    entry.canonical_name
                ));
            };
            if definitions[piece_index as usize].kind != STRUCTURE_KIND_STATIC {
                return Err(format!(
                    "estrutura '{}': a peça '{piece_name}' não é uma estrutura estática do pacote",
                    entry.canonical_name
                ));
            }
            if definitions[piece_index as usize].size != rules.piece_size {
                return Err(format!(
                    "estrutura '{}': a peça '{piece_name}' mede {:?}; 'piece_size' pede {:?}",
                    entry.canonical_name, definitions[piece_index as usize].size, rules.piece_size
                ));
            }
        }
    }
    Ok(())
}

fn parse_structure_builder_ivec3(
    context_label: &str,
    field_name: &str,
    value: &Value,
) -> Result<[i32; 3], String> {
    let array = value
        .as_array()
        .filter(|items| items.len() == 3)
        .ok_or_else(|| format!("{context_label}: '{field_name}' deve ser array [x, y, z]"))?;
    let mut result = [0i32; 3];
    for component_index in 0..3 {
        let integer_value = json_integer(&array[component_index]).ok_or_else(|| {
            format!("{context_label}: '{field_name}[{component_index}]' deve ser inteiro válido")
        })?;
        if integer_value < i64::from(i32::MIN) || integer_value > i64::from(i32::MAX) {
            return Err(format!(
                "{context_label}: '{field_name}[{component_index}]' deve ser inteiro válido"
            ));
        }
        result[component_index] = integer_value as i32;
    }
    Ok(result)
}

fn resolve_structure_block_id(
    resolved: &ResolvedPack,
    context_label: &str,
    field_label: &str,
    block_name: &str,
) -> Result<u32, String> {
    if block_name.is_empty() || block_name == "." || block_name == "air" || block_name == "core:air"
    {
        return Ok(0);
    }
    let &block_index_found = resolved.block_index.get(block_name).ok_or_else(|| {
        format!("{context_label}: bloco '{block_name}' referenciado em '{field_label}' não encontrado")
    })?;
    Ok(resolved.blocks[block_index_found].assigned_id)
}

fn resolve_structure_voxel_token(
    resolved: &ResolvedPack,
    local_palette: &HashMap<String, u32>,
    context_label: &str,
    field_label: &str,
    token: &str,
) -> Result<u32, String> {
    if let Some(&block_id) = local_palette.get(token) {
        return Ok(block_id);
    }
    resolve_structure_block_id(resolved, context_label, field_label, token)
}

fn fill_static_grid_from_layers_y(
    resolved: &ResolvedPack,
    local_palette: &HashMap<String, u32>,
    context_label: &str,
    size: [u32; 3],
    layers_value: &Value,
    voxel_grid: &mut [u32],
) -> Result<(), String> {
    let layers_array = layers_value
        .as_array()
        .filter(|items| items.len() == size[1] as usize)
        .ok_or_else(|| {
            format!(
                "{context_label}: 'layers_y' deve ter comprimento {} (size.y)",
                size[1]
            )
        })?;
    for (layer_y_index, layer_value) in layers_array.iter().enumerate() {
        let rows_array = layer_value
            .as_array()
            .filter(|items| items.len() == size[2] as usize)
            .ok_or_else(|| {
                format!(
                    "{context_label}: 'layers_y[{layer_y_index}]' deve ter comprimento {} (size.z)",
                    size[2]
                )
            })?;
        for (row_z_index, row_value) in rows_array.iter().enumerate() {
            if let Some(row_string) = row_value.as_str() {
                if row_string.len() != size[0] as usize {
                    return Err(format!(
                        "{context_label}: 'layers_y[{layer_y_index}][{row_z_index}]' tem comprimento {} (esperado {})",
                        row_string.len(),
                        size[0]
                    ));
                }
                for column_x_index in 0..size[0] as usize {
                    let symbol = &row_string[column_x_index..column_x_index + 1];
                    let block_id = if let Some(&palette_block_id) = local_palette.get(symbol) {
                        palette_block_id
                    } else if symbol == " " || symbol == "." {
                        0
                    } else {
                        return Err(format!(
                            "{context_label}: símbolo '{symbol}' em 'layers_y[{layer_y_index}][{row_z_index}][{column_x_index}]' não encontrado em 'palette'"
                        ));
                    };
                    let linear_index = (layer_y_index * (size[2] as usize) + row_z_index)
                        * (size[0] as usize)
                        + column_x_index;
                    voxel_grid[linear_index] = block_id;
                }
            } else if let Some(row_cells) = row_value.as_array() {
                if row_cells.len() != size[0] as usize {
                    return Err(format!(
                        "{context_label}: 'layers_y[{layer_y_index}][{row_z_index}]' tem {} células (esperado {})",
                        row_cells.len(),
                        size[0]
                    ));
                }
                for (column_x_index, cell_value) in row_cells.iter().enumerate() {
                    let cell_token = cell_value.as_str().ok_or_else(|| {
                        format!(
                            "{context_label}: 'layers_y[{layer_y_index}][{row_z_index}][{column_x_index}]' deve ser string"
                        )
                    })?;
                    let block_id = resolve_structure_voxel_token(
                        resolved,
                        local_palette,
                        context_label,
                        &format!("layers_y[{layer_y_index}][{row_z_index}][{column_x_index}]"),
                        cell_token,
                    )?;
                    let linear_index = (layer_y_index * (size[2] as usize) + row_z_index)
                        * (size[0] as usize)
                        + column_x_index;
                    voxel_grid[linear_index] = block_id;
                }
            } else {
                return Err(format!(
                    "{context_label}: 'layers_y[{layer_y_index}][{row_z_index}]' deve ser string ou array de strings"
                ));
            }
        }
    }
    Ok(())
}

fn fill_static_grid_from_voxels(
    resolved: &ResolvedPack,
    local_palette: &HashMap<String, u32>,
    context_label: &str,
    size: [u32; 3],
    voxels_value: &Value,
    voxel_grid: &mut [u32],
) -> Result<(), String> {
    let voxels_array = voxels_value
        .as_array()
        .ok_or_else(|| format!("{context_label}: 'voxels' deve ser array"))?;
    for (voxel_index, voxel_entry) in voxels_array.iter().enumerate() {
        let voxel_object = voxel_entry
            .as_object()
            .ok_or_else(|| format!("{context_label}: 'voxels[{voxel_index}]' deve ser objeto JSON"))?;
        let coordinate = if let Some(pos_value) = voxel_object.get("pos") {
            parse_structure_builder_ivec3(
                context_label,
                &format!("voxels[{voxel_index}].pos"),
                pos_value,
            )?
        } else {
            let x_value = voxel_object.get("x").ok_or_else(|| {
                format!("{context_label}: 'voxels[{voxel_index}]' deve declarar 'pos' ou ('x', 'y', 'z')")
            })?;
            let y_value = voxel_object.get("y").ok_or_else(|| {
                format!("{context_label}: 'voxels[{voxel_index}]' deve declarar 'pos' ou ('x', 'y', 'z')")
            })?;
            let z_value = voxel_object.get("z").ok_or_else(|| {
                format!("{context_label}: 'voxels[{voxel_index}]' deve declarar 'pos' ou ('x', 'y', 'z')")
            })?;
            let coord_x = json_integer(x_value).ok_or_else(|| {
                format!("{context_label}: coordenadas em 'voxels[{voxel_index}]' devem ser inteiros")
            })?;
            let coord_y = json_integer(y_value).ok_or_else(|| {
                format!("{context_label}: coordenadas em 'voxels[{voxel_index}]' devem ser inteiros")
            })?;
            let coord_z = json_integer(z_value).ok_or_else(|| {
                format!("{context_label}: coordenadas em 'voxels[{voxel_index}]' devem ser inteiros")
            })?;
            [coord_x as i32, coord_y as i32, coord_z as i32]
        };

        if coordinate[0] < 0
            || coordinate[0] >= size[0] as i32
            || coordinate[1] < 0
            || coordinate[1] >= size[1] as i32
            || coordinate[2] < 0
            || coordinate[2] >= size[2] as i32
        {
            return Err(format!(
                "{context_label}: coordenada {coordinate:?} em 'voxels[{voxel_index}]' fora dos limites {size:?}"
            ));
        }
        let block_token = voxel_object
            .get("block")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                format!("{context_label}: 'voxels[{voxel_index}]' exige campo 'block' string não vazio")
            })?;
        let block_id = resolve_structure_voxel_token(
            resolved,
            local_palette,
            context_label,
            &format!("voxels[{voxel_index}].block"),
            block_token,
        )?;
        let linear_index = (coordinate[1] as usize * size[2] as usize + coordinate[2] as usize)
            * size[0] as usize
            + coordinate[0] as usize;
        voxel_grid[linear_index] = block_id;
    }
    Ok(())
}

fn parse_underground_climate_document(
    config_option: Option<&Map<String, Value>>,
) -> Result<UndergroundClimateDocument, String> {
    let mut document = UndergroundClimateDocument::default();
    let Some(root_map) = config_option else {
        return Ok(document);
    };
    let Some(climate_value) = root_map.get("climate").filter(|value| !value.is_null()) else {
        return Ok(document);
    };
    let climate_obj = climate_value.as_object().ok_or_else(|| {
        "worldgen.underground_biomes.climate deve ser um objeto JSON".to_string()
    })?;
    if let Some(value) = climate_obj
        .get("temperature_frequency")
        .and_then(json_number)
    {
        document.temperature_frequency = value as f32;
    }
    if let Some(value) = climate_obj
        .get("humidity_frequency")
        .and_then(json_number)
    {
        document.humidity_frequency = value as f32;
    }
    if let Some(value) = climate_obj
        .get("weirdness_frequency")
        .and_then(json_number)
    {
        document.weirdness_frequency = value as f32;
    }
    if let Some(value) = climate_obj.get("vertical_scale").and_then(json_number) {
        document.vertical_scale = value as f32;
    }
    if let Some(noise_value) = climate_obj.get("noise_type").filter(|value| !value.is_null()) {
        document.noise_type = if let Some(noise_name) = noise_value.as_str() {
            match noise_name {
                "simplex" => BIOME_NOISE_TYPE_SIMPLEX,
                "perlin" => BIOME_NOISE_TYPE_PERLIN,
                "cellular" => BIOME_NOISE_TYPE_CELLULAR,
                _ => {
                    return Err(format!(
                        "worldgen.underground_biomes.climate.noise_type desconhecido '{noise_name}'"
                    ));
                }
            }
        } else if let Some(noise_int) = json_integer(noise_value) {
            if !(0..=2).contains(&noise_int) {
                return Err(
                    "worldgen.underground_biomes.climate.noise_type fora de 0..=2".to_string(),
                );
            }
            noise_int as u32
        } else {
            return Err(
                "worldgen.underground_biomes.climate.noise_type deve ser string ou inteiro"
                    .to_string(),
            );
        };
    }
    if let Some(octaves_value) = climate_obj.get("octaves").and_then(json_integer) {
        if octaves_value < 0 || octaves_value > i64::from(u32::MAX) {
            return Err("worldgen.underground_biomes.climate.octaves inválido".to_string());
        }
        document.octaves = octaves_value as u32;
    }
    if let Some(seed_value) = climate_obj.get("seed_offset").and_then(json_integer) {
        document.seed_offset = seed_value as u32;
    }
    for (key, target) in [
        ("temperature_graph", &mut document.temperature_graph),
        ("humidity_graph", &mut document.humidity_graph),
        ("weirdness_graph", &mut document.weirdness_graph),
    ] {
        if let Some(graph_name) = climate_obj
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            *target = Some(graph_name.to_string());
        }
    }
    Ok(document)
}

fn parse_underground_altitude_range(
    context_label: &str,
    value: Option<&Value>,
) -> Result<(i32, i32), String> {
    let mut min_altitude = 0i32;
    let mut max_altitude = MAX_UNDERGROUND_ALTITUDE;
    let Some(value) = value.filter(|item| !item.is_null()) else {
        return Ok((min_altitude, max_altitude));
    };
    let range_object = value
        .as_object()
        .ok_or_else(|| format!("{context_label}: 'altitude' deve ser objeto com 'min' e 'max'"))?;
    if let Some(limit) = range_object.get("min").filter(|item| !item.is_null()) {
        min_altitude = json_integer(limit)
            .filter(|alt| (0..=i64::from(MAX_UNDERGROUND_ALTITUDE)).contains(alt))
            .ok_or_else(|| {
                format!("{context_label}: 'altitude.min' deve ser inteiro entre 0 e {MAX_UNDERGROUND_ALTITUDE}")
            })? as i32;
    }
    if let Some(limit) = range_object.get("max").filter(|item| !item.is_null()) {
        max_altitude = json_integer(limit)
            .filter(|alt| (0..=i64::from(MAX_UNDERGROUND_ALTITUDE)).contains(alt))
            .ok_or_else(|| {
                format!("{context_label}: 'altitude.max' deve ser inteiro entre 0 e {MAX_UNDERGROUND_ALTITUDE}")
            })? as i32;
    }
    if min_altitude > max_altitude {
        return Err(format!(
            "{context_label}: 'altitude.min' maior que 'altitude.max'"
        ));
    }
    Ok((min_altitude, max_altitude))
}

fn parse_cave_depth_range(context_label: &str, value: Option<&Value>) -> Result<[u32; 2], String> {
    let mut depth_range = [DEFAULT_CAVE_BIOME_MINIMUM_DEPTH, DEFAULT_CAVE_BIOME_MAXIMUM_DEPTH];
    let Some(value) = value.filter(|item| !item.is_null()) else {
        return Ok(depth_range);
    };
    let range_object = value
        .as_object()
        .ok_or_else(|| format!("{context_label}: 'depth' deve ser objeto com 'min' e 'max'"))?;
    for (index, key) in ["min", "max"].iter().enumerate() {
        if let Some(limit) = range_object.get(*key).filter(|item| !item.is_null()) {
            let depth = json_integer(limit)
                .filter(|depth| (0..=i64::from(DEFAULT_CAVE_BIOME_MAXIMUM_DEPTH)).contains(depth))
                .ok_or_else(|| {
                    format!("{context_label}: 'depth.{key}' deve ser inteiro entre 0 e {DEFAULT_CAVE_BIOME_MAXIMUM_DEPTH}")
                })?;
            depth_range[index] = depth as u32;
        }
    }
    if depth_range[0] > depth_range[1] {
        return Err(format!("{context_label}: 'depth.min' maior que 'depth.max'"));
    }
    Ok(depth_range)
}

fn resolve_biome_block_id(
    resolved: &ResolvedPack,
    context_label: &str,
    field_name: &str,
    value: Option<&Value>,
    required: bool,
) -> Result<u32, String> {
    let Some(value) = value.filter(|item| !item.is_null()) else {
        if required {
            return Err(format!("{context_label}: campo '{field_name}' obrigatório"));
        }
        return Ok(0);
    };
    let Some(block_name) = value.as_str().filter(|name| !name.is_empty()) else {
        if required {
            return Err(format!(
                "{context_label}: campo '{field_name}' deve ser string não vazia"
            ));
        }
        return Ok(0);
    };
    let &block_idx = resolved.block_index.get(block_name).ok_or_else(|| {
        format!("{context_label}: bloco '{block_name}' referenciado em '{field_name}' não encontrado")
    })?;
    Ok(resolved.blocks[block_idx].assigned_id)
}

fn parse_biome_layer(
    context_label: &str,
    layer_object: &Map<String, Value>,
) -> Result<BiomeNoiseLayer, String> {
    let amplitude = layer_object
        .get("amplitude")
        .and_then(json_number)
        .ok_or_else(|| {
            format!("{context_label}: campos 'amplitude', 'frequency' e 'octaves' obrigatórios")
        })?;
    let frequency = layer_object
        .get("frequency")
        .and_then(json_number)
        .ok_or_else(|| {
            format!("{context_label}: campos 'amplitude', 'frequency' e 'octaves' obrigatórios")
        })?;
    let octaves = layer_object
        .get("octaves")
        .and_then(json_number)
        .ok_or_else(|| {
            format!("{context_label}: campos 'amplitude', 'frequency' e 'octaves' obrigatórios")
        })?;
    if !(1.0..=8.0).contains(&octaves) {
        return Err(format!("{context_label}: 'octaves' = {octaves} fora de 1..8"));
    }

    let type_str = layer_object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{context_label}: campo 'type' obrigatório"))?;
    let noise_type = match type_str {
        "simplex" => BIOME_NOISE_TYPE_SIMPLEX,
        "perlin" => BIOME_NOISE_TYPE_PERLIN,
        "cellular" => BIOME_NOISE_TYPE_CELLULAR,
        _ => {
            return Err(format!(
                "{context_label}: 'type' desconhecido '{type_str}' (simplex|perlin|cellular)"
            ));
        }
    };

    let mut operation = BIOME_NOISE_OP_ADD;
    if let Some(op_val) = layer_object.get("op") {
        let op_str = op_val
            .as_str()
            .ok_or_else(|| format!("{context_label}: 'op' deve ser string"))?;
        operation = match op_str {
            "add" | "adicao" => BIOME_NOISE_OP_ADD,
            "subtract" | "subtracao" => BIOME_NOISE_OP_SUBTRACT,
            _ => {
                return Err(format!(
                    "{context_label}: 'op' desconhecido '{op_str}' (add|subtract)"
                ));
            }
        };
    }

    Ok(BiomeNoiseLayer {
        amplitude: amplitude as f32,
        frequencia: frequency as f32,
        oitavas: octaves as u32,
        tipo: noise_type,
        operacao: operation,
        padding: [0; 3],
    })
}
