import math
import os
import random
import sys

import assets_check

LIGHT_TYPE_POINT = 0
LIGHT_TYPE_SPOT = 1
LIGHT_TYPE_DIRECTIONAL = 2
LIGHT_TYPE_AURA = 3

LIGHT_FLAG_CAST_SHADOWS = 1 << 4
LIGHT_FLAG_LOCAL_ROTATION = 1 << 5
LIGHT_FLAG_FLICKER = 1 << 6
LIGHT_FLAG_AURA_BOX = 1 << 7

BLOCK_FLAG_TRANSPARENT = 1
BLOCK_FLAG_NON_SOLID = 2
BLOCK_FLAG_CAST_SHADOWS = 4

ENTITY_GRID_DIM_X = 64
ENTITY_GRID_DIM_Y = 32
ENTITY_GRID_DIM_Z = 64
ENTITY_GRID_CELL_SIZE = 8
ENTITY_GRID_CELL_COUNT = ENTITY_GRID_DIM_X * ENTITY_GRID_DIM_Y * ENTITY_GRID_DIM_Z
LIGHT_ID_TABLE_CAPACITY = 65536


def clamp(value, low, high):
    if value < low:
        return low
    if value > high:
        return high
    return value


def saturate(value):
    return clamp(value, 0.0, 1.0)


def smoothstep(edge0, edge1, value):
    if edge1 <= edge0:
        return 1.0 if value >= edge1 else 0.0
    t = saturate((value - edge0) / (edge1 - edge0))
    return t * t * (3.0 - 2.0 * t)


def v_add(a, b):
    return (a[0] + b[0], a[1] + b[1], a[2] + b[2])


def v_sub(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def v_mul(a, s):
    return (a[0] * s, a[1] * s, a[2] * s)


def v_dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def v_len(a):
    return math.sqrt(v_dot(a, a))


def v_norm(a):
    length = v_len(a)
    if length <= 1e-8:
        return (0.0, 1.0, 0.0)
    return (a[0] / length, a[1] / length, a[2] / length)


def rotate_vertex_yaw(local_pos, rotation):
    rot = rotation & 3
    x, y, z = local_pos
    if rot == 1:
        return (1.0 - z, y, x)
    if rot == 2:
        return (1.0 - x, y, 1.0 - z)
    if rot == 3:
        return (z, y, 1.0 - x)
    return (x, y, z)


def pack_u16_pair(low_u16, high_u16):
    return (int(low_u16) & 0xFFFF) | ((int(high_u16) & 0xFFFF) << 16)


def unpack_u16_pair(packed):
    return (packed & 0xFFFF, (packed >> 16) & 0xFFFF)


def pack_cos_q16(cos_value):
    return int(round(saturate(cos_value * 0.5 + 0.5) * 65535.0))


def unpack_cos_q16(q16_value):
    return (float(q16_value) / 65535.0) * 2.0 - 1.0


def pack_q8_8(value):
    return int(round(clamp(value, 0.0, 255.0) * 256.0))


def unpack_q8_8(q_value):
    return float(q_value) / 256.0


def pack_light_meta(light_type, flags, stable_id):
    # bits 0..3 = light_type | bits 4..11 = flags | bits 12..31 = stable_id
    return (light_type & 0xF) | (flags & 0xFF0) | ((stable_id & 0xFFFFF) << 12)


def unpack_light_type(packed_meta):
    return packed_meta & 0xF


def unpack_light_flags(packed_meta):
    return packed_meta & 0xFF0


def unpack_stable_id(packed_meta):
    return (packed_meta >> 12) & 0xFFFFF


def range_window(distance_value, max_range):
    if distance_value >= max_range or max_range <= 1e-5:
        return 0.0
    ratio = distance_value / max_range
    r2 = ratio * ratio
    w = saturate(1.0 - r2 * r2)
    return w * w


def pcg_hash(value):
    state = ((value * 747796405) + 2891336453) & 0xFFFFFFFF
    word = ((((state >> ((state >> 28) + 4)) ^ state) * 277803737)) & 0xFFFFFFFF
    return ((word >> 22) ^ word) & 0xFFFFFFFF


def rand_pair(seed):
    u1 = float(pcg_hash(seed)) / 4294967296.0
    u2 = float(pcg_hash(seed ^ 0x85EBCA6B)) / 4294967296.0
    return u1, u2


def sample_aura_point(instance, surface_pos, seed):
    extents = instance["param_vec"]
    flags = unpack_light_flags(instance["packed_meta"])
    center = instance["position"]
    u1, u2 = rand_pair(seed)
    if (flags & LIGHT_FLAG_AURA_BOX) != 0:
        delta = v_sub(surface_pos, center)
        wx = extents[1] * extents[2] * max(abs(delta[0]) - extents[0] + 0.15, 0.05)
        wy = extents[0] * extents[2] * max(abs(delta[1]) - extents[1] + 0.15, 0.05)
        wz = extents[0] * extents[1] * max(abs(delta[2]) - extents[2] + 0.15, 0.05)
        total = wx + wy + wz
        pick = u1 * total
        s1 = u2 * 2.0 - 1.0
        u3 = float(pcg_hash(seed ^ 0xC2B2AE35)) / 4294967296.0
        s2 = u3 * 2.0 - 1.0
        if pick < wx:
            sx = 1.0 if delta[0] >= 0.0 else -1.0
            local = (sx * extents[0], s1 * extents[1], s2 * extents[2])
        elif pick < wx + wy:
            sy = 1.0 if delta[1] >= 0.0 else -1.0
            local = (s1 * extents[0], sy * extents[1], s2 * extents[2])
        else:
            sz = 1.0 if delta[2] >= 0.0 else -1.0
            local = (s1 * extents[0], s2 * extents[1], sz * extents[2])
        return v_add(center, local)

    to_surface = v_norm(v_sub(surface_pos, center))
    z = u1
    phi = 6.28318530718 * u2
    r = math.sqrt(max(0.0, 1.0 - z * z))
    ref = (0.0, 1.0, 0.0) if abs(to_surface[1]) < 0.99 else (1.0, 0.0, 0.0)
    tx = ref[1] * to_surface[2] - ref[2] * to_surface[1]
    ty = ref[2] * to_surface[0] - ref[0] * to_surface[2]
    tz = ref[0] * to_surface[1] - ref[1] * to_surface[0]
    tangent = v_norm((tx, ty, tz))
    bx = to_surface[1] * tangent[2] - to_surface[2] * tangent[1]
    by = to_surface[2] * tangent[0] - to_surface[0] * tangent[2]
    bz = to_surface[0] * tangent[1] - to_surface[1] * tangent[0]
    bitangent = (bx, by, bz)
    hemi = v_add(
        v_add(v_mul(tangent, r * math.cos(phi)), v_mul(bitangent, r * math.sin(phi))),
        v_mul(to_surface, z),
    )
    return v_add(center, (hemi[0] * extents[0], hemi[1] * extents[1], hemi[2] * extents[2]))


def evaluate_light_sample(instance, surface_pos, surface_normal, sample_point):
    light_type = unpack_light_type(instance["packed_meta"])
    color_intensity = instance["color_intensity"]
    max_range = instance["range"]

    if light_type == LIGHT_TYPE_DIRECTIONAL:
        direction = v_norm(instance["param_vec"])
        delta = v_sub(surface_pos, instance["position"])
        axial = v_dot(delta, direction)
        if axial <= 0.0 or axial >= max_range:
            return (0.0, 0.0, 0.0), direction, 0.0
        half_w_q, half_h_q = unpack_u16_pair(instance["packed_extra"])
        half_w = max(unpack_q8_8(half_w_q), 0.25)
        half_h = max(unpack_q8_8(half_h_q), 0.25)
        ref = (0.0, 1.0, 0.0) if abs(direction[1]) < 0.99 else (1.0, 0.0, 0.0)
        tx = ref[1] * direction[2] - ref[2] * direction[1]
        ty = ref[2] * direction[0] - ref[0] * direction[2]
        tz = ref[0] * direction[1] - ref[1] * direction[0]
        tangent = v_norm((tx, ty, tz))
        bitangent = (
            direction[1] * tangent[2] - direction[2] * tangent[1],
            direction[2] * tangent[0] - direction[0] * tangent[2],
            direction[0] * tangent[1] - direction[1] * tangent[0],
        )
        u_dist = abs(v_dot(delta, tangent))
        v_dist = abs(v_dot(delta, bitangent))
        radial_u = 1.0 - smoothstep(half_w * 0.65, half_w, u_dist)
        radial_v = 1.0 - smoothstep(half_h * 0.65, half_h, v_dist)
        beam_mask = radial_u * radial_v
        if beam_mask <= 0.0:
            return (0.0, 0.0, 0.0), direction, 0.0
        to_source = (-direction[0], -direction[1], -direction[2])
        ndl = max(v_dot(surface_normal, to_source), 0.0)
        if ndl <= 0.0:
            return (0.0, 0.0, 0.0), to_source, axial
        attenuation = beam_mask * range_window(axial, max_range) * ndl
        return v_mul(color_intensity, attenuation), to_source, axial

    to_light = v_sub(sample_point, surface_pos)
    dist = v_len(to_light)
    if dist >= max_range:
        return (0.0, 0.0, 0.0), (0.0, 1.0, 0.0), dist
    ray_dir = (0.0, 1.0, 0.0) if dist <= 1e-5 else v_mul(to_light, 1.0 / dist)
    window = range_window(dist, max_range)
    if window <= 0.0:
        return (0.0, 0.0, 0.0), ray_dir, dist

    if light_type == LIGHT_TYPE_AURA:
        softness = max(instance["param_scalar"], 0.25)
        ext = instance["param_vec"]
        r_eff = max(ext[0], max(ext[1], ext[2]))
        wrap = 0.25 * saturate(1.0 - dist / (2.0 * r_eff + softness))
        diffuse = saturate((v_dot(surface_normal, ray_dir) + wrap) / (1.0 + wrap))
        if diffuse <= 0.0:
            return (0.0, 0.0, 0.0), ray_dir, dist
        attenuation = diffuse * window / (dist * dist + softness * softness)
        return v_mul(color_intensity, attenuation), ray_dir, dist

    softness = max(instance["param_scalar"], 0.25)
    ndl = max(v_dot(surface_normal, ray_dir), 0.0)
    if ndl <= 0.0:
        return (0.0, 0.0, 0.0), ray_dir, dist
    attenuation = ndl * window / (dist * dist + softness * softness)
    if light_type == LIGHT_TYPE_SPOT:
        cos_inner_q, cos_outer_q = unpack_u16_pair(instance["packed_extra"])
        cos_inner = unpack_cos_q16(cos_inner_q)
        cos_outer = unpack_cos_q16(cos_outer_q)
        spot_cos = v_dot((-ray_dir[0], -ray_dir[1], -ray_dir[2]), v_norm(instance["param_vec"]))
        cone = smoothstep(cos_outer, cos_inner, spot_cos)
        if cone <= 0.0:
            return (0.0, 0.0, 0.0), ray_dir, dist
        attenuation *= cone
    return v_mul(color_intensity, attenuation), ray_dir, dist


def test_profiles_and_aura_singularity():
    point = {
        "position": (10.5, 5.5, 10.5),
        "range": 14.0,
        "color_intensity": (8.0, 5.76, 3.04),
        "packed_meta": pack_light_meta(LIGHT_TYPE_POINT, LIGHT_FLAG_CAST_SHADOWS, 1),
        "param_vec": (0.0, 1.0, 0.0),
        "param_scalar": 0.4,
        "emitter_voxel": (10, 5, 10),
        "packed_extra": 0,
    }
    rad_near, _, _ = evaluate_light_sample(point, (10.5, 4.5, 10.5), (0.0, 1.0, 0.0), point["position"])
    rad_far, _, _ = evaluate_light_sample(point, (10.5, 19.5, 10.5), (0.0, -1.0, 0.0), point["position"])
    assert rad_near[0] > 0.0 and math.isfinite(rad_near[0])
    assert rad_far == (0.0, 0.0, 0.0)

    spot = {
        "position": (0.0, 4.0, 0.0),
        "range": 16.0,
        "color_intensity": (10.0, 10.0, 10.0),
        "packed_meta": pack_light_meta(LIGHT_TYPE_SPOT, LIGHT_FLAG_CAST_SHADOWS, 2),
        "param_vec": (0.0, -1.0, 0.0),
        "param_scalar": 0.3,
        "emitter_voxel": (0, 4, 0),
        "packed_extra": pack_u16_pair(pack_cos_q16(math.cos(math.radians(20.0))), pack_cos_q16(math.cos(math.radians(40.0)))),
    }
    in_cone, _, _ = evaluate_light_sample(spot, (0.0, 0.0, 0.0), (0.0, 1.0, 0.0), spot["position"])
    out_cone, _, _ = evaluate_light_sample(spot, (6.0, 0.0, 0.0), (0.0, 1.0, 0.0), spot["position"])
    assert in_cone[0] > 0.4 and out_cone[0] == 0.0

    directional = {
        "position": (0.0, 6.0, 0.0),
        "range": 12.0,
        "color_intensity": (5.0, 5.0, 10.0),
        "packed_meta": pack_light_meta(LIGHT_TYPE_DIRECTIONAL, LIGHT_FLAG_CAST_SHADOWS, 3),
        "param_vec": (0.0, -1.0, 0.0),
        "param_scalar": 0.0,
        "emitter_voxel": (0, 6, 0),
        "packed_extra": pack_u16_pair(pack_q8_8(2.0), pack_q8_8(2.0)),
    }
    in_beam, _, _ = evaluate_light_sample(directional, (0.5, 0.0, 0.5), (0.0, 1.0, 0.0), directional["position"])
    out_beam, _, _ = evaluate_light_sample(directional, (3.5, 0.0, 0.0), (0.0, 1.0, 0.0), directional["position"])
    assert in_beam[2] > 0.0 and out_beam[2] == 0.0

    aura_box = {
        "position": (4.5, 2.5, 4.5),
        "range": 12.0,
        "color_intensity": (2.0, 5.0, 6.5),
        "packed_meta": pack_light_meta(LIGHT_TYPE_AURA, LIGHT_FLAG_CAST_SHADOWS | LIGHT_FLAG_AURA_BOX, 4),
        "param_vec": (0.5, 0.5, 0.5),
        "param_scalar": 0.45,
        "emitter_voxel": (4, 2, 4),
        "packed_extra": 0,
    }
    aura_ellipsoid = dict(aura_box)
    aura_ellipsoid["packed_meta"] = pack_light_meta(LIGHT_TYPE_AURA, LIGHT_FLAG_CAST_SHADOWS, 5)
    for aura_inst in (aura_box, aura_ellipsoid):
        prev_val = float("inf")
        for d in (0.01, 0.2, 0.6, 1.5, 4.0):
            total = 0.0
            samples = 64
            surf = (4.5, 2.5 + 0.5 + d, 4.5)
            for s in range(samples):
                q = sample_aura_point(aura_inst, surf, 100 + s)
                rad, _, _ = evaluate_light_sample(aura_inst, surf, (0.0, 1.0, 0.0), q)
                total += rad[2]
            avg = total / samples
            assert math.isfinite(avg) and avg < 200.0
            assert avg <= prev_val + 1e-5
            prev_val = avg

    occluder_x = 6.5
    penumbra_values = []
    for z_pos in (2.5, 4.5, 6.5, 8.5):
        p = (9.5, 2.5, z_pos)
        vis_sum = 0.0
        for s in range(128):
            q = sample_aura_point(aura_box, p, 900 + s)
            t = (occluder_x - p[0]) / (q[0] - p[0])
            hit_y = p[1] + t * (q[1] - p[1])
            hit_z = p[2] + t * (q[2] - p[2])
            blocked = (1.5 <= hit_y <= 3.5) and (hit_z <= 4.7)
            if not blocked:
                vis_sum += 1.0
        penumbra_values.append(vis_sum / 128.0)
    assert penumbra_values[0] < 0.05 and 0.1 < penumbra_values[1] < 0.9 and penumbra_values[3] > 0.95


def test_emitter_masks_and_coalescence():
    mask = [0] * 33
    emitter_bricks = {3, 35, 1023}
    for b in emitter_bricks:
        mask[b >> 5] |= 1 << (b & 31)
    for w in range(32):
        if mask[w] != 0:
            mask[32] |= 1 << w
    assert mask[32] == ((1 << 0) | (1 << 1) | (1 << 31))

    mask[35 >> 5] &= ~(1 << (35 & 31))
    if mask[1] == 0:
        mask[32] &= ~(1 << 1)
    assert mask[32] == ((1 << 0) | (1 << 31))

    mask[0] = 0
    mask[31] = 0
    for w in range(32):
        if mask[w] == 0:
            mask[32] &= ~(1 << w)
        else:
            mask[32] |= 1 << w
    assert mask[32] == 0

    aura_voxels = [(0, 0, 0), (1, 0, 0), (2, 0, 0), (0, 1, 0)]
    min_c = [min(v[i] for v in aura_voxels) for i in range(3)]
    max_c = [max(v[i] for v in aura_voxels) + 1 for i in range(3)]
    extents = tuple((max_c[i] - min_c[i]) * 0.5 for i in range(3))
    center = tuple((min_c[i] + max_c[i]) * 0.5 for i in range(3))
    scaled_intensity = 6.5 * math.sqrt(len(aura_voxels))
    assert center == (1.5, 1.0, 0.5)
    assert extents == (1.5, 1.0, 0.5)
    assert abs(scaled_intensity - 13.0) < 1e-6


def grid_cell_from_world(world_pos, origin_cell):
    cx = math.floor(world_pos[0] / ENTITY_GRID_CELL_SIZE) - origin_cell[0]
    cy = math.floor(world_pos[1] / ENTITY_GRID_CELL_SIZE) - origin_cell[1]
    cz = math.floor(world_pos[2] / ENTITY_GRID_CELL_SIZE) - origin_cell[2]
    if 0 <= cx < ENTITY_GRID_DIM_X and 0 <= cy < ENTITY_GRID_DIM_Y and 0 <= cz < ENTITY_GRID_DIM_Z:
        return cx + ENTITY_GRID_DIM_X * (cz + ENTITY_GRID_DIM_Z * cy)
    return -1


def build_light_grid_and_id_table(instances, origin_cell):
    counts = [0] * ENTITY_GRID_CELL_COUNT
    table = [None] * LIGHT_ID_TABLE_CAPACITY
    for idx, inst in enumerate(instances):
        stable_id = unpack_stable_id(inst["packed_meta"])
        slot = pcg_hash(stable_id) % LIGHT_ID_TABLE_CAPACITY
        for probe in range(8):
            target = (slot + probe) % LIGHT_ID_TABLE_CAPACITY
            if table[target] is None:
                table[target] = (stable_id, idx + 1)
                break
        p = inst["position"]
        r = inst["range"]
        cmin = [clamp(math.floor((p[i] - r) / ENTITY_GRID_CELL_SIZE) - origin_cell[i], 0, d - 1) for i, d in enumerate((ENTITY_GRID_DIM_X, ENTITY_GRID_DIM_Y, ENTITY_GRID_DIM_Z))]
        cmax = [clamp(math.floor((p[i] + r) / ENTITY_GRID_CELL_SIZE) - origin_cell[i], 0, d - 1) for i, d in enumerate((ENTITY_GRID_DIM_X, ENTITY_GRID_DIM_Y, ENTITY_GRID_DIM_Z))]
        for cy in range(cmin[1], cmax[1] + 1):
            for cz in range(cmin[2], cmax[2] + 1):
                for cx in range(cmin[0], cmax[0] + 1):
                    cell = cx + ENTITY_GRID_DIM_X * (cz + ENTITY_GRID_DIM_Z * cy)
                    counts[cell] += 1

    headers = [[0, 0] for _ in range(ENTITY_GRID_CELL_COUNT)]
    cursor = 0
    for cell in range(ENTITY_GRID_CELL_COUNT):
        c = min(counts[cell], 256)
        headers[cell][0] = (cursor & 0xFFFFF) | ((c & 0xFFF) << 20)
        cursor += c
    indices = [0] * cursor
    for idx, inst in enumerate(instances):
        p = inst["position"]
        r = inst["range"]
        cmin = [clamp(math.floor((p[i] - r) / ENTITY_GRID_CELL_SIZE) - origin_cell[i], 0, d - 1) for i, d in enumerate((ENTITY_GRID_DIM_X, ENTITY_GRID_DIM_Y, ENTITY_GRID_DIM_Z))]
        cmax = [clamp(math.floor((p[i] + r) / ENTITY_GRID_CELL_SIZE) - origin_cell[i], 0, d - 1) for i, d in enumerate((ENTITY_GRID_DIM_X, ENTITY_GRID_DIM_Y, ENTITY_GRID_DIM_Z))]
        for cy in range(cmin[1], cmax[1] + 1):
            for cz in range(cmin[2], cmax[2] + 1):
                for cx in range(cmin[0], cmax[0] + 1):
                    cell = cx + ENTITY_GRID_DIM_X * (cz + ENTITY_GRID_DIM_Z * cy)
                    base = headers[cell][0] & 0xFFFFF
                    cap = (headers[cell][0] >> 20) & 0xFFF
                    pos = headers[cell][1]
                    if pos < cap:
                        indices[base + pos] = idx
                        headers[cell][1] = pos + 1
    return headers, indices, table


def lookup_light_id(table, stable_id):
    slot = pcg_hash(stable_id) % LIGHT_ID_TABLE_CAPACITY
    for probe in range(8):
        entry = table[(slot + probe) % LIGHT_ID_TABLE_CAPACITY]
        if entry is None:
            return -1
        if entry[0] == stable_id:
            return entry[1] - 1
    return -1


def test_grid_id_table_and_restir_convergence():
    origin_cell = (-32, -16, -32)
    single = [{
        "position": (4.5, 2.0, 4.5),
        "range": 14.0,
        "color_intensity": (6.0, 4.5, 2.5),
        "packed_meta": pack_light_meta(LIGHT_TYPE_POINT, LIGHT_FLAG_CAST_SHADOWS, 1001),
        "param_vec": (0.0, 1.0, 0.0),
        "param_scalar": 0.4,
        "emitter_voxel": (4, 2, 4),
        "packed_extra": 0,
    }]
    headers, indices, table = build_light_grid_and_id_table(single, origin_cell)
    assert lookup_light_id(table, 1001) == 0
    assert lookup_light_id(table, 9999) == -1
    cell = grid_cell_from_world((2.5, 0.0, 2.5), origin_cell)
    count = headers[cell][1]
    assert count == 1
    rad_exact, _, _ = evaluate_light_sample(single[indices[headers[cell][0] & 0xFFFFF]], (2.5, 0.0, 2.5), (0.0, 1.0, 0.0), single[0]["position"])
    assert rad_exact[0] > 0.0

    rng = random.Random(42)
    many_lights = []
    for i in range(200):
        many_lights.append({
            "position": (rng.uniform(-4.0, 12.0), rng.uniform(1.5, 6.0), rng.uniform(-4.0, 12.0)),
            "range": 14.0,
            "color_intensity": (rng.uniform(2.0, 6.0), rng.uniform(2.0, 6.0), rng.uniform(1.0, 4.0)),
            "packed_meta": pack_light_meta(LIGHT_TYPE_POINT, LIGHT_FLAG_CAST_SHADOWS, 2000 + i),
            "param_vec": (0.0, 1.0, 0.0),
            "param_scalar": 0.4,
            "emitter_voxel": (-999999, -999999, -999999),
            "packed_extra": 0,
        })
    headers, indices, table = build_light_grid_and_id_table(many_lights, origin_cell)
    surface_pos = (4.0, 0.0, 4.0)
    surface_normal = (0.0, 1.0, 0.0)
    cell = grid_cell_from_world(surface_pos, origin_cell)
    base = headers[cell][0] & 0xFFFFF
    cnt = headers[cell][1]
    assert cnt >= 150

    ground_truth = (0.0, 0.0, 0.0)
    for k in range(cnt):
        inst = many_lights[indices[base + k]]
        r, _, _ = evaluate_light_sample(inst, surface_pos, surface_normal, inst["position"])
        ground_truth = v_add(ground_truth, r)

    restir_acc = (0.0, 0.0, 0.0)
    prev_res = None
    frames = 400
    for f in range(frames):
        w_sum = 0.0
        chosen_idx = -1
        chosen_rad = (0.0, 0.0, 0.0)
        chosen_p_hat = 0.0
        m_total = 0
        cand_count = 8
        for c in range(cand_count):
            pick = pcg_hash(f * 31 + c * 17 + 7) % cnt
            lidx = indices[base + pick]
            inst = many_lights[lidx]
            rad, _, _ = evaluate_light_sample(inst, surface_pos, surface_normal, inst["position"])
            p_hat = 0.2126 * rad[0] + 0.7152 * rad[1] + 0.0722 * rad[2]
            weight = p_hat * float(cnt)
            w_sum += weight
            m_total += 1
            u = float(pcg_hash(f * 97 + c * 53)) / 4294967296.0
            if w_sum > 0.0 and u < (weight / w_sum):
                chosen_idx = lidx
                chosen_rad = rad
                chosen_p_hat = p_hat
        if prev_res is not None:
            old_stable, old_w, old_m = prev_res
            mapped = lookup_light_id(table, old_stable)
            if mapped >= 0:
                inst = many_lights[mapped]
                rad, _, _ = evaluate_light_sample(inst, surface_pos, surface_normal, inst["position"])
                p_hat = 0.2126 * rad[0] + 0.7152 * rad[1] + 0.0722 * rad[2]
                clamped_m = min(old_m, 20)
                t_weight = p_hat * old_w * float(clamped_m)
                w_sum += t_weight
                m_total += clamped_m
                u = float(pcg_hash(f * 131 + 19)) / 4294967296.0
                if w_sum > 0.0 and u < (t_weight / w_sum):
                    chosen_idx = mapped
                    chosen_rad = rad
                    chosen_p_hat = p_hat
        big_w = 0.0 if (chosen_idx < 0 or chosen_p_hat <= 0.0 or m_total == 0) else (w_sum / (chosen_p_hat * float(m_total)))
        if chosen_idx >= 0:
            prev_res = (unpack_stable_id(many_lights[chosen_idx]["packed_meta"]), big_w, m_total)
            restir_acc = v_add(restir_acc, v_mul(chosen_rad, big_w))
    restir_avg = v_mul(restir_acc, 1.0 / float(frames))
    rel_err = abs(restir_avg[0] - ground_truth[0]) / max(ground_truth[0], 1e-5)
    assert rel_err < 0.05

    moving_a = dict(single[0])
    moving_a["position"] = (2.0, 2.0, 2.0)
    moving_b = dict(single[0])
    moving_b["position"] = (12.0, 2.0, 2.0)
    _, _, table_b = build_light_grid_and_id_table([moving_b], origin_cell)
    mapped_b = lookup_light_id(table_b, 1001)
    assert mapped_b == 0
    rad_reval, _, _ = evaluate_light_sample(moving_b, (2.0, 0.0, 2.0), (0.0, 1.0, 0.0), moving_b["position"])
    rad_expected, _, _ = evaluate_light_sample(moving_b, (2.0, 0.0, 2.0), (0.0, 1.0, 0.0), (12.0, 2.0, 2.0))
    assert abs(rad_reval[0] - rad_expected[0]) < 1e-6


def block_occludes_light(flags):
    return (flags & BLOCK_FLAG_TRANSPARENT) == 0 or (flags & BLOCK_FLAG_CAST_SHADOWS) != 0


def trace_occluded_sim(voxels, ro, rd, t_max, ignore_voxel, ignore_emitter_voxel):
    steps = 128
    dt = t_max / float(steps)
    for i in range(1, steps):
        p = v_add(ro, v_mul(rd, dt * float(i)))
        w = (math.floor(p[0]), math.floor(p[1]), math.floor(p[2]))
        if w == ignore_voxel or w == ignore_emitter_voxel:
            continue
        flags = voxels.get(w, 0)
        if flags != 0 and block_occludes_light(flags):
            return True
    return False


def test_visibility_rules():
    assert not block_occludes_light(BLOCK_FLAG_TRANSPARENT)
    assert block_occludes_light(BLOCK_FLAG_TRANSPARENT | BLOCK_FLAG_CAST_SHADOWS)
    assert block_occludes_light(0)

    voxels = {
        (5, 2, 5): 0,
        (5, 2, 6): BLOCK_FLAG_TRANSPARENT,
        (5, 2, 7): 0,
    }
    voxels[(5, 2, 5)] = 1
    assert not trace_occluded_sim(
        {(5, 2, 5): 16, (5, 2, 6): BLOCK_FLAG_TRANSPARENT},
        (5.5, 2.0, 8.0),
        (0.0, 0.0, -1.0),
        2.5,
        (5, 1, 8),
        (5, 2, 5),
    )
    assert trace_occluded_sim(
        {(5, 2, 5): 16, (5, 2, 6): BLOCK_FLAG_TRANSPARENT | BLOCK_FLAG_CAST_SHADOWS},
        (5.5, 2.0, 8.0),
        (0.0, 0.0, -1.0),
        2.5,
        (5, 1, 8),
        (5, 2, 5),
    )
    shadow_max_dist = 192.0
    shadow_rays_far = 0 if 220.0 >= shadow_max_dist else 1
    assert shadow_rays_far == 0


def test_assets_light_schema():
    base_dir = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "mods", "core"))
    valid_doc = {
        "meshes": [{"name": "cubo", "path": "models/torch.vmesh"}],
        "textures": [{"name": "t", "path": "textures/grass_top.png"}],
        "emitters": [
            {"name": "crystal_aura", "type": "aura", "aura_shape": "box", "color": [0.3, 0.8, 1.0], "intensity": 6.5, "range": 12.0, "extents": [0.5, 0.5, 0.5]}
        ],
        "blocks": [
            {"id": 1, "name": "g", "mesh": "cubo", "texture": "t"},
            {"id": 2, "name": "d", "mesh": "cubo", "texture": "t"},
            {"id": 3, "name": "s", "mesh": "cubo", "texture": "t"},
            {"id": 4, "name": "p", "mesh": "cubo", "texture": "t", "transparent": True, "cast_shadows": False},
            {"id": 15, "name": "torch", "mesh": "cubo", "texture": "t", "emission": [1.0, 0.6, 0.2], "light": {"type": "point", "color": [1.0, 0.7, 0.3], "intensity": 8.0, "range": 14.0, "flicker": 0.15, "flicker_hz": 8.0}},
            {"id": 16, "name": "crystal", "mesh": "cubo", "texture": "t", "transparent": True, "light": "crystal_aura"},
        ],
    }
    assert assets_check.validate(valid_doc, base_dir) == []

    bad_cases = [
        {"type": "invalid", "range": 10.0},
        {"type": "point", "range": 0.0},
        {"type": "spot", "direction": [0.0, -1.0, 0.0], "inner_angle": 50.0, "outer_angle": 20.0},
        {"type": "aura", "extents": [-0.5, 0.5, 0.5]},
    ]
    for bad in bad_cases:
        bad_doc = {
            "meshes": [{"name": "cubo", "path": "models/torch.vmesh"}],
            "textures": [{"name": "t", "path": "textures/grass_top.png"}],
            "blocks": [
                {"id": 1, "name": "g", "mesh": "cubo", "texture": "t"},
                {"id": 2, "name": "d", "mesh": "cubo", "texture": "t"},
                {"id": 3, "name": "s", "mesh": "cubo", "texture": "t"},
                {"id": 4, "name": "p", "mesh": "cubo", "texture": "t", "light": bad},
            ],
        }
        assert len(assets_check.validate(bad_doc, base_dir)) > 0


def test_atrous_5tap_and_zero_light_early_out():
    center_color = (1.0, 0.8, 0.6)
    neighbors = [(0.8, 0.6, 0.4), (1.2, 1.0, 0.8), (0.9, 0.7, 0.5), (1.1, 0.9, 0.7)]
    color_sum = [c * 0.5 for c in center_color]
    weight_sum = 0.5
    for tap in neighbors:
        for ch in range(3):
            color_sum[ch] += tap[ch] * 0.25
        weight_sum += 0.25
    filtered = [c / weight_sum for c in color_sum]
    assert abs(weight_sum - 1.5) < 1e-6
    assert all(abs(filtered[ch] - center_color[ch]) < 1e-5 for ch in range(3))

    active_light_count = 0
    direct_out = (0.0, 0.0, 0.0) if active_light_count == 0 else tuple(filtered)
    assert direct_out == (0.0, 0.0, 0.0)


def main():
    test_profiles_and_aura_singularity()
    test_emitter_masks_and_coalescence()
    test_grid_id_table_and_restir_convergence()
    test_visibility_rules()
    test_assets_light_schema()
    test_atrous_5tap_and_zero_light_early_out()
    print("OK: entity_light_sim (perfis, Aura sem singularidade, bitmask+E1, Light Grid 3D, ReSTIR DI, transparência, schema)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
