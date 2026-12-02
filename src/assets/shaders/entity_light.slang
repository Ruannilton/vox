import common;
import lighting;
import rt;

static const uint ENTITY_LIGHT_COLLECT_OFFSET_X = 9u;
static const uint ENTITY_LIGHT_COLLECT_OFFSET_Y = 5u;
static const uint ENTITY_LIGHT_COLLECT_OFFSET_Z = 9u;
static const uint ENTITY_LIGHT_RESTIR_MAX_M      = 12u;
static const uint ENTITY_LIGHT_RESTIR_MAX_AGE    = 24u;
static const uint ENTITY_LIGHT_SPATIAL_MAX_M     = 4u;
static const uint ENTITY_LIGHT_INITIAL_SAMPLES   = 8u;
static const uint ENTITY_LIGHT_FALLBACK_TOP_K    = 8u;
static const uint ENTITY_LIGHT_FALLBACK_SHADOW_K = 4u;
static const uint ENTITY_LIGHT_SPATIAL_SAMPLES   = 3u;
static const float ENTITY_LIGHT_SPATIAL_RADIUS   = 10.0;
static const float ENTITY_LIGHT_WEIGHT_CLAMP     = 10.0;
static const float ENTITY_LIGHT_RADIANCE_CLAMP   = 16.0;

groupshared uint shared_chunk_slot;
groupshared uint shared_emitter_summary;

struct UnpackedReservoir {
    uint  stable_id;
    float weight_y;
    uint  confidence_m;
    uint  age;
    uint  packed_sample;
};

uint hash_world_voxel(int3 world_voxel) {
    uint combined = (uint(world_voxel.x) * 73856093u)
        ^ (uint(world_voxel.y) * 19349663u)
        ^ (uint(world_voxel.z) * 83492791u);
    return entity_light_pcg_hash(combined);
}

uint hash_brick_emitter(int3 brick_world_origin, uint emitter_def_index) {
    uint combined = (uint(brick_world_origin.x) * 73856093u)
        ^ (uint(brick_world_origin.y) * 19349663u)
        ^ (uint(brick_world_origin.z) * 83492791u)
        ^ (emitter_def_index * 2654435761u);
    return entity_light_pcg_hash(combined);
}

float emitter_animation_factor(LightEmitterDefinition emitter_def, uint seed_hash) {
    if ((emitter_def.type_and_flags & LIGHT_FLAG_FLICKER) == 0u) {
        return 1.0;
    }
    float time_seconds = light_globals.params.w;
    float phase = float(seed_hash & 0xFFFFu) * (6.28318530718 / 65535.0);
    float flicker_amplitude = clamp(emitter_def.anim_params.x, 0.0, 0.5);
    float flicker_hz = emitter_def.anim_params.y;
    float pulse_amplitude = clamp(emitter_def.anim_params.z, 0.0, 0.5);
    float pulse_hz = emitter_def.anim_params.w;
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
    float cell_size = float(ENTITY_LIGHT_GRID_CELL_SIZE);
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
    result.packed_sample = raw.w;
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

[shader("compute")]
[numthreads(64, 1, 1)]
void light_collect_dynamic(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint* light_state = entity_light_state_ptr();
    LightInstance* dynamic_entity_lights = entity_dynamic_lights_ptr();
    uint frame_slot = light_globals.viewport_and_frame.w;
    uint state_base = frame_slot * LIGHT_STATE_WORDS_PER_FRAME;
    uint dynamic_count = light_globals.counts.x;
    if (dispatch_thread_id.x == 0u) {
        light_state[state_base + 5u] = dynamic_count;
    }
    if (dispatch_thread_id.x >= dynamic_count) {
        return;
    }
    LightInstance instance = dynamic_entity_lights[frame_slot * MAX_DYNAMIC_ENTITY_LIGHTS + dispatch_thread_id.x];
    push_light_instance(instance);
}

[shader("compute")]
[numthreads(32, 1, 1)]
void light_collect_chunks(
    uint3 group_id : SV_GroupID,
    uint  group_index : SV_GroupIndex
) {
    int3 camera_chunk = int3(floor(push_constants.camera_position)) >> 5;
    int3 chunk_coordinate = camera_chunk + int3(group_id) - int3(
        int(ENTITY_LIGHT_COLLECT_OFFSET_X),
        int(ENTITY_LIGHT_COLLECT_OFFSET_Y),
        int(ENTITY_LIGHT_COLLECT_OFFSET_Z));

    if (group_index == 0u) {
        uint slot = chunk_slot_at(chunk_coordinate);
        uint summary = 0u;
        if (slot != NEIGHBOR_SLOT_INVALID && (chunk_headers[slot].flags & CHUNK_FLAG_EMPTY) == 0u) {
            summary = chunk_emitter_masks[slot * CHUNK_EMITTER_MASK_WORDS_PER_SLOT + 32u];
        }
        shared_chunk_slot = slot;
        shared_emitter_summary = summary;
    }
    GroupMemoryBarrierWithGroupSync();

    if (shared_emitter_summary == 0u) {
        return;
    }

    uint word_index = group_index;
    if (((shared_emitter_summary >> word_index) & 1u) == 0u) {
        return;
    }

    uint slot = shared_chunk_slot;
    uint brick_mask = chunk_emitter_masks[slot * CHUNK_EMITTER_MASK_WORDS_PER_SLOT + word_index];
    int3 chunk_origin = chunk_coordinate << 5;
    uint occupancy_base = slot * OCCUPANCY_WORDS_PER_CHUNK;

    while (brick_mask != 0u) {
        uint bit_position = firstbitlow(brick_mask);
        brick_mask &= ~(1u << bit_position);
        uint brick_index = word_index * 32u + bit_position;
        uint occupancy_word = occupancy_pool[occupancy_base + brick_index];
        if (occupancy_word == 0u) {
            continue;
        }

        int3 brick_coordinate = brick_coordinate_from_index(brick_index);
        int3 brick_base_voxel = chunk_origin + brick_coordinate * BRICK_SIZE;

        uint aura_emitter_index = 0u;
        uint aura_count = 0u;
        uint aura_rotation = 0u;
        int3 aura_first_voxel = int3(0);
        float3 aura_min_world = float3(0.0);
        float3 aura_max_world = float3(0.0);

        uint remaining_voxels = occupancy_word;
        while (remaining_voxels != 0u) {
            uint local_bit = firstbitlow(remaining_voxels);
            remaining_voxels &= ~(1u << local_bit);
            int3 local_in_brick = local_coordinate_from_bit_index(local_bit);
            int3 local_voxel = brick_coordinate * BRICK_SIZE + local_in_brick;
            int3 world_voxel = brick_base_voxel + local_in_brick;
            uint block_id = read_block_identifier_fast(slot, local_voxel);
            if (block_id == 0u) {
                continue;
            }
            BlockDefinition block_def = global_block_registry[block_id];
            if (block_def.emitter_def_index == 0u) {
                continue;
            }
            LightEmitterDefinition emitter_def = light_emitter_definitions[block_def.emitter_def_index];
            uint light_type = emitter_def.type_and_flags & 0xFu;

            if (light_type == LIGHT_TYPE_AURA) {
                if (aura_count == 0u) {
                    aura_emitter_index = block_def.emitter_def_index;
                    aura_rotation = block_def.rotation;
                    aura_first_voxel = world_voxel;
                    aura_min_world = float3(world_voxel);
                    aura_max_world = float3(world_voxel + int3(1));
                    aura_count = 1u;
                } else if (block_def.emitter_def_index == aura_emitter_index) {
                    aura_min_world = min(aura_min_world, float3(world_voxel));
                    aura_max_world = max(aura_max_world, float3(world_voxel + int3(1)));
                    aura_count += 1u;
                } else {
                    emit_individual_voxel_light(world_voxel, block_def.rotation, block_def.emitter_def_index, emitter_def);
                }
            } else {
                emit_individual_voxel_light(world_voxel, block_def.rotation, block_def.emitter_def_index, emitter_def);
            }
        }

        if (aura_count == 1u) {
            LightEmitterDefinition aura_def = light_emitter_definitions[aura_emitter_index];
            emit_individual_voxel_light(aura_first_voxel, aura_rotation, aura_emitter_index, aura_def);
        } else if (aura_count >= 2u) {
            LightEmitterDefinition aura_def = light_emitter_definitions[aura_emitter_index];
            uint brick_hash = hash_brick_emitter(brick_base_voxel, aura_emitter_index);
            float animation_factor = emitter_animation_factor(aura_def, brick_hash);
            float3 coalesced_center = 0.5 * (aura_min_world + aura_max_world);
            float3 base_extents = aura_def.shape_params.xyz;
            float3 coalesced_extents = max(0.5 * (aura_max_world - aura_min_world), base_extents);
            float extra_radius = length(max(coalesced_extents - base_extents, float3(0.0)));
            uint flags = (aura_def.type_and_flags & 0xFF0u) | LIGHT_FLAG_AURA_BOX;
            uint stable_id = 2048u + (brick_hash % 1046527u);

            LightInstance coalesced_instance;
            coalesced_instance.position = coalesced_center;
            coalesced_instance.range = aura_def.range + extra_radius;
            coalesced_instance.color_intensity = aura_def.color * (aura_def.intensity * sqrt(float(aura_count)) * animation_factor);
            // bits 0..3 = light_type | bits 4..11 = flags | bits 12..31 = stable_id
            coalesced_instance.packed_meta = LIGHT_TYPE_AURA | flags | (stable_id << 12u);
            coalesced_instance.param_vec = coalesced_extents;
            coalesced_instance.param_scalar = aura_def.shape_params.w;
            coalesced_instance.emitter_voxel = int3(-2147483648, -2147483648, -2147483648);
            coalesced_instance.packed_extra = 0u;
            push_light_instance(coalesced_instance);
        }
    }
}

[shader("compute")]
[numthreads(64, 1, 1)]
void light_grid_count(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint* light_state = entity_light_state_ptr();
    LightInstance* light_instances = entity_light_instances_ptr();
    uint2* light_id_table = entity_light_id_table_ptr();
    uint2* light_grid_headers = entity_light_grid_headers_ptr();
    uint frame_slot = light_globals.viewport_and_frame.w;
    uint state_base = frame_slot * LIGHT_STATE_WORDS_PER_FRAME;
    uint active_count = min(light_state[state_base + 0u], light_globals.counts.w);
    if (dispatch_thread_id.x >= active_count) {
        return;
    }

    LightInstance instance = light_instances[dispatch_thread_id.x];
    uint stable_id = instance.packed_meta >> 12u;
    if (stable_id != 0u) {
        uint base_slot = entity_light_pcg_hash(stable_id) & (LIGHT_ID_TABLE_CAPACITY - 1u);
        for (uint probe = 0u; probe < 8u; probe++) {
            uint slot = (base_slot + probe) & (LIGHT_ID_TABLE_CAPACITY - 1u);
            uint previous_key = 0u;
            InterlockedCompareExchange(light_id_table[slot].x, 0u, stable_id, previous_key);
            if (previous_key == 0u) {
                light_id_table[slot].y = dispatch_thread_id.x + 1u;
                break;
            }
        }
    }

    int3 cell_min;
    int3 cell_max;
    if (!compute_light_cell_bounds(instance, cell_min, cell_max)) {
        return;
    }

    int3 dims = int3(light_globals.entity_grid_dims.xyz);
    for (int cell_y = cell_min.y; cell_y <= cell_max.y; cell_y++) {
        for (int cell_z = cell_min.z; cell_z <= cell_max.z; cell_z++) {
            for (int cell_x = cell_min.x; cell_x <= cell_max.x; cell_x++) {
                uint cell_index = uint(cell_x + dims.x * (cell_z + dims.z * cell_y));
                uint previous_count = 0u;
                InterlockedAdd(light_grid_headers[cell_index].y, 1u, previous_count);
            }
        }
    }
}

[shader("compute")]
[numthreads(256, 1, 1)]
void light_grid_allocate(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint* light_state = entity_light_state_ptr();
    uint2* light_grid_headers = entity_light_grid_headers_ptr();
    uint cell_index = dispatch_thread_id.x;
    if (cell_index >= ENTITY_LIGHT_GRID_CELL_COUNT) {
        return;
    }

    uint raw_count = light_grid_headers[cell_index].y;
    if (raw_count == 0u) {
        return;
    }

    uint frame_slot = light_globals.viewport_and_frame.w;
    uint state_base = frame_slot * LIGHT_STATE_WORDS_PER_FRAME;
    uint previous_nonempty = 0u;
    InterlockedAdd(light_state[state_base + 4u], 1u, previous_nonempty);

    uint capped_count = min(raw_count, MAX_LIGHTS_PER_GRID_CELL);
    if (raw_count > MAX_LIGHTS_PER_GRID_CELL) {
        uint previous_overflow = 0u;
        InterlockedAdd(light_state[state_base + 3u], raw_count - MAX_LIGHTS_PER_GRID_CELL, previous_overflow);
    }

    uint base_offset = 0u;
    InterlockedAdd(light_state[state_base + 2u], capped_count, base_offset);
    if (base_offset >= MAX_ENTITY_LIGHT_GRID_INDICES) {
        uint previous_overflow = 0u;
        InterlockedAdd(light_state[state_base + 3u], capped_count, previous_overflow);
        light_grid_headers[cell_index] = uint2(0u, 0u);
        return;
    }

    if (base_offset + capped_count > MAX_ENTITY_LIGHT_GRID_INDICES) {
        uint overflow_amount = base_offset + capped_count - MAX_ENTITY_LIGHT_GRID_INDICES;
        capped_count = MAX_ENTITY_LIGHT_GRID_INDICES - base_offset;
        uint previous_overflow = 0u;
        InterlockedAdd(light_state[state_base + 3u], overflow_amount, previous_overflow);
    }

    // bits 0..19 = base_offset | bits 20..31 = capacity
    light_grid_headers[cell_index] = uint2((base_offset & 0xFFFFFu) | (capped_count << 20u), 0u);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void light_grid_scatter(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint* light_state = entity_light_state_ptr();
    LightInstance* light_instances = entity_light_instances_ptr();
    uint2* light_grid_headers = entity_light_grid_headers_ptr();
    uint* light_grid_indices = entity_light_grid_indices_ptr();
    uint frame_slot = light_globals.viewport_and_frame.w;
    uint state_base = frame_slot * LIGHT_STATE_WORDS_PER_FRAME;
    uint active_count = min(light_state[state_base + 0u], light_globals.counts.w);
    if (dispatch_thread_id.x >= active_count) {
        return;
    }

    LightInstance instance = light_instances[dispatch_thread_id.x];
    int3 cell_min;
    int3 cell_max;
    if (!compute_light_cell_bounds(instance, cell_min, cell_max)) {
        return;
    }

    int3 dims = int3(light_globals.entity_grid_dims.xyz);
    for (int cell_y = cell_min.y; cell_y <= cell_max.y; cell_y++) {
        for (int cell_z = cell_min.z; cell_z <= cell_max.z; cell_z++) {
            for (int cell_x = cell_min.x; cell_x <= cell_max.x; cell_x++) {
                uint cell_index = uint(cell_x + dims.x * (cell_z + dims.z * cell_y));
                uint header = light_grid_headers[cell_index].x;
                uint capacity = header >> 20u;
                if (capacity == 0u) {
                    continue;
                }
                uint base_offset = header & 0xFFFFFu;
                uint local_slot = 0u;
                InterlockedAdd(light_grid_headers[cell_index].y, 1u, local_slot);
                if (local_slot < capacity) {
                    light_grid_indices[base_offset + local_slot] = dispatch_thread_id.x;
                }
            }
        }
    }
}

void evaluate_fallback_topk(
    int cell_index,
    float3 surface_position,
    float3 surface_normal,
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

    float3 ray_origin = surface_position + surface_normal * 0.01;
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

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_initial_temporal(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    int2 pixel = int2(dispatch_thread_id.xy);
    uint viewport_width = light_globals.viewport_and_frame.x;
    uint viewport_height = light_globals.viewport_and_frame.y;
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) {
        return;
    }

    uint pixel_linear = uint(pixel.y) * viewport_width + uint(pixel.x);
    float4 gbuffer0 = gbuffer0_image[pixel];
    uint block_id = uint(gbuffer0.w);
    if (block_id == 0u) {
        write_current_reservoir(pixel_linear, uint4(0u, 0u, 0u, 0u));
        direct_radiance_image[pixel] = float4(0.0);
        direct_filtered_image[pixel] = float4(0.0);
        return;
    }

    float3 surface_position = gbuffer0.xyz;
    float3 surface_normal = normalize(gbuffer1_image[pixel].xyz);
    float shadow_fade = shadow_distance_fade(surface_position);
    int3 own_voxel = int3(floor(surface_position - surface_normal * 0.01));
    int cell_index = entity_light_grid_cell_from_world(surface_position);

    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR) == 0u) {
        float3 fallback_radiance;
        evaluate_fallback_topk(cell_index, surface_position, surface_normal, shadow_fade, own_voxel, fallback_radiance);
        write_current_reservoir(pixel_linear, uint4(0u, 0u, 0u, 0u));
        direct_filtered_image[pixel] = float4(fallback_radiance, 1.0);
        return;
    }

    uint frame_tick = light_globals.viewport_and_frame.z;
    uint pixel_seed = pixel_linear ^ (frame_tick * 0x9E3779B9u) ^ 0x4CF5AD43u;
    LightInstance* light_instances = entity_light_instances_ptr();
    uint2* light_grid_headers = entity_light_grid_headers_ptr();
    uint* light_grid_indices = entity_light_grid_indices_ptr();

    uint   chosen_stable_id = 0u;
    uint   chosen_packed_sample = 0u;
    float  chosen_p_hat = 0.0;
    float  weight_sum = 0.0;
    float3 chosen_direction = float3(0.0, 1.0, 0.0);
    float  chosen_distance = 0.0;
    uint   chosen_flags = 0u;
    int3   chosen_emitter_voxel = int3(-2147483648, -2147483648, -2147483648);

    if (cell_index >= 0) {
        uint2 cell_header = light_grid_headers[uint(cell_index)];
        uint base_offset = cell_header.x & 0xFFFFFu;
        uint capacity = cell_header.x >> 20u;
        uint cell_count = min(cell_header.y, capacity);
        if (cell_count > 0u) {
            bool exhaustively_scanned = cell_count <= ENTITY_LIGHT_INITIAL_SAMPLES;
            uint candidate_count = exhaustively_scanned ? cell_count : ENTITY_LIGHT_INITIAL_SAMPLES;
            float importance_multiplier = exhaustively_scanned ? 1.0 : (float(cell_count) / float(candidate_count));

            for (uint candidate_idx = 0u; candidate_idx < candidate_count; candidate_idx++) {
                uint list_offset = exhaustively_scanned
                    ? candidate_idx
                    : (entity_light_pcg_hash(pixel_seed ^ (candidate_idx * 0x85EBCA6Bu)) % cell_count);
                uint instance_index = light_grid_indices[base_offset + list_offset];
                LightInstance instance = light_instances[instance_index];

                uint candidate_packed_sample = 0u;
                float3 sample_point = resolve_light_sample_point(
                    instance,
                    surface_position,
                    0u,
                    true,
                    pixel_seed ^ (candidate_idx * 0xC2B2AE35u) ^ 0x517CC1B7u,
                    candidate_packed_sample);
                float3 radiance;
                float3 ray_direction;
                float  ray_distance;
                evaluate_light_sample(
                    instance,
                    surface_position,
                    surface_normal,
                    sample_point,
                    radiance,
                    ray_direction,
                    ray_distance);
                float p_hat = entity_light_luminance(radiance);
                float candidate_weight = p_hat * importance_multiplier;
                if (candidate_weight <= 0.0) {
                    continue;
                }

                weight_sum += candidate_weight;
                float random_pick = float(entity_light_pcg_hash(pixel_seed ^ (candidate_idx * 0x27D4EB2Du))) * (1.0 / 4294967296.0);
                if (random_pick * weight_sum <= candidate_weight) {
                    chosen_stable_id = instance.packed_meta >> 12u;
                    chosen_packed_sample = candidate_packed_sample;
                    chosen_p_hat = p_hat;
                    chosen_direction = ray_direction;
                    chosen_distance = ray_distance;
                    chosen_flags = instance.packed_meta & 0xFF0u;
                    chosen_emitter_voxel = instance.emitter_voxel;
                }
            }
        }
    }

    float initial_weight_y = chosen_p_hat > 1e-8 ? (weight_sum / chosen_p_hat) : 0.0;
    if (chosen_stable_id != 0u &&
        initial_weight_y > 0.0 &&
        shadow_fade > 0.0 &&
        (chosen_flags & LIGHT_FLAG_CAST_SHADOWS) != 0u) {
        float3 ray_origin = surface_position + surface_normal * 0.01;
        float ray_limit = min(max(chosen_distance - 0.02, 0.0), light_globals.params.x);
        if (ray_limit > 0.02 &&
            trace_occluded_emitter(ray_origin, chosen_direction, ray_limit, own_voxel, chosen_emitter_voxel)) {
            initial_weight_y *= 1.0 - shadow_fade;
            if (initial_weight_y <= 1e-6) {
                initial_weight_y = 0.0;
                chosen_p_hat = 0.0;
            }
        }
    }

    uint   out_stable_id = chosen_stable_id;
    uint   out_packed_sample = chosen_packed_sample;
    float  out_p_hat = chosen_p_hat;
    uint   out_confidence_m = 1u;
    uint   out_age = 0u;
    float  combined_weight_sum = chosen_p_hat * initial_weight_y;

    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_DI_HISTORY_VALID) != 0u) {
        float4 clip_position = mul(rt_globals.previous_view_projection_matrix, float4(surface_position, 1.0));
        if (clip_position.w > 0.0) {
            float2 uv = (clip_position.xy / clip_position.w) * 0.5 + 0.5;
            if (all(uv >= 0.0) && all(uv <= 1.0)) {
                int2 previous_pixel = clamp(
                    int2(uv * float2(float(viewport_width), float(viewport_height))),
                    int2(0, 0),
                    int2(int(viewport_width) - 1, int(viewport_height) - 1));
                float4 previous_gbuffer0 = gbuffer0_image[previous_pixel];
                float3 previous_normal = normalize(gbuffer1_image[previous_pixel].xyz);
                float current_depth = length(surface_position - rt_globals.previous_camera_position.xyz);
                float previous_depth = length(previous_gbuffer0.xyz - rt_globals.previous_camera_position.xyz);
                bool surface_matches = uint(previous_gbuffer0.w) != 0u &&
                    dot(surface_normal, previous_normal) > 0.9 &&
                    abs(current_depth - previous_depth) <= 0.1 * max(current_depth, 1e-3);
                if (surface_matches) {
                    uint previous_linear = uint(previous_pixel.y) * viewport_width + uint(previous_pixel.x);
                    UnpackedReservoir temporal = unpack_reservoir(read_previous_reservoir(previous_linear));
                    uint clamped_m = min(temporal.confidence_m, ENTITY_LIGHT_RESTIR_MAX_M);
                    if (temporal.stable_id != 0u &&
                        clamped_m > 0u &&
                        temporal.weight_y > 0.0 &&
                        temporal.age < ENTITY_LIGHT_RESTIR_MAX_AGE) {
                        int moved_index = lookup_light_instance_by_stable_id(temporal.stable_id);
                        if (moved_index >= 0) {
                            LightInstance moved_instance = light_instances[uint(moved_index)];
                            uint unused_packed = 0u;
                            float3 temporal_point = resolve_light_sample_point(
                                moved_instance,
                                surface_position,
                                temporal.packed_sample,
                                false,
                                pixel_seed,
                                unused_packed);
                            float3 temporal_radiance;
                            float3 temporal_direction;
                            float  temporal_distance;
                            evaluate_light_sample(
                                moved_instance,
                                surface_position,
                                surface_normal,
                                temporal_point,
                                temporal_radiance,
                                temporal_direction,
                                temporal_distance);
                            float p_hat_temporal = entity_light_luminance(temporal_radiance);
                            bool validate_ray = ((frame_tick + uint(pixel.x) * 3u + uint(pixel.y) * 5u) & 3u) == 0u ||
                                temporal.weight_y > 5.0;
                            if (p_hat_temporal > 0.0 &&
                                validate_ray &&
                                shadow_fade > 0.0 &&
                                (moved_instance.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u) {
                                float3 ray_origin = surface_position + surface_normal * 0.01;
                                float ray_limit = min(max(temporal_distance - 0.02, 0.0), light_globals.params.x);
                                if (ray_limit > 0.02 &&
                                    trace_occluded_emitter(ray_origin, temporal_direction, ray_limit, own_voxel, moved_instance.emitter_voxel)) {
                                    p_hat_temporal *= 1.0 - shadow_fade;
                                }
                            }
                            if (p_hat_temporal > 1e-8) {
                                float temporal_weight = float(clamped_m) * p_hat_temporal * temporal.weight_y;
                                combined_weight_sum += temporal_weight;
                                uint total_m = 1u + clamped_m;
                                float pick_temporal = float(entity_light_pcg_hash(pixel_seed ^ 0x1B873593u)) * (1.0 / 4294967296.0);
                                if (pick_temporal * combined_weight_sum <= temporal_weight) {
                                    out_stable_id = temporal.stable_id;
                                    out_packed_sample = temporal.packed_sample;
                                    out_p_hat = p_hat_temporal;
                                    out_age = temporal.age + 1u;
                                }
                                float out_weight_y = out_p_hat > 1e-8
                                    ? (combined_weight_sum / (float(total_m) * out_p_hat))
                                    : 0.0;
                                out_confidence_m = min(total_m, ENTITY_LIGHT_RESTIR_MAX_M);
                                write_current_reservoir(
                                    pixel_linear,
                                    pack_reservoir(out_stable_id, out_weight_y, out_confidence_m, out_age, out_packed_sample));
                                return;
                            }
                        }
                    }
                }
            }
        }
    }

    float final_weight_y = out_p_hat > 1e-8 ? (combined_weight_sum / out_p_hat) : 0.0;
    write_current_reservoir(
        pixel_linear,
        pack_reservoir(out_stable_id, final_weight_y, out_confidence_m, out_age, out_packed_sample));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_spatial(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    int2 pixel = int2(dispatch_thread_id.xy);
    uint viewport_width = light_globals.viewport_and_frame.x;
    uint viewport_height = light_globals.viewport_and_frame.y;
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) {
        return;
    }

    float4 gbuffer0 = gbuffer0_image[pixel];
    if (uint(gbuffer0.w) == 0u) {
        direct_radiance_image[pixel] = float4(0.0);
        return;
    }

    float3 surface_position = gbuffer0.xyz;
    float3 surface_normal = normalize(gbuffer1_image[pixel].xyz);
    float shadow_fade = shadow_distance_fade(surface_position);
    int3 own_voxel = int3(floor(surface_position - surface_normal * 0.01));

    uint pixel_linear = uint(pixel.y) * viewport_width + uint(pixel.x);
    uint frame_tick = light_globals.viewport_and_frame.z;
    uint spatial_seed = pixel_linear ^ (frame_tick * 0x7F4A7C15u) ^ 0xA3C59AC3u;
    LightInstance* light_instances = entity_light_instances_ptr();

    UnpackedReservoir center_reservoir = unpack_reservoir(read_current_reservoir(pixel_linear));
    uint   chosen_stable_id = 0u;
    uint   chosen_packed_sample = 0u;
    int    chosen_instance_index = -1;
    float  weight_sum = 0.0;
    uint   total_m = max(center_reservoir.confidence_m, 1u);

    if (center_reservoir.stable_id != 0u && center_reservoir.weight_y > 0.0) {
        int center_instance_index = lookup_light_instance_by_stable_id(center_reservoir.stable_id);
        if (center_instance_index >= 0) {
            LightInstance center_instance = light_instances[uint(center_instance_index)];
            uint unused_packed = 0u;
            float3 center_point = resolve_light_sample_point(
                center_instance,
                surface_position,
                center_reservoir.packed_sample,
                false,
                spatial_seed,
                unused_packed);
            float3 center_radiance;
            float3 center_direction;
            float  center_distance;
            evaluate_light_sample(
                center_instance,
                surface_position,
                surface_normal,
                center_point,
                center_radiance,
                center_direction,
                center_distance);
            float center_p_hat = entity_light_luminance(center_radiance);
            if (center_p_hat > 1e-8) {
                weight_sum = float(total_m) * center_p_hat * center_reservoir.weight_y;
                chosen_stable_id = center_reservoir.stable_id;
                chosen_packed_sample = center_reservoir.packed_sample;
                chosen_instance_index = center_instance_index;
            }
        }
    }

    for (uint sample_idx = 0u; sample_idx < ENTITY_LIGHT_SPATIAL_SAMPLES; sample_idx++) {
        float2 rand_uv = entity_light_rand_pair(spatial_seed ^ (sample_idx * 0x9E3779B9u));
        float angle = 6.28318530718 * rand_uv.x;
        float radius = ENTITY_LIGHT_SPATIAL_RADIUS * sqrt(rand_uv.y);
        int2 offset = int2(round(float2(cos(angle), sin(angle)) * radius));
        int2 neighbor_pixel = pixel + offset;
        if (neighbor_pixel.x < 0 || neighbor_pixel.y < 0 ||
            uint(neighbor_pixel.x) >= viewport_width || uint(neighbor_pixel.y) >= viewport_height) {
            continue;
        }
        if (all(neighbor_pixel == pixel)) {
            continue;
        }

        float4 neighbor_gbuffer0 = gbuffer0_image[neighbor_pixel];
        if (uint(neighbor_gbuffer0.w) == 0u) {
            continue;
        }
        float3 neighbor_normal = normalize(gbuffer1_image[neighbor_pixel].xyz);
        if (dot(surface_normal, neighbor_normal) < 0.9) {
            continue;
        }
        float plane_distance = abs(dot(surface_normal, neighbor_gbuffer0.xyz - surface_position));
        if (plane_distance > 0.35) {
            continue;
        }

        uint neighbor_linear = uint(neighbor_pixel.y) * viewport_width + uint(neighbor_pixel.x);
        UnpackedReservoir neighbor = unpack_reservoir(read_current_reservoir(neighbor_linear));
        uint neighbor_m = min(neighbor.confidence_m, ENTITY_LIGHT_SPATIAL_MAX_M);
        total_m += neighbor_m;
        if (neighbor.stable_id == 0u || neighbor_m == 0u || neighbor.weight_y <= 0.0) {
            continue;
        }

        int neighbor_instance_index = lookup_light_instance_by_stable_id(neighbor.stable_id);
        if (neighbor_instance_index < 0) {
            continue;
        }

        LightInstance neighbor_instance = light_instances[uint(neighbor_instance_index)];
        uint unused_packed = 0u;
        float3 neighbor_point = resolve_light_sample_point(
            neighbor_instance,
            surface_position,
            neighbor.packed_sample,
            false,
            spatial_seed ^ sample_idx,
            unused_packed);
        float3 neighbor_radiance;
        float3 neighbor_direction;
        float  neighbor_distance;
        evaluate_light_sample(
            neighbor_instance,
            surface_position,
            surface_normal,
            neighbor_point,
            neighbor_radiance,
            neighbor_direction,
            neighbor_distance);
        float p_hat_neighbor = entity_light_luminance(neighbor_radiance);
        float neighbor_weight = float(neighbor_m) * p_hat_neighbor * neighbor.weight_y;
        if (neighbor_weight <= 0.0) {
            continue;
        }

        weight_sum += neighbor_weight;
        float pick_rand = float(entity_light_pcg_hash(spatial_seed ^ (sample_idx * 0xC2B2AE35u))) * (1.0 / 4294967296.0);
        if (pick_rand * weight_sum <= neighbor_weight) {
            chosen_stable_id = neighbor.stable_id;
            chosen_packed_sample = neighbor.packed_sample;
            chosen_instance_index = neighbor_instance_index;
        }
    }

    float3 output_radiance = float3(0.0);
    if (chosen_stable_id != 0u && chosen_instance_index >= 0 && weight_sum > 0.0) {
        LightInstance winner = light_instances[uint(chosen_instance_index)];
        uint unused_packed = 0u;
        float3 sample_point = resolve_light_sample_point(
            winner,
            surface_position,
            chosen_packed_sample,
            false,
            spatial_seed,
            unused_packed);
        float3 winner_radiance;
        float3 winner_direction;
        float  winner_distance;
        evaluate_light_sample(
            winner,
            surface_position,
            surface_normal,
            sample_point,
            winner_radiance,
            winner_direction,
            winner_distance);
        float winner_p_hat = entity_light_luminance(winner_radiance);
        if (winner_p_hat > 1e-8) {
            float final_weight = clamp(weight_sum / (float(total_m) * winner_p_hat), 0.0, ENTITY_LIGHT_WEIGHT_CLAMP);
            float visibility = 1.0;
            if (shadow_fade > 0.0 && (winner.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u) {
                float3 ray_origin = surface_position + surface_normal * 0.01;
                float ray_limit = min(max(winner_distance - 0.02, 0.0), light_globals.params.x);
                if (ray_limit > 0.02 &&
                    trace_occluded_emitter(ray_origin, winner_direction, ray_limit, own_voxel, winner.emitter_voxel)) {
                    visibility = 1.0 - shadow_fade;
                }
            }
            output_radiance = min(winner_radiance * (final_weight * visibility), float3(ENTITY_LIGHT_RADIANCE_CLAMP));
        }
    }

    direct_radiance_image[pixel] = float4(output_radiance, 1.0);
}

void atrous_filter_direct(int2 pixel, int step_width, bool read_from_radiance) {
    uint viewport_width = light_globals.viewport_and_frame.x;
    uint viewport_height = light_globals.viewport_and_frame.y;
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) {
        return;
    }

    float4 center_gbuffer0 = gbuffer0_image[pixel];
    if (uint(center_gbuffer0.w) == 0u) {
        if (read_from_radiance) {
            direct_filtered_image[pixel] = float4(0.0);
        } else {
            direct_radiance_image[pixel] = float4(0.0);
        }
        return;
    }

    float3 center_position = center_gbuffer0.xyz;
    float3 center_normal = normalize(gbuffer1_image[pixel].xyz);
    float3 center_color = read_from_radiance ? direct_radiance_image[pixel].rgb : direct_filtered_image[pixel].rgb;
    float  center_luma = entity_light_luminance(center_color);

    static const float ATROUS_KERNEL[3] = { 0.25, 0.5, 0.25 };
    float3 color_sum = center_color * (ATROUS_KERNEL[1] * ATROUS_KERNEL[1]);
    float  weight_sum = ATROUS_KERNEL[1] * ATROUS_KERNEL[1];

    for (int offset_y = -1; offset_y <= 1; offset_y++) {
        for (int offset_x = -1; offset_x <= 1; offset_x++) {
            if (offset_x == 0 && offset_y == 0) {
                continue;
            }
            int2 tap_pixel = pixel + int2(offset_x * step_width, offset_y * step_width);
            if (tap_pixel.x < 0 || tap_pixel.y < 0 ||
                uint(tap_pixel.x) >= viewport_width || uint(tap_pixel.y) >= viewport_height) {
                continue;
            }
            float4 tap_gbuffer0 = gbuffer0_image[tap_pixel];
            if (uint(tap_gbuffer0.w) == 0u) {
                continue;
            }

            float3 tap_normal = normalize(gbuffer1_image[tap_pixel].xyz);
            float normal_dot = max(dot(center_normal, tap_normal), 0.0);
            float normal_weight = pow(normal_dot, 32.0);
            float plane_distance = abs(dot(center_normal, tap_gbuffer0.xyz - center_position));
            float plane_weight = exp(-plane_distance * 4.0);

            float3 tap_color = read_from_radiance ? direct_radiance_image[tap_pixel].rgb : direct_filtered_image[tap_pixel].rgb;
            float tap_luma = entity_light_luminance(tap_color);
            float luma_weight = exp(-abs(center_luma - tap_luma) / (0.5 + 1.5 * center_luma));

            float kernel_weight = ATROUS_KERNEL[offset_x + 1] * ATROUS_KERNEL[offset_y + 1];
            float weight = kernel_weight * normal_weight * plane_weight * luma_weight;
            color_sum += tap_color * weight;
            weight_sum += weight;
        }
    }

    float3 filtered = min(color_sum / max(weight_sum, 1e-5), float3(ENTITY_LIGHT_RADIANCE_CLAMP));
    if (read_from_radiance) {
        direct_filtered_image[pixel] = float4(filtered, 1.0);
    } else {
        direct_radiance_image[pixel] = float4(filtered, 1.0);
    }
}

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_atrous_1(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    atrous_filter_direct(int2(dispatch_thread_id.xy), 1, true);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_atrous_2(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    atrous_filter_direct(int2(dispatch_thread_id.xy), 2, false);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_atrous_3(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    atrous_filter_direct(int2(dispatch_thread_id.xy), 4, true);
}
