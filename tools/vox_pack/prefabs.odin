package main

import "core:encoding/json"
import "core:fmt"
import "core:mem"
import "core:strings"
import vpack "../vpack"

REFLECT_KIND_U8 :: u8(1)
REFLECT_KIND_I8 :: u8(2)
REFLECT_KIND_U16 :: u8(3)
REFLECT_KIND_I16 :: u8(4)
REFLECT_KIND_U32 :: u8(5)
REFLECT_KIND_I32 :: u8(6)
REFLECT_KIND_U64 :: u8(7)
REFLECT_KIND_I64 :: u8(8)
REFLECT_KIND_F32 :: u8(9)
REFLECT_KIND_F64 :: u8(10)
REFLECT_KIND_BOOL :: u8(11)
REFLECT_KIND_VEC2_F32 :: u8(12)
REFLECT_KIND_VEC3_F32 :: u8(13)
REFLECT_KIND_VEC4_F32 :: u8(14)
REFLECT_KIND_VEC3_I32 :: u8(15)

ComponentFieldMeta :: struct {
	semantic_kind: string,
	default_value: json.Value,
	has_default:   bool,
}

build_entity_prefabs :: proc(
	resolved: ^ResolvedPack,
	block_registry: []vpack.BlockDefinition,
	built_structures: ^BuiltStructures,
) -> []vpack.VpackEntityPrefab {
	schemas := make(map[string]vpack.ReflectedComponentSchema, 32, context.temp_allocator)
	register_native_component_schemas(&schemas)

	for module in resolved.ecs_wasm_modules {
		reflected := vpack.parse_wasm_reflection(module.wasm_bytes, context.temp_allocator)
		for schema in reflected {
			schemas[schema.name] = schema
		}
	}

	field_metas := make(map[string]ComponentFieldMeta, 64, context.temp_allocator)
	parse_component_json_metas(resolved, &field_metas)

	out := make([dynamic]vpack.VpackEntityPrefab, 0, 32)

	for block_id in 1 ..< len(resolved.block_id_order) {
		block_idx := resolved.block_id_order[block_id]
		if block_idx < 0 {
			continue
		}
		block_entry := resolved.blocks[block_idx]
		comps_val, has_comps := block_entry.fields["components"]
		if !has_comps || comps_val == nil {
			continue
		}
		comps_obj, is_obj := comps_val.(json.Object)
		if !is_obj || len(comps_obj) == 0 {
			continue
		}
		count_before := len(out)
		serialize_entity_components(
			vpack.ENTITY_PREFAB_TARGET_BLOCK,
			u32(block_id),
			block_entry.owner_mod,
			fmt.tprintf("bloco '{}'", block_entry.canonical_name),
			comps_obj,
			schemas,
			field_metas,
			resolved,
			built_structures,
			&out,
		)
		if len(out) > count_before {
			block_registry[block_id].flags |= vpack.BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY
		}
	}

	for mob_entry, mob_index in resolved.mob_species {
		parsed, err := json.parse_string(mob_entry.value, allocator = context.temp_allocator)
		if err != .None {
			continue
		}
		root_obj, is_root := parsed.(json.Object)
		if !is_root {
			continue
		}
		comps_val, has_comps := root_obj["components"]
		if !has_comps || comps_val == nil {
			continue
		}
		comps_obj, is_obj := comps_val.(json.Object)
		if !is_obj || len(comps_obj) == 0 {
			continue
		}
		owner_mod := extract_namespace(mob_entry.key)
		serialize_entity_components(
			vpack.ENTITY_PREFAB_TARGET_MOB,
			u32(mob_index),
			owner_mod,
			fmt.tprintf("mob '{}'", mob_entry.key),
			comps_obj,
			schemas,
			field_metas,
			resolved,
			built_structures,
			&out,
		)
	}

	for struct_entry in resolved.structures {
		struct_id, found_id := built_structures.index_by_name[struct_entry.canonical_name]
		if !found_id {
			continue
		}
		comps_val, has_comps := struct_entry.fields["components"]
		if !has_comps || comps_val == nil {
			continue
		}
		comps_obj, is_obj := comps_val.(json.Object)
		if !is_obj || len(comps_obj) == 0 {
			continue
		}
		count_before := len(out)
		serialize_entity_components(
			vpack.ENTITY_PREFAB_TARGET_STRUCTURE,
			struct_id,
			struct_entry.owner_mod,
			fmt.tprintf("estrutura '{}'", struct_entry.canonical_name),
			comps_obj,
			schemas,
			field_metas,
			resolved,
			built_structures,
			&out,
		)
		if len(out) > count_before {
			built_structures.definitions[struct_id].event_mask |= vpack.STRUCTURE_EVENT_ON_SPAWN
		}
	}

	if len(out) == 0 {
		delete(out)
		return nil
	}
	return out[:]
}

@(private="file")
register_native_component_schemas :: proc(schemas: ^map[string]vpack.ReflectedComponentSchema) {
	schemas^["vox:transform"] = make_schema("vox:transform", 24, 4, []vpack.ReflectedFieldSchema{
		{"position", REFLECT_KIND_VEC3_F32, 0, 12},
		{"rotation", REFLECT_KIND_VEC3_F32, 12, 12},
	})
	schemas^["vox:velocity"] = make_schema("vox:velocity", 12, 4, []vpack.ReflectedFieldSchema{
		{"linear", REFLECT_KIND_VEC3_F32, 0, 12},
	})
	schemas^["vox:voxel_position"] = make_schema("vox:voxel_position", 12, 4, []vpack.ReflectedFieldSchema{
		{"coord", REFLECT_KIND_VEC3_I32, 0, 12},
	})
	schemas^["vox:voxel_block_id"] = make_schema("vox:voxel_block_id", 4, 4, []vpack.ReflectedFieldSchema{
		{"block_id", REFLECT_KIND_U32, 0, 4},
	})
	schemas^["vox:last_simulated_tick"] = make_schema("vox:last_simulated_tick", 8, 8, []vpack.ReflectedFieldSchema{
		{"tick", REFLECT_KIND_U64, 0, 8},
	})
	schemas^["vox:dynamic_voxel_light"] = make_schema("vox:dynamic_voxel_light", 16, 4, []vpack.ReflectedFieldSchema{
		{"intensity_scale", REFLECT_KIND_F32, 0, 4},
		{"range_scale", REFLECT_KIND_F32, 4, 4},
		{"flicker_boost", REFLECT_KIND_F32, 8, 4},
		{"active", REFLECT_KIND_U32, 12, 4},
	})
	schemas^["vox:player_tag"] = make_schema("vox:player_tag", 0, 1, nil)
	schemas^["vox:mob_species_id"] = make_schema("vox:mob_species_id", 2, 2, []vpack.ReflectedFieldSchema{
		{"species_id", REFLECT_KIND_U16, 0, 2},
	})
	schemas^["vox:mob_vitals"] = make_schema("vox:mob_vitals", 20, 4, []vpack.ReflectedFieldSchema{
		{"health", REFLECT_KIND_F32, 0, 4},
		{"hunger", REFLECT_KIND_F32, 4, 4},
		{"fear", REFLECT_KIND_F32, 8, 4},
		{"energy", REFLECT_KIND_F32, 12, 4},
		{"ai_phase", REFLECT_KIND_U16, 16, 2},
		{"reserved", REFLECT_KIND_U16, 18, 2},
	})
	schemas^["vox:mob_brain_state"] = make_schema("vox:mob_brain_state", 40, 8, []vpack.ReflectedFieldSchema{
		{"active_action", REFLECT_KIND_U8, 0, 1},
		{"sub_stage", REFLECT_KIND_U8, 1, 1},
		{"reserved", REFLECT_KIND_U16, 2, 2},
		{"action_timer", REFLECT_KIND_F32, 4, 4},
		{"hysteresis_bonus", REFLECT_KIND_F32, 8, 4},
		{"target_voxel", REFLECT_KIND_VEC3_I32, 12, 12},
		{"has_target_voxel", REFLECT_KIND_U32, 24, 4},
		{"target_entity_bits", REFLECT_KIND_U64, 32, 8},
	})
	schemas^["vox:mob_animation_intent"] = make_schema("vox:mob_animation_intent", 24, 4, []vpack.ReflectedFieldSchema{
		{"action_id", REFLECT_KIND_U8, 0, 1},
		{"sub_stage", REFLECT_KIND_U8, 1, 1},
		{"grounded", REFLECT_KIND_U8, 2, 1},
		{"frozen", REFLECT_KIND_U8, 3, 1},
		{"speed_ratio", REFLECT_KIND_F32, 4, 4},
		{"look_target", REFLECT_KIND_VEC3_F32, 8, 12},
		{"has_look_target", REFLECT_KIND_U32, 20, 4},
	})
	schemas^["vox:mob_locomotion"] = make_schema("vox:mob_locomotion", 52, 4, []vpack.ReflectedFieldSchema{
		{"desired_velocity_xz", REFLECT_KIND_VEC2_F32, 0, 8},
		{"velocity", REFLECT_KIND_VEC3_F32, 8, 12},
		{"yaw_radians", REFLECT_KIND_F32, 20, 4},
		{"max_step_up", REFLECT_KIND_F32, 24, 4},
		{"min_step_width", REFLECT_KIND_F32, 28, 4},
		{"snap_to_ground", REFLECT_KIND_F32, 32, 4},
		{"half_extents", REFLECT_KIND_VEC3_F32, 36, 12},
		{"grounded", REFLECT_KIND_U8, 48, 1},
		{"frozen", REFLECT_KIND_U8, 49, 1},
		{"jump_requested", REFLECT_KIND_U8, 50, 1},
		{"locomotion_mode", REFLECT_KIND_U8, 51, 1},
	})
	schemas^["vox:mob_movement_config"] = make_schema("vox:mob_movement_config", 24, 4, []vpack.ReflectedFieldSchema{
		{"walk_speed", REFLECT_KIND_F32, 0, 4},
		{"flee_speed", REFLECT_KIND_F32, 4, 4},
		{"half_extents", REFLECT_KIND_VEC3_F32, 8, 12},
		{"max_step_up", REFLECT_KIND_U8, 20, 1},
		{"max_safe_drop", REFLECT_KIND_U8, 21, 1},
		{"reserved", REFLECT_KIND_U16, 22, 2},
	})
	schemas^["vox:mob_herbivore_ai"] = make_schema("vox:mob_herbivore_ai", 40, 8, []vpack.ReflectedFieldSchema{
		{"edible_tag_hash", REFLECT_KIND_U64, 0, 8},
		{"perception_radius", REFLECT_KIND_I32, 8, 4},
		{"flee_trigger_distance", REFLECT_KIND_F32, 12, 4},
		{"flee_safe_distance", REFLECT_KIND_F32, 16, 4},
		{"hysteresis_bonus", REFLECT_KIND_F32, 20, 4},
		{"hunger_decay_per_second", REFLECT_KIND_F32, 24, 4},
		{"graze_duration_seconds", REFLECT_KIND_F32, 28, 4},
		{"graze_satiety_gain", REFLECT_KIND_F32, 32, 4},
		{"grazed_replacement_block_id", REFLECT_KIND_U32, 36, 4},
	})
	schemas^["vox:mob_perception"] = make_schema("vox:mob_perception", 48, 8, []vpack.ReflectedFieldSchema{
		{"vision_radius", REFLECT_KIND_F32, 0, 4},
		{"hearing_radius", REFLECT_KIND_F32, 4, 4},
		{"block_scan_radius", REFLECT_KIND_I32, 8, 4},
		{"fov_cos", REFLECT_KIND_F32, 12, 4},
		{"require_los", REFLECT_KIND_U8, 16, 1},
		{"nearest_threat_pos", REFLECT_KIND_VEC3_F32, 20, 12},
		{"nearest_threat_dist", REFLECT_KIND_F32, 32, 4},
		{"threat_kind", REFLECT_KIND_U8, 36, 1},
		{"nearest_threat_entity_bits", REFLECT_KIND_U64, 40, 8},
	})
	schemas^["vox:mob_diet"] = make_schema("vox:mob_diet", 72, 8, []vpack.ReflectedFieldSchema{
		{"edible_block_tag_hashes", REFLECT_KIND_U64, 0, 32},
		{"edible_block_tag_count", REFLECT_KIND_U32, 32, 4},
		{"search_radius", REFLECT_KIND_I32, 36, 4},
		{"hunger_decay_per_second", REFLECT_KIND_F32, 40, 4},
		{"graze_duration_seconds", REFLECT_KIND_F32, 44, 4},
		{"satiety_gain", REFLECT_KIND_F32, 48, 4},
		{"grazed_replacement_block_id", REFLECT_KIND_U32, 52, 4},
		{"hysteresis_bonus", REFLECT_KIND_F32, 56, 4},
	})
	schemas^["vox:mob_fear"] = make_schema("vox:mob_fear", 88, 8, []vpack.ReflectedFieldSchema{
		{"fear_mob_tag_hashes", REFLECT_KIND_U64, 0, 32},
		{"fear_block_tag_hashes", REFLECT_KIND_U64, 32, 32},
		{"fear_mob_tag_count", REFLECT_KIND_U32, 64, 4},
		{"fear_block_tag_count", REFLECT_KIND_U32, 68, 4},
		{"trigger_distance", REFLECT_KIND_F32, 72, 4},
		{"safe_distance", REFLECT_KIND_F32, 76, 4},
		{"fear_flags", REFLECT_KIND_U32, 80, 4},
	})
	schemas^["vox:mob_ground_locomotion"] = make_schema("vox:mob_ground_locomotion", 64, 8, []vpack.ReflectedFieldSchema{
		{"avoid_block_tag_hashes", REFLECT_KIND_U64, 0, 32},
		{"avoid_block_tag_count", REFLECT_KIND_U32, 32, 4},
		{"walk_speed", REFLECT_KIND_F32, 36, 4},
		{"flee_speed", REFLECT_KIND_F32, 40, 4},
		{"half_extents", REFLECT_KIND_VEC3_F32, 44, 12},
		{"max_step_up", REFLECT_KIND_U8, 56, 1},
		{"max_safe_drop", REFLECT_KIND_U8, 57, 1},
	})
	schemas^["vox:mob_aerial_locomotion"] = make_schema("vox:mob_aerial_locomotion", 64, 8, []vpack.ReflectedFieldSchema{
		{"perch_block_tag_hashes", REFLECT_KIND_U64, 0, 16},
		{"perch_block_tag_count", REFLECT_KIND_U32, 16, 4},
		{"cruise_speed", REFLECT_KIND_F32, 20, 4},
		{"flee_speed", REFLECT_KIND_F32, 24, 4},
		{"min_agl", REFLECT_KIND_F32, 28, 4},
		{"max_agl", REFLECT_KIND_F32, 32, 4},
		{"vertical_speed", REFLECT_KIND_F32, 36, 4},
		{"obstacle_avoid_radius", REFLECT_KIND_F32, 40, 4},
		{"perch_chance", REFLECT_KIND_F32, 44, 4},
		{"perch_timer", REFLECT_KIND_F32, 48, 4},
		{"aerial_flags", REFLECT_KIND_U32, 52, 4},
		{"target_altitude", REFLECT_KIND_F32, 56, 4},
	})
	schemas^["vox:mob_brain_override"] = make_schema("vox:mob_brain_override", 32, 8, []vpack.ReflectedFieldSchema{
		{"override_action", REFLECT_KIND_U8, 0, 1},
		{"override_priority", REFLECT_KIND_U8, 1, 1},
		{"active", REFLECT_KIND_U8, 2, 1},
		{"ttl_ticks", REFLECT_KIND_U32, 4, 4},
		{"target_pos", REFLECT_KIND_VEC3_F32, 8, 12},
		{"has_target_pos", REFLECT_KIND_U32, 20, 4},
		{"target_entity_bits", REFLECT_KIND_U64, 24, 8},
	})
	schemas^["vox:mob_lifecycle"] = make_schema("vox:mob_lifecycle", 64, 8, []vpack.ReflectedFieldSchema{
		{"mother_entity_bits", REFLECT_KIND_U64, 0, 8},
		{"damage_author_bits", REFLECT_KIND_U64, 8, 8},
		{"last_update_tick", REFLECT_KIND_U64, 16, 8},
		{"age_seconds", REFLECT_KIND_F32, 24, 4},
		{"adult_age_seconds", REFLECT_KIND_F32, 28, 4},
		{"max_age_seconds", REFLECT_KIND_F32, 32, 4},
		{"baby_scale", REFLECT_KIND_F32, 36, 4},
		{"scale", REFLECT_KIND_F32, 40, 4},
		{"litter_cooldown_seconds", REFLECT_KIND_F32, 44, 4},
		{"death_timer_seconds", REFLECT_KIND_F32, 48, 4},
		{"lifecycle_flags", REFLECT_KIND_U32, 52, 4},
		{"damage_cause", REFLECT_KIND_U32, 56, 4},
	})
	schemas^["vox:mob_predation"] = make_schema("vox:mob_predation", 64, 8, []vpack.ReflectedFieldSchema{
		{"prey_mob_tag_hashes", REFLECT_KIND_U64, 0, 32},
		{"prey_mob_tag_count", REFLECT_KIND_U32, 32, 4},
		{"hunt_speed", REFLECT_KIND_F32, 36, 4},
		{"attack_reach", REFLECT_KIND_F32, 40, 4},
		{"attack_damage", REFLECT_KIND_F32, 44, 4},
		{"attack_interval_seconds", REFLECT_KIND_F32, 48, 4},
		{"satiety_gain", REFLECT_KIND_F32, 52, 4},
		{"give_up_seconds", REFLECT_KIND_F32, 56, 4},
		{"attack_cooldown_seconds", REFLECT_KIND_F32, 60, 4},
	})
	schemas^["vox:mob_herd"] = make_schema("vox:mob_herd", 48, 8, []vpack.ReflectedFieldSchema{
		{"companion_mob_tag_hash", REFLECT_KIND_U64, 0, 8},
		{"herd_radius", REFLECT_KIND_F32, 8, 4},
		{"cohesion", REFLECT_KIND_F32, 12, 4},
		{"alert_radius", REFLECT_KIND_F32, 16, 4},
		{"alert_max_hops", REFLECT_KIND_U32, 20, 4},
		{"alert_timer_seconds", REFLECT_KIND_F32, 24, 4},
		{"alert_hops", REFLECT_KIND_U32, 28, 4},
		{"alert_position", REFLECT_KIND_VEC3_F32, 32, 12},
	})
	schemas^["vox:mob_needs"] = make_schema("vox:mob_needs", 48, 4, []vpack.ReflectedFieldSchema{
		{"thirst", REFLECT_KIND_F32, 0, 4},
		{"sleepiness", REFLECT_KIND_F32, 4, 4},
		{"loneliness", REFLECT_KIND_F32, 8, 4},
		{"thirst_per_second", REFLECT_KIND_F32, 12, 4},
		{"sleepiness_per_second", REFLECT_KIND_F32, 16, 4},
		{"loneliness_per_second", REFLECT_KIND_F32, 20, 4},
		{"drink_seconds", REFLECT_KIND_F32, 24, 4},
		{"water_search_radius", REFLECT_KIND_F32, 28, 4},
		{"sleep_start_day_fraction", REFLECT_KIND_F32, 32, 4},
		{"sleep_end_day_fraction", REFLECT_KIND_F32, 36, 4},
		{"needs_flags", REFLECT_KIND_U32, 40, 4},
	})
	schemas^["vox:mob_home"] = make_schema("vox:mob_home", 24, 4, []vpack.ReflectedFieldSchema{
		{"home_position", REFLECT_KIND_VEC3_F32, 0, 12},
		{"home_radius", REFLECT_KIND_F32, 12, 4},
		{"home_flags", REFLECT_KIND_U32, 16, 4},
	})
	schemas^["vox:mob_aquatic_locomotion"] = make_schema("vox:mob_aquatic_locomotion", 48, 4, []vpack.ReflectedFieldSchema{
		{"swim_speed", REFLECT_KIND_F32, 0, 4},
		{"flee_speed", REFLECT_KIND_F32, 4, 4},
		{"vertical_speed", REFLECT_KIND_F32, 8, 4},
		{"min_depth", REFLECT_KIND_F32, 12, 4},
		{"max_depth", REFLECT_KIND_F32, 16, 4},
		{"buoyancy", REFLECT_KIND_F32, 20, 4},
		{"obstacle_avoid_radius", REFLECT_KIND_F32, 24, 4},
		{"max_out_of_water_seconds", REFLECT_KIND_F32, 28, 4},
		{"out_of_water_seconds", REFLECT_KIND_F32, 32, 4},
		{"target_depth", REFLECT_KIND_F32, 36, 4},
		{"aquatic_flags", REFLECT_KIND_U32, 40, 4},
	})
	schemas^["vox:explosive_fuse"] = make_schema("vox:explosive_fuse", 32, 4, []vpack.ReflectedFieldSchema{
		{"remaining_ticks", REFLECT_KIND_U32, 0, 4},
		{"power", REFLECT_KIND_F32, 4, 4},
		{"radius", REFLECT_KIND_F32, 8, 4},
		{"knockback_impulse", REFLECT_KIND_F32, 12, 4},
		{"entity_damage", REFLECT_KIND_F32, 16, 4},
		{"fire_chance", REFLECT_KIND_F32, 20, 4},
		{"chain_delay_ticks", REFLECT_KIND_U32, 24, 4},
		{"flags", REFLECT_KIND_U32, 28, 4},
	})
	schemas^["vox:fuel_burner"] = make_schema("vox:fuel_burner", 24, 4, []vpack.ReflectedFieldSchema{
		{"remaining_seconds", REFLECT_KIND_F32, 0, 4},
		{"max_seconds", REFLECT_KIND_F32, 4, 4},
		{"low_fuel_threshold", REFLECT_KIND_F32, 8, 4},
		{"depleted_block_id", REFLECT_KIND_U32, 12, 4},
		{"burn_rate", REFLECT_KIND_F32, 16, 4},
		{"flags", REFLECT_KIND_U32, 20, 4},
	})
	schemas^["vox:light_animator"] = make_schema("vox:light_animator", 24, 4, []vpack.ReflectedFieldSchema{
		{"profile", REFLECT_KIND_U8, 0, 1},
		{"base_intensity", REFLECT_KIND_F32, 4, 4},
		{"base_range", REFLECT_KIND_F32, 8, 4},
		{"amplitude", REFLECT_KIND_F32, 12, 4},
		{"frequency_hz", REFLECT_KIND_F32, 16, 4},
		{"phase_offset", REFLECT_KIND_F32, 20, 4},
	})
	schemas^["vox:wind_source"] = make_schema("vox:wind_source", 28, 4, []vpack.ReflectedFieldSchema{
		{"direction", REFLECT_KIND_VEC3_F32, 0, 12},
		{"range", REFLECT_KIND_F32, 12, 4},
		{"radius", REFLECT_KIND_F32, 16, 4},
		{"strength", REFLECT_KIND_F32, 20, 4},
		{"flags", REFLECT_KIND_U32, 24, 4},
	})
	schemas^["vox:wind_resistance"] = make_schema("vox:wind_resistance", 4, 4, []vpack.ReflectedFieldSchema{
		{"resistance", REFLECT_KIND_F32, 0, 4},
	})
	schemas^["vox:structure_instance"] = make_schema("vox:structure_instance", 28, 4, []vpack.ReflectedFieldSchema{
		{"structure_id", REFLECT_KIND_U32, 0, 4},
		{"instance_index", REFLECT_KIND_U32, 4, 4},
		{"instance_generation", REFLECT_KIND_U32, 8, 4},
		{"rotation_yaw", REFLECT_KIND_U32, 12, 4},
		{"anchor", REFLECT_KIND_VEC3_I32, 16, 12},
	})
}

@(private="file")
make_schema :: proc(name: string, size: u32, align: u32, fields: []vpack.ReflectedFieldSchema) -> vpack.ReflectedComponentSchema {
	cloned_fields: []vpack.ReflectedFieldSchema = nil
	if len(fields) > 0 {
		cloned_fields = make([]vpack.ReflectedFieldSchema, len(fields), context.temp_allocator)
		copy(cloned_fields, fields)
	}
	return vpack.ReflectedComponentSchema {
		name   = name,
		size   = size,
		align  = align,
		fields = cloned_fields,
	}
}

@(private="file")
parse_component_json_metas :: proc(resolved: ^ResolvedPack, out: ^map[string]ComponentFieldMeta) {
	for pair in resolved.ecs_component_schemas {
		parsed, err := json.parse_string(pair.value, allocator = context.temp_allocator)
		if err != .None {
			continue
		}
		root_obj, is_root := parsed.(json.Object)
		if !is_root {
			continue
		}
		comp_id := pair.key
		if id_val, has_id := root_obj["id"].(string); has_id && id_val != "" {
			comp_id = id_val
		}
		fields_arr, has_fields := root_obj["fields"].(json.Array)
		if !has_fields {
			continue
		}
		for item in fields_arr {
			fobj, ok := item.(json.Object)
			if !ok {
				continue
			}
			fname, has_name := fobj["name"].(string)
			if !has_name || fname == "" {
				continue
			}
			kind_str, _ := fobj["kind"].(string)
			def_val, has_def := fobj["default"]
			meta_key := fmt.tprintf("{}::{}", comp_id, fname)
			out^[meta_key] = ComponentFieldMeta {
				semantic_kind = kind_str,
				default_value = def_val,
				has_default   = has_def,
			}
		}
	}
}

@(private="file")
serialize_entity_components :: proc(
	target_kind: u8,
	target_id: u32,
	owner_mod: string,
	context_label: string,
	comps_obj: json.Object,
	schemas: map[string]vpack.ReflectedComponentSchema,
	field_metas: map[string]ComponentFieldMeta,
	resolved: ^ResolvedPack,
	built_structures: ^BuiltStructures,
	out: ^[dynamic]vpack.VpackEntityPrefab,
) {
	for raw_name, comp_value in comps_obj {
		canonical_name := vpack.canonicalize_resource_id(owner_mod, raw_name, context.temp_allocator)
		schema, found := schemas[canonical_name]
		if !found {
			fatal("{}: componente '{}' não encontrado em schemas nativos ou vox_reflect", context_label, canonical_name)
		}
		raw_bytes := make([]u8, int(schema.size))
		for field in schema.fields {
			meta_key := fmt.tprintf("{}::{}", canonical_name, field.name)
			meta, has_meta := field_metas[meta_key]
			if has_meta && meta.has_default {
				write_prefab_field(
					raw_bytes[field.offset : field.offset + field.size],
					field,
					meta.semantic_kind,
					meta.default_value,
					owner_mod,
					fmt.tprintf("{}.components.{}.{}", context_label, canonical_name, field.name),
					resolved,
					built_structures,
				)
			}
		}
		if comp_obj, is_obj := comp_value.(json.Object); is_obj {
			for field in schema.fields {
				fval, present := comp_obj[field.name]
				if !present {
					continue
				}
				meta_key := fmt.tprintf("{}::{}", canonical_name, field.name)
				meta := field_metas[meta_key]
				write_prefab_field(
					raw_bytes[field.offset : field.offset + field.size],
					field,
					meta.semantic_kind,
					fval,
					owner_mod,
					fmt.tprintf("{}.components.{}.{}", context_label, canonical_name, field.name),
					resolved,
					built_structures,
				)
				if arr, is_arr := fval.(json.Array); is_arr && field.kind == REFLECT_KIND_U64 && strings.has_suffix(field.name, "_hashes") {
					count_name := fmt.tprintf("{}_count", field.name[:len(field.name) - len("_hashes")])
					if _, has_explicit := comp_obj[count_name]; !has_explicit {
						for count_field in schema.fields {
							if count_field.name == count_name && count_field.kind == REFLECT_KIND_U32 && count_field.size >= 4 {
								c := u32(min(len(arr), int(field.size) / 8))
								mem.copy(raw_data(raw_bytes[count_field.offset:]), &c, 4)
								break
							}
						}
					}
				}
			}
		}
		append(out, vpack.VpackEntityPrefab {
			target_kind    = target_kind,
			target_id      = target_id,
			component_name = strings.clone(canonical_name),
			raw_bytes      = raw_bytes,
		})
	}
}

@(private="file")
write_prefab_field :: proc(
	dst: []u8,
	field: vpack.ReflectedFieldSchema,
	semantic_kind: string,
	value: json.Value,
	owner_mod: string,
	label: string,
	resolved: ^ResolvedPack,
	built_structures: ^BuiltStructures,
) {
	if str_val, is_str := value.(string); is_str {
		if semantic_kind == "block_tag_ref" || field.kind == REFLECT_KIND_U64 {
			h := vpack.fnv1a_64(transmute([]u8)str_val)
			if len(dst) >= 8 {
				mem.copy(raw_data(dst), &h, 8)
			}
			return
		}
		if semantic_kind == "structure_ref" {
			qualified := vpack.canonicalize_resource_id(owner_mod, str_val, context.temp_allocator)
			sid, ok := built_structures.index_by_name[qualified]
			if !ok {
				fatal("{}: estrutura '{}' não encontrada", label, qualified)
			}
			if len(dst) >= 4 {
				mem.copy(raw_data(dst), &sid, 4)
			}
			return
		}
		if semantic_kind == "mob_species_ref" {
			qualified := vpack.canonicalize_resource_id(owner_mod, str_val, context.temp_allocator)
			idx, ok := resolved.mob_species_index[qualified]
			if !ok {
				fatal("{}: mob '{}' não encontrado", label, qualified)
			}
			id_u32 := u32(idx)
			if len(dst) >= 4 {
				mem.copy(raw_data(dst), &id_u32, 4)
			} else if len(dst) >= 2 {
				id_u16 := u16(idx)
				mem.copy(raw_data(dst), &id_u16, 2)
			}
			return
		}
		if field.kind == REFLECT_KIND_U32 || semantic_kind == "block_ref" {
			bid: u32 = 0
			if str_val != "air" && str_val != "core:air" && str_val != "" {
				qualified := vpack.canonicalize_resource_id(owner_mod, str_val, context.temp_allocator)
				bidx, ok := resolved.block_index[qualified]
				if !ok {
					fatal("{}: bloco '{}' não encontrado", label, qualified)
				}
				bid = resolved.blocks[bidx].assigned_id
			}
			if len(dst) >= 4 {
				mem.copy(raw_data(dst), &bid, 4)
			}
			return
		}
	}

	switch field.kind {
	case REFLECT_KIND_U8:
		if n, ok := json_number(value); ok && len(dst) >= 1 {
			dst[0] = u8(n)
		}
	case REFLECT_KIND_I8:
		if n, ok := json_number(value); ok && len(dst) >= 1 {
			dst[0] = u8(i8(n))
		}
	case REFLECT_KIND_U16:
		if n, ok := json_number(value); ok && len(dst) >= 2 {
			v := u16(n)
			mem.copy(raw_data(dst), &v, 2)
		}
	case REFLECT_KIND_I16:
		if n, ok := json_number(value); ok && len(dst) >= 2 {
			v := i16(n)
			mem.copy(raw_data(dst), &v, 2)
		}
	case REFLECT_KIND_U32:
		if n, ok := json_number(value); ok && len(dst) >= 4 {
			v := u32(n)
			mem.copy(raw_data(dst), &v, 4)
		}
	case REFLECT_KIND_I32:
		if n, ok := json_number(value); ok && len(dst) >= 4 {
			v := i32(n)
			mem.copy(raw_data(dst), &v, 4)
		}
	case REFLECT_KIND_U64:
		if arr, is_arr := value.(json.Array); is_arr {
			count := min(len(arr), len(dst) / 8)
			for i in 0 ..< count {
				h: u64 = 0
				if s, is_str := arr[i].(string); is_str {
					h = vpack.fnv1a_64(transmute([]u8)s)
				} else if n, ok := json_number(arr[i]); ok {
					h = u64(n)
				}
				mem.copy(raw_data(dst[i * 8:]), &h, 8)
			}
		} else if n, ok := json_number(value); ok && len(dst) >= 8 {
			v := u64(n)
			mem.copy(raw_data(dst), &v, 8)
		}
	case REFLECT_KIND_I64:
		if n, ok := json_number(value); ok && len(dst) >= 8 {
			v := i64(n)
			mem.copy(raw_data(dst), &v, 8)
		}
	case REFLECT_KIND_F32:
		if n, ok := json_number(value); ok && len(dst) >= 4 {
			v := f32(n)
			mem.copy(raw_data(dst), &v, 4)
		}
	case REFLECT_KIND_F64:
		if n, ok := json_number(value); ok && len(dst) >= 8 {
			v := f64(n)
			mem.copy(raw_data(dst), &v, 8)
		}
	case REFLECT_KIND_BOOL:
		if b, is_bool := value.(bool); is_bool && len(dst) >= 1 {
			dst[0] = 1 if b else 0
		} else if n, ok := json_number(value); ok && len(dst) >= 1 {
			dst[0] = 1 if n != 0 else 0
		}
	case REFLECT_KIND_VEC2_F32, REFLECT_KIND_VEC3_F32, REFLECT_KIND_VEC4_F32:
		if arr, is_arr := value.(json.Array); is_arr {
			count := min(len(arr), len(dst) / 4)
			for i in 0 ..< count {
				if n, ok := json_number(arr[i]); ok {
					v := f32(n)
					mem.copy(raw_data(dst[i * 4:]), &v, 4)
				}
			}
		}
	case REFLECT_KIND_VEC3_I32:
		if arr, is_arr := value.(json.Array); is_arr {
			count := min(len(arr), len(dst) / 4)
			for i in 0 ..< count {
				if n, ok := json_number(arr[i]); ok {
					v := i32(n)
					mem.copy(raw_data(dst[i * 4:]), &v, 4)
				}
			}
		}
	}
}

@(private="file")
json_number :: proc(val: json.Value) -> (f64, bool) {
	#partial switch v in val {
	case json.Float:
		return v, true
	case json.Integer:
		return f64(v), true
	}
	return 0, false
}

extract_namespace :: proc(qualified_name: string) -> string {
	idx := strings.index_byte(qualified_name, ':')
	if idx > 0 {
		return qualified_name[:idx]
	}
	return "core"
}
