use std::collections::HashMap;

use serde_json::{Map, Value};
use vox_vpack::wasm_reflect::{
    ReflectFieldKind, ReflectedComponentSchema, ReflectedFieldSchema, parse_wasm_reflection,
};
use vox_vpack::{
    BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY, BlockDefinition, ENTITY_PREFAB_TARGET_BLOCK,
    ENTITY_PREFAB_TARGET_MOB, ENTITY_PREFAB_TARGET_STRUCTURE, VpackEntityPrefab, fnv1a_64,
};

use crate::builder::BuiltStructures;
use crate::resolver::{ResolvedPack, canonicalize_resource_id};

const STRUCTURE_EVENT_ON_SPAWN: u32 = 1;

struct ComponentFieldMeta {
    semantic_kind: String,
    default_value: Option<Value>,
}

pub(crate) fn build_entity_prefabs(
    resolved: &ResolvedPack,
    block_registry: &mut [BlockDefinition],
    built_structures: &mut BuiltStructures,
) -> Result<Vec<VpackEntityPrefab>, String> {
    let mut schemas = HashMap::new();
    register_native_component_schemas(&mut schemas);

    for module in &resolved.ecs_wasm_modules {
        for schema in parse_wasm_reflection(&module.wasm_bytes) {
            schemas.insert(schema.name.clone(), schema);
        }
    }

    let mut field_metas = HashMap::new();
    parse_component_json_metas(resolved, &mut field_metas);

    let mut output = Vec::new();

    for block_id in 1..resolved.block_id_order.len() {
        let block_idx = resolved.block_id_order[block_id];
        if block_idx < 0 {
            continue;
        }
        let block_entry = &resolved.blocks[block_idx as usize];
        let Some(comps_obj) = block_entry.fields.get("components").and_then(Value::as_object)
        else {
            continue;
        };
        if comps_obj.is_empty() {
            continue;
        }
        let count_before = output.len();
        serialize_entity_components(
            ENTITY_PREFAB_TARGET_BLOCK,
            block_id as u32,
            &block_entry.owner_mod,
            &format!("bloco '{}'", block_entry.canonical_name),
            comps_obj,
            &schemas,
            &field_metas,
            resolved,
            built_structures,
            &mut output,
        )?;
        if output.len() > count_before {
            block_registry[block_id].flags |= BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY;
        }
    }

    for (mob_index, mob_entry) in resolved.mob_species.iter().enumerate() {
        let Ok(Value::Object(root_obj)) = serde_json::from_str::<Value>(&mob_entry.value) else {
            continue;
        };
        let Some(comps_obj) = root_obj.get("components").and_then(Value::as_object) else {
            continue;
        };
        if comps_obj.is_empty() {
            continue;
        }
        let owner_mod = extract_namespace(&mob_entry.key);
        serialize_entity_components(
            ENTITY_PREFAB_TARGET_MOB,
            mob_index as u32,
            owner_mod,
            &format!("mob '{}'", mob_entry.key),
            comps_obj,
            &schemas,
            &field_metas,
            resolved,
            built_structures,
            &mut output,
        )?;
    }

    for struct_entry in &resolved.structures {
        let Some(&struct_id) = built_structures.index_by_name.get(&struct_entry.canonical_name)
        else {
            continue;
        };
        let Some(comps_obj) = struct_entry.fields.get("components").and_then(Value::as_object)
        else {
            continue;
        };
        if comps_obj.is_empty() {
            continue;
        }
        let count_before = output.len();
        serialize_entity_components(
            ENTITY_PREFAB_TARGET_STRUCTURE,
            struct_id,
            &struct_entry.owner_mod,
            &format!("estrutura '{}'", struct_entry.canonical_name),
            comps_obj,
            &schemas,
            &field_metas,
            resolved,
            built_structures,
            &mut output,
        )?;
        if output.len() > count_before {
            built_structures.definitions[struct_id as usize].event_mask |= STRUCTURE_EVENT_ON_SPAWN;
        }
    }

    Ok(output)
}

fn field_schema(
    name: &str,
    kind: ReflectFieldKind,
    offset: u16,
    size: u16,
) -> ReflectedFieldSchema {
    ReflectedFieldSchema {
        name: name.to_string(),
        kind,
        offset,
        size,
    }
}

fn insert_schema(
    schemas: &mut HashMap<String, ReflectedComponentSchema>,
    name: &str,
    size: u32,
    align: u32,
    fields: Vec<ReflectedFieldSchema>,
) {
    schemas.insert(
        name.to_string(),
        ReflectedComponentSchema {
            name: name.to_string(),
            size,
            align,
            fields,
        },
    );
}

fn register_native_component_schemas(schemas: &mut HashMap<String, ReflectedComponentSchema>) {
    use ReflectFieldKind::*;
    insert_schema(
        schemas,
        "vox:transform",
        24,
        4,
        vec![
            field_schema("position", Vec3F32, 0, 12),
            field_schema("rotation", Vec3F32, 12, 12),
        ],
    );
    insert_schema(
        schemas,
        "vox:velocity",
        12,
        4,
        vec![field_schema("linear", Vec3F32, 0, 12)],
    );
    insert_schema(
        schemas,
        "vox:voxel_position",
        12,
        4,
        vec![field_schema("coord", Vec3I32, 0, 12)],
    );
    insert_schema(
        schemas,
        "vox:voxel_block_id",
        4,
        4,
        vec![field_schema("block_id", U32, 0, 4)],
    );
    insert_schema(
        schemas,
        "vox:last_simulated_tick",
        8,
        8,
        vec![field_schema("tick", U64, 0, 8)],
    );
    insert_schema(
        schemas,
        "vox:dynamic_voxel_light",
        16,
        4,
        vec![
            field_schema("intensity_scale", F32, 0, 4),
            field_schema("range_scale", F32, 4, 4),
            field_schema("flicker_boost", F32, 8, 4),
            field_schema("active", U32, 12, 4),
        ],
    );
    insert_schema(schemas, "vox:player_tag", 0, 1, Vec::new());
    insert_schema(
        schemas,
        "vox:mob_species_id",
        2,
        2,
        vec![field_schema("species_id", U16, 0, 2)],
    );
    insert_schema(
        schemas,
        "vox:mob_vitals",
        20,
        4,
        vec![
            field_schema("health", F32, 0, 4),
            field_schema("hunger", F32, 4, 4),
            field_schema("fear", F32, 8, 4),
            field_schema("energy", F32, 12, 4),
            field_schema("ai_phase", U16, 16, 2),
            field_schema("reserved", U16, 18, 2),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_brain_state",
        40,
        8,
        vec![
            field_schema("active_action", U8, 0, 1),
            field_schema("sub_stage", U8, 1, 1),
            field_schema("reserved", U16, 2, 2),
            field_schema("action_timer", F32, 4, 4),
            field_schema("hysteresis_bonus", F32, 8, 4),
            field_schema("target_voxel", Vec3I32, 12, 12),
            field_schema("has_target_voxel", U32, 24, 4),
            field_schema("target_entity_bits", U64, 32, 8),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_animation_intent",
        24,
        4,
        vec![
            field_schema("action_id", U8, 0, 1),
            field_schema("sub_stage", U8, 1, 1),
            field_schema("grounded", U8, 2, 1),
            field_schema("frozen", U8, 3, 1),
            field_schema("speed_ratio", F32, 4, 4),
            field_schema("look_target", Vec3F32, 8, 12),
            field_schema("has_look_target", U32, 20, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_locomotion",
        52,
        4,
        vec![
            field_schema("desired_velocity_xz", Vec2F32, 0, 8),
            field_schema("velocity", Vec3F32, 8, 12),
            field_schema("yaw_radians", F32, 20, 4),
            field_schema("max_step_up", F32, 24, 4),
            field_schema("min_step_width", F32, 28, 4),
            field_schema("snap_to_ground", F32, 32, 4),
            field_schema("half_extents", Vec3F32, 36, 12),
            field_schema("grounded", U8, 48, 1),
            field_schema("frozen", U8, 49, 1),
            field_schema("jump_requested", U8, 50, 1),
            field_schema("locomotion_mode", U8, 51, 1),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_movement_config",
        24,
        4,
        vec![
            field_schema("walk_speed", F32, 0, 4),
            field_schema("flee_speed", F32, 4, 4),
            field_schema("half_extents", Vec3F32, 8, 12),
            field_schema("max_step_up", U8, 20, 1),
            field_schema("max_safe_drop", U8, 21, 1),
            field_schema("reserved", U16, 22, 2),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_herbivore_ai",
        40,
        8,
        vec![
            field_schema("edible_tag_hash", U64, 0, 8),
            field_schema("perception_radius", I32, 8, 4),
            field_schema("flee_trigger_distance", F32, 12, 4),
            field_schema("flee_safe_distance", F32, 16, 4),
            field_schema("hysteresis_bonus", F32, 20, 4),
            field_schema("hunger_decay_per_second", F32, 24, 4),
            field_schema("graze_duration_seconds", F32, 28, 4),
            field_schema("graze_satiety_gain", F32, 32, 4),
            field_schema("grazed_replacement_block_id", U32, 36, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_perception",
        48,
        8,
        vec![
            field_schema("vision_radius", F32, 0, 4),
            field_schema("hearing_radius", F32, 4, 4),
            field_schema("block_scan_radius", I32, 8, 4),
            field_schema("fov_cos", F32, 12, 4),
            field_schema("require_los", U8, 16, 1),
            field_schema("nearest_threat_pos", Vec3F32, 20, 12),
            field_schema("nearest_threat_dist", F32, 32, 4),
            field_schema("threat_kind", U8, 36, 1),
            field_schema("nearest_threat_entity_bits", U64, 40, 8),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_diet",
        72,
        8,
        vec![
            field_schema("edible_block_tag_hashes", U64, 0, 32),
            field_schema("edible_block_tag_count", U32, 32, 4),
            field_schema("search_radius", I32, 36, 4),
            field_schema("hunger_decay_per_second", F32, 40, 4),
            field_schema("graze_duration_seconds", F32, 44, 4),
            field_schema("satiety_gain", F32, 48, 4),
            field_schema("grazed_replacement_block_id", U32, 52, 4),
            field_schema("hysteresis_bonus", F32, 56, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_fear",
        88,
        8,
        vec![
            field_schema("fear_mob_tag_hashes", U64, 0, 32),
            field_schema("fear_block_tag_hashes", U64, 32, 32),
            field_schema("fear_mob_tag_count", U32, 64, 4),
            field_schema("fear_block_tag_count", U32, 68, 4),
            field_schema("trigger_distance", F32, 72, 4),
            field_schema("safe_distance", F32, 76, 4),
            field_schema("fear_flags", U32, 80, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_ground_locomotion",
        64,
        8,
        vec![
            field_schema("avoid_block_tag_hashes", U64, 0, 32),
            field_schema("avoid_block_tag_count", U32, 32, 4),
            field_schema("walk_speed", F32, 36, 4),
            field_schema("flee_speed", F32, 40, 4),
            field_schema("half_extents", Vec3F32, 44, 12),
            field_schema("max_step_up", U8, 56, 1),
            field_schema("max_safe_drop", U8, 57, 1),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_aerial_locomotion",
        64,
        8,
        vec![
            field_schema("perch_block_tag_hashes", U64, 0, 16),
            field_schema("perch_block_tag_count", U32, 16, 4),
            field_schema("cruise_speed", F32, 20, 4),
            field_schema("flee_speed", F32, 24, 4),
            field_schema("min_agl", F32, 28, 4),
            field_schema("max_agl", F32, 32, 4),
            field_schema("vertical_speed", F32, 36, 4),
            field_schema("obstacle_avoid_radius", F32, 40, 4),
            field_schema("perch_chance", F32, 44, 4),
            field_schema("perch_timer", F32, 48, 4),
            field_schema("aerial_flags", U32, 52, 4),
            field_schema("target_altitude", F32, 56, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_brain_override",
        32,
        8,
        vec![
            field_schema("override_action", U8, 0, 1),
            field_schema("override_priority", U8, 1, 1),
            field_schema("active", U8, 2, 1),
            field_schema("ttl_ticks", U32, 4, 4),
            field_schema("target_pos", Vec3F32, 8, 12),
            field_schema("has_target_pos", U32, 20, 4),
            field_schema("target_entity_bits", U64, 24, 8),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_lifecycle",
        64,
        8,
        vec![
            field_schema("mother_entity_bits", U64, 0, 8),
            field_schema("damage_author_bits", U64, 8, 8),
            field_schema("last_update_tick", U64, 16, 8),
            field_schema("age_seconds", F32, 24, 4),
            field_schema("adult_age_seconds", F32, 28, 4),
            field_schema("max_age_seconds", F32, 32, 4),
            field_schema("baby_scale", F32, 36, 4),
            field_schema("scale", F32, 40, 4),
            field_schema("litter_cooldown_seconds", F32, 44, 4),
            field_schema("death_timer_seconds", F32, 48, 4),
            field_schema("lifecycle_flags", U32, 52, 4),
            field_schema("damage_cause", U32, 56, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_predation",
        64,
        8,
        vec![
            field_schema("prey_mob_tag_hashes", U64, 0, 32),
            field_schema("prey_mob_tag_count", U32, 32, 4),
            field_schema("hunt_speed", F32, 36, 4),
            field_schema("attack_reach", F32, 40, 4),
            field_schema("attack_damage", F32, 44, 4),
            field_schema("attack_interval_seconds", F32, 48, 4),
            field_schema("satiety_gain", F32, 52, 4),
            field_schema("give_up_seconds", F32, 56, 4),
            field_schema("attack_cooldown_seconds", F32, 60, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_herd",
        48,
        8,
        vec![
            field_schema("companion_mob_tag_hash", U64, 0, 8),
            field_schema("herd_radius", F32, 8, 4),
            field_schema("cohesion", F32, 12, 4),
            field_schema("alert_radius", F32, 16, 4),
            field_schema("alert_max_hops", U32, 20, 4),
            field_schema("alert_timer_seconds", F32, 24, 4),
            field_schema("alert_hops", U32, 28, 4),
            field_schema("alert_position", Vec3F32, 32, 12),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_needs",
        48,
        4,
        vec![
            field_schema("thirst", F32, 0, 4),
            field_schema("sleepiness", F32, 4, 4),
            field_schema("loneliness", F32, 8, 4),
            field_schema("thirst_per_second", F32, 12, 4),
            field_schema("sleepiness_per_second", F32, 16, 4),
            field_schema("loneliness_per_second", F32, 20, 4),
            field_schema("drink_seconds", F32, 24, 4),
            field_schema("water_search_radius", F32, 28, 4),
            field_schema("sleep_start_day_fraction", F32, 32, 4),
            field_schema("sleep_end_day_fraction", F32, 36, 4),
            field_schema("needs_flags", U32, 40, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_home",
        24,
        4,
        vec![
            field_schema("home_position", Vec3F32, 0, 12),
            field_schema("home_radius", F32, 12, 4),
            field_schema("home_flags", U32, 16, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:mob_aquatic_locomotion",
        48,
        4,
        vec![
            field_schema("swim_speed", F32, 0, 4),
            field_schema("flee_speed", F32, 4, 4),
            field_schema("vertical_speed", F32, 8, 4),
            field_schema("min_depth", F32, 12, 4),
            field_schema("max_depth", F32, 16, 4),
            field_schema("buoyancy", F32, 20, 4),
            field_schema("obstacle_avoid_radius", F32, 24, 4),
            field_schema("max_out_of_water_seconds", F32, 28, 4),
            field_schema("out_of_water_seconds", F32, 32, 4),
            field_schema("target_depth", F32, 36, 4),
            field_schema("aquatic_flags", U32, 40, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:explosive_fuse",
        32,
        4,
        vec![
            field_schema("remaining_ticks", U32, 0, 4),
            field_schema("power", F32, 4, 4),
            field_schema("radius", F32, 8, 4),
            field_schema("knockback_impulse", F32, 12, 4),
            field_schema("entity_damage", F32, 16, 4),
            field_schema("fire_chance", F32, 20, 4),
            field_schema("chain_delay_ticks", U32, 24, 4),
            field_schema("flags", U32, 28, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:fuel_burner",
        24,
        4,
        vec![
            field_schema("remaining_seconds", F32, 0, 4),
            field_schema("max_seconds", F32, 4, 4),
            field_schema("low_fuel_threshold", F32, 8, 4),
            field_schema("depleted_block_id", U32, 12, 4),
            field_schema("burn_rate", F32, 16, 4),
            field_schema("flags", U32, 20, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:light_animator",
        24,
        4,
        vec![
            field_schema("profile", U8, 0, 1),
            field_schema("base_intensity", F32, 4, 4),
            field_schema("base_range", F32, 8, 4),
            field_schema("amplitude", F32, 12, 4),
            field_schema("frequency_hz", F32, 16, 4),
            field_schema("phase_offset", F32, 20, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:audio_trigger_box",
        44,
        4,
        vec![
            field_schema("minimum", Vec3F32, 0, 12),
            field_schema("maximum", Vec3F32, 12, 12),
            field_schema("fade_blocks", F32, 24, 4),
            field_schema("zone_id", U32, 28, 4),
            field_schema("enter_sound_id", U32, 32, 4),
            field_schema("exit_sound_id", U32, 36, 4),
            field_schema("priority", I32, 40, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:wind_source",
        28,
        4,
        vec![
            field_schema("direction", Vec3F32, 0, 12),
            field_schema("range", F32, 12, 4),
            field_schema("radius", F32, 16, 4),
            field_schema("strength", F32, 20, 4),
            field_schema("flags", U32, 24, 4),
        ],
    );
    insert_schema(
        schemas,
        "vox:wind_resistance",
        4,
        4,
        vec![field_schema("resistance", F32, 0, 4)],
    );
    insert_schema(
        schemas,
        "vox:structure_instance",
        28,
        4,
        vec![
            field_schema("structure_id", U32, 0, 4),
            field_schema("instance_index", U32, 4, 4),
            field_schema("instance_generation", U32, 8, 4),
            field_schema("rotation_yaw", U32, 12, 4),
            field_schema("anchor", Vec3I32, 16, 12),
        ],
    );
}

fn parse_component_json_metas(
    resolved: &ResolvedPack,
    out: &mut HashMap<String, ComponentFieldMeta>,
) {
    for pair in &resolved.ecs_component_schemas {
        let Ok(Value::Object(root_obj)) = serde_json::from_str::<Value>(&pair.value) else {
            continue;
        };
        let comp_id = root_obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or(&pair.key);
        let Some(fields_arr) = root_obj.get("fields").and_then(Value::as_array) else {
            continue;
        };
        for item in fields_arr {
            let Some(fobj) = item.as_object() else {
                continue;
            };
            let Some(fname) = fobj
                .get("name")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            let semantic_kind = fobj
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let default_value = fobj.get("default").cloned();
            out.insert(
                format!("{comp_id}::{fname}"),
                ComponentFieldMeta {
                    semantic_kind,
                    default_value,
                },
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn serialize_entity_components(
    target_kind: u8,
    target_id: u32,
    owner_mod: &str,
    context_label: &str,
    comps_obj: &Map<String, Value>,
    schemas: &HashMap<String, ReflectedComponentSchema>,
    field_metas: &HashMap<String, ComponentFieldMeta>,
    resolved: &ResolvedPack,
    built_structures: &BuiltStructures,
    out: &mut Vec<VpackEntityPrefab>,
) -> Result<(), String> {
    for (raw_name, comp_value) in comps_obj {
        let canonical_name = canonicalize_resource_id(owner_mod, raw_name);
        let schema = schemas.get(&canonical_name).ok_or_else(|| {
            format!(
                "{context_label}: componente '{canonical_name}' não encontrado em schemas nativos ou vox_reflect"
            )
        })?;
        let mut raw_bytes = vec![0u8; schema.size as usize];
        for field in &schema.fields {
            let meta_key = format!("{canonical_name}::{}", field.name);
            if let Some(meta) = field_metas.get(&meta_key)
                && let Some(ref default_value) = meta.default_value
            {
                let start = field.offset as usize;
                let end = start + field.size as usize;
                write_prefab_field(
                    &mut raw_bytes[start..end],
                    field,
                    &meta.semantic_kind,
                    default_value,
                    owner_mod,
                    &format!("{context_label}.components.{canonical_name}.{}", field.name),
                    resolved,
                    built_structures,
                )?;
            }
        }
        if let Some(comp_obj) = comp_value.as_object() {
            for field in &schema.fields {
                let Some(fval) = comp_obj.get(&field.name) else {
                    continue;
                };
                let meta_key = format!("{canonical_name}::{}", field.name);
                let semantic_kind = field_metas
                    .get(&meta_key)
                    .map(|meta| meta.semantic_kind.as_str())
                    .unwrap_or("");
                let start = field.offset as usize;
                let end = start + field.size as usize;
                write_prefab_field(
                    &mut raw_bytes[start..end],
                    field,
                    semantic_kind,
                    fval,
                    owner_mod,
                    &format!("{context_label}.components.{canonical_name}.{}", field.name),
                    resolved,
                    built_structures,
                )?;
                if let Some(arr) = fval.as_array()
                    && field.kind == ReflectFieldKind::U64
                    && let Some(prefix) = field.name.strip_suffix("_hashes")
                {
                    let count_name = format!("{prefix}_count");
                    if !comp_obj.contains_key(&count_name)
                        && let Some(count_field) = schema.fields.iter().find(|candidate| {
                            candidate.name == count_name
                                && candidate.kind == ReflectFieldKind::U32
                                && candidate.size >= 4
                        })
                    {
                        let count = arr.len().min((field.size as usize) / 8) as u32;
                        let offset = count_field.offset as usize;
                        raw_bytes[offset..offset + 4].copy_from_slice(&count.to_le_bytes());
                    }
                }
            }
        }
        out.push(VpackEntityPrefab {
            target_kind,
            target_id,
            component_name: canonical_name,
            raw_bytes,
        });
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_prefab_field(
    dst: &mut [u8],
    field: &ReflectedFieldSchema,
    semantic_kind: &str,
    value: &Value,
    owner_mod: &str,
    label: &str,
    resolved: &ResolvedPack,
    built_structures: &BuiltStructures,
) -> Result<(), String> {
    if let Some(str_val) = value.as_str() {
        if semantic_kind == "block_tag_ref" || field.kind == ReflectFieldKind::U64 {
            let hash = fnv1a_64(str_val.as_bytes());
            if dst.len() >= 8 {
                dst[..8].copy_from_slice(&hash.to_le_bytes());
            }
            return Ok(());
        }
        if semantic_kind == "structure_ref" {
            let qualified = canonicalize_resource_id(owner_mod, str_val);
            let &sid = built_structures
                .index_by_name
                .get(&qualified)
                .ok_or_else(|| format!("{label}: estrutura '{qualified}' não encontrada"))?;
            if dst.len() >= 4 {
                dst[..4].copy_from_slice(&sid.to_le_bytes());
            }
            return Ok(());
        }
        if semantic_kind == "mob_species_ref" {
            let qualified = canonicalize_resource_id(owner_mod, str_val);
            let &idx = resolved
                .mob_species_index
                .get(&qualified)
                .ok_or_else(|| format!("{label}: mob '{qualified}' não encontrado"))?;
            if dst.len() >= 4 {
                dst[..4].copy_from_slice(&(idx as u32).to_le_bytes());
            } else if dst.len() >= 2 {
                dst[..2].copy_from_slice(&(idx as u16).to_le_bytes());
            }
            return Ok(());
        }
        if field.kind == ReflectFieldKind::U32 || semantic_kind == "block_ref" {
            let mut block_id: u32 = 0;
            if str_val != "air" && str_val != "core:air" && !str_val.is_empty() {
                let qualified = canonicalize_resource_id(owner_mod, str_val);
                let &bidx = resolved
                    .block_index
                    .get(&qualified)
                    .ok_or_else(|| format!("{label}: bloco '{qualified}' não encontrado"))?;
                block_id = resolved.blocks[bidx].assigned_id;
            }
            if dst.len() >= 4 {
                dst[..4].copy_from_slice(&block_id.to_le_bytes());
            }
            return Ok(());
        }
    }

    match field.kind {
        ReflectFieldKind::U8 => {
            if let Some(number) = value.as_f64()
                && !dst.is_empty()
            {
                dst[0] = number as u8;
            }
        }
        ReflectFieldKind::I8 => {
            if let Some(number) = value.as_f64()
                && !dst.is_empty()
            {
                dst[0] = (number as i8) as u8;
            }
        }
        ReflectFieldKind::U16 => {
            if let Some(number) = value.as_f64()
                && dst.len() >= 2
            {
                dst[..2].copy_from_slice(&(number as u16).to_le_bytes());
            }
        }
        ReflectFieldKind::I16 => {
            if let Some(number) = value.as_f64()
                && dst.len() >= 2
            {
                dst[..2].copy_from_slice(&(number as i16).to_le_bytes());
            }
        }
        ReflectFieldKind::U32 => {
            if let Some(number) = value.as_f64()
                && dst.len() >= 4
            {
                dst[..4].copy_from_slice(&(number as u32).to_le_bytes());
            }
        }
        ReflectFieldKind::I32 => {
            if let Some(number) = value.as_f64()
                && dst.len() >= 4
            {
                dst[..4].copy_from_slice(&(number as i32).to_le_bytes());
            }
        }
        ReflectFieldKind::U64 => {
            if let Some(arr) = value.as_array() {
                let count = arr.len().min(dst.len() / 8);
                for (index, item) in arr.iter().take(count).enumerate() {
                    let hash = if let Some(text) = item.as_str() {
                        fnv1a_64(text.as_bytes())
                    } else if let Some(number) = item.as_f64() {
                        number as u64
                    } else {
                        0
                    };
                    dst[index * 8..index * 8 + 8].copy_from_slice(&hash.to_le_bytes());
                }
            } else if let Some(number) = value.as_f64()
                && dst.len() >= 8
            {
                dst[..8].copy_from_slice(&(number as u64).to_le_bytes());
            }
        }
        ReflectFieldKind::I64 => {
            if let Some(number) = value.as_f64()
                && dst.len() >= 8
            {
                dst[..8].copy_from_slice(&(number as i64).to_le_bytes());
            }
        }
        ReflectFieldKind::F32 => {
            if let Some(number) = value.as_f64()
                && dst.len() >= 4
            {
                dst[..4].copy_from_slice(&(number as f32).to_le_bytes());
            }
        }
        ReflectFieldKind::F64 => {
            if let Some(number) = value.as_f64()
                && dst.len() >= 8
            {
                dst[..8].copy_from_slice(&number.to_le_bytes());
            }
        }
        ReflectFieldKind::Bool => {
            if !dst.is_empty() {
                if let Some(flag) = value.as_bool() {
                    dst[0] = u8::from(flag);
                } else if let Some(number) = value.as_f64() {
                    dst[0] = u8::from(number != 0.0);
                }
            }
        }
        ReflectFieldKind::Vec2F32 | ReflectFieldKind::Vec3F32 | ReflectFieldKind::Vec4F32 => {
            if let Some(arr) = value.as_array() {
                let count = arr.len().min(dst.len() / 4);
                for (index, item) in arr.iter().take(count).enumerate() {
                    if let Some(number) = item.as_f64() {
                        dst[index * 4..index * 4 + 4].copy_from_slice(&(number as f32).to_le_bytes());
                    }
                }
            }
        }
        ReflectFieldKind::Vec3I32 => {
            if let Some(arr) = value.as_array() {
                let count = arr.len().min(dst.len() / 4);
                for (index, item) in arr.iter().take(count).enumerate() {
                    if let Some(number) = item.as_f64() {
                        dst[index * 4..index * 4 + 4].copy_from_slice(&(number as i32).to_le_bytes());
                    }
                }
            }
        }
    }
    Ok(())
}

fn extract_namespace(qualified_name: &str) -> &str {
    match qualified_name.split_once(':') {
        Some((namespace, _)) if !namespace.is_empty() => namespace,
        _ => "core",
    }
}
