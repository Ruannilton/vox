import common;
import lighting;
import lib.subvoxel_dda;
import lib.biome_tint;
import lib.texture_animation;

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
static const uint RT_DIFFUSE_TRACE_ITERATION_LIMIT = 96;
static const float RT_RAY_EPSILON          = 1e-3;
static const float RT_STEP_EPSILON         = 1e-4;

RayHit trace_ray_diffuse(float3 ray_origin, float3 ray_direction_in, float t_max, int3 ignore_voxel) {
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
    uint max_steps = min(RT_DIFFUSE_TRACE_ITERATION_LIMIT, uint(max(t_max, 8.0) * 1.5));

    [loop] for (uint iteration = 0; iteration < max_steps && t < t_max; iteration++) {
        float3 position = ray_origin + ray_direction * (t + RT_RAY_EPSILON);
        int3   world_voxel = int3(floor(position));
        int3   chunk_coordinate = world_voxel >> 5;
        if (any(chunk_coordinate != cached_chunk_coordinate)) {
            cached_chunk_coordinate = chunk_coordinate;
            cached_slot = chunk_slot_at(chunk_coordinate);
            cached_empty = cached_slot == NEIGHBOR_SLOT_INVALID ||
                (chunk_headers[cached_slot].flags & CHUNK_FLAG_EMPTY) != 0u;
        }
        uint slot = cached_slot;

        int3 cell_min;
        int3 cell_size;
        if (cached_empty) {
            cell_min = chunk_coordinate << 5;
            cell_size = int3(32);
        } else {
            int3 local = world_voxel - (chunk_coordinate << 5);
            uint occupancy_base = slot * OCCUPANCY_WORDS_PER_CHUNK;
            uint coarse_cell = uint(local.x >> 3) + 4u * (uint(local.z >> 3) + 4u * uint(local.y >> 3));
            if (((occupancy_pool[occupancy_base + BRICKS_PER_CHUNK + (coarse_cell >> 5)] >> (coarse_cell & 31u)) & 1u) == 0u) {
                cell_min = (world_voxel >> 3) << 3;
                cell_size = int3(8);
            } else {
                uint brick_index = brick_index_from_coordinate(brick_coordinate_from_local(local));
                uint opaque_word = occupancy_pool[occupancy_base + OPAQUE_WORD_BASE + brick_index];
                if (opaque_word == 0u) {
                    cell_min = int3((world_voxel.x >> 2) << 2, (world_voxel.y >> 1) << 1, (world_voxel.z >> 2) << 2);
                    cell_size = BRICK_SIZE;
                } else {
                    uint bit = bit_index_from_local_coordinate(coordinate_inside_brick(local));
                    if (!all(world_voxel == ignore_voxel) && ((opaque_word >> bit) & 1u) != 0u) {
                        uint block_id = read_block_identifier_fast(slot, local);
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
                    cell_min = world_voxel;
                    cell_size = int3(1);
                }
            }
        }
        t = max(exit_t(ray_origin, inverse_direction, ray_direction, cell_min, cell_size), t + RT_STEP_EPSILON);
    }
    return miss;
}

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
                uint brick_index = brick_index_from_coordinate(brick_coordinate_from_local(local));
                uint opaque_word = occupancy_pool[occupancy_base + OPAQUE_WORD_BASE + brick_index];
                if (opaque_word == 0u && !brick_has_ray_candidates(occupancy_base, brick_index)) {
                    cell_min = int3((world_voxel.x >> 2) << 2, (world_voxel.y >> 1) << 1, (world_voxel.z >> 2) << 2);
                    cell_size = BRICK_SIZE;
                } else {
                    uint bit = bit_index_from_local_coordinate(coordinate_inside_brick(local));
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
                        if (brick_has_ray_candidates(occupancy_base, brick_index)
                            && ((occupancy_pool[occupancy_base + brick_index] >> bit) & 1u) != 0u) {
                            uint block_id = read_block_identifier_fast(slot, local);
                            if (block_id != 0u) {
                                BlockDefinition def = global_block_registry[block_id];
                                if ((def.flags & BLOCK_DEFINITION_FLAG_SUBVOXEL) != 0u) {
                                    uint s_slot;
                                    uint s_rot;
                                    if (subvoxel_hash_lookup(world_voxel, s_slot, s_rot)) {
                                        SubvoxelSlotGpu* s_ptr = ((SubvoxelSlotGpu*)subvoxel_globals_ptr().shape_slots_address) + s_slot;
                                        float s_t = t_max;
                                        float3 s_normal;
                                        float3 s_color;
                                        if (subvoxel_dda_opaque(s_ptr, world_voxel, s_rot, ray_origin, ray_direction,
                                                                t + RT_RAY_EPSILON, s_t, s_normal, s_color, false)) {
                                            RayHit result;
                                            result.voxel = world_voxel;
                                            result.face_normal = s_normal;
                                            result.t = s_t;
                                            result.block_id = block_id;
                                            result.hit = true;
                                            result.template_color = s_color;
                                            result.has_template_color = true;
                                            return result;
                                        }
                                    }
                                } else if (block_occludes_light(def)) {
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

static const uint2 RT_LOW_DISCREPANCY_STEP       = uint2(3242174889u, 2447445414u);
static const float RT_DENOISE_PLANE_SIGMA        = 4.0;
static const uint  RT_DENOISE_FLAG_HISTORY_INDEX = 1u << 4u;
static const uint  RT_DENOISE_GI_FLAG_VALID      = 1u << 30u;
static const uint  RT_DENOISE_GI_FLAG_SKY_MISS   = 1u << 31u;
static const int2  RT_CHECKER_PASS0_OFFSETS[8]   = {
    int2(-1, -1), int2(1, -1), int2(-1, 1), int2(1, 1),
    int2(-2, 0), int2(2, 0), int2(0, -2), int2(0, 2)
};
static const float RT_CHECKER_PASS0_WEIGHTS[8]   = {
    1.0, 1.0, 1.0, 1.0, 0.5, 0.5, 0.5, 0.5
};
static const int2  RT_CHECKER_PASS1_OFFSETS[8]   = {
    int2(-2, -2), int2(2, -2), int2(-2, 2), int2(2, 2),
    int2(-4, 0), int2(4, 0), int2(0, -4), int2(0, 4)
};
static const float RT_CHECKER_PASS1_WEIGHTS[8]   = {
    1.0, 1.0, 1.0, 1.0, 0.5, 0.5, 0.5, 0.5
};
static const int2  RT_CHECKER_TRACED_RECON_OFFSETS[4] = {
    int2(-1, -1), int2(1, -1), int2(-1, 1), int2(1, 1)
};
static const int2  RT_CHECKER_UNTRACED_RECON_OFFSETS[4] = {
    int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1)
};

bool rt_within_radius(float3 world_position) {
    float maximum_distance = rt_globals.gi_parameters.w;
    if (maximum_distance <= 0.0) return false;
    float3 delta = world_position - push_constants.camera_position;
    return dot(delta, delta) < maximum_distance * maximum_distance;
}

float3 rt_resolve_gi_reservoir(
    GiReservoir* reservoirs,
    int2 pixel,
    uint half_width,
    float3 surface_position,
    float3 surface_normal
) {
    uint half_index = uint(pixel.x >> 1) + uint(pixel.y) * half_width;
    GiReservoir res = reservoirs[half_index];
    if ((res.hit_normal_flags & RT_DENOISE_GI_FLAG_VALID) == 0u) {
        return float3(0.0);
    }
    float3 dir;
    if ((res.hit_normal_flags & RT_DENOISE_GI_FLAG_SKY_MISS) != 0u) {
        dir = normalize(float3(res.hit_x, res.hit_y, res.hit_z));
    } else {
        float3 delta = float3(res.hit_x, res.hit_y, res.hit_z) - surface_position;
        float len2 = dot(delta, delta);
        if (len2 <= 1e-6) return float3(0.0);
        dir = delta * rsqrt(len2);
    }
    float cos_theta = max(dot(surface_normal, dir), 0.0);
    float weight_y = float(res.weight_and_meta & 0xFFFFu) * (GI_WEIGHT_CLAMP / 65535.0);
    return unpack_rgb9e5(res.radiance_rgb9e5) * (weight_y * cos_theta);
}

float rt_gi_reservoir_confidence(GiReservoir* reservoirs, int2 pixel, uint half_width) {
    uint half_index = uint(pixel.x >> 1) + uint(pixel.y) * half_width;
    return float((reservoirs[half_index].weight_and_meta >> 16u) & 0xFFu);
}

bool rt_pixel_traced(int2 pixel) {
    return (((uint(pixel.x) ^ uint(pixel.y) ^ uint(rt_globals.viewport_and_flags.z)) & 1u) == 0u);
}

bool rt_traced_pixel_from_half(int2 half_pixel, out int2 pixel) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    int traced_column = half_pixel.x * 2 + int((uint(half_pixel.y) ^ uint(rt_globals.viewport_and_flags.z)) & 1u);
    pixel = int2(min(traced_column, int(viewport_width) - 1), half_pixel.y);
    return uint(half_pixel.x) < ((viewport_width + 1u) >> 1u);
}

void rt_denoise_pass1_impl(
    RWTexture2D<float4> source,
    RWTexture2D<float4> destination,
    int2 pixel,
    int2 half_pixel
) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) return;

    uint center_packed = guide_normal_block_image.Load(int3(pixel, 0));
    uint center_block_id;
    float3 center_normal;
    unpack_guide_normal_block(center_packed, center_normal, center_block_id);
    if (center_block_id == 0u) {
        destination[half_pixel] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }
    float2 viewport_size = rt_globals.viewport_and_flags.xy;
    float center_depth = depth_image.Load(int3(pixel, 0));
    float3 center_world_pos = reconstruct_world_position(pixel, center_depth, viewport_size, rt_globals.inv_view_projection_matrix);
    if (!rt_within_radius(center_world_pos)) {
        destination[half_pixel] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    bool center_dynamic = is_dynamic_entity_guide(center_block_id);
    float3 weighted_sum = source[half_pixel].rgb;
    float weight_sum = 1.0;
    [unroll]
    for (int tap_index = 0; tap_index < 8; tap_index++) {
        int2 tap = pixel + RT_CHECKER_PASS1_OFFSETS[tap_index];
        if (uint(tap.x) >= viewport_width || uint(tap.y) >= viewport_height) continue;
        uint tap_packed = guide_normal_block_image.Load(int3(tap, 0));
        uint tap_block_id;
        float3 tap_normal;
        unpack_guide_normal_block(tap_packed, tap_normal, tap_block_id);
        if (tap_block_id == 0u || is_dynamic_entity_guide(tap_block_id) != center_dynamic) continue;
        float normal_weight = normal_similarity(max(dot(center_normal, tap_normal), 0.0));
        if (normal_weight <= 1e-4) continue;
        float tap_depth = depth_image.Load(int3(tap, 0));
        if (tap_depth <= 0.0 || abs(tap_depth - center_depth) > max(center_depth * 0.25, 1e-4)) continue;
        float3 tap_world_pos = reconstruct_world_position(tap, tap_depth, viewport_size, rt_globals.inv_view_projection_matrix);
        if (!rt_within_radius(tap_world_pos)) continue;
        float plane_distance = abs(dot(center_normal, tap_world_pos - center_world_pos));
        float position_weight = exp(-plane_distance * RT_DENOISE_PLANE_SIGMA);
        if (position_weight <= 1e-4) continue;
        float weight = RT_CHECKER_PASS1_WEIGHTS[tap_index] * position_weight * normal_weight;
        weighted_sum += source[int2(tap.x >> 1, tap.y)].rgb * weight;
        weight_sum += weight;
    }
    destination[half_pixel] = float4(weighted_sum / max(weight_sum, 1e-5), 1.0);
}

void rt_denoise_image_impl(
    RWTexture2D<float4> source,
    RWTexture2D<float4> destination,
    int2 pixel
) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) return;

    uint center_packed = guide_normal_block_image.Load(int3(pixel, 0));
    uint center_block_id;
    float3 center_normal;
    unpack_guide_normal_block(center_packed, center_normal, center_block_id);
    if (center_block_id == 0u) {
        destination[pixel] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }
    float2 viewport_size = rt_globals.viewport_and_flags.xy;
    float center_depth = depth_image.Load(int3(pixel, 0));
    float3 center_world_pos = reconstruct_world_position(pixel, center_depth, viewport_size, rt_globals.inv_view_projection_matrix);
    if (!rt_within_radius(center_world_pos)) {
        destination[pixel] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    bool center_dynamic = is_dynamic_entity_guide(center_block_id);
    bool center_traced = rt_pixel_traced(pixel);
    int2 half_pixel = int2(pixel.x >> 1, pixel.y);
    float3 weighted_sum = center_traced ? source[half_pixel].rgb : float3(0.0);
    float weight_sum = center_traced ? 1.0 : 0.0;
    float kernel_weight = center_traced ? 0.5 : 1.0;
    [unroll]
    for (int tap_index = 0; tap_index < 4; tap_index++) {
        int2 offset = center_traced
            ? RT_CHECKER_TRACED_RECON_OFFSETS[tap_index]
            : RT_CHECKER_UNTRACED_RECON_OFFSETS[tap_index];
        int2 tap = pixel + offset;
        if (uint(tap.x) >= viewport_width || uint(tap.y) >= viewport_height) continue;
        uint tap_packed = guide_normal_block_image.Load(int3(tap, 0));
        uint tap_block_id;
        float3 tap_normal;
        unpack_guide_normal_block(tap_packed, tap_normal, tap_block_id);
        if (tap_block_id == 0u || is_dynamic_entity_guide(tap_block_id) != center_dynamic) continue;
        float normal_weight = normal_similarity(max(dot(center_normal, tap_normal), 0.0));
        if (normal_weight <= 1e-4) continue;
        float tap_depth = depth_image.Load(int3(tap, 0));
        if (tap_depth <= 0.0 || abs(tap_depth - center_depth) > max(center_depth * 0.25, 1e-4)) continue;
        float3 tap_world_pos = reconstruct_world_position(tap, tap_depth, viewport_size, rt_globals.inv_view_projection_matrix);
        if (!rt_within_radius(tap_world_pos)) continue;
        float plane_distance = abs(dot(center_normal, tap_world_pos - center_world_pos));
        float position_weight = exp(-plane_distance * RT_DENOISE_PLANE_SIGMA);
        if (position_weight <= 1e-4) continue;
        float weight = kernel_weight * position_weight * normal_weight;
        weighted_sum += source[int2(tap.x >> 1, tap.y)].rgb * weight;
        weight_sum += weight;
    }
    if (weight_sum <= 1e-4) {
        weighted_sum = source[half_pixel].rgb;
        weight_sum = 1.0;
    }
    destination[pixel] = float4(weighted_sum / max(weight_sum, 1e-5), 1.0);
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

float2 rt_low_discrepancy_sample(uint index, uint2 offset) {
    uint2 value = offset + index * RT_LOW_DISCREPANCY_STEP;
    return float2(value) * (1.0 / 4294967296.0);
}

float3 rt_hit_emission(BlockDefinition definition) {
    bool sampled_as_light = definition.emitter_def_index != 0u
        && (light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_ENABLED) != 0u;
    return sampled_as_light ? float3(0.0) : definition.emission_color;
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

float3 rt_sample_block_albedo(float3 world_position, float3 world_normal, BlockDefinition definition, uint face_index) {
    float mip_level = float(rt_globals.albedo_mip_level);
    float3 albedo = rt_sample_triplanar_albedo(world_position, world_normal, texture_face_layer(definition.albedo_faces[face_index]), mip_level);
    uint tint_kind = biome_tint_kind(definition, face_index);
    if (tint_kind == 0u) return albedo;
    float mask = definition.biome_tint_mask != 0u && abs(world_normal.y) < 0.5
        ? rt_sample_triplanar_albedo(world_position, world_normal, definition.biome_tint_mask - 1u, mip_level).r
        : 1.0;
    return biome_tinted_albedo(albedo, world_position.xz, tint_kind, mask);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_denoise_0(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    int2 half_pixel = int2(dispatch_thread_id.xy);
    int2 pixel;
    if (!rt_traced_pixel_from_half(half_pixel, pixel)) return;
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) return;

    uint center_packed = guide_normal_block_image.Load(int3(pixel, 0));
    uint center_block_id;
    float3 center_normal;
    unpack_guide_normal_block(center_packed, center_normal, center_block_id);
    if (center_block_id == 0u) {
        filtered_output_image[half_pixel] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    float2 viewport_size = rt_globals.viewport_and_flags.xy;
    float center_depth = depth_image.Load(int3(pixel, 0));
    float3 center_world_pos = reconstruct_world_position(pixel, center_depth, viewport_size, rt_globals.inv_view_projection_matrix);
    if (!rt_within_radius(center_world_pos)) {
        filtered_output_image[half_pixel] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }

    uint half_width = (viewport_width + 1u) >> 1u;
    bool use_a = (uint(rt_globals.viewport_and_flags.w) & RT_DENOISE_FLAG_HISTORY_INDEX) != 0u;
    GiReservoir* curr_reservoirs = use_a ? gi_reservoirs_a_ptr() : gi_reservoirs_b_ptr();

    uint frame_index = uint(rt_globals.viewport_and_flags.z);
    bool center_dynamic = is_dynamic_entity_guide(center_block_id);
    bool traced_this_frame = (((uint(pixel.x) ^ uint(pixel.y) ^ frame_index) & 1u) == 0u);
    bool reduced = (uint(rt_globals.viewport_and_flags.w) & RT_FLAG_GI_REDUCED) != 0u;
    float center_weight = !traced_this_frame
        ? 0.0
        : (reduced ? rt_gi_reservoir_confidence(curr_reservoirs, pixel, half_width) : 1.0);
    float3 weighted_sum = center_weight > 0.0
        ? rt_resolve_gi_reservoir(curr_reservoirs, pixel, half_width, center_world_pos, center_normal) * center_weight
        : float3(0.0);
    float weight_sum = center_weight;

    [unroll]
    for (int tap_index = 0; tap_index < 8; tap_index++) {
        int2 tap = pixel + RT_CHECKER_PASS0_OFFSETS[tap_index];
        if (uint(tap.x) >= viewport_width || uint(tap.y) >= viewport_height) continue;
        uint tap_packed = guide_normal_block_image.Load(int3(tap, 0));
        uint tap_block_id;
        float3 tap_normal;
        unpack_guide_normal_block(tap_packed, tap_normal, tap_block_id);
        if (tap_block_id == 0u || is_dynamic_entity_guide(tap_block_id) != center_dynamic) continue;
        float tap_confidence = reduced ? rt_gi_reservoir_confidence(curr_reservoirs, tap, half_width) : 1.0;
        if (tap_confidence <= 0.0) continue;
        float normal_weight = normal_similarity(max(dot(center_normal, tap_normal), 0.0));
        if (normal_weight <= 1e-4) continue;
        float tap_depth = depth_image.Load(int3(tap, 0));
        if (tap_depth <= 0.0 || abs(tap_depth - center_depth) > max(center_depth * 0.25, 1e-4)) continue;
        float3 tap_world_pos = reconstruct_world_position(tap, tap_depth, viewport_size, rt_globals.inv_view_projection_matrix);
        if (!rt_within_radius(tap_world_pos)) continue;
        float plane_distance = abs(dot(center_normal, tap_world_pos - center_world_pos));
        float position_weight = exp(-plane_distance * RT_DENOISE_PLANE_SIGMA);
        if (position_weight <= 1e-4) continue;
        float weight = RT_CHECKER_PASS0_WEIGHTS[tap_index] * tap_confidence * position_weight * normal_weight;
        weighted_sum += rt_resolve_gi_reservoir(curr_reservoirs, tap, half_width, tap_world_pos, tap_normal) * weight;
        weight_sum += weight;
    }
    filtered_output_image[half_pixel] = float4(weighted_sum / max(weight_sum, 1e-5), 1.0);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_denoise_1(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    int2 half_pixel = int2(dispatch_thread_id.xy);
    int2 pixel;
    if (!rt_traced_pixel_from_half(half_pixel, pixel)) return;
    rt_denoise_pass1_impl(filtered_output_image, history_a_image, pixel, half_pixel);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void rt_denoise_2(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    rt_denoise_image_impl(history_a_image, filtered_output_image, int2(dispatch_thread_id.xy));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void sun_shadow_trace(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint half_width = (viewport_width + 1u) >> 1u;
    if (dispatch_thread_id.x >= half_width || dispatch_thread_id.y >= viewport_height) return;

    int2 half_pixel = int2(int(dispatch_thread_id.x), int(dispatch_thread_id.y));
    int2 pixel;
    if (!rt_traced_pixel_from_half(half_pixel, pixel) || uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) {
        history_b_image[half_pixel] = float4(1.0, -1.0, 0.0, 0.0);
        return;
    }

    uint packed = guide_normal_block_image.Load(int3(pixel, 0));
    uint block_id;
    float3 normal;
    unpack_guide_normal_block(packed, normal, block_id);
    if (block_id == 0u) {
        history_b_image[half_pixel] = float4(1.0, -1.0, 0.0, 0.0);
        return;
    }

    float depth = depth_image.Load(int3(pixel, 0));
    float2 viewport_size = rt_globals.viewport_and_flags.xy;
    float3 world_position = reconstruct_world_position(pixel, depth, viewport_size, rt_globals.inv_view_projection_matrix);
    float camera_distance = length(world_position - push_constants.camera_position);
    float3 sun_direction = light_globals.sun_direction.xyz;
    float normal_dot_sun = max(dot(normal, sun_direction), 0.0);
    float sun_visibility = 0.0;
    if (normal_dot_sun > 0.0) {
        float shadow_fade = shadow_distance_fade(world_position);
        if (shadow_fade <= 0.0) {
            sun_visibility = sky_exposure_untraced_sun(sky_exposure_at_surface(world_position, normal));
        } else {
            int3 own_voxel;
            float3 ray_origin = compute_voxel_ray_origin(world_position, normal, block_id, own_voxel);
            float traced_sun = trace_occluded(ray_origin, sun_direction, light_globals.params.x, own_voxel) ? 0.0 : 1.0;
            if (shadow_fade < 1.0) {
                float untraced_sun = sky_exposure_untraced_sun(sky_exposure_at_surface(world_position, normal));
                sun_visibility = lerp(untraced_sun, traced_sun, shadow_fade);
            } else {
                sun_visibility = traced_sun;
            }
        }
    }
    history_b_image[half_pixel] = float4(sun_visibility, camera_distance, 0.0, 1.0);
}

