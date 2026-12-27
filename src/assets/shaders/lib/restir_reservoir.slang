import common;
import lighting;

static const uint  ENTITY_LIGHT_COLLECT_OFFSET_X = 9u;
static const uint  ENTITY_LIGHT_COLLECT_OFFSET_Y = 5u;
static const uint  ENTITY_LIGHT_COLLECT_OFFSET_Z = 9u;
static const uint  ENTITY_LIGHT_RESTIR_MAX_M     = 12u;
static const uint  ENTITY_LIGHT_RESTIR_MAX_AGE   = 24u;
static const uint  ENTITY_LIGHT_SPATIAL_MAX_M    = 4u;
static const uint  ENTITY_LIGHT_INITIAL_SAMPLES  = 8u;
static const uint  ENTITY_LIGHT_FALLBACK_TOP_K   = 8u;
static const uint  ENTITY_LIGHT_FALLBACK_SHADOW_K = 4u;
static const uint  ENTITY_LIGHT_SPATIAL_SAMPLES  = 3u;
static const float ENTITY_LIGHT_SPATIAL_RADIUS   = 10.0;
static const float ENTITY_LIGHT_WEIGHT_CLAMP     = 10.0;
static const float ENTITY_LIGHT_RADIANCE_CLAMP   = 16.0;
static const uint  DIRECT_TILE_SIZE              = 8u;
static const uint  DIRECT_TILE_HAS_RESERVOIR     = 1u << 0u;
static const uint  DIRECT_TILE_HAS_RADIANCE      = 1u << 1u;
static const int   DIRECT_TILE_SPATIAL_REACH     = 2;
static const int   DIRECT_TILE_FILTER_REACH      = 1;

// bits 0..29 = ponto da amostra | bit 30 = luz ocluída neste pixel e quadro | bit 31 = luz visível neste pixel e quadro
static const uint  PACKED_SAMPLE_POINT_MASK      = 0x3FFFFFFFu;
static const uint  PACKED_SAMPLE_OCCLUDED        = 1u << 30u;
static const uint  PACKED_SAMPLE_VISIBLE         = 1u << 31u;

struct UnpackedReservoir {
    uint  stable_id;
    float weight_y;
    uint  confidence_m;
    uint  age;
    uint  packed_sample;
    uint  tested_visibility;
};

uint hash_world_voxel(int3 world_voxel) {
    uint h = uint(world_voxel.x) * 0x1F123BB5u ^ uint(world_voxel.y) * 0x5F356495u ^ uint(world_voxel.z) * 0x27D4EB2Du;
    return pcg_hash(h);
}

uint hash_brick_emitter(int3 brick_world_origin, uint emitter_def_index) {
    uint h = uint(brick_world_origin.x) * 0x9E3779B9u ^ uint(brick_world_origin.y) * 0x85EBCA6Bu ^
             uint(brick_world_origin.z) * 0xC2B2AE35u ^ (emitter_def_index * 0x27D4EB2Du);
    return pcg_hash(h);
}

float emitter_animation_factor(LightEmitterDefinition emitter_def, uint seed_hash) {
    float flicker_amplitude = emitter_def.anim_params.x;
    float flicker_hz        = emitter_def.anim_params.y;
    float pulse_amplitude   = emitter_def.anim_params.z;
    float pulse_hz          = emitter_def.anim_params.w;
    if (flicker_amplitude <= 0.0 && pulse_amplitude <= 0.0) {
        return 1.0;
    }
    float time_seconds = light_globals.params.w;
    float phase = float(seed_hash & 1023u) * (6.28318530718 / 1024.0);
    float flicker_wave = 0.65 * sin(time_seconds * flicker_hz * 6.28318530718 + phase)
        + 0.35 * sin(time_seconds * flicker_hz * 14.1371669412 + phase * 1.7);
    float pulse_wave = sin(time_seconds * pulse_hz * 6.28318530718 + phase * 0.5);
    return max(0.05, 1.0 + flicker_amplitude * flicker_wave + pulse_amplitude * pulse_wave);
}

void push_light_instance(LightInstance instance) {
    uint* light_state = entity_light_state_ptr();
    LightInstance* light_instances = entity_light_instances_ptr();
    uint frame_slot = light_globals.viewport_and_frame.w;
    uint state_base = frame_slot * LIGHT_STATE_WORDS_PER_FRAME;
    uint capacity = light_globals.counts.w;
    uint destination_index = 0u;
    InterlockedAdd(light_state[state_base + 0u], 1u, destination_index);
    if (destination_index < capacity) {
        light_instances[destination_index] = instance;
    } else {
        uint previous_overflow = 0u;
        InterlockedAdd(light_state[state_base + 1u], 1u, previous_overflow);
    }
}

void emit_individual_voxel_light(
    int3 world_voxel,
    uint rotation,
    uint emitter_def_index,
    LightEmitterDefinition emitter_def
) {
    uint voxel_hash = hash_world_voxel(world_voxel) ^ (emitter_def_index * 0x9E3779B9u);
    uint light_type = emitter_def.type_and_flags & 0xFu;
    uint flags = emitter_def.type_and_flags & 0xFF0u;
    uint yaw = rotation & 3u;
    bool rotate_local = (flags & LIGHT_FLAG_LOCAL_ROTATION) != 0u;

    float3 local_offset = rotate_local
        ? rotate_vertex_yaw(emitter_def.local_offset, yaw)
        : emitter_def.local_offset;
    float3 world_position = float3(world_voxel) + local_offset;

    float animation_factor = emitter_animation_factor(emitter_def, voxel_hash);
    float3 color_intensity = emitter_def.color * (emitter_def.intensity * animation_factor);

    float3 param_vec = float3(0.0, 1.0, 0.0);
    float param_scalar = 0.4;
    uint packed_extra = 0u;

    if (light_type == LIGHT_TYPE_POINT) {
        param_scalar = emitter_def.shape_params.y;
        packed_extra = pack_light_animation_factor(animation_factor);
    } else if (light_type == LIGHT_TYPE_SPOT) {
        param_vec = rotate_local
            ? normalize(rotate_vector_yaw(emitter_def.direction, yaw))
            : normalize(emitter_def.direction);
        param_scalar = emitter_def.shape_params.w;
        uint q_inner = uint(round(saturate(emitter_def.shape_params.x * 0.5 + 0.5) * 65535.0));
        uint q_outer = uint(round(saturate(emitter_def.shape_params.y * 0.5 + 0.5) * 65535.0));
        // bits 0..15 = cos_inner Q0.16 | bits 16..31 = cos_outer Q0.16
        packed_extra = (q_inner & 0xFFFFu) | ((q_outer & 0xFFFFu) << 16u);
    } else if (light_type == LIGHT_TYPE_DIRECTIONAL) {
        param_vec = rotate_local
            ? normalize(rotate_vector_yaw(emitter_def.direction, yaw))
            : normalize(emitter_def.direction);
        param_scalar = emitter_def.shape_params.w;
        uint q_width = min(uint(round(max(emitter_def.shape_params.x, 0.25) * 256.0)), 65535u);
        uint q_height = min(uint(round(max(emitter_def.shape_params.y, 0.25) * 256.0)), 65535u);
        // bits 0..15 = half_width Q8.8 | bits 16..31 = half_height Q8.8
        packed_extra = q_width | (q_height << 16u);
    } else if (light_type == LIGHT_TYPE_AURA) {
        float3 extents = emitter_def.shape_params.xyz;
        if (rotate_local && (yaw == 1u || yaw == 3u)) {
            extents = float3(extents.z, extents.y, extents.x);
        }
        param_vec = extents;
        param_scalar = emitter_def.shape_params.w;
        packed_extra = pack_light_animation_factor(animation_factor);
    }

    uint stable_id = 2048u + (voxel_hash % 1046527u);
    LightInstance instance;
    instance.position = world_position;
    instance.range = emitter_def.range;
    instance.color_intensity = color_intensity;
    // bits 0..3 = light_type | bits 4..11 = flags | bits 12..31 = stable_id
    instance.packed_meta = light_type | flags | (stable_id << 12u);
    instance.param_vec = param_vec;
    instance.param_scalar = param_scalar;
    instance.emitter_voxel = world_voxel;
    instance.packed_extra = packed_extra;
    push_light_instance(instance);
}

bool compute_light_cell_bounds(LightInstance instance, out int3 cell_min, out int3 cell_max) {
    int3 dims = int3(light_globals.entity_grid_dims.xyz);
    int3 origin_cell = light_globals.entity_grid_origin_cell.xyz;
    float cell_size = float(max(light_globals.entity_grid_origin_cell.w, 1));
    float3 aabb_min = instance.position - float3(instance.range);
    float3 aabb_max = instance.position + float3(instance.range);
    int3 raw_min = int3(floor(aabb_min / cell_size)) - origin_cell;
    int3 raw_max = int3(floor(aabb_max / cell_size)) - origin_cell;
    if (raw_max.x < 0 || raw_max.y < 0 || raw_max.z < 0 ||
        raw_min.x >= dims.x || raw_min.y >= dims.y || raw_min.z >= dims.z) {
        cell_min = int3(0);
        cell_max = int3(-1);
        return false;
    }
    cell_min = clamp(raw_min, int3(0), dims - int3(1));
    cell_max = clamp(raw_max, int3(0), dims - int3(1));
    return true;
}

uint direct_tile_index(int2 tile) {
    uint tiles_per_row = (light_globals.viewport_and_frame.x + DIRECT_TILE_SIZE - 1u) / DIRECT_TILE_SIZE;
    return uint(tile.y) * tiles_per_row + uint(tile.x);
}

uint direct_tile_activity_near(int2 tile, int reach, uint lane) {
    int side = reach * 2 + 1;
    if (lane >= uint(side * side)) {
        return 0u;
    }
    int2 neighbor = tile + int2(int(lane) % side, int(lane) / side) - reach;
    int2 tile_count = (int2(light_globals.viewport_and_frame.xy) + int(DIRECT_TILE_SIZE) - 1) / int(DIRECT_TILE_SIZE);
    if (any(neighbor < 0) || any(neighbor >= tile_count)) {
        return 0u;
    }
    return entity_di_tile_activity_ptr()[direct_tile_index(neighbor)];
}

uint4 read_previous_reservoir(uint pixel_linear) {
    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG) == 0u) {
        return entity_di_reservoirs_a_ptr()[pixel_linear];
    }
    return entity_di_reservoirs_b_ptr()[pixel_linear];
}

uint4 read_current_reservoir(uint pixel_linear) {
    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG) == 0u) {
        return entity_di_reservoirs_b_ptr()[pixel_linear];
    }
    return entity_di_reservoirs_a_ptr()[pixel_linear];
}

void write_current_reservoir(uint pixel_linear, uint4 packed_reservoir) {
    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG) == 0u) {
        entity_di_reservoirs_b_ptr()[pixel_linear] = packed_reservoir;
    } else {
        entity_di_reservoirs_a_ptr()[pixel_linear] = packed_reservoir;
    }
}

UnpackedReservoir unpack_reservoir(uint4 raw) {
    UnpackedReservoir result;
    result.stable_id = raw.x;
    result.weight_y = asfloat(raw.y);
    result.confidence_m = raw.z & 0xFFFFu;
    result.age = (raw.z >> 16u) & 0xFFFFu;
    result.packed_sample = raw.w & PACKED_SAMPLE_POINT_MASK;
    result.tested_visibility = raw.w & ~PACKED_SAMPLE_POINT_MASK;
    if (!isfinite(result.weight_y) || result.weight_y < 0.0) {
        result.weight_y = 0.0;
    }
    return result;
}

uint4 pack_reservoir(uint stable_id, float weight_y, uint confidence_m, uint age, uint packed_sample) {
    uint4 packed_value;
    packed_value.x = stable_id;
    packed_value.y = asuint(clamp(weight_y, 0.0, ENTITY_LIGHT_WEIGHT_CLAMP));
    // bits 0..15 = confidence_m | bits 16..31 = age
    packed_value.z = (min(confidence_m, 65535u) & 0xFFFFu) | ((min(age, 65535u) & 0xFFFFu) << 16u);
    packed_value.w = packed_sample;
    return packed_value;
}

void evaluate_fallback_topk(
    int cell_index,
    float3 surface_position,
    float3 surface_normal,
    float3 ray_origin,
    float shadow_fade,
    int3 own_voxel,
    out float3 out_radiance
) {
    out_radiance = float3(0.0);
    if (cell_index < 0) {
        return;
    }

    LightInstance* light_instances = entity_light_instances_ptr();
    uint2* light_grid_headers = entity_light_grid_headers_ptr();
    uint* light_grid_indices = entity_light_grid_indices_ptr();
    uint2 cell_header = light_grid_headers[uint(cell_index)];
    uint base_offset = cell_header.x & 0xFFFFFu;
    uint capacity = cell_header.x >> 20u;
    uint cell_count = min(cell_header.y, capacity);
    if (cell_count == 0u) {
        return;
    }

    float top_luma[ENTITY_LIGHT_FALLBACK_TOP_K];
    uint  top_instance[ENTITY_LIGHT_FALLBACK_TOP_K];
    for (uint k = 0u; k < ENTITY_LIGHT_FALLBACK_TOP_K; k++) {
        top_luma[k] = 0.0;
        top_instance[k] = 0u;
    }
    uint top_count = 0u;

    for (uint i = 0u; i < cell_count; i++) {
        uint instance_index = light_grid_indices[base_offset + i];
        LightInstance instance = light_instances[instance_index];
        float3 candidate_radiance;
        float3 candidate_direction;
        float  candidate_distance;
        evaluate_light_sample(
            instance,
            surface_position,
            surface_normal,
            instance.position,
            candidate_radiance,
            candidate_direction,
            candidate_distance);
        float candidate_luma = entity_light_luminance(candidate_radiance);
        if (candidate_luma <= 1e-6) {
            continue;
        }
        uint insert_pos = min(top_count, ENTITY_LIGHT_FALLBACK_TOP_K);
        for (uint slot = 0u; slot < top_count; slot++) {
            if (candidate_luma > top_luma[slot]) {
                insert_pos = slot;
                break;
            }
        }
        if (insert_pos < ENTITY_LIGHT_FALLBACK_TOP_K) {
            uint limit = min(top_count, ENTITY_LIGHT_FALLBACK_TOP_K - 1u);
            for (uint shift = limit; shift > insert_pos; shift--) {
                top_luma[shift] = top_luma[shift - 1u];
                top_instance[shift] = top_instance[shift - 1u];
            }
            top_luma[insert_pos] = candidate_luma;
            top_instance[insert_pos] = instance_index;
            if (top_count < ENTITY_LIGHT_FALLBACK_TOP_K) {
                top_count += 1u;
            }
        }
    }

    float max_shadow_distance = light_globals.params.x;
    for (uint k = 0u; k < top_count; k++) {
        LightInstance instance = light_instances[top_instance[k]];
        float3 sample_radiance;
        float3 ray_direction;
        float  ray_distance;
        evaluate_light_sample(
            instance,
            surface_position,
            surface_normal,
            instance.position,
            sample_radiance,
            ray_direction,
            ray_distance);
        float visibility = 1.0;
        if (k < ENTITY_LIGHT_FALLBACK_SHADOW_K &&
            shadow_fade > 0.0 &&
            (instance.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u) {
            float ray_limit = min(max(ray_distance - 0.02, 0.0), max_shadow_distance);
            if (ray_limit > 0.02 &&
                trace_occluded_emitter(ray_origin, ray_direction, ray_limit, own_voxel, instance.emitter_voxel)) {
                visibility = 1.0 - shadow_fade;
            }
        }
        out_radiance += sample_radiance * visibility;
    }
    out_radiance = min(out_radiance, float3(ENTITY_LIGHT_RADIANCE_CLAMP));
}
