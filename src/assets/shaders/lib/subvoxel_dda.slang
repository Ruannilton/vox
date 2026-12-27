import common;

static const float SUBVOXEL_AXIS_EPSILON = 1e-6;
static const float SUBVOXEL_STEP_EPSILON = 1e-4;

float subvoxel_srgb_to_linear(float channel) {
    return channel <= 0.04045 ? (channel / 12.92) : pow((channel + 0.055) / 1.055, 2.4);
}

float3 unpack_rgb565_srgb_to_linear(uint packed) {
    float r = float((packed >> 11u) & 0x1Fu) / 31.0;
    float g = float((packed >> 5u) & 0x3Fu) / 63.0;
    float b = float(packed & 0x1Fu) / 31.0;
    return float3(
        subvoxel_srgb_to_linear(r),
        subvoxel_srgb_to_linear(g),
        subvoxel_srgb_to_linear(b)
    );
}

uint subvoxel_read_color_rgb565(SubvoxelSlotGpu* slot, uint linear_index) {
    uint word = slot.color_rgb565_packed[linear_index >> 1u];
    return (word >> ((linear_index & 1u) * 16u)) & 0xFFFFu;
}

uint subvoxel_read_alpha4(SubvoxelSlotGpu* slot, uint linear_index) {
    return (slot.alpha4[linear_index >> 3u] >> ((linear_index & 7u) * 4u)) & 0xFu;
}

bool subvoxel_is_coarse_occupied(SubvoxelGridHeader header, int3 coarse_cell) {
    if (any(coarse_cell < 0) || any(coarse_cell >= 4)) return false;
    uint cidx = uint(coarse_cell.x) | (uint(coarse_cell.z) << 2u) | (uint(coarse_cell.y) << 4u);
    return ((header.coarse_mask[cidx >> 5u] >> (cidx & 31u)) & 1u) != 0u;
}

bool subvoxel_is_occupied(SubvoxelSlotGpu* slot, uint linear_index) {
    return ((slot.occupancy[linear_index >> 5u] >> (linear_index & 31u)) & 1u) != 0u;
}

void subvoxel_unpack_tight_bounds(uint packed_bounds, out float3 local_min, out float3 local_max) {
    float3 bmin = float3(
        float(packed_bounds & 0xFu),
        float((packed_bounds >> 4u) & 0xFu),
        float((packed_bounds >> 8u) & 0xFu)
    );
    float3 bmax = float3(
        float((packed_bounds >> 12u) & 0xFu) + 1.0,
        float((packed_bounds >> 16u) & 0xFu) + 1.0,
        float((packed_bounds >> 20u) & 0xFu) + 1.0
    );
    local_min = bmin / 16.0;
    local_max = bmax / 16.0;
}

void subvoxel_world_tight_aabb(
    int3 world_voxel,
    uint packed_bounds,
    uint rotation_yaw,
    out float3 world_min,
    out float3 world_max
) {
    float3 lmin;
    float3 lmax;
    subvoxel_unpack_tight_bounds(packed_bounds, lmin, lmax);
    float3 r0 = rotate_vertex_yaw(float3(lmin.x, lmin.y, lmin.z), rotation_yaw);
    float3 r1 = rotate_vertex_yaw(float3(lmax.x, lmin.y, lmin.z), rotation_yaw);
    float3 r2 = rotate_vertex_yaw(float3(lmin.x, lmax.y, lmin.z), rotation_yaw);
    float3 r3 = rotate_vertex_yaw(float3(lmax.x, lmax.y, lmin.z), rotation_yaw);
    float3 r4 = rotate_vertex_yaw(float3(lmin.x, lmin.y, lmax.z), rotation_yaw);
    float3 r5 = rotate_vertex_yaw(float3(lmax.x, lmin.y, lmax.z), rotation_yaw);
    float3 r6 = rotate_vertex_yaw(float3(lmin.x, lmax.y, lmax.z), rotation_yaw);
    float3 r7 = rotate_vertex_yaw(float3(lmax.x, lmax.y, lmax.z), rotation_yaw);
    float3 local_min_r = min(min(min(r0, r1), min(r2, r3)), min(min(r4, r5), min(r6, r7)));
    float3 local_max_r = max(max(max(r0, r1), max(r2, r3)), max(max(r4, r5), max(r6, r7)));
    world_min = float3(world_voxel) + local_min_r;
    world_max = float3(world_voxel) + local_max_r;
}

uint subvoxel_hash_key(int3 world_voxel, uint hash_mask) {
    uint hx = uint(world_voxel.x) * 0x9E3779B1u;
    uint hy = uint(world_voxel.y) * 0x85EBCA77u;
    uint hz = uint(world_voxel.z) * 0xC2B2AE3Du;
    return (hx ^ hy ^ hz) & hash_mask;
}

bool subvoxel_hash_lookup(int3 world_voxel, out uint shape_slot, out uint rotation_yaw) {
    shape_slot = 0u;
    rotation_yaw = 0u;
    if (rt_globals.subvoxel_globals_address == 0ull) return false;
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    if (sg.instance_count == 0u || sg.hash_table_address == 0ull) return false;
    SubvoxelHashEntry* table = (SubvoxelHashEntry*)sg.hash_table_address;
    uint base_idx = subvoxel_hash_key(world_voxel, sg.hash_mask);
    for (uint probe = 0u; probe < 16u; probe++) {
        SubvoxelHashEntry entry = table[(base_idx + probe) & sg.hash_mask];
        if (entry.slot_and_rot == SUBVOXEL_HASH_EMPTY_SLOT) return false;
        if (all(entry.world_voxel == world_voxel)) {
            shape_slot = entry.slot_and_rot & 0xFFFFFFu;
            rotation_yaw = (entry.slot_and_rot >> 24u) & 3u;
            return true;
        }
    }
    return false;
}

float3 subvoxel_rotate_vector_yaw(float3 v, uint rotation) {
    return rotate_vertex_yaw(v, rotation) - rotate_vertex_yaw(float3(0.0), rotation);
}

bool subvoxel_dda_opaque(
    SubvoxelSlotGpu* slot,
    int3 world_voxel,
    uint rotation_yaw,
    float3 ray_origin,
    float3 ray_direction,
    float t_min,
    inout float t_best,
    out float3 hit_normal,
    out float3 hit_color,
    bool any_hit
) {
    hit_normal = float3(0.0, 1.0, 0.0);
    hit_color = float3(0.0);
    if (slot.header.occupied_count == 0u) return false;

    uint inverse_rotation = (4u - (rotation_yaw & 3u)) & 3u;
    float3 voxel_origin = ray_origin - float3(world_voxel);
    float3 local_origin = rotate_vertex_yaw(voxel_origin, inverse_rotation);
    float3 local_dir_raw = rotate_vertex_yaw(voxel_origin + ray_direction, inverse_rotation) - local_origin;

    float3 local_dir = float3(
        abs(local_dir_raw.x) < SUBVOXEL_AXIS_EPSILON ? (local_dir_raw.x >= 0.0 ? SUBVOXEL_AXIS_EPSILON : -SUBVOXEL_AXIS_EPSILON) : local_dir_raw.x,
        abs(local_dir_raw.y) < SUBVOXEL_AXIS_EPSILON ? (local_dir_raw.y >= 0.0 ? SUBVOXEL_AXIS_EPSILON : -SUBVOXEL_AXIS_EPSILON) : local_dir_raw.y,
        abs(local_dir_raw.z) < SUBVOXEL_AXIS_EPSILON ? (local_dir_raw.z >= 0.0 ? SUBVOXEL_AXIS_EPSILON : -SUBVOXEL_AXIS_EPSILON) : local_dir_raw.z
    );

    float3 grid_origin = local_origin * 16.0;
    float3 grid_dir = local_dir * 16.0;
    float3 inv_dir = 1.0 / grid_dir;

    float3 box_t0 = (float3(0.0) - grid_origin) * inv_dir;
    float3 box_t1 = (float3(16.0) - grid_origin) * inv_dir;
    float3 box_tmin = min(box_t0, box_t1);
    float3 box_tmax = max(box_t0, box_t1);
    float t_enter = max(max(box_tmin.x, box_tmin.y), box_tmin.z);
    float t_exit = min(min(box_tmax.x, box_tmax.y), box_tmax.z);
    float t_start = max(t_enter, t_min);
    float t_limit = min(t_exit, t_best);
    if (t_start >= t_limit) return false;

    float3 step_sign = float3(
        grid_dir.x >= 0.0 ? 1.0 : -1.0,
        grid_dir.y >= 0.0 ? 1.0 : -1.0,
        grid_dir.z >= 0.0 ? 1.0 : -1.0
    );
    float3 step_pos = step_sign * 0.5 + 0.5;
    float3 t_delta = abs(inv_dir);

    float t = t_start;
    float3 pos = grid_origin + grid_dir * (t + SUBVOXEL_STEP_EPSILON);
    int3 cell = clamp(int3(floor(pos)), int3(0), int3(15));
    float3 t_axis = (float3(cell) + step_pos - grid_origin) * inv_dir;
    int entry_axis = -1;
    if (t_enter > t_min) {
        entry_axis = box_tmin.x > box_tmin.y
            ? (box_tmin.x > box_tmin.z ? 0 : 2)
            : (box_tmin.y > box_tmin.z ? 1 : 2);
    }

    uint alpha_threshold = any_hit ? 8u : SUBVOXEL_ALPHA_OPAQUE;

    [loop]
    for (uint step = 0u; step < SUBVOXEL_DDA_MAX_STEPS && t < t_limit; step++) {
        int3 coarse_cell = cell >> 2;
        if (!subvoxel_is_coarse_occupied(slot.header, coarse_cell)) {
            float3 coarse_bound = float3((coarse_cell + int3(step_pos)) << 2);
            float3 t_coarse = (coarse_bound - grid_origin) * inv_dir;
            int adv = t_coarse.x < t_coarse.y
                ? (t_coarse.x < t_coarse.z ? 0 : 2)
                : (t_coarse.y < t_coarse.z ? 1 : 2);
            t = t_coarse[adv];
            if (t >= t_limit) break;
            entry_axis = adv;
            pos = grid_origin + grid_dir * (t + SUBVOXEL_STEP_EPSILON);
            cell = clamp(int3(floor(pos)), int3(0), int3(15));
            t_axis = (float3(cell) + step_pos - grid_origin) * inv_dir;
            continue;
        }

        uint linear_index = uint(cell.x) | (uint(cell.z) << 4u) | (uint(cell.y) << 8u);
        if (subvoxel_is_occupied(slot, linear_index)) {
            uint alpha = subvoxel_read_alpha4(slot, linear_index);
            if (alpha >= alpha_threshold) {
                float t_hit = entry_axis < 0 ? t_start : t;
                if (t_hit >= t_best) return false;
                if (any_hit) return true;

                float3 local_normal = float3(0.0);
                if (entry_axis < 0) {
                    float3 mag = abs(grid_dir);
                    uint dom = mag.x > mag.y ? (mag.x > mag.z ? 0u : 2u) : (mag.y > mag.z ? 1u : 2u);
                    local_normal[dom] = -step_sign[dom];
                } else {
                    local_normal[entry_axis] = -step_sign[entry_axis];
                }
                t_best = t_hit;
                hit_normal = subvoxel_rotate_vector_yaw(local_normal, rotation_yaw & 3u);
                hit_color = unpack_rgb565_srgb_to_linear(subvoxel_read_color_rgb565(slot, linear_index));
                return true;
            }
        }

        int adv = t_axis.x < t_axis.y
            ? (t_axis.x < t_axis.z ? 0 : 2)
            : (t_axis.y < t_axis.z ? 1 : 2);
        t = t_axis[adv];
        t_axis[adv] += t_delta[adv];
        cell[adv] += int(step_sign[adv]);
        entry_axis = adv;
        if (cell[adv] < 0 || cell[adv] >= 16) break;
    }
    return false;
}

bool subvoxel_dda_translucent_accumulate(
    SubvoxelSlotGpu* slot,
    int3 world_voxel,
    uint rotation_yaw,
    float3 ray_origin,
    float3 ray_direction,
    float t_min,
    float t_limit,
    out float3 accum_color,
    out float accum_alpha,
    out float3 first_hit_normal,
    out float first_hit_t
) {
    accum_color = float3(0.0);
    accum_alpha = 0.0;
    first_hit_normal = float3(0.0, 1.0, 0.0);
    first_hit_t = t_limit;
    if (slot.header.occupied_count == 0u) return false;

    uint inverse_rotation = (4u - (rotation_yaw & 3u)) & 3u;
    float3 voxel_origin = ray_origin - float3(world_voxel);
    float3 local_origin = rotate_vertex_yaw(voxel_origin, inverse_rotation);
    float3 local_dir_raw = rotate_vertex_yaw(voxel_origin + ray_direction, inverse_rotation) - local_origin;

    float3 local_dir = float3(
        abs(local_dir_raw.x) < SUBVOXEL_AXIS_EPSILON ? (local_dir_raw.x >= 0.0 ? SUBVOXEL_AXIS_EPSILON : -SUBVOXEL_AXIS_EPSILON) : local_dir_raw.x,
        abs(local_dir_raw.y) < SUBVOXEL_AXIS_EPSILON ? (local_dir_raw.y >= 0.0 ? SUBVOXEL_AXIS_EPSILON : -SUBVOXEL_AXIS_EPSILON) : local_dir_raw.y,
        abs(local_dir_raw.z) < SUBVOXEL_AXIS_EPSILON ? (local_dir_raw.z >= 0.0 ? SUBVOXEL_AXIS_EPSILON : -SUBVOXEL_AXIS_EPSILON) : local_dir_raw.z
    );

    float3 grid_origin = local_origin * 16.0;
    float3 grid_dir = local_dir * 16.0;
    float3 inv_dir = 1.0 / grid_dir;

    float3 box_t0 = (float3(0.0) - grid_origin) * inv_dir;
    float3 box_t1 = (float3(16.0) - grid_origin) * inv_dir;
    float3 box_tmin = min(box_t0, box_t1);
    float3 box_tmax = max(box_t0, box_t1);
    float t_enter = max(max(box_tmin.x, box_tmin.y), box_tmin.z);
    float t_exit = min(min(box_tmax.x, box_tmax.y), box_tmax.z);
    float t_start = max(t_enter, t_min);
    float t_end = min(t_exit, t_limit);
    if (t_start >= t_end) return false;

    float3 step_sign = float3(
        grid_dir.x >= 0.0 ? 1.0 : -1.0,
        grid_dir.y >= 0.0 ? 1.0 : -1.0,
        grid_dir.z >= 0.0 ? 1.0 : -1.0
    );
    float3 step_pos = step_sign * 0.5 + 0.5;
    float3 t_delta = abs(inv_dir);

    float t = t_start;
    float3 pos = grid_origin + grid_dir * (t + SUBVOXEL_STEP_EPSILON);
    int3 cell = clamp(int3(floor(pos)), int3(0), int3(15));
    float3 t_axis = (float3(cell) + step_pos - grid_origin) * inv_dir;
    int entry_axis = -1;
    if (t_enter > t_min) {
        entry_axis = box_tmin.x > box_tmin.y
            ? (box_tmin.x > box_tmin.z ? 0 : 2)
            : (box_tmin.y > box_tmin.z ? 1 : 2);
    }

    float transmittance = 1.0;
    bool hit_any = false;

    [loop]
    for (uint step = 0u; step < SUBVOXEL_DDA_MAX_STEPS && t < t_end; step++) {
        int3 coarse_cell = cell >> 2;
        if (!subvoxel_is_coarse_occupied(slot.header, coarse_cell)) {
            float3 coarse_bound = float3((coarse_cell + int3(step_pos)) << 2);
            float3 t_coarse = (coarse_bound - grid_origin) * inv_dir;
            int adv = t_coarse.x < t_coarse.y
                ? (t_coarse.x < t_coarse.z ? 0 : 2)
                : (t_coarse.y < t_coarse.z ? 1 : 2);
            t = t_coarse[adv];
            if (t >= t_end) break;
            entry_axis = adv;
            pos = grid_origin + grid_dir * (t + SUBVOXEL_STEP_EPSILON);
            cell = clamp(int3(floor(pos)), int3(0), int3(15));
            t_axis = (float3(cell) + step_pos - grid_origin) * inv_dir;
            continue;
        }

        uint linear_index = uint(cell.x) | (uint(cell.z) << 4u) | (uint(cell.y) << 8u);
        if (subvoxel_is_occupied(slot, linear_index)) {
            uint alpha = subvoxel_read_alpha4(slot, linear_index);
            if (alpha >= 1u && alpha < SUBVOXEL_ALPHA_OPAQUE) {
                float t_hit = entry_axis < 0 ? t_start : t;
                if (t_hit < t_end) {
                    if (!hit_any) {
                        hit_any = true;
                        first_hit_t = t_hit;
                        float3 local_normal = float3(0.0);
                        if (entry_axis < 0) {
                            float3 mag = abs(grid_dir);
                            uint dom = mag.x > mag.y ? (mag.x > mag.z ? 0u : 2u) : (mag.y > mag.z ? 1u : 2u);
                            local_normal[dom] = -step_sign[dom];
                        } else {
                            local_normal[entry_axis] = -step_sign[entry_axis];
                        }
                        first_hit_normal = subvoxel_rotate_vector_yaw(local_normal, rotation_yaw & 3u);
                    }
                    float src_alpha = float(alpha) / 15.0;
                    float3 rgb = unpack_rgb565_srgb_to_linear(subvoxel_read_color_rgb565(slot, linear_index));
                    accum_color += transmittance * src_alpha * rgb;
                    transmittance *= (1.0 - src_alpha);
                    if (transmittance < 0.02) break;
                }
            }
        }

        int adv = t_axis.x < t_axis.y
            ? (t_axis.x < t_axis.z ? 0 : 2)
            : (t_axis.y < t_axis.z ? 1 : 2);
        t = t_axis[adv];
        t_axis[adv] += t_delta[adv];
        cell[adv] += int(step_sign[adv]);
        entry_axis = adv;
        if (cell[adv] < 0 || cell[adv] >= 16) break;
    }

    accum_alpha = 1.0 - transmittance;
    return hit_any;
}
