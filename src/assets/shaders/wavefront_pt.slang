import common;
import lighting;
import rt;

// bits 28 = x_parity | bit 29 = template_color (HitItem) or emitter_ray (ShadowRayItem)
static const uint  WF_FLAG_X_PARITY          = 1u << 28u;
static const uint  WF_FLAG_TEMPLATE_COLOR    = 1u << 29u;
static const uint  WF_FLAG_EMITTER_RAY       = 1u << 29u;

// bits 30 = valid | bit 31 = sky_miss
static const uint  GI_FLAG_VALID             = 1u << 30u;
static const uint  GI_FLAG_SKY_MISS          = 1u << 31u;

static const uint  RT_FLAG_GI_ENABLED        = 1u << 0u;
static const uint  RT_FLAG_HISTORY_VALID     = 1u << 3u;
static const uint  RT_FLAG_HISTORY_INDEX     = 1u << 4u;

static const uint  GI_RESTIR_MAX_M           = 12u;
static const uint  GI_RESTIR_MAX_AGE         = 24u;
static const uint  GI_REDUCED_MAX_M          = 24u;
static const uint  GI_REDUCED_MAX_AGE        = 96u;
static const uint  GI_NEE_CANDIDATES         = 8u;
static const float GI_JACOBIAN_CLAMP         = 2.0;
static const float GI_RADIANCE_CLAMP         = 16.0;
static const float GI_REL_DEPTH_TOLERANCE    = 0.05;
static const float GI_NORMAL_MIN_DOT         = 0.9;
static const int   GI_SPATIAL_RADIUS         = 6;
static const int   GI_SPATIAL_RADIUS_X       = 3;
static const float GI_PLANE_DISTANCE_LIMIT   = 0.35;
static const float GI_TEMPORAL_PLANE_LIMIT   = 0.25;
static const float GI_STILL_PIXEL_TOLERANCE  = 0.25;

GiReservoir* curr_gi_reservoirs_ptr() {
    bool use_a = (uint(rt_globals.viewport_and_flags.w) & RT_FLAG_HISTORY_INDEX) != 0u;
    return use_a ? gi_reservoirs_a_ptr() : gi_reservoirs_b_ptr();
}

GiReservoir* prev_gi_reservoirs_ptr() {
    bool use_a = (uint(rt_globals.viewport_and_flags.w) & RT_FLAG_HISTORY_INDEX) != 0u;
    return use_a ? gi_reservoirs_b_ptr() : gi_reservoirs_a_ptr();
}

// bits 0..16 = unorm16 weight_y (0..4.0) | bits 16..24 = M | bits 24..32 = age
uint pack_gi_weight_meta(float weight_y, uint confidence_m, uint age) {
    uint w16 = uint(round(saturate(weight_y / GI_WEIGHT_CLAMP) * 65535.0)) & 0xFFFFu;
    return w16 | ((min(confidence_m, 255u) & 0xFFu) << 16u) | ((min(age, 255u) & 0xFFu) << 24u);
}

void unpack_gi_weight_meta(uint packed, out float weight_y, out uint confidence_m, out uint age) {
    weight_y = float(packed & 0xFFFFu) * (GI_WEIGHT_CLAMP / 65535.0);
    confidence_m = (packed >> 16u) & 0xFFu;
    age = (packed >> 24u) & 0xFFu;
}

float gi_luminance(float3 color) {
    return dot(color, float3(0.2126, 0.7152, 0.0722));
}

float evaluate_gi_target_pdf(
    GiReservoir sample_res,
    float3 surface_position,
    float3 surface_normal,
    out float3 out_direction,
    out float out_distance
) {
    out_direction = float3(0.0, 1.0, 0.0);
    out_distance = 0.0;
    if ((sample_res.hit_normal_flags & GI_FLAG_VALID) == 0u) {
        return 0.0;
    }
    float3 radiance = unpack_rgb9e5(sample_res.radiance_rgb9e5);
    float lum = gi_luminance(radiance);
    if (lum <= 1e-6) {
        return 0.0;
    }
    if ((sample_res.hit_normal_flags & GI_FLAG_SKY_MISS) != 0u) {
        out_direction = normalize(float3(sample_res.hit_x, sample_res.hit_y, sample_res.hit_z));
        out_distance = rt_globals.gi_parameters.y;
        float cos_theta = dot(surface_normal, out_direction);
        return cos_theta > 0.05 ? (lum * cos_theta) : 0.0;
    }
    float3 hit_pos = float3(sample_res.hit_x, sample_res.hit_y, sample_res.hit_z);
    float3 delta = hit_pos - surface_position;
    float dist = length(delta);
    if (dist <= 0.15) {
        return 0.0;
    }
    out_direction = delta / dist;
    out_distance = dist;
    float cos_theta = dot(surface_normal, out_direction);
    if (cos_theta <= 0.05) {
        return 0.0;
    }
    float3 hit_normal;
    uint dummy_block;
    unpack_guide_normal_block(sample_res.hit_normal_flags & 0xFFFFFu, hit_normal, dummy_block);
    if (dot(hit_normal, -out_direction) <= 0.05) {
        return 0.0;
    }
    return lum * cos_theta;
}

float compute_gi_jacobian(GiReservoir sample_res, float3 target_pos, float3 source_pos) {
    if ((sample_res.hit_normal_flags & GI_FLAG_SKY_MISS) != 0u) {
        return 1.0;
    }
    float3 hit_pos = float3(sample_res.hit_x, sample_res.hit_y, sample_res.hit_z);
    float3 hit_normal;
    uint dummy_block;
    unpack_guide_normal_block(sample_res.hit_normal_flags & 0xFFFFFu, hit_normal, dummy_block);

    float3 v_src = hit_pos - source_pos;
    float dist2_src = max(dot(v_src, v_src), 1e-4);
    float cos_src = max(dot(hit_normal, -v_src * rsqrt(dist2_src)), 0.05);

    float3 v_dst = hit_pos - target_pos;
    float dist2_dst = max(dot(v_dst, v_dst), 1e-4);
    float cos_dst = dot(hit_normal, -v_dst * rsqrt(dist2_dst));
    if (cos_dst <= 0.05) {
        return 0.0;
    }
    return clamp((cos_dst / cos_src) * (dist2_src / dist2_dst), 0.0, GI_JACOBIAN_CLAMP);
}

groupshared uint shared_octant_counts[8];
groupshared uint shared_octant_offsets[8];
groupshared uint shared_octant_cursors[8];
groupshared uint shared_wg_base;
groupshared WfRayItem shared_binned_rays[64];

uint wf_direction_octant(float3 direction) {
    return (direction.x >= 0.0 ? 1u : 0u)
         | (direction.y >= 0.0 ? 2u : 0u)
         | (direction.z >= 0.0 ? 4u : 0u);
}

uint pack_own_voxel_delta(int3 own_voxel, float3 origin) {
    int3 delta = clamp(own_voxel - int3(floor(origin)), int3(-1), int3(1)) + int3(1);
    return (uint(delta.x) & 3u) | ((uint(delta.y) & 3u) << 2u) | ((uint(delta.z) & 3u) << 4u);
}

int3 unpack_own_voxel_delta(uint packed, float3 origin) {
    int dx = int(packed & 3u) - 1;
    int dy = int((packed >> 2u) & 3u) - 1;
    int dz = int((packed >> 4u) & 3u) - 1;
    return int3(floor(origin)) + int3(dx, dy, dz);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void wf_raygen(
    uint3 dispatch_thread_id : SV_DispatchThreadID,
    uint  group_index : SV_GroupIndex
) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint half_width = (viewport_width + 1u) >> 1u;
    uint capacity = half_width * viewport_height;

    if (group_index < 8u) {
        shared_octant_counts[group_index] = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    bool active = false;
    uint octant = 0u;
    WfRayItem ray_item;
    ray_item.origin_x = 0.0;
    ray_item.origin_y = 0.0;
    ray_item.origin_z = 0.0;
    ray_item.oct_dir = 0u;
    ray_item.pixel_and_flags = 0u;
    ray_item.throughput_rgb9e5 = 0u;

    if (dispatch_thread_id.x < half_width && dispatch_thread_id.y < viewport_height) {
        uint frame_index = uint(rt_globals.viewport_and_flags.z);
        uint x_parity = (dispatch_thread_id.y ^ frame_index) & 1u;
        int2 half_pixel = int2(int(dispatch_thread_id.x), int(dispatch_thread_id.y));
        int2 pixel = int2(int(dispatch_thread_id.x * 2u + x_parity), int(dispatch_thread_id.y));
        uint half_index = dispatch_thread_id.x + dispatch_thread_id.y * half_width;

        GiReservoir empty_res;
        empty_res.hit_x = 0.0;
        empty_res.hit_y = 0.0;
        empty_res.hit_z = 0.0;
        empty_res.hit_normal_flags = 0u;
        empty_res.radiance_rgb9e5 = 0u;
        empty_res.weight_and_meta = 0u;
        curr_gi_reservoirs_ptr()[half_index] = empty_res;
        radiance_image[half_pixel] = float4(0.0, 0.0, 0.0, 0.0);

        bool gi_enabled = (uint(rt_globals.viewport_and_flags.w) & RT_FLAG_GI_ENABLED) != 0u;
        if (gi_enabled && uint(pixel.x) < viewport_width) {
            uint packed_guide = guide_normal_block_image.Load(int3(pixel, 0));
            uint block_id;
            float3 normal;
            unpack_guide_normal_block(packed_guide, normal, block_id);
            if (block_id != 0u) {
                float2 viewport_size = rt_globals.viewport_and_flags.xy;
                float depth = depth_image.Load(int3(pixel, 0));
                float3 world_position = reconstruct_world_position(
                    pixel, depth, viewport_size, rt_globals.inv_view_projection_matrix);
                bool reduced = (uint(rt_globals.viewport_and_flags.w) & RT_FLAG_GI_REDUCED) != 0u;
                bool traces_this_frame = !reduced || ((dispatch_thread_id.x ^ (frame_index >> 1u)) & 1u) == 0u;
                if (rt_within_radius(world_position) && traces_this_frame) {
                    uint pixel_index = uint(pixel.x) + uint(pixel.y) * viewport_width;
                    uint2 direction_offset = uint2(
                        uint(pixel.x) * RT_LOW_DISCREPANCY_STEP.x + uint(pixel.y) * RT_LOW_DISCREPANCY_STEP.y,
                        pcg_hash(pixel_index));
                    uint direction_index = reduced ? (frame_index >> 2u) : (frame_index >> 1u);
                    float2 direction_sample = rt_low_discrepancy_sample(direction_index, direction_offset);
                    float3 bounce_direction = rt_cosine_hemisphere_sample(direction_sample, normal);
                    int3 own_voxel;
                    float3 bounce_origin = compute_voxel_ray_origin(world_position, normal, block_id, own_voxel);

                    ray_item.origin_x = bounce_origin.x;
                    ray_item.origin_y = bounce_origin.y;
                    ray_item.origin_z = bounce_origin.z;
                    ray_item.oct_dir = pack_oct_dir16(bounce_direction);
                    ray_item.pixel_and_flags = pack_wf_pixel(
                        dispatch_thread_id.x,
                        dispatch_thread_id.y,
                        x_parity != 0u ? WF_FLAG_X_PARITY : 0u);
                    ray_item.throughput_rgb9e5 = pack_own_voxel_delta(own_voxel, bounce_origin);
                    octant = wf_direction_octant(bounce_direction);
                    active = true;
                    InterlockedAdd(shared_octant_counts[octant], 1u);
                }
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();

    if (group_index == 0u) {
        uint running = 0u;
        [unroll]
        for (uint b = 0u; b < 8u; b++) {
            shared_octant_offsets[b] = running;
            shared_octant_cursors[b] = running;
            running += shared_octant_counts[b];
        }
        uint wg_base = 0u;
        if (running > 0u) {
            InterlockedAdd(wf_counters_ptr()[0], running, wg_base);
        }
        shared_wg_base = wg_base;
    }
    GroupMemoryBarrierWithGroupSync();

    if (active) {
        uint local_slot = 0u;
        InterlockedAdd(shared_octant_cursors[octant], 1u, local_slot);
        shared_binned_rays[local_slot] = ray_item;
    }
    GroupMemoryBarrierWithGroupSync();

    uint total = shared_octant_offsets[7] + shared_octant_counts[7];
    if (group_index < total) {
        uint slot = shared_wg_base + group_index;
        if (slot < capacity) {
            wf_ray_queue_ptr()[slot] = shared_binned_rays[group_index];
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void wf_finalize_ray_queue() {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint capacity = ((viewport_width + 1u) >> 1u) * viewport_height;
    uint* counters = wf_counters_ptr();
    uint count = min(counters[0], capacity);
    counters[4] = (count + 63u) / 64u;
    counters[5] = 1u;
    counters[6] = 1u;
    counters[7] = 0u;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void wf_intersect(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint half_width = (viewport_width + 1u) >> 1u;
    uint capacity = half_width * viewport_height;
    uint ray_count = min(wf_counters_ptr()[0], capacity);

    bool emitted_hit = false;
    WfHitItem hit_item;
    hit_item.hit_x = 0.0;
    hit_item.hit_y = 0.0;
    hit_item.hit_z = 0.0;
    hit_item.t = 0.0;
    hit_item.normal_block = 0u;
    hit_item.pixel_and_flags = 0u;

    uint index = dispatch_thread_id.x;
    if (index < ray_count) {
        WfRayItem ray_item = wf_ray_queue_ptr()[index];
        int2 half_pixel = unpack_wf_half_pixel(ray_item.pixel_and_flags);
        uint x_parity = (ray_item.pixel_and_flags & WF_FLAG_X_PARITY) != 0u ? 1u : 0u;
        int2 pixel = int2(half_pixel.x * 2 + int(x_parity), half_pixel.y);
        uint half_index = uint(half_pixel.x) + uint(half_pixel.y) * half_width;

        float3 origin = float3(ray_item.origin_x, ray_item.origin_y, ray_item.origin_z);
        float3 direction = unpack_oct_dir16(ray_item.oct_dir);
        int3 own_voxel = unpack_own_voxel_delta(ray_item.throughput_rgb9e5, origin);
        float secondary_t_max = rt_globals.gi_parameters.y;

        RayHit bounce_hit = trace_ray_diffuse(origin, direction, secondary_t_max, own_voxel);
        if (!bounce_hit.hit) {
            float3 sky = lerp(
                light_globals.sky_horizon.rgb,
                light_globals.sky_zenith.rgb,
                direction.y * 0.5 + 0.5)
                * sky_exposure_at_ray_end(origin + direction * secondary_t_max);
            radiance_image[half_pixel] = float4(sky, 1.0);

            GiReservoir sky_res;
            sky_res.hit_x = direction.x;
            sky_res.hit_y = direction.y;
            sky_res.hit_z = direction.z;
            sky_res.hit_normal_flags =
                (pack_guide_normal_block(-direction, 0u) & 0xFFFFFu) | GI_FLAG_VALID | GI_FLAG_SKY_MISS;
            sky_res.radiance_rgb9e5 = pack_rgb9e5(sky);
            sky_res.weight_and_meta = 0u;
            curr_gi_reservoirs_ptr()[half_index] = sky_res;
        } else {
            float3 hit_point = origin + direction * bounce_hit.t;
            uint normal_block = pack_guide_normal_block(bounce_hit.face_normal, bounce_hit.block_id);
            uint flags = x_parity != 0u ? WF_FLAG_X_PARITY : 0u;
            if (bounce_hit.has_template_color) {
                radiance_image[half_pixel] = float4(bounce_hit.template_color, 1.0);
                flags |= WF_FLAG_TEMPLATE_COLOR;
            }

            GiReservoir hit_res;
            hit_res.hit_x = hit_point.x;
            hit_res.hit_y = hit_point.y;
            hit_res.hit_z = hit_point.z;
            hit_res.hit_normal_flags = (normal_block & 0xFFFFFu) | GI_FLAG_VALID;
            hit_res.radiance_rgb9e5 = 0u;
            hit_res.weight_and_meta = 0u;
            curr_gi_reservoirs_ptr()[half_index] = hit_res;

            hit_item.hit_x = hit_point.x;
            hit_item.hit_y = hit_point.y;
            hit_item.hit_z = hit_point.z;
            hit_item.t = bounce_hit.t;
            hit_item.normal_block = normal_block;
            hit_item.pixel_and_flags = pack_wf_pixel(uint(half_pixel.x), uint(half_pixel.y), flags);
            emitted_hit = true;
        }
    }

    uint lane_offset = WavePrefixCountBits(emitted_hit);
    uint wave_total = WaveActiveCountBits(emitted_hit);
    uint wave_base = 0u;
    if (WaveIsFirstLane() && wave_total > 0u) {
        InterlockedAdd(wf_counters_ptr()[1], wave_total, wave_base);
    }
    wave_base = WaveReadLaneFirst(wave_base);
    if (emitted_hit) {
        uint slot = wave_base + lane_offset;
        if (slot < capacity) {
            wf_hit_queue_ptr()[slot] = hit_item;
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void wf_finalize_hit_queue() {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint capacity = ((viewport_width + 1u) >> 1u) * viewport_height;
    uint* counters = wf_counters_ptr();
    uint count = min(counters[1], capacity);
    counters[8] = (count + 63u) / 64u;
    counters[9] = 1u;
    counters[10] = 1u;
    counters[11] = 0u;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void wf_hit_shade(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint half_width = (viewport_width + 1u) >> 1u;
    uint capacity = half_width * viewport_height;
    uint hit_count = min(wf_counters_ptr()[1], capacity);

    bool emitted_shadow = false;
    WfShadowRayItem shadow_item;
    shadow_item.origin_x = 0.0;
    shadow_item.origin_y = 0.0;
    shadow_item.origin_z = 0.0;
    shadow_item.oct_dir = 0u;
    shadow_item.t_max = 0.0;
    shadow_item.radiance_rgb9e5 = 0u;
    shadow_item.pixel_and_flags = 0u;

    uint index = dispatch_thread_id.x;
    if (index < hit_count) {
        WfHitItem hit_item = wf_hit_queue_ptr()[index];
        int2 half_pixel = unpack_wf_half_pixel(hit_item.pixel_and_flags);
        uint x_parity = (hit_item.pixel_and_flags & WF_FLAG_X_PARITY) != 0u ? 1u : 0u;
        int2 pixel = int2(half_pixel.x * 2 + int(x_parity), half_pixel.y);
        uint frame_index = uint(rt_globals.viewport_and_flags.z);
        uint pixel_index = uint(pixel.x) + uint(pixel.y) * viewport_width;
        uint seed = pixel_index ^ (frame_index * 0x9E3779B9u);

        float3 hit_point = float3(hit_item.hit_x, hit_item.hit_y, hit_item.hit_z);
        float3 hit_normal;
        uint block_id;
        unpack_guide_normal_block(hit_item.normal_block, hit_normal, block_id);
        BlockDefinition hit_definition = global_block_registry[block_id];

        float3 hit_albedo;
        if ((hit_item.pixel_and_flags & WF_FLAG_TEMPLATE_COLOR) != 0u) {
            hit_albedo = radiance_image[half_pixel].rgb;
        } else {
            uint face_index = rt_face_index_from_normal(hit_normal);
            hit_albedo = rt_sample_block_albedo(hit_point, hit_normal, hit_definition, face_index);
        }

        float hit_metallic = saturate(hit_definition.base_metallic);
        float3 diffuse_albedo = hit_albedo * (1.0 - hit_metallic);

        float3 immediate_radiance = rt_hit_emission(hit_definition);
        float3 shadow_origin = hit_point + hit_normal * 0.01;

        float3 sun_direction = light_globals.sun_direction.xyz;
        float ndl = max(dot(hit_normal, sun_direction), 0.0);
        float3 sun_contrib = ndl > 0.0 ? (light_globals.sun_color.rgb * ndl * diffuse_albedo) : float3(0.0);
        float sun_lum = gi_luminance(sun_contrib);

        float3 nee_contrib = float3(0.0);
        float3 nee_direction = float3(0.0, 1.0, 0.0);
        float nee_distance = 0.0;
        bool nee_needs_shadow = false;

        bool bounce_shadows_enabled = (light_globals.counts.z & RENDER_FLAG_GI_BOUNCE_SHADOWS) != 0u;
        if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_ENABLED) != 0u) {
            int cell_index = entity_light_grid_cell_from_world(hit_point);
            if (cell_index >= 0) {
                uint2 header = entity_light_grid_headers_ptr()[uint(cell_index)];
                uint cell_capacity = header.x >> 20u;
                uint cell_count = min(header.y, cell_capacity);
                if (cell_count > 0u) {
                    uint base_offset = header.x & 0xFFFFFu;
                    bool exhaustive = cell_count <= GI_NEE_CANDIDATES;
                    uint candidate_count = exhaustive ? cell_count : GI_NEE_CANDIDATES;
                    float importance_multiplier = exhaustive ? 1.0 : (float(cell_count) / float(candidate_count));
                    uint pick_seed = seed ^ 0x9E3779B9u ^ uint(cell_index);
                    uint start_offset = exhaustive ? 0u : (entity_light_pcg_hash(pick_seed) % cell_count);
                    float hit_shadow_fade = shadow_distance_fade(hit_point);

                    float3 unshadowed_nee = float3(0.0);
                    float shadow_weight_sum = 0.0;
                    float3 chosen_shadow_radiance = float3(0.0);
                    float chosen_shadow_luma = 0.0;

                    for (uint candidate_index = 0u; candidate_index < candidate_count; candidate_index++) {
                        uint list_offset = candidate_index;
                        if (!exhaustive) {
                            uint bucket_start = (candidate_index * cell_count) / candidate_count;
                            uint bucket_end = ((candidate_index + 1u) * cell_count) / candidate_count;
                            uint bucket_size = max(bucket_end - bucket_start, 1u);
                            uint jitter = entity_light_pcg_hash(pick_seed ^ (candidate_index * 0x85EBCA6Bu)) % bucket_size;
                            list_offset = (start_offset + bucket_start + jitter) % cell_count;
                        }
                        uint instance_index = entity_light_grid_indices_ptr()[base_offset + list_offset];
                        LightInstance instance = entity_light_instances_ptr()[instance_index];
                        uint packed_sample = 0u;
                        float3 sample_point = resolve_light_sample_point(
                            instance, hit_point, 0u, true, pick_seed ^ (candidate_index * 0xC2B2AE35u) ^ 0x517CC1B7u, packed_sample);
                        float3 local_radiance;
                        float3 local_direction;
                        float local_distance;
                        evaluate_light_sample(
                            instance, hit_point, hit_normal, sample_point,
                            local_radiance, local_direction, local_distance);
                        float local_luma = entity_light_luminance(local_radiance);
                        if (local_luma <= 1e-5) {
                            continue;
                        }
                        bool cast_shadow = bounce_shadows_enabled
                            && (instance.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u
                            && hit_shadow_fade > 0.0
                            && min(max(local_distance - 0.02, 0.0), light_globals.params.x) > 0.02;
                        if (!cast_shadow) {
                            unshadowed_nee += local_radiance * importance_multiplier;
                        } else {
                            float candidate_weight = local_luma * importance_multiplier;
                            shadow_weight_sum += candidate_weight;
                            float pick_shadow = float(pcg_hash(pick_seed ^ (candidate_index * 0x27D4EB2Du))) * (1.0 / 4294967296.0);
                            if (pick_shadow * shadow_weight_sum <= candidate_weight) {
                                chosen_shadow_radiance = local_radiance;
                                chosen_shadow_luma = local_luma;
                                nee_direction = local_direction;
                                nee_distance = local_distance;
                                nee_needs_shadow = true;
                            }
                        }
                    }

                    immediate_radiance = min(immediate_radiance + unshadowed_nee * diffuse_albedo, float3(GI_RADIANCE_CLAMP));
                    if (nee_needs_shadow && chosen_shadow_luma > 1e-5) {
                        nee_contrib = min(chosen_shadow_radiance * (shadow_weight_sum / chosen_shadow_luma) * diffuse_albedo, float3(GI_RADIANCE_CLAMP));
                    } else {
                        nee_needs_shadow = false;
                    }
                }
            }
        }

        if (!bounce_shadows_enabled) {
            immediate_radiance = min(immediate_radiance + sun_contrib, float3(GI_RADIANCE_CLAMP));
            radiance_image[half_pixel] = float4(immediate_radiance, 1.0);
        } else {
            radiance_image[half_pixel] = float4(immediate_radiance, 1.0);

            float nee_lum = nee_needs_shadow ? gi_luminance(nee_contrib) : 0.0;
            float total_lum = sun_lum + nee_lum;
            if (total_lum > 1e-6) {
                bool pick_sun = true;
                float3 chosen_contrib = sun_contrib;
                if (sun_lum > 0.0 && nee_lum > 0.0) {
                    float p_sun = sun_lum / total_lum;
                    float rand_val = float(pcg_hash(seed ^ 0xC2B2AE35u)) * (1.0 / 4294967296.0);
                    if (rand_val < p_sun) {
                        pick_sun = true;
                        chosen_contrib = min(sun_contrib / max(p_sun, 1e-4), float3(GI_RADIANCE_CLAMP));
                    } else {
                        pick_sun = false;
                        chosen_contrib = min(nee_contrib / max(1.0 - p_sun, 1e-4), float3(GI_RADIANCE_CLAMP));
                    }
                } else if (nee_lum > 0.0) {
                    pick_sun = false;
                    chosen_contrib = nee_contrib;
                }

                shadow_item.origin_x = shadow_origin.x;
                shadow_item.origin_y = shadow_origin.y;
                shadow_item.origin_z = shadow_origin.z;
                shadow_item.oct_dir = pack_oct_dir16(pick_sun ? sun_direction : nee_direction);
                shadow_item.t_max = pick_sun ? light_globals.params.x : nee_distance;
                shadow_item.radiance_rgb9e5 = pack_rgb9e5(chosen_contrib);
                uint shadow_flags = (x_parity != 0u ? WF_FLAG_X_PARITY : 0u)
                    | (pick_sun ? 0u : WF_FLAG_EMITTER_RAY);
                shadow_item.pixel_and_flags = pack_wf_pixel(uint(half_pixel.x), uint(half_pixel.y), shadow_flags);
                emitted_shadow = true;
            }
        }
    }

    uint lane_offset = WavePrefixCountBits(emitted_shadow);
    uint wave_total = WaveActiveCountBits(emitted_shadow);
    uint wave_base = 0u;
    if (WaveIsFirstLane() && wave_total > 0u) {
        InterlockedAdd(wf_counters_ptr()[2], wave_total, wave_base);
    }
    wave_base = WaveReadLaneFirst(wave_base);
    if (emitted_shadow) {
        uint slot = wave_base + lane_offset;
        if (slot < capacity) {
            wf_shadow_queue_ptr()[slot] = shadow_item;
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void wf_finalize_shadow_queue() {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint capacity = ((viewport_width + 1u) >> 1u) * viewport_height;
    uint* counters = wf_counters_ptr();
    uint count = min(counters[2], capacity);
    counters[12] = (count + 63u) / 64u;
    counters[13] = 1u;
    counters[14] = 1u;
    counters[15] = 0u;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void wf_shadow_traverse(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint half_width = (viewport_width + 1u) >> 1u;
    uint capacity = half_width * viewport_height;
    uint shadow_count = min(wf_counters_ptr()[2], capacity);
    uint index = dispatch_thread_id.x;
    if (index >= shadow_count) {
        return;
    }

    WfShadowRayItem item = wf_shadow_queue_ptr()[index];
    int2 half_pixel = unpack_wf_half_pixel(item.pixel_and_flags);
    uint half_index = uint(half_pixel.x) + uint(half_pixel.y) * half_width;
    float3 origin = float3(item.origin_x, item.origin_y, item.origin_z);
    float3 direction = unpack_oct_dir16(item.oct_dir);

    GiReservoir hit_res = curr_gi_reservoirs_ptr()[half_index];
    float3 hit_normal;
    uint dummy_block;
    unpack_guide_normal_block(hit_res.hit_normal_flags & 0xFFFFFu, hit_normal, dummy_block);
    int3 own_voxel = int3(floor(origin - hit_normal * 0.02));

    bool occluded;
    if ((item.pixel_and_flags & WF_FLAG_EMITTER_RAY) != 0u) {
        int3 emitter_voxel = int3(floor(origin + direction * item.t_max));
        float ray_limit = min(max(item.t_max - 0.02, 0.0), light_globals.params.x);
        occluded = ray_limit > 0.02
            && trace_occluded_emitter(origin, direction, ray_limit, own_voxel, emitter_voxel);
    } else {
        occluded = trace_occluded(origin, direction, item.t_max, own_voxel);
    }

    if (!occluded) {
        float3 contrib = unpack_rgb9e5(item.radiance_rgb9e5);
        float3 prev = radiance_image[half_pixel].rgb;
        radiance_image[half_pixel] = float4(prev + contrib, 1.0);
    }
}

[shader("compute")]
[numthreads(8, 8, 1)]
void gi_restir_temporal(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint half_width = (viewport_width + 1u) >> 1u;
    if (dispatch_thread_id.x >= half_width || dispatch_thread_id.y >= viewport_height) {
        return;
    }

    uint frame_index = uint(rt_globals.viewport_and_flags.z);
    uint x_parity = (dispatch_thread_id.y ^ frame_index) & 1u;
    int2 half_pixel = int2(int(dispatch_thread_id.x), int(dispatch_thread_id.y));
    int2 pixel = int2(int(dispatch_thread_id.x * 2u + x_parity), int(dispatch_thread_id.y));
    uint half_index = dispatch_thread_id.x + dispatch_thread_id.y * half_width;

    GiReservoir out_res;
    out_res.hit_x = 0.0;
    out_res.hit_y = 0.0;
    out_res.hit_z = 0.0;
    out_res.hit_normal_flags = 0u;
    out_res.radiance_rgb9e5 = 0u;
    out_res.weight_and_meta = 0u;

    if (uint(pixel.x) >= viewport_width) {
        gi_reservoirs_temp_ptr()[half_index] = out_res;
        return;
    }

    uint packed_guide = guide_normal_block_image.Load(int3(pixel, 0));
    uint block_id;
    float3 normal;
    unpack_guide_normal_block(packed_guide, normal, block_id);
    if (block_id == 0u) {
        gi_reservoirs_temp_ptr()[half_index] = out_res;
        return;
    }

    float2 viewport_size = rt_globals.viewport_and_flags.xy;
    float depth = depth_image.Load(int3(pixel, 0));
    float3 world_position = reconstruct_world_position(
        pixel, depth, viewport_size, rt_globals.inv_view_projection_matrix);
    if (!rt_within_radius(world_position)) {
        gi_reservoirs_temp_ptr()[half_index] = out_res;
        return;
    }

    GiReservoir curr_sample = curr_gi_reservoirs_ptr()[half_index];
    float3 curr_radiance = min(radiance_image[half_pixel].rgb, float3(GI_RADIANCE_CLAMP));
    curr_sample.radiance_rgb9e5 = pack_rgb9e5(curr_radiance);

    float3 dummy_dir;
    float dummy_dist;
    float p_hat_curr = evaluate_gi_target_pdf(curr_sample, world_position, normal, dummy_dir, dummy_dist);
    float w_sum = (p_hat_curr > 1e-6) ? gi_luminance(curr_radiance) : 0.0;
    uint total_m = (curr_sample.hit_normal_flags & GI_FLAG_VALID) != 0u ? 1u : 0u;
    uint age = 0u;
    GiReservoir selected = curr_sample;
    float selected_p_hat = p_hat_curr;
    bool reduced = (uint(rt_globals.viewport_and_flags.w) & RT_FLAG_GI_REDUCED) != 0u;
    float sky_change_rate = saturate(light_globals.ambient_ground.w);
    uint base_confidence = reduced ? GI_REDUCED_MAX_M : GI_RESTIR_MAX_M;
    uint base_age = reduced ? min(GI_REDUCED_MAX_AGE, sky_change_rate > 0.0001 ? 60u : GI_REDUCED_MAX_AGE) : GI_RESTIR_MAX_AGE;
    uint maximum_confidence = max(2u, uint(round(float(base_confidence) / (1.0 + sky_change_rate * 8.0))));
    uint maximum_age = max(2u, uint(round(float(base_age) / (1.0 + sky_change_rate * 20.0))));
    bool has_new_sample = (curr_sample.hit_normal_flags & GI_FLAG_VALID) != 0u;

    bool history_valid = (uint(rt_globals.viewport_and_flags.w) & RT_FLAG_HISTORY_VALID) != 0u
        && !is_dynamic_entity_guide(block_id);
    if (history_valid) {
        float4 clip = mul(rt_globals.previous_view_projection_matrix, float4(world_position, 1.0));
        if (clip.w > 0.0) {
            float2 uv = clip.xy / clip.w * 0.5 + 0.5;
            if (all(uv >= 0.0) && all(uv <= 1.0)) {
                int2 base_prev_pixel = min(
                    int2(uv * viewport_size),
                    int2(int(viewport_width) - 1, int(viewport_height) - 1));
                uint prev_frame_index = (frame_index ^ 1u) & 1u;
                uint prev_parity = (uint(base_prev_pixel.y) ^ prev_frame_index) & 1u;
                int2 prev_pixel = base_prev_pixel;
                bool matched_guide = false;
                if ((uint(base_prev_pixel.x) & 1u) == prev_parity) {
                    uint prev_packed = prev_guide_normal_block_image.Load(int3(prev_pixel, 0));
                    uint prev_block_id;
                    float3 prev_normal;
                    unpack_guide_normal_block(prev_packed, prev_normal, prev_block_id);
                    matched_guide = (prev_block_id != 0u
                        && !is_dynamic_entity_guide(prev_block_id)
                        && dot(prev_normal, normal) > GI_NORMAL_MIN_DOT);
                } else {
                    float subpixel_x = uv.x * viewport_size.x - float(base_prev_pixel.x) - 0.5;
                    int preferred = (abs(subpixel_x) > GI_STILL_PIXEL_TOLERANCE)
                        ? (subpixel_x > 0.0 ? 1 : -1)
                        : (((frame_index & 1u) != 0u) ? 1 : -1);
                    int2 cand_a = int2(clamp(base_prev_pixel.x + preferred, 0, int(viewport_width) - 1), base_prev_pixel.y);
                    uint packed_a = prev_guide_normal_block_image.Load(int3(cand_a, 0));
                    uint block_a;
                    float3 norm_a;
                    unpack_guide_normal_block(packed_a, norm_a, block_a);
                    if ((uint(cand_a.x) & 1u) == prev_parity && block_a != 0u && !is_dynamic_entity_guide(block_a) && dot(norm_a, normal) > GI_NORMAL_MIN_DOT) {
                        prev_pixel = cand_a;
                        matched_guide = true;
                    } else {
                        int2 cand_b = int2(clamp(base_prev_pixel.x - preferred, 0, int(viewport_width) - 1), base_prev_pixel.y);
                        uint packed_b = prev_guide_normal_block_image.Load(int3(cand_b, 0));
                        uint block_b;
                        float3 norm_b;
                        unpack_guide_normal_block(packed_b, norm_b, block_b);
                        if ((uint(cand_b.x) & 1u) == prev_parity && block_b != 0u && !is_dynamic_entity_guide(block_b) && dot(norm_b, normal) > GI_NORMAL_MIN_DOT) {
                            prev_pixel = cand_b;
                            matched_guide = true;
                        }
                    }
                }

                if (matched_guide) {
                    float prev_depth = prev_depth_image.Load(int3(prev_pixel, 0));
                    float3 prev_world_pos = reconstruct_world_position(
                        prev_pixel, prev_depth, viewport_size, rt_globals.prev_inv_view_projection_matrix);
                    float self_dist = length(world_position - rt_globals.previous_camera_position.xyz);
                    float prev_dist = length(prev_world_pos - rt_globals.previous_camera_position.xyz);
                    float plane_distance = abs(dot(normal, prev_world_pos - world_position));
                    if (abs(self_dist - prev_dist) <= GI_REL_DEPTH_TOLERANCE * max(self_dist, 1e-3)
                        && plane_distance <= GI_TEMPORAL_PLANE_LIMIT) {
                        uint prev_half_idx = uint(prev_pixel.x >> 1) + uint(prev_pixel.y) * half_width;
                        GiReservoir prev_res = prev_gi_reservoirs_ptr()[prev_half_idx];
                        if (sky_change_rate > 0.01 && (prev_res.hit_normal_flags & GI_FLAG_SKY_MISS) != 0u) {
                            float3 sky_dir = normalize(float3(prev_res.hit_x, prev_res.hit_y, prev_res.hit_z));
                            float3 live_sky = lerp(
                                light_globals.sky_horizon.rgb,
                                light_globals.sky_zenith.rgb,
                                sky_dir.y * 0.5 + 0.5);
                            prev_res.radiance_rgb9e5 = pack_rgb9e5(live_sky);
                        }
                        float prev_weight_y;
                        uint prev_m;
                        uint prev_age;
                        unpack_gi_weight_meta(prev_res.weight_and_meta, prev_weight_y, prev_m, prev_age);
                        if ((prev_res.hit_normal_flags & GI_FLAG_VALID) != 0u
                            && prev_m > 0u
                            && prev_age < maximum_age) {
                            uint clamped_prev_m = min(prev_m, maximum_confidence);
                            float p_hat_prev = evaluate_gi_target_pdf(
                                prev_res, world_position, normal, dummy_dir, dummy_dist);
                            float jacobian = compute_gi_jacobian(prev_res, world_position, prev_world_pos);
                            float w_prev = p_hat_prev * prev_weight_y * float(clamped_prev_m) * jacobian;
                            if (prev_weight_y <= 0.0 || w_prev > 0.0 || reduced) {
                                w_sum += w_prev;
                                total_m += clamped_prev_m;
                                uint seed = (uint(pixel.x) + uint(pixel.y) * viewport_width)
                                    ^ (frame_index * 0x27D4EB2Du);
                                float rand_val = float(pcg_hash(seed)) * (1.0 / 4294967296.0);
                                if (!has_new_sample || (w_prev > 0.0 && rand_val * w_sum <= w_prev)) {
                                    selected = prev_res;
                                    selected_p_hat = p_hat_prev;
                                    age = min(prev_age + 1u, maximum_age);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    float final_weight = (total_m > 0u && selected_p_hat > 1e-6)
        ? clamp(w_sum / (float(total_m) * selected_p_hat), 0.0, GI_WEIGHT_CLAMP)
        : 0.0;
    uint out_m = min(total_m, maximum_confidence);
    selected.weight_and_meta = pack_gi_weight_meta(final_weight, out_m, age);
    gi_reservoirs_temp_ptr()[half_index] = selected;
}

// bits 0..2 = x + 1 | bits 2..4 = y + 1 | bits 4..6 = z + 1 | bit 6 = nenhum voxel ignorado
uint pack_ignored_voxel(float3 ray_origin, int3 ignored_voxel) {
    int3 offset = ignored_voxel - int3(floor(ray_origin)) + 1;
    if (any(offset < 0) || any(offset > 2)) {
        return 1u << 6u;
    }
    return uint(offset.x) | (uint(offset.y) << 2u) | (uint(offset.z) << 4u);
}

int3 unpack_ignored_voxel(float3 ray_origin, uint packed) {
    if ((packed & (1u << 6u)) != 0u) {
        return int3(2147483647, 2147483647, 2147483647);
    }
    int3 offset = int3(int(packed & 3u), int((packed >> 2u) & 3u), int((packed >> 4u) & 3u));
    return int3(floor(ray_origin)) + offset - 1;
}

bool write_spatial_reservoir(uint3 dispatch_thread_id, out WfShadowRayItem visibility_item) {
    visibility_item.origin_x = 0.0;
    visibility_item.origin_y = 0.0;
    visibility_item.origin_z = 0.0;
    visibility_item.oct_dir = 0u;
    visibility_item.t_max = 0.0;
    visibility_item.radiance_rgb9e5 = 0u;
    visibility_item.pixel_and_flags = 0u;
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint half_width = (viewport_width + 1u) >> 1u;
    if (dispatch_thread_id.x >= half_width || dispatch_thread_id.y >= viewport_height) {
        return false;
    }

    uint frame_index = uint(rt_globals.viewport_and_flags.z);
    uint x_parity = (dispatch_thread_id.y ^ frame_index) & 1u;
    int2 pixel = int2(int(dispatch_thread_id.x * 2u + x_parity), int(dispatch_thread_id.y));
    uint half_index = dispatch_thread_id.x + dispatch_thread_id.y * half_width;

    GiReservoir center_res = gi_reservoirs_temp_ptr()[half_index];
    if ((uint(rt_globals.viewport_and_flags.w) & RT_FLAG_GI_REDUCED) != 0u) {
        curr_gi_reservoirs_ptr()[half_index] = center_res;
        return false;
    }
    if (uint(pixel.x) >= viewport_width) {
        curr_gi_reservoirs_ptr()[half_index] = center_res;
        return false;
    }

    uint packed_guide = guide_normal_block_image.Load(int3(pixel, 0));
    uint block_id;
    float3 normal;
    unpack_guide_normal_block(packed_guide, normal, block_id);
    if (block_id == 0u) {
        curr_gi_reservoirs_ptr()[half_index] = center_res;
        return false;
    }

    float2 viewport_size = rt_globals.viewport_and_flags.xy;
    float depth = depth_image.Load(int3(pixel, 0));
    float3 world_position = reconstruct_world_position(
        pixel, depth, viewport_size, rt_globals.inv_view_projection_matrix);
    if (!rt_within_radius(world_position)) {
        curr_gi_reservoirs_ptr()[half_index] = center_res;
        return false;
    }

    float center_weight_y;
    uint center_m;
    uint center_age;
    unpack_gi_weight_meta(center_res.weight_and_meta, center_weight_y, center_m, center_age);

    float3 sel_dir;
    float sel_dist;
    float center_p_hat = evaluate_gi_target_pdf(center_res, world_position, normal, sel_dir, sel_dist);
    float w_sum = center_p_hat * center_weight_y * float(center_m);
    uint total_m = center_m;
    uint age = center_age;
    GiReservoir selected = center_res;
    float selected_p_hat = center_p_hat;
    bool switched_from_neighbor = false;

    float self_cam_dist = length(world_position - push_constants.camera_position);
    uint base_seed = (uint(pixel.x) + uint(pixel.y) * viewport_width) ^ (frame_index * 0x85EBCA6Bu);

    [unroll]
    for (uint tap_idx = 0u; tap_idx < 3u; tap_idx++) {
        uint tap_seed = pcg_hash(base_seed ^ (tap_idx * 0x9E3779B9u));
        int ox = int(tap_seed % uint(GI_SPATIAL_RADIUS_X * 2 + 1)) - GI_SPATIAL_RADIUS_X;
        int oy = int((tap_seed >> 8u) % uint(GI_SPATIAL_RADIUS * 2 + 1)) - GI_SPATIAL_RADIUS;
        if (ox == 0 && oy == 0) continue;
        int2 tap_half = int2(int(dispatch_thread_id.x) + ox, int(dispatch_thread_id.y) + oy);
        if (tap_half.x < 0 || tap_half.x >= int(half_width) || tap_half.y < 0 || tap_half.y >= int(viewport_height)) {
            continue;
        }
        uint tap_parity = (uint(tap_half.y) ^ frame_index) & 1u;
        int2 tap_pixel = int2(tap_half.x * 2 + int(tap_parity), tap_half.y);
        if (uint(tap_pixel.x) >= viewport_width) continue;

        uint tap_packed = guide_normal_block_image.Load(int3(tap_pixel, 0));
        uint tap_block_id;
        float3 tap_normal;
        unpack_guide_normal_block(tap_packed, tap_normal, tap_block_id);
        if (tap_block_id == 0u || is_dynamic_entity_guide(tap_block_id) != is_dynamic_entity_guide(block_id) || dot(normal, tap_normal) <= GI_NORMAL_MIN_DOT) continue;

        float tap_depth = depth_image.Load(int3(tap_pixel, 0));
        float3 tap_world_pos = reconstruct_world_position(
            tap_pixel, tap_depth, viewport_size, rt_globals.inv_view_projection_matrix);
        float tap_cam_dist = length(tap_world_pos - push_constants.camera_position);
        if (abs(self_cam_dist - tap_cam_dist) > GI_REL_DEPTH_TOLERANCE * max(self_cam_dist, 1e-3)) continue;
        if (abs(dot(normal, tap_world_pos - world_position)) > GI_PLANE_DISTANCE_LIMIT) continue;

        uint tap_half_idx = uint(tap_half.x) + uint(tap_half.y) * half_width;
        GiReservoir tap_res = gi_reservoirs_temp_ptr()[tap_half_idx];
        float tap_weight_y;
        uint tap_m;
        uint tap_age;
        unpack_gi_weight_meta(tap_res.weight_and_meta, tap_weight_y, tap_m, tap_age);
        if ((tap_res.hit_normal_flags & GI_FLAG_VALID) == 0u || tap_m == 0u) continue;

        uint clamped_tap_m = min(tap_m, 4u);
        if (tap_weight_y <= 0.0) {
            total_m += clamped_tap_m;
            continue;
        }
        float3 tap_dir;
        float tap_dist;
        float p_hat_tap = evaluate_gi_target_pdf(tap_res, world_position, normal, tap_dir, tap_dist);
        float jacobian = compute_gi_jacobian(tap_res, world_position, tap_world_pos);
        float w_tap = p_hat_tap * tap_weight_y * float(clamped_tap_m) * jacobian;
        if (w_tap <= 0.0) continue;

        w_sum += w_tap;
        total_m += clamped_tap_m;
        float rand_val = float(pcg_hash(tap_seed ^ 0x517CC1B7u)) * (1.0 / 4294967296.0);
        if (rand_val * w_sum <= w_tap) {
            selected = tap_res;
            selected_p_hat = p_hat_tap;
            sel_dir = tap_dir;
            sel_dist = tap_dist;
            age = tap_age;
            switched_from_neighbor = true;
        }
    }

    bool needs_visibility = false;
    if (switched_from_neighbor) {
        int3 own_voxel;
        float3 ray_origin = compute_voxel_ray_origin(world_position, normal, block_id, own_voxel);
        bool is_sky = (selected.hit_normal_flags & GI_FLAG_SKY_MISS) != 0u;
        float check_t_max = is_sky ? rt_globals.gi_parameters.y : max(sel_dist - 0.08, 0.02);
        needs_visibility = is_sky || sel_dist > 0.15;
        visibility_item.origin_x = ray_origin.x;
        visibility_item.origin_y = ray_origin.y;
        visibility_item.origin_z = ray_origin.z;
        visibility_item.oct_dir = pack_oct_dir16(sel_dir);
        visibility_item.t_max = check_t_max;
        visibility_item.radiance_rgb9e5 = pack_ignored_voxel(ray_origin, own_voxel);
        visibility_item.pixel_and_flags = pack_wf_pixel(dispatch_thread_id.x, dispatch_thread_id.y, 0u);
    }

    float final_weight = (total_m > 0u && selected_p_hat > 1e-6)
        ? clamp(w_sum / (float(total_m) * selected_p_hat), 0.0, GI_WEIGHT_CLAMP)
        : 0.0;
    uint out_m = min(total_m, GI_RESTIR_MAX_M);
    selected.weight_and_meta = pack_gi_weight_meta(final_weight, out_m, age);
    curr_gi_reservoirs_ptr()[half_index] = selected;
    return needs_visibility;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void gi_restir_spatial(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    WfShadowRayItem visibility_item;
    bool needs_visibility = write_spatial_reservoir(dispatch_thread_id, visibility_item);

    uint lane_offset = WavePrefixCountBits(needs_visibility);
    uint wave_total = WaveActiveCountBits(needs_visibility);
    uint wave_base = 0u;
    if (WaveIsFirstLane() && wave_total > 0u) {
        InterlockedAdd(wf_counters_ptr()[3], wave_total, wave_base);
    }
    wave_base = WaveReadLaneFirst(wave_base);
    if (needs_visibility) {
        wf_shadow_queue_ptr()[wave_base + lane_offset] = visibility_item;
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void wf_finalize_spatial_queue() {
    uint* counters = wf_counters_ptr();
    counters[12] = (counters[3] + 63u) / 64u;
    counters[13] = 1u;
    counters[14] = 1u;
    counters[15] = 0u;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void gi_spatial_visibility(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint index = dispatch_thread_id.x;
    if (index >= wf_counters_ptr()[3]) {
        return;
    }
    WfShadowRayItem item = wf_shadow_queue_ptr()[index];
    float3 origin = float3(item.origin_x, item.origin_y, item.origin_z);
    int3 ignored_voxel = unpack_ignored_voxel(origin, item.radiance_rgb9e5);
    if (trace_occluded(origin, unpack_oct_dir16(item.oct_dir), item.t_max, ignored_voxel)) {
        int2 half_pixel = unpack_wf_half_pixel(item.pixel_and_flags);
        uint half_width = (uint(rt_globals.viewport_and_flags.x) + 1u) >> 1u;
        uint half_index = uint(half_pixel.x) + uint(half_pixel.y) * half_width;
        curr_gi_reservoirs_ptr()[half_index] = gi_reservoirs_temp_ptr()[half_index];
    }
}
