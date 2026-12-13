import common;
import lighting;

struct RayHit {
    int3   voxel;
    float3 face_normal;
    float  t;
    uint   block_id;
    bool   hit;
    float3 template_color;
    bool   has_template_color;
};

static const uint RT_TRACE_ITERATION_LIMIT = 192;
static const float RT_RAY_EPSILON          = 1e-3;
static const float RT_STEP_EPSILON         = 1e-4;

RayHit trace_ray(float3 ray_origin, float3 ray_direction_in, float t_max, int3 ignore_voxel) {
    RayHit miss;
    miss.voxel = int3(0);
    miss.face_normal = float3(0.0, 1.0, 0.0);
    miss.t = t_max;
    miss.block_id = 0u;
    miss.hit = false;
    miss.template_color = float3(0.0);
    miss.has_template_color = false;

    float3 ray_direction = float3(
        abs(ray_direction_in.x) < 1e-6 ? 1e-6 : ray_direction_in.x,
        abs(ray_direction_in.y) < 1e-6 ? 1e-6 : ray_direction_in.y,
        abs(ray_direction_in.z) < 1e-6 ? 1e-6 : ray_direction_in.z);
    float3 inverse_direction = 1.0 / ray_direction;
    float t = 0.0;
    int3 cached_chunk_coordinate = int3(2147483647, 2147483647, 2147483647);
    uint cached_slot = NEIGHBOR_SLOT_INVALID;
    bool cached_empty = true;

    [loop] for (uint iteration = 0; iteration < RT_TRACE_ITERATION_LIMIT && t < t_max; iteration++) {
        float3 position = ray_origin + ray_direction * (t + RT_RAY_EPSILON);
        int3   world_voxel = int3(floor(position));
        int3   chunk_coordinate = world_voxel >> 5;
        if (any(chunk_coordinate != cached_chunk_coordinate)) {
            cached_chunk_coordinate = chunk_coordinate;
            cached_slot = chunk_slot_at(chunk_coordinate);
            cached_empty = cached_slot == NEIGHBOR_SLOT_INVALID ||
                (chunk_headers[cached_slot].flags & CHUNK_FLAG_EMPTY) != 0u;
        }
        uint   slot = cached_slot;

        int3 cell_min;
        int3 cell_size;
        if (cached_empty) {
            cell_min = chunk_coordinate << 5;
            cell_size = int3(32);
        } else {
            int3   local = world_voxel - (chunk_coordinate << 5);
            uint   occupancy_base = slot * OCCUPANCY_WORDS_PER_CHUNK;
            uint   coarse_cell = uint(local.x >> 3) + 4u * (uint(local.z >> 3) + 4u * uint(local.y >> 3));
            if (((occupancy_pool[occupancy_base + BRICKS_PER_CHUNK + (coarse_cell >> 5)] >> (coarse_cell & 31u)) & 1u) == 0u) {
                cell_min = (world_voxel >> 3) << 3;
                cell_size = int3(8);
            } else {
                uint brick_index = brick_index_from_coordinate(local / BRICK_SIZE);
                uint opaque_word = occupancy_pool[occupancy_base + OPAQUE_WORD_BASE + brick_index];
                bool descend_to_voxels = opaque_word != 0u;
                if (!descend_to_voxels) {
                    uint ray_candidate_bits = occupancy_pool[occupancy_base + HEAVY_BRICK_WORD_BASE + (brick_index >> 5u)];
                    descend_to_voxels = ((ray_candidate_bits >> (brick_index & 31u)) & 1u) != 0u;
                }
                if (!descend_to_voxels) {
                    cell_min = int3((world_voxel.x >> 2) << 2, (world_voxel.y >> 1) << 1, (world_voxel.z >> 2) << 2);
                    cell_size = BRICK_SIZE;
                } else {
                    uint occupancy_word = occupancy_pool[occupancy_base + brick_index];
                    uint bit = bit_index_from_local_coordinate(local % BRICK_SIZE);
                    if (all(world_voxel == ignore_voxel)) {
                        cell_min = world_voxel;
                        cell_size = int3(1);
                    } else if (((opaque_word >> bit) & 1u) != 0u) {
                        uint block_id = read_block_identifier_fast(slot, local);
                        BlockDefinition def = global_block_registry[block_id];
                        MeshTemplate tmpl = mesh_templates[def.mesh_template_index];
                        if ((tmpl.flags & TEMPLATE_FLAG_HEAVY) == 0u &&
                            ((tmpl.flags & TEMPLATE_FLAG_FULL_CUBE) != 0u || tmpl.triangle_count == 0u)) {
                            float3 entry_boundary = float3(
                                ray_direction.x > 0.0 ? float(world_voxel.x) : float(world_voxel.x + 1),
                                ray_direction.y > 0.0 ? float(world_voxel.y) : float(world_voxel.y + 1),
                                ray_direction.z > 0.0 ? float(world_voxel.z) : float(world_voxel.z + 1));
                            float3 entry_t_per_axis = (entry_boundary - ray_origin) * inverse_direction;
                            float  entry_t = max(entry_t_per_axis.x, max(entry_t_per_axis.y, entry_t_per_axis.z));
                            uint   face_axis = entry_t_per_axis.x > entry_t_per_axis.y
                                ? (entry_t_per_axis.x > entry_t_per_axis.z ? 0u : 2u)
                                : (entry_t_per_axis.y > entry_t_per_axis.z ? 1u : 2u);
                            float3 face_normal = float3(0.0);
                            face_normal[face_axis] = ray_direction[face_axis] > 0.0 ? -1.0 : 1.0;

                            RayHit result;
                            result.voxel = world_voxel;
                            result.face_normal = face_normal;
                            result.t = min(entry_t, t_max);
                            result.block_id = block_id;
                            result.hit = true;
                            result.template_color = float3(0.0);
                            result.has_template_color = false;
                            return result;
                        }

                        if ((tmpl.flags & TEMPLATE_FLAG_SPARSE_PRESENT) != 0u) {
                            float sparse_t = t_max;
                            float3 sparse_normal;
                            float3 sparse_color;
                            if (sparse_intersect_voxel(world_voxel, def, ray_origin, ray_direction,
                                                       t + RT_RAY_EPSILON, sparse_t,
                                                       sparse_normal, sparse_color, false)) {
                                RayHit result;
                                result.voxel = world_voxel;
                                result.face_normal = sparse_normal;
                                result.t = sparse_t;
                                result.block_id = block_id;
                                result.hit = true;
                                result.template_color = sparse_color;
                                result.has_template_color = true;
                                return result;
                            }
                        } else {
                            float mesh_t = t_max;
                            float3 mesh_normal;
                            if (intersect_voxel_mesh(world_voxel, def, tmpl, ray_origin, ray_direction,
                                                     t + RT_RAY_EPSILON, mesh_t, mesh_normal, false)) {
                                RayHit result;
                                result.voxel = world_voxel;
                                result.face_normal = mesh_normal;
                                result.t = mesh_t;
                                result.block_id = block_id;
                                result.hit = true;
                                result.template_color = float3(0.0);
                                result.has_template_color = false;
                                return result;
                            }
                        }
                        cell_min = world_voxel;
                        cell_size = int3(1);
                    } else {
                        if (((occupancy_word >> bit) & 1u) != 0u) {
                            uint block_id = read_block_identifier_fast(slot, local);
                            if (block_id != 0u) {
                                BlockDefinition def = global_block_registry[block_id];
                                if (block_occludes_light(def)) {
                                    MeshTemplate tmpl = mesh_templates[def.mesh_template_index];
                                    bool rt_candidate = (tmpl.flags & TEMPLATE_FLAG_HEAVY) != 0u ||
                                        ((tmpl.flags & TEMPLATE_FLAG_VMESH) != 0u &&
                                         (tmpl.flags & TEMPLATE_FLAG_FULL_CUBE) == 0u &&
                                         tmpl.triangle_count > 0u);
                                    if (rt_candidate) {
                                        if ((tmpl.flags & TEMPLATE_FLAG_SPARSE_PRESENT) != 0u) {
                                            float sparse_t = t_max;
                                            float3 sparse_normal;
                                            float3 sparse_color;
                                            if (sparse_intersect_voxel(world_voxel, def, ray_origin, ray_direction,
                                                                       t + RT_RAY_EPSILON, sparse_t,
                                                                       sparse_normal, sparse_color, false)) {
                                                RayHit result;
                                                result.voxel = world_voxel;
                                                result.face_normal = sparse_normal;
                                                result.t = sparse_t;
                                                result.block_id = block_id;
                                                result.hit = true;
                                                result.template_color = sparse_color;
                                                result.has_template_color = true;
                                                return result;
                                            }
                                        } else {
                                            float mesh_t = t_max;
                                            float3 mesh_normal;
                                            if (intersect_voxel_mesh(world_voxel, def, tmpl, ray_origin, ray_direction,
                                                                     t + RT_RAY_EPSILON, mesh_t, mesh_normal, false)) {
                                                RayHit result;
                                                result.voxel = world_voxel;
                                                result.face_normal = mesh_normal;
                                                result.t = mesh_t;
                                                result.block_id = block_id;
                                                result.hit = true;
                                                result.template_color = float3(0.0);
                                                result.has_template_color = false;
                                                return result;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        cell_min = world_voxel;
                        cell_size = int3(1);
                    }
                }
            }
        }
        t = max(exit_t(ray_origin, inverse_direction, ray_direction, cell_min, cell_size), t + RT_STEP_EPSILON);
    }
    return miss;
}

static const float RT_ACCUM_RELATIVE_DEPTH_TOLERANCE = 0.05;
static const float RT_ACCUM_NORMAL_MIN_DOT           = 0.9;

bool rt_within_radius(float3 world_position) {
    float maximum_distance = rt_globals.gi_parameters.w;
    if (maximum_distance <= 0.0) return false;
    float3 delta = world_position - push_constants.camera_position;
    return dot(delta, delta) < maximum_distance * maximum_distance;
}

void rt_accumulate_impl(
    RWTexture2D<float4> history_in,
    RWTexture2D<float4> history_out,
    int2 pixel
) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) return;

    bool history_valid = (uint(rt_globals.viewport_and_flags.w) & 8u) != 0u;

    float4 gbuffer0 = gbuffer0_image[pixel];
    uint block_id = uint(gbuffer0.w);
    if (block_id == 0u || !rt_within_radius(gbuffer0.xyz)) {
        history_out[pixel] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    uint frame_index = uint(rt_globals.viewport_and_flags.z);
    bool traced_this_frame = (((uint(pixel.x) ^ uint(pixel.y) ^ frame_index) & 1u) == 0u);
    float3 normal = normalize(gbuffer1_image[pixel].xyz);

    bool has_valid_history = false;
    float4 history_sample = float4(0.0);
    if (history_valid) {
        float4 clip = mul(rt_globals.previous_view_projection_matrix, float4(gbuffer0.xyz, 1.0));
        if (clip.w > 0.0) {
            float2 uv = clip.xy / clip.w * 0.5 + 0.5;
            if (all(uv >= 0.0) && all(uv <= 1.0)) {
                int2 history_pixel = int2(uv * float2(float(viewport_width), float(viewport_height)));
                history_pixel = min(history_pixel, int2(int(viewport_width) - 1, int(viewport_height) - 1));
                history_sample = history_in[history_pixel];
                if (history_sample.a > 0.0) {
                    float4 history_gbuffer0 = prev_gbuffer0_image[history_pixel];
                    float3 history_normal = normalize(prev_gbuffer1_image[history_pixel].xyz);
                    float self_depth = length(gbuffer0.xyz - rt_globals.previous_camera_position.xyz);
                    float history_depth = length(history_gbuffer0.xyz - rt_globals.previous_camera_position.xyz);
                    has_valid_history = uint(history_gbuffer0.w) == block_id
                        && dot(history_normal, normal) > RT_ACCUM_NORMAL_MIN_DOT
                        && abs(self_depth - history_depth) <= RT_ACCUM_RELATIVE_DEPTH_TOLERANCE * max(self_depth, 1e-3);
                }
            }
        }
    }

    if (traced_this_frame) {
        float3 current = radiance_image[pixel].rgb;
        if (has_valid_history) {
            float alpha = rt_globals.gi_parameters.x;
            history_out[pixel] = float4(lerp(history_sample.rgb, current, alpha), alpha);
        } else {
            history_out[pixel] = float4(current, 1.0);
        }
        return;
    }

    if (has_valid_history) {
        history_out[pixel] = history_sample;
        return;
    }

    float3 recon_sum = float3(0.0);
    float recon_weight = 0.0;
    [unroll]
    for (int axis = 0; axis < 2; axis++) {
        [unroll]
        for (int direction = -1; direction <= 1; direction += 2) {
            int2 tap = pixel;
            tap[axis] += direction;
            if (uint(tap.x) >= viewport_width || uint(tap.y) >= viewport_height) continue;
            float4 tap_rad = radiance_image[tap];
            if (tap_rad.a <= 0.0) continue;
            float4 tap_g0 = gbuffer0_image[tap];
            if (uint(tap_g0.w) != block_id) continue;
            float3 delta = tap_g0.xyz - gbuffer0.xyz;
            float pos_w = exp(-dot(delta, delta) * RT_DENOISE_POSITION_SIGMA);
            float3 tap_n = normalize(gbuffer1_image[tap].xyz);
            float norm_w = pow(max(dot(normal, tap_n), 0.0), RT_DENOISE_NORMAL_POWER);
            float w = pos_w * norm_w;
            recon_sum += tap_rad.rgb * w;
            recon_weight += w;
        }
    }
    if (recon_weight > 1e-5) {
        history_out[pixel] = float4(recon_sum / recon_weight, 1.0);
    } else {
        history_out[pixel] = float4(0.0, 0.0, 0.0, 0.0);
    }
}

static const float RT_DENOISE_POSITION_SIGMA = 0.25;
static const float RT_DENOISE_NORMAL_POWER   = 32.0;

void rt_denoise_impl(
    RWTexture2D<float4> source,
    RWTexture2D<float4> destination,
    int2 pixel,
    int step
) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) return;

    float4 center_gbuffer0 = gbuffer0_image[pixel];
    if (uint(center_gbuffer0.w) == 0u || !rt_within_radius(center_gbuffer0.xyz)) {
        destination[pixel] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    float4 center = source[pixel];
    float3 center_normal = normalize(gbuffer1_image[pixel].xyz);

    float3 weighted_sum = center.a > 0.0 ? center.rgb : float3(0.0);
    float weight_sum = center.a > 0.0 ? 1.0 : 0.0;
    [unroll]
    for (int axis = 0; axis < 2; axis++) {
        [unroll]
        for (int direction = -1; direction <= 1; direction += 2) {
            int2 tap = pixel;
            tap[axis] += direction * step;
            if (uint(tap.x) >= viewport_width || uint(tap.y) >= viewport_height) continue;
            float4 tap_sample = source[tap];
            if (tap_sample.a <= 0.0) continue;
            float4 tap_gbuffer0 = gbuffer0_image[tap];
            if (uint(tap_gbuffer0.w) != uint(center_gbuffer0.w)) continue;
            float3 delta = tap_gbuffer0.xyz - center_gbuffer0.xyz;
            float position_weight = exp(-dot(delta, delta) * RT_DENOISE_POSITION_SIGMA);
            float3 tap_normal = normalize(gbuffer1_image[tap].xyz);
            float normal_weight = pow(max(dot(center_normal, tap_normal), 0.0), RT_DENOISE_NORMAL_POWER);
            float weight = position_weight * normal_weight;
            weighted_sum += tap_sample.rgb * weight;
            weight_sum += weight;
        }
    }
    float out_alpha = weight_sum > 0.0 ? max(center.a, 0.08) : 0.0;
    destination[pixel] = float4(weighted_sum / max(weight_sum, 1e-5), out_alpha);
}

float3 rt_cosine_hemisphere_sample(float2 random_values, float3 normal) {
    float radius = sqrt(random_values.x);
    float angle = 6.28318530718 * random_values.y;
    float3 local_direction = float3(
        radius * cos(angle),
        radius * sin(angle),
        sqrt(max(0.0, 1.0 - random_values.x)));
    float3 tangent_reference = abs(normal.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
    float3 tangent = normalize(cross(tangent_reference, normal));
    float3 bitangent = cross(normal, tangent);
    return tangent * local_direction.x + bitangent * local_direction.y + normal * local_direction.z;
}

uint rt_face_index_from_normal(float3 normal) {
    float3 abs_normal = abs(normal);
    if (abs_normal.y >= abs_normal.x && abs_normal.y >= abs_normal.z) return normal.y > 0.0 ? 2u : 3u;
    if (abs_normal.x >= abs_normal.z) return normal.x > 0.0 ? 0u : 1u;
    return normal.z > 0.0 ? 4u : 5u;
}

float3 rt_sample_triplanar_albedo(float3 world_position, float3 world_normal, uint texture_layer, float mip_level) {
    float3 blend_weights = abs(world_normal);
    blend_weights = blend_weights / (blend_weights.x + blend_weights.y + blend_weights.z);
    float4 x_projection = block_albedo_textures.SampleLevel(float3(world_position.zy, float(texture_layer)), mip_level);
    float4 y_projection = block_albedo_textures.SampleLevel(float3(world_position.xz, float(texture_layer)), mip_level);
    float4 z_projection = block_albedo_textures.SampleLevel(float3(world_position.xy, float(texture_layer)), mip_level);
    return (x_projection * blend_weights.x + y_projection * blend_weights.y + z_projection * blend_weights.z).rgb;
}

float3 evaluate_secondary_bounce_radiance(RayHit bounce_hit, float3 hit_point, uint seed) {
    BlockDefinition hit_definition = global_block_registry[bounce_hit.block_id];
    float3 hit_albedo;
    if (bounce_hit.has_template_color) {
        hit_albedo = bounce_hit.template_color;
    } else {
        uint face_index = rt_face_index_from_normal(bounce_hit.face_normal);
        hit_albedo = rt_sample_triplanar_albedo(
            hit_point, bounce_hit.face_normal, hit_definition.albedo_faces[face_index], float(rt_globals.albedo_mip_level));
    }

    float3 bounce_radiance = hit_definition.emission_color;
    float3 sun_direction = light_globals.sun_direction.xyz;
    float ndl = max(dot(bounce_hit.face_normal, sun_direction), 0.0);
    if (ndl > 0.0) {
        float3 shadow_origin = hit_point + bounce_hit.face_normal * 0.01;
        if (!trace_occluded(shadow_origin, sun_direction, light_globals.params.x, bounce_hit.voxel)) {
            bounce_radiance += light_globals.sun_color.rgb * ndl * hit_albedo;
        }
    }

    int cell_index = entity_light_grid_cell_from_world(hit_point);
    if (cell_index >= 0) {
        uint2 header = entity_light_grid_headers_ptr()[uint(cell_index)];
        uint cell_count = header.y;
        if (cell_count > 0u) {
            uint base_offset = header.x & 0xFFFFFu;
            uint pick_seed = seed ^ 0x9E3779B9u ^ uint(cell_index);
            uint pick = entity_light_pcg_hash(pick_seed) % cell_count;
            uint instance_index = entity_light_grid_indices_ptr()[base_offset + pick];
            LightInstance instance = entity_light_instances_ptr()[instance_index];
            uint packed_sample = 0u;
            float3 sample_point = resolve_light_sample_point(instance, hit_point, 0u, true, pick_seed ^ 0x517CC1B7u, packed_sample);
            float3 local_radiance;
            float3 local_direction;
            float local_distance;
            evaluate_light_sample(instance, hit_point, bounce_hit.face_normal, sample_point, local_radiance, local_direction, local_distance);
            if (entity_light_luminance(local_radiance) > 1e-5) {
                bool visible = true;
                if ((instance.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u && shadow_distance_fade(hit_point) > 0.0) {
                    float3 shadow_origin = hit_point + bounce_hit.face_normal * 0.01;
                    float ray_limit = min(max(local_distance - 0.02, 0.0), light_globals.params.x);
                    if (ray_limit > 0.02 && trace_occluded_emitter(shadow_origin, local_direction, ray_limit, bounce_hit.voxel, instance.emitter_voxel)) {
                        visible = false;
                    }
                }
                if (visible) {
                    float3 nee_contrib = min(local_radiance * float(cell_count) * hit_albedo, float3(16.0));
                    bounce_radiance += nee_contrib;
                }
            }
        }
    }
    return bounce_radiance;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_accumulate_a(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    rt_accumulate_impl(history_a_image, history_b_image, int2(dispatch_thread_id.xy));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_accumulate_b(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    rt_accumulate_impl(history_b_image, history_a_image, int2(dispatch_thread_id.xy));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_denoise_a1(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    rt_denoise_impl(history_a_image, radiance_image, int2(dispatch_thread_id.xy), 1);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_denoise_a2(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    rt_denoise_impl(radiance_image, history_a_image, int2(dispatch_thread_id.xy), 2);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_denoise_a3(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    rt_denoise_impl(history_a_image, filtered_output_image, int2(dispatch_thread_id.xy), 4);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_denoise_b1(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    rt_denoise_impl(history_b_image, radiance_image, int2(dispatch_thread_id.xy), 1);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_denoise_b2(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    rt_denoise_impl(radiance_image, history_b_image, int2(dispatch_thread_id.xy), 2);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_denoise_b3(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    rt_denoise_impl(history_b_image, filtered_output_image, int2(dispatch_thread_id.xy), 4);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_trace(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint frame_index = uint(rt_globals.viewport_and_flags.z);
    int2 pixel = int2(
        int(dispatch_thread_id.x * 2u + ((dispatch_thread_id.y ^ frame_index) & 1u)),
        int(dispatch_thread_id.y));
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) return;

    bool gi_enabled = (uint(rt_globals.viewport_and_flags.w) & 1u) != 0u;

    float4 gbuffer0 = gbuffer0_image[pixel];
    uint block_id = uint(gbuffer0.w);
    if (block_id == 0u || !gi_enabled || !rt_within_radius(gbuffer0.xyz)) {
        radiance_image[pixel] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    float3 world_position = gbuffer0.xyz;
    float3 normal = normalize(gbuffer1_image[pixel].xyz);

    uint pixel_index = uint(pixel.x) + uint(pixel.y) * viewport_width;
    uint seed = pixel_index ^ (frame_index * 0x9E3779B9u);
    float u1 = float(pcg_hash(seed)) * (1.0 / 4294967296.0);
    float u2 = float(pcg_hash(seed ^ 0x85EBCA6Bu)) * (1.0 / 4294967296.0);

    float3 bounce_direction = rt_cosine_hemisphere_sample(float2(u1, u2), normal);
    float3 bounce_origin = world_position + normal * 0.01;
    int3   own_voxel = int3(floor(world_position - normal * 0.01));
    float  secondary_t_max = rt_globals.gi_parameters.y;

    RayHit bounce_hit = trace_ray(bounce_origin, bounce_direction, secondary_t_max, own_voxel);

    float3 indirect_radiance;
    if (!bounce_hit.hit) {
        indirect_radiance = lerp(light_globals.sky_horizon.rgb, light_globals.sky_zenith.rgb,
                                 bounce_direction.y * 0.5 + 0.5);
    } else {
        float3 hit_point = bounce_origin + bounce_direction * bounce_hit.t;
        indirect_radiance = evaluate_secondary_bounce_radiance(bounce_hit, hit_point, seed);
    }

    radiance_image[pixel] = float4(indirect_radiance, 1.0);
}

