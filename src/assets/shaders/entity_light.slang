import common;
import lighting;
import rt;
import lib.restir_reservoir;

groupshared uint shared_chunk_slot;
groupshared uint shared_emitter_summary;
groupshared uint shared_tile_nearby;
groupshared uint shared_tile_result;

uint trace_light_visibility(float3 ray_origin, float3 direction, float ray_limit, int3 own_voxel, int3 emitter_voxel) {
    return trace_occluded_emitter(ray_origin, direction, ray_limit, own_voxel, emitter_voxel)
        ? PACKED_SAMPLE_OCCLUDED
        : PACKED_SAMPLE_VISIBLE;
}

void sample_initial_cell_candidate(
    int cell_index,
    float3 surface_position,
    float3 surface_normal,
    float3 ray_origin,
    float shadow_fade,
    int3 own_voxel,
    uint pixel_seed,
    out uint out_stable_id,
    out uint out_packed_sample,
    out float out_p_hat,
    out float out_initial_weight_y,
    out uint out_tested_visibility
) {
    out_tested_visibility = 0u;
    out_stable_id = 0u;
    out_packed_sample = 0u;
    out_p_hat = 0.0;
    out_initial_weight_y = 0.0;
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

    float weight_sum = 0.0;
    float3 chosen_direction = float3(0.0, 1.0, 0.0);
    float chosen_distance = 0.0;
    uint chosen_flags = 0u;
    int3 chosen_emitter_voxel = int3(-2147483648, -2147483648, -2147483648);

    bool exhaustively_scanned = cell_count <= ENTITY_LIGHT_INITIAL_SAMPLES;
    uint candidate_count = exhaustively_scanned ? cell_count : ENTITY_LIGHT_INITIAL_SAMPLES;
    float importance_multiplier = exhaustively_scanned ? 1.0 : (float(cell_count) / float(candidate_count));

    for (uint candidate_idx = 0u; candidate_idx < candidate_count; candidate_idx++) {
        uint list_offset = exhaustively_scanned
            ? candidate_idx
            : (pcg_hash(pixel_seed ^ (candidate_idx * 0x85EBCA6Bu)) % cell_count);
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
        float ray_distance;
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
        float random_pick = float(pcg_hash(pixel_seed ^ (candidate_idx * 0x27D4EB2Du))) * (1.0 / 4294967296.0);
        if (random_pick * weight_sum <= candidate_weight) {
            out_stable_id = instance.packed_meta >> 12u;
            out_packed_sample = candidate_packed_sample;
            out_p_hat = p_hat;
            chosen_direction = ray_direction;
            chosen_distance = ray_distance;
            chosen_flags = instance.packed_meta & 0xFF0u;
            chosen_emitter_voxel = instance.emitter_voxel;
        }
    }

    out_initial_weight_y = out_p_hat > 1e-8 ? (weight_sum / out_p_hat) : 0.0;
    if (out_stable_id != 0u &&
        out_initial_weight_y > 0.0 &&
        shadow_fade > 0.0 &&
        (light_globals.counts.z & RENDER_FLAG_ENTITY_SHADOWS) != 0u &&
        (chosen_flags & LIGHT_FLAG_CAST_SHADOWS) != 0u) {
        float ray_limit = min(max(chosen_distance - 0.02, 0.0), light_globals.params.x);
        if (ray_limit > 0.02) {
            out_tested_visibility = trace_light_visibility(
                ray_origin, chosen_direction, ray_limit, own_voxel, chosen_emitter_voxel);
        }
        if (out_tested_visibility == PACKED_SAMPLE_OCCLUDED) {
            out_initial_weight_y *= 1.0 - shadow_fade;
            if (out_initial_weight_y <= 1e-6) {
                out_initial_weight_y = 0.0;
                out_p_hat = 0.0;
            }
        }
    }
}

bool try_temporal_reservoir_reuse(
    int2 pixel,
    uint viewport_width,
    uint viewport_height,
    uint frame_tick,
    uint pixel_seed,
    float3 surface_position,
    float3 surface_normal,
    float3 ray_origin,
    float shadow_fade,
    int3 own_voxel,
    bool stochastic_initial_cell,
    inout uint out_stable_id,
    inout uint out_packed_sample,
    inout float out_p_hat,
    inout uint out_confidence_m,
    inout uint out_age,
    inout uint tested_visibility,
    inout float combined_weight_sum,
    out float out_final_weight_y
) {
    out_final_weight_y = 0.0;
    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_DI_HISTORY_VALID) == 0u) {
        return false;
    }

    float4 clip_position = mul(rt_globals.previous_view_projection_matrix, float4(surface_position, 1.0));
    if (clip_position.w <= 0.0) {
        return false;
    }
    float2 uv = (clip_position.xy / clip_position.w) * 0.5 + 0.5;
    if (any(uv < 0.0) || any(uv > 1.0)) {
        return false;
    }

    float2 viewport_size = float2(float(viewport_width), float(viewport_height));
    int2 previous_pixel = clamp(
        int2(uv * viewport_size),
        int2(0, 0),
        int2(int(viewport_width) - 1, int(viewport_height) - 1));
    uint previous_linear = uint(previous_pixel.y) * viewport_width + uint(previous_pixel.x);
    UnpackedReservoir temporal = unpack_reservoir(read_previous_reservoir(previous_linear));
    uint clamped_m = min(temporal.confidence_m, ENTITY_LIGHT_RESTIR_MAX_M);
    bool empty_temporal_sample = temporal.stable_id == 0u || temporal.weight_y <= 0.0;
    if (clamped_m == 0u || temporal.age >= ENTITY_LIGHT_RESTIR_MAX_AGE) {
        return false;
    }
    if (empty_temporal_sample && out_stable_id != 0u && !stochastic_initial_cell) {
        return false;
    }

    uint prev_packed = prev_guide_normal_block_image.Load(int3(previous_pixel, 0));
    uint previous_block_id;
    float3 previous_normal;
    unpack_guide_normal_block(prev_packed, previous_normal, previous_block_id);
    if (previous_block_id == 0u || is_dynamic_entity_guide(previous_block_id) || dot(surface_normal, previous_normal) <= 0.9) {
        return false;
    }
    float prev_depth = prev_depth_image.Load(int3(previous_pixel, 0));
    float3 previous_world_pos = reconstruct_world_position(
        previous_pixel, prev_depth, viewport_size, rt_globals.prev_inv_view_projection_matrix);
    float current_depth = length(surface_position - rt_globals.previous_camera_position.xyz);
    float previous_depth = length(previous_world_pos - rt_globals.previous_camera_position.xyz);
    if (abs(current_depth - previous_depth) > 0.1 * max(current_depth, 1e-3)) {
        return false;
    }

    if (empty_temporal_sample) {
        uint total_m = 1u + clamped_m;
        out_final_weight_y = out_p_hat > 1e-8
            ? (combined_weight_sum / (float(total_m) * out_p_hat))
            : 0.0;
        out_confidence_m = min(total_m, ENTITY_LIGHT_RESTIR_MAX_M);
        out_age = out_stable_id == 0u ? min(temporal.age + 1u, ENTITY_LIGHT_RESTIR_MAX_AGE) : 0u;
        return true;
    }

    int moved_index = lookup_light_instance_by_stable_id(temporal.stable_id);
    if (moved_index < 0) {
        return false;
    }

    LightInstance moved_instance = entity_light_instances_ptr()[uint(moved_index)];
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
    float temporal_distance;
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
    bool already_tested = temporal.stable_id == out_stable_id && temporal.packed_sample == out_packed_sample;
    uint temporal_visibility = already_tested ? tested_visibility : 0u;
    if (p_hat_temporal > 0.0 &&
        validate_ray &&
        shadow_fade > 0.0 &&
        (light_globals.counts.z & RENDER_FLAG_ENTITY_SHADOWS) != 0u &&
        (moved_instance.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u) {
        float ray_limit = min(max(temporal_distance - 0.02, 0.0), light_globals.params.x);
        if (ray_limit > 0.02 && temporal_visibility == 0u) {
            temporal_visibility = trace_light_visibility(
                ray_origin, temporal_direction, ray_limit, own_voxel, moved_instance.emitter_voxel);
        }
        if (temporal_visibility == PACKED_SAMPLE_OCCLUDED) {
            p_hat_temporal *= 1.0 - shadow_fade;
        }
    }
    if (p_hat_temporal <= 1e-8) {
        return false;
    }

    float temporal_weight = float(clamped_m) * p_hat_temporal * temporal.weight_y;
    combined_weight_sum += temporal_weight;
    uint total_m = 1u + clamped_m;
    float pick_temporal = float(pcg_hash(pixel_seed ^ 0x1B873593u)) * (1.0 / 4294967296.0);
    if (pick_temporal * combined_weight_sum <= temporal_weight) {
        out_stable_id = temporal.stable_id;
        out_packed_sample = temporal.packed_sample;
        out_p_hat = p_hat_temporal;
        out_age = temporal.age + 1u;
        tested_visibility = temporal_visibility;
    }
    out_final_weight_y = out_p_hat > 1e-8
        ? (combined_weight_sum / (float(total_m) * out_p_hat))
        : 0.0;
    out_confidence_m = min(total_m, ENTITY_LIGHT_RESTIR_MAX_M);
    return true;
}

void atrous_filter_direct(int2 pixel, int step_width, bool read_from_radiance) {
    uint viewport_width = light_globals.viewport_and_frame.x;
    uint viewport_height = light_globals.viewport_and_frame.y;
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) {
        return;
    }

    uint* light_state = entity_light_state_ptr();
    uint frame_slot = light_globals.viewport_and_frame.w;
    uint state_base = frame_slot * LIGHT_STATE_WORDS_PER_FRAME;
    if (min(light_state[state_base + 0u], light_globals.counts.w) == 0u) {
        return;
    }

    uint center_packed = guide_normal_block_image.Load(int3(pixel, 0));
    uint center_block_id;
    float3 center_normal;
    unpack_guide_normal_block(center_packed, center_normal, center_block_id);
    if (center_block_id == 0u) {
        if (read_from_radiance) {
            direct_filtered_image[pixel] = float4(0.0);
        } else {
            direct_radiance_image[pixel] = float4(0.0);
        }
        return;
    }

    float2 viewport_size = float2(float(viewport_width), float(viewport_height));
    float center_depth = depth_image.Load(int3(pixel, 0));
    float3 center_position = reconstruct_world_position(pixel, center_depth, viewport_size, rt_globals.inv_view_projection_matrix);
    float3 center_color = read_from_radiance ? direct_radiance_image[pixel].rgb : direct_filtered_image[pixel].rgb;
    float  center_luma = entity_light_luminance(center_color);

    float3 color_sum = center_color * 0.5;
    float  weight_sum = 0.5;

    [unroll]
    for (int tap_index = 0; tap_index < 4; tap_index++) {
        int tap_axis = tap_index >> 1;
        int tap_offset = ((tap_index & 1) * 2 - 1) * step_width;
        int2 tap_pixel = pixel;
        tap_pixel[tap_axis] += tap_offset;
        if (tap_pixel.x < 0 || tap_pixel.y < 0 ||
            uint(tap_pixel.x) >= viewport_width || uint(tap_pixel.y) >= viewport_height) {
            continue;
        }
        uint tap_packed = guide_normal_block_image.Load(int3(tap_pixel, 0));
        uint tap_block_id;
        float3 tap_normal;
        unpack_guide_normal_block(tap_packed, tap_normal, tap_block_id);
        if (tap_block_id == 0u) {
            continue;
        }

        float tap_depth = depth_image.Load(int3(tap_pixel, 0));
        float normal_weight = normal_similarity(max(dot(center_normal, tap_normal), 0.0));
        if (normal_weight <= 1e-4) {
            continue;
        }
        float3 tap_position = reconstruct_world_position(tap_pixel, tap_depth, viewport_size, rt_globals.inv_view_projection_matrix);
        float plane_distance = abs(dot(center_normal, tap_position - center_position));
        float plane_weight = exp(-plane_distance * 4.0);

        float3 tap_color = read_from_radiance ? direct_radiance_image[tap_pixel].rgb : direct_filtered_image[tap_pixel].rgb;
        float tap_luma = entity_light_luminance(tap_color);
        float luma_weight = exp(-abs(center_luma - tap_luma) / (0.5 + 1.5 * center_luma));

        float weight = 0.25 * normal_weight * plane_weight * luma_weight;
        color_sum += tap_color * weight;
        weight_sum += weight;
    }

    float3 filtered = min(color_sum / max(weight_sum, 1e-5), float3(ENTITY_LIGHT_RADIANCE_CLAMP));
    if (read_from_radiance) {
        direct_filtered_image[pixel] = float4(filtered, 1.0);
    } else {
        direct_radiance_image[pixel] = float4(filtered, 1.0);
    }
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
            if (block_def.emitter_def_index == 0u || (block_def.flags & BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER) != 0u) {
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
            coalesced_instance.packed_extra = pack_light_animation_factor(animation_factor);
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
        uint base_slot = pcg_hash(stable_id) & (LIGHT_ID_TABLE_CAPACITY - 1u);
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
    uint frame_slot = light_globals.viewport_and_frame.w;
    uint state_base = frame_slot * LIGHT_STATE_WORDS_PER_FRAME;
    if (min(light_state[state_base + 0u], light_globals.counts.w) == 0u) {
        return;
    }
    uint2* light_grid_headers = entity_light_grid_headers_ptr();
    uint cell_index = dispatch_thread_id.x;
    if (cell_index >= ENTITY_LIGHT_GRID_CELL_COUNT) {
        return;
    }

    uint raw_count = light_grid_headers[cell_index].y;
    if (raw_count == 0u) {
        return;
    }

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

bool write_initial_reservoir(int2 pixel) {
    uint viewport_width = light_globals.viewport_and_frame.x;
    uint viewport_height = light_globals.viewport_and_frame.y;
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) {
        return false;
    }

    uint pixel_linear = uint(pixel.y) * viewport_width + uint(pixel.x);
    uint* light_state = entity_light_state_ptr();
    uint frame_slot = light_globals.viewport_and_frame.w;
    uint state_base = frame_slot * LIGHT_STATE_WORDS_PER_FRAME;
    if (min(light_state[state_base + 0u], light_globals.counts.w) == 0u) {
        return false;
    }

    uint packed_guide = guide_normal_block_image.Load(int3(pixel, 0));
    uint block_id;
    float3 surface_normal;
    unpack_guide_normal_block(packed_guide, surface_normal, block_id);
    if (block_id == 0u) {
        write_current_reservoir(pixel_linear, uint4(0u, 0u, 0u, 0u));
        direct_radiance_image[pixel] = float4(0.0);
        direct_filtered_image[pixel] = float4(0.0);
        return false;
    }

    float2 viewport_size = float2(float(viewport_width), float(viewport_height));
    float depth = depth_image.Load(int3(pixel, 0));
    float3 surface_position = reconstruct_world_position(
        pixel, depth, viewport_size, rt_globals.inv_view_projection_matrix);
    float shadow_fade = shadow_distance_fade(surface_position);
    int3 own_voxel;
    float3 ray_origin = compute_voxel_ray_origin(surface_position, surface_normal, block_id, own_voxel);
    int cell_index = entity_light_grid_cell_from_world(ray_origin);

    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR) == 0u) {
        float3 fallback_radiance;
        evaluate_fallback_topk(cell_index, surface_position, surface_normal, ray_origin, shadow_fade, own_voxel, fallback_radiance);
        write_current_reservoir(pixel_linear, uint4(0u, 0u, 0u, 0u));
        direct_filtered_image[pixel] = float4(fallback_radiance, 1.0);
        return false;
    }

    bool stochastic_initial_cell = false;
    if (cell_index >= 0) {
        uint2 cell_header = entity_light_grid_headers_ptr()[uint(cell_index)];
        uint cell_count = min(cell_header.y, cell_header.x >> 20u);
        if (cell_count == 0u) {
            write_current_reservoir(pixel_linear, pack_reservoir(0u, 0.0, 1u, 0u, 0u));
            return false;
        }
        stochastic_initial_cell = cell_count > ENTITY_LIGHT_INITIAL_SAMPLES;
    }

    uint frame_tick = light_globals.viewport_and_frame.z;
    uint pixel_seed = pixel_linear ^ (frame_tick * 0x9E3779B9u) ^ 0x4CF5AD43u;

    uint chosen_stable_id;
    uint chosen_packed_sample;
    float chosen_p_hat;
    float initial_weight_y;
    uint tested_visibility;
    sample_initial_cell_candidate(
        cell_index,
        surface_position,
        surface_normal,
        ray_origin,
        shadow_fade,
        own_voxel,
        pixel_seed,
        chosen_stable_id,
        chosen_packed_sample,
        chosen_p_hat,
        initial_weight_y,
        tested_visibility);

    uint out_stable_id = chosen_stable_id;
    uint out_packed_sample = chosen_packed_sample;
    float out_p_hat = chosen_p_hat;
    uint out_confidence_m = 1u;
    uint out_age = 0u;
    float combined_weight_sum = chosen_p_hat * initial_weight_y;
    float temporal_weight_y = 0.0;

    if (try_temporal_reservoir_reuse(
            pixel,
            viewport_width,
            viewport_height,
            frame_tick,
            pixel_seed,
            surface_position,
            surface_normal,
            ray_origin,
            shadow_fade,
            own_voxel,
            stochastic_initial_cell,
            out_stable_id,
            out_packed_sample,
            out_p_hat,
            out_confidence_m,
            out_age,
            tested_visibility,
            combined_weight_sum,
            temporal_weight_y)) {
        write_current_reservoir(
            pixel_linear,
            pack_reservoir(out_stable_id, temporal_weight_y, out_confidence_m, out_age, out_packed_sample | tested_visibility));
        return temporal_weight_y > 0.0;
    }

    float final_weight_y = out_p_hat > 1e-8 ? (combined_weight_sum / out_p_hat) : 0.0;
    write_current_reservoir(
        pixel_linear,
        pack_reservoir(out_stable_id, final_weight_y, out_confidence_m, out_age, out_packed_sample | tested_visibility));
    return final_weight_y > 0.0;
}

bool write_spatial_radiance(int2 pixel) {
    uint viewport_width = light_globals.viewport_and_frame.x;
    uint viewport_height = light_globals.viewport_and_frame.y;
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) {
        return false;
    }

    uint* light_state = entity_light_state_ptr();
    uint frame_slot = light_globals.viewport_and_frame.w;
    uint state_base = frame_slot * LIGHT_STATE_WORDS_PER_FRAME;
    if (min(light_state[state_base + 0u], light_globals.counts.w) == 0u) {
        return false;
    }

    uint packed_guide = guide_normal_block_image.Load(int3(pixel, 0));
    uint block_id;
    float3 surface_normal;
    unpack_guide_normal_block(packed_guide, surface_normal, block_id);
    if (block_id == 0u) {
        direct_radiance_image[pixel] = float4(0.0);
        return false;
    }

    float2 viewport_size = float2(float(viewport_width), float(viewport_height));
    float depth = depth_image.Load(int3(pixel, 0));
    float3 surface_position = reconstruct_world_position(
        pixel, depth, viewport_size, rt_globals.inv_view_projection_matrix);
    float shadow_fade = shadow_distance_fade(surface_position);
    int3 own_voxel;
    float3 spatial_ray_origin = compute_voxel_ray_origin(surface_position, surface_normal, block_id, own_voxel);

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

        uint neighbor_packed = guide_normal_block_image.Load(int3(neighbor_pixel, 0));
        uint neighbor_block_id;
        float3 neighbor_normal;
        unpack_guide_normal_block(neighbor_packed, neighbor_normal, neighbor_block_id);
        if (neighbor_block_id == 0u) {
            continue;
        }
        if (dot(surface_normal, neighbor_normal) < 0.9) {
            continue;
        }
        float neighbor_depth = depth_image.Load(int3(neighbor_pixel, 0));
        float3 neighbor_position = reconstruct_world_position(
            neighbor_pixel, neighbor_depth, viewport_size, rt_globals.inv_view_projection_matrix);
        float plane_distance = abs(dot(surface_normal, neighbor_position - surface_position));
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
        float pick_rand = float(pcg_hash(spatial_seed ^ (sample_idx * 0xC2B2AE35u))) * (1.0 / 4294967296.0);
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
            if (shadow_fade > 0.0 &&
                (light_globals.counts.z & RENDER_FLAG_ENTITY_SHADOWS) != 0u &&
                (winner.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u) {
                float ray_limit = min(max(winner_distance - 0.02, 0.0), light_globals.params.x);
                bool already_tested = chosen_stable_id == center_reservoir.stable_id
                    && chosen_packed_sample == center_reservoir.packed_sample;
                uint winner_visibility = already_tested ? center_reservoir.tested_visibility : 0u;
                if (ray_limit > 0.02 && winner_visibility == 0u) {
                    winner_visibility = trace_light_visibility(
                        spatial_ray_origin, winner_direction, ray_limit, own_voxel, winner.emitter_voxel);
                }
                if (winner_visibility == PACKED_SAMPLE_OCCLUDED) {
                    visibility = 1.0 - shadow_fade;
                }
            }
            output_radiance = min(winner_radiance * (final_weight * visibility), float3(ENTITY_LIGHT_RADIANCE_CLAMP));
        }
    }

    direct_radiance_image[pixel] = float4(output_radiance, 1.0);
    return any(output_radiance > 0.0);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_initial_temporal(
    uint3 dispatch_thread_id : SV_DispatchThreadID,
    uint3 group_id : SV_GroupID,
    uint  group_index : SV_GroupIndex
) {
    if (group_index == 0u) {
        shared_tile_result = 0u;
    }
    GroupMemoryBarrierWithGroupSync();
    if (write_initial_reservoir(int2(dispatch_thread_id.xy))) {
        InterlockedOr(shared_tile_result, DIRECT_TILE_HAS_RESERVOIR);
    }
    GroupMemoryBarrierWithGroupSync();
    if (group_index == 0u) {
        entity_di_tile_activity_ptr()[direct_tile_index(int2(group_id.xy))] = shared_tile_result;
    }
}

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_spatial(
    uint3 dispatch_thread_id : SV_DispatchThreadID,
    uint3 group_id : SV_GroupID,
    uint  group_index : SV_GroupIndex
) {
    if (group_index == 0u) {
        shared_tile_nearby = 0u;
        shared_tile_result = 0u;
    }
    GroupMemoryBarrierWithGroupSync();
    InterlockedOr(shared_tile_nearby, direct_tile_activity_near(int2(group_id.xy), DIRECT_TILE_SPATIAL_REACH, group_index));
    GroupMemoryBarrierWithGroupSync();
    if ((shared_tile_nearby & DIRECT_TILE_HAS_RESERVOIR) == 0u) {
        direct_radiance_image[int2(dispatch_thread_id.xy)] = float4(0.0);
        return;
    }
    if (write_spatial_radiance(int2(dispatch_thread_id.xy))) {
        InterlockedOr(shared_tile_result, DIRECT_TILE_HAS_RADIANCE);
    }
    GroupMemoryBarrierWithGroupSync();
    if (group_index == 0u && shared_tile_result != 0u) {
        InterlockedOr(entity_di_tile_activity_ptr()[direct_tile_index(int2(group_id.xy))], DIRECT_TILE_HAS_RADIANCE);
    }
}

void atrous_filter_direct_tile(int2 pixel, int2 tile, uint group_index, int step_width, bool read_from_radiance) {
    if (group_index == 0u) {
        shared_tile_nearby = 0u;
    }
    GroupMemoryBarrierWithGroupSync();
    InterlockedOr(shared_tile_nearby, direct_tile_activity_near(tile, DIRECT_TILE_FILTER_REACH, group_index));
    GroupMemoryBarrierWithGroupSync();
    if ((shared_tile_nearby & DIRECT_TILE_HAS_RADIANCE) != 0u) {
        atrous_filter_direct(pixel, step_width, read_from_radiance);
    } else if (read_from_radiance) {
        direct_filtered_image[pixel] = float4(0.0);
    } else {
        direct_radiance_image[pixel] = float4(0.0);
    }
}

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_atrous_1(
    uint3 dispatch_thread_id : SV_DispatchThreadID,
    uint3 group_id : SV_GroupID,
    uint  group_index : SV_GroupIndex
) {
    atrous_filter_direct_tile(int2(dispatch_thread_id.xy), int2(group_id.xy), group_index, 1, true);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_atrous_2(
    uint3 dispatch_thread_id : SV_DispatchThreadID,
    uint3 group_id : SV_GroupID,
    uint  group_index : SV_GroupIndex
) {
    atrous_filter_direct_tile(int2(dispatch_thread_id.xy), int2(group_id.xy), group_index, 2, false);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void light_direct_atrous_3(
    uint3 dispatch_thread_id : SV_DispatchThreadID,
    uint3 group_id : SV_GroupID,
    uint  group_index : SV_GroupIndex
) {
    atrous_filter_direct_tile(int2(dispatch_thread_id.xy), int2(group_id.xy), group_index, 4, true);
}
