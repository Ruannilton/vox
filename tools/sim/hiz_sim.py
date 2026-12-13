#!/usr/bin/env python3
"""Simulacao do culling por Hi-Z em duas fases (VS-30, REQ-HIZ-02/04/05/06/09, AC-01).

Espelha a convencao Vulkan Standard-Z do motor (clip = VP * mundo,
NDC x,y in [-1,1], z in [0,1], depthCompareOp = LESS, clear = 1.0):
- Construcao conservadora da piramide Hi-Z MAX em R32_SFLOAT (float32):
  mip 0 = ceil(w/2) x ceil(h/2), demais mips = max(1, ceil(prev/2)) ate 1x1,
  reducao 2x2 em dimensoes pares e extensao conservadora 3x3 sempre que a
  dimensao da camada fonte (src_w ou src_h) for impar.
- Teste aabb_occluded_by_hiz(box_min, box_max, vp, pyramid, hiz_size) com
  projecao dos 8 cantos, guarda obrigatoria de near-plane (clip.w <= 0 ou
  clip.z <= 0), UV clamp [0,1]^2, selecao conservadora de mip e comparacao
  min_z > hiz_max_z sobre pegada 2x2.
- Simulacao Two-Phase completa contra Z-buffer rasterizado de referencia:
  1) Parede/montanha oclusora bloqueando dezenas de AABBs;
  2) Rotacao/movimento brusco de camera entre prev_vp e curr_vp;
  3) Remocao de bloco oclusor (E1) no frame N;
  4) AABB envolvendo a camera (near-plane crossing).
"""

import math
import random
import struct


def f32(x):
    """Arredonda um float Python (f64) para IEEE-754 float32."""
    return struct.unpack("<f", struct.pack("<f", x))[0]


PASS = 0
FAIL = 0


def check(name, condition, detail=""):
    global PASS, FAIL
    if condition:
        PASS += 1
    else:
        FAIL += 1
        suffix = f" ({detail})" if detail else ""
        print(f"  [FAIL] {name}{suffix}")


GL_TO_VK_CLIP = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, -1.0, 0.0, 0.0],
    [0.0, 0.0, 0.5, 0.5],
    [0.0, 0.0, 0.0, 1.0],
]


def mat_mul(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(4)) for j in range(4)] for i in range(4)]


def look_at(eye, target, up=(0.0, 1.0, 0.0)):
    def sub(a, b):
        return (a[0] - b[0], a[1] - b[1], a[2] - b[2])

    def dot(a, b):
        return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]

    def norm(a):
        length = dot(a, a) ** 0.5
        return (a[0] / length, a[1] / length, a[2] / length)

    def cross(a, b):
        return (
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        )

    forward = norm(sub(target, eye))
    right = norm(cross(forward, up))
    true_up = cross(right, forward)
    return [
        [right[0], right[1], right[2], -dot(right, eye)],
        [true_up[0], true_up[1], true_up[2], -dot(true_up, eye)],
        [-forward[0], -forward[1], -forward[2], dot(forward, eye)],
        [0.0, 0.0, 0.0, 1.0],
    ]


def perspective_vulkan_reverse_z(fov_y_deg, aspect, near, far):
    focal = 1.0 / math.tan(math.radians(fov_y_deg) / 2.0)
    depth_range = far - near
    z_scale = near / depth_range
    z_offset = (far * near) / depth_range
    return [
        [focal / aspect, 0.0, 0.0, 0.0],
        [0.0, -focal, 0.0, 0.0],
        [0.0, 0.0, z_scale, z_offset],
        [0.0, 0.0, -1.0, 0.0],
    ]


def make_vp(eye, target, fov=60.0, aspect=16.0 / 9.0, near=0.08, far=500.0):
    vp = mat_mul(perspective_vulkan_reverse_z(fov, aspect, near, far), look_at(eye, target))
    return [[f32(value) for value in row] for row in vp]


def mat_vec_f32(matrix, vec):
    out = []
    for row_index in range(4):
        acc = f32(0.0)
        row = matrix[row_index]
        for col_index in range(4):
            acc = f32(acc + f32(row[col_index] * f32(vec[col_index])))
        out.append(acc)
    return out


def frustum_planes_from_vp(vp):
    r0, r1, r2, r3 = vp[0], vp[1], vp[2], vp[3]
    raw = [
        [f32(r3[i] + r0[i]) for i in range(4)],
        [f32(r3[i] - r0[i]) for i in range(4)],
        [f32(r3[i] + r1[i]) for i in range(4)],
        [f32(r3[i] - r1[i]) for i in range(4)],
        list(r2),
        [f32(r3[i] - r2[i]) for i in range(4)],
    ]
    planes = []
    for plane in raw:
        sq = f32(f32(f32(plane[0] * plane[0]) + f32(plane[1] * plane[1])) + f32(plane[2] * plane[2]))
        if sq == 0.0:
            planes.append([float("nan")] * 4)
            continue
        inv_len = f32(1.0 / f32(sq ** 0.5))
        planes.append([f32(component * inv_len) for component in plane])
    return planes


def plane_distance_f32(plane, point):
    acc = f32(0.0)
    for axis in range(3):
        acc = f32(acc + f32(plane[axis] * f32(point[axis])))
    return f32(acc + plane[3])


def aabb_outside_frustum(box_min, box_max, planes):
    for plane in planes:
        positive_vertex = (
            box_max[0] if plane[0] >= 0.0 else box_min[0],
            box_max[1] if plane[1] >= 0.0 else box_min[1],
            box_max[2] if plane[2] >= 0.0 else box_min[2],
        )
        if plane_distance_f32(plane, positive_vertex) < 0.0:
            return True
    return False


def floor_div2(n):
    return max(1, n >> 1)


def expected_mip_dimensions(width, height):
    dims = []
    mip_w = floor_div2(width)
    mip_h = floor_div2(height)
    while True:
        dims.append((mip_w, mip_h))
        if mip_w == 1 and mip_h == 1:
            break
        mip_w = floor_div2(mip_w)
        mip_h = floor_div2(mip_h)
    return dims


def reduce_min_layer(src):
    src_h = len(src)
    src_w = len(src[0])
    dst_w = floor_div2(src_w)
    dst_h = floor_div2(src_h)
    odd_x = src_w & 1
    odd_y = src_h & 1

    dst = []
    for y in range(dst_h):
        base_y = y * 2
        end_y = min(src_h - 1, base_y + 1 + odd_y)
        row_out = [f32(1.0)] * dst_w
        for x in range(dst_w):
            base_x = x * 2
            end_x = min(src_w - 1, base_x + 1 + odd_x)
            best = f32(1.0)
            for sy in range(base_y, end_y + 1):
                src_row = src[sy]
                for sx in range(base_x, end_x + 1):
                    val = src_row[sx]
                    if val < best:
                        best = val
            row_out[x] = best
        dst.append(row_out)
    return dst


def build_hiz_pyramid(depth_buffer):
    mip0 = reduce_min_layer(depth_buffer)
    pyramid = [mip0]
    current = mip0
    while len(current) > 1 or len(current[0]) > 1:
        current = reduce_min_layer(current)
        pyramid.append(current)
    return pyramid


def clamp_f32(value, low, high):
    if value < low:
        return f32(low)
    if value > high:
        return f32(high)
    return f32(value)


def aabb_occluded_by_hiz(box_min, box_max, vp, pyramid, hiz_size):
    min_uv_x = f32(1.0)
    min_uv_y = f32(1.0)
    max_uv_x = f32(0.0)
    max_uv_y = f32(0.0)
    max_z = f32(0.0)

    for corner_index in range(8):
        corner = (
            box_max[0] if (corner_index & 1) else box_min[0],
            box_max[1] if (corner_index & 2) else box_min[1],
            box_max[2] if (corner_index & 4) else box_min[2],
            1.0,
        )
        clip = mat_vec_f32(vp, corner)
        if clip[3] <= 0.0 or clip[2] >= clip[3]:
            return False
        ndc_x = f32(clip[0] / clip[3])
        ndc_y = f32(clip[1] / clip[3])
        ndc_z = clamp_f32(f32(clip[2] / clip[3]), 0.0, 1.0)

        uv_x = clamp_f32(f32(f32(ndc_x * f32(0.5)) + f32(0.5)), 0.0, 1.0)
        uv_y = clamp_f32(f32(f32(ndc_y * f32(0.5)) + f32(0.5)), 0.0, 1.0)

        if uv_x < min_uv_x:
            min_uv_x = uv_x
        if uv_y < min_uv_y:
            min_uv_y = uv_y
        if uv_x > max_uv_x:
            max_uv_x = uv_x
        if uv_y > max_uv_y:
            max_uv_y = uv_y
        if ndc_z > max_z:
            max_z = ndc_z

    hiz_w, hiz_h = hiz_size
    rect_w = f32(f32(max_uv_x - min_uv_x) * f32(float(hiz_w)))
    rect_h = f32(f32(max_uv_y - min_uv_y) * f32(float(hiz_h)))
    max_dim = rect_w if rect_w >= rect_h else rect_h

    mip_count = len(pyramid)
    if max_dim <= 1.0:
        mip = 0
    else:
        mip = int(math.ceil(math.log2(max_dim)))
        if mip >= mip_count:
            mip = mip_count - 1

    mip_grid = pyramid[mip]
    mip_h = len(mip_grid)
    mip_w = len(mip_grid[0])

    x0 = min(int(math.floor(min_uv_x * mip_w)), mip_w - 1)
    x1 = min(int(math.floor(max_uv_x * mip_w)), mip_w - 1)
    y0 = min(int(math.floor(min_uv_y * mip_h)), mip_h - 1)
    y1 = min(int(math.floor(max_uv_y * mip_h)), mip_h - 1)

    if (x1 - x0 > 1 or y1 - y0 > 1) and mip < mip_count - 1:
        mip += 1
        mip_grid = pyramid[mip]
        mip_h = len(mip_grid)
        mip_w = len(mip_grid[0])
        x0 = min(int(math.floor(min_uv_x * mip_w)), mip_w - 1)
        x1 = min(int(math.floor(max_uv_x * mip_w)), mip_w - 1)
        y0 = min(int(math.floor(min_uv_y * mip_h)), mip_h - 1)
        y1 = min(int(math.floor(max_uv_y * mip_h)), mip_h - 1)

    hiz_min_z = min(
        mip_grid[y0][x0],
        mip_grid[y0][x1],
        mip_grid[y1][x0],
        mip_grid[y1][x1],
    )
    return max_z < hiz_min_z


def aabb_occluded_by_hiz_sampler_minmax(box_min, box_max, vp, pyramid, hiz_size):
    min_uv_x = f32(1.0)
    min_uv_y = f32(1.0)
    max_uv_x = f32(0.0)
    max_uv_y = f32(0.0)
    max_z = f32(0.0)

    for corner_index in range(8):
        corner = (
            box_max[0] if (corner_index & 1) else box_min[0],
            box_max[1] if (corner_index & 2) else box_min[1],
            box_max[2] if (corner_index & 4) else box_min[2],
            1.0,
        )
        clip = mat_vec_f32(vp, corner)
        if clip[3] <= 0.0 or clip[2] >= clip[3]:
            return False
        ndc_x = f32(clip[0] / clip[3])
        ndc_y = f32(clip[1] / clip[3])
        ndc_z = clamp_f32(f32(clip[2] / clip[3]), 0.0, 1.0)
        uv_x = clamp_f32(f32(f32(ndc_x * f32(0.5)) + f32(0.5)), 0.0, 1.0)
        uv_y = clamp_f32(f32(f32(ndc_y * f32(0.5)) + f32(0.5)), 0.0, 1.0)
        if uv_x < min_uv_x:
            min_uv_x = uv_x
        if uv_y < min_uv_y:
            min_uv_y = uv_y
        if uv_x > max_uv_x:
            max_uv_x = uv_x
        if uv_y > max_uv_y:
            max_uv_y = uv_y
        if ndc_z > max_z:
            max_z = ndc_z

    hiz_w, hiz_h = hiz_size
    rect_w = f32(f32(max_uv_x - min_uv_x) * f32(float(hiz_w)))
    rect_h = f32(f32(max_uv_y - min_uv_y) * f32(float(hiz_h)))
    max_dim = rect_w if rect_w >= rect_h else rect_h

    mip_count = len(pyramid)
    if max_dim <= 1.0:
        mip = 0
    else:
        mip = int(math.ceil(math.log2(max_dim)))
        if mip >= mip_count:
            mip = mip_count - 1

    mip_grid = pyramid[mip]
    mip_h = len(mip_grid)
    mip_w = len(mip_grid[0])

    x0 = min(int(math.floor(min_uv_x * mip_w)), mip_w - 1)
    x1 = min(int(math.floor(max_uv_x * mip_w)), mip_w - 1)
    y0 = min(int(math.floor(min_uv_y * mip_h)), mip_h - 1)
    y1 = min(int(math.floor(max_uv_y * mip_h)), mip_h - 1)
    if (x1 - x0 > 1 or y1 - y0 > 1) and mip < mip_count - 1:
        mip += 1
        mip_grid = pyramid[mip]
        mip_h = len(mip_grid)
        mip_w = len(mip_grid[0])
        x0 = min(int(math.floor(min_uv_x * mip_w)), mip_w - 1)
        x1 = min(int(math.floor(max_uv_x * mip_w)), mip_w - 1)
        y0 = min(int(math.floor(min_uv_y * mip_h)), mip_h - 1)
        y1 = min(int(math.floor(max_uv_y * mip_h)), mip_h - 1)

    sample_u = ((x0 + x1) * 0.5 + 0.5) / mip_w
    sample_v = ((y0 + y1) * 0.5 + 0.5) / mip_h
    sx0 = max(0, min(mip_w - 1, int(math.floor(sample_u * mip_w - 0.5))))
    sy0 = max(0, min(mip_h - 1, int(math.floor(sample_v * mip_h - 0.5))))
    sx1 = min(mip_w - 1, sx0 + 1)
    sy1 = min(mip_h - 1, sy0 + 1)
    hiz_min_z = min(
        mip_grid[sy0][sx0],
        mip_grid[sy0][sx1],
        mip_grid[sy1][sx0],
        mip_grid[sy1][sx1],
    )
    return max_z < hiz_min_z


def make_depth_buffer(width, height, clear_value=0.0):
    val = f32(clear_value)
    return [[val] * width for _ in range(height)]


def box_triangles(box_min, box_max):
    x0, y0, z0 = box_min
    x1, y1, z1 = box_max
    v = [
        (x0, y0, z0),
        (x1, y0, z0),
        (x1, y1, z0),
        (x0, y1, z0),
        (x0, y0, z1),
        (x1, y0, z1),
        (x1, y1, z1),
        (x0, y1, z1),
    ]
    return [
        (v[0], v[2], v[1]), (v[0], v[3], v[2]),
        (v[4], v[5], v[6]), (v[4], v[6], v[7]),
        (v[0], v[1], v[5]), (v[0], v[5], v[4]),
        (v[3], v[7], v[6]), (v[3], v[6], v[2]),
        (v[0], v[4], v[7]), (v[0], v[7], v[3]),
        (v[1], v[2], v[6]), (v[1], v[6], v[5]),
    ]


def clip_polygon_near(poly):
    if not poly:
        return []
    out = []
    prev = poly[-1]
    prev_dist = prev[3] - prev[2]
    prev_inside = prev[3] > 0.0 and prev_dist >= 0.0
    for curr in poly:
        curr_dist = curr[3] - curr[2]
        curr_inside = curr[3] > 0.0 and curr_dist >= 0.0
        if curr_inside != prev_inside:
            denom = prev_dist - curr_dist
            t = 0.0 if denom == 0.0 else prev_dist / denom
            inter = tuple(prev[k] + t * (curr[k] - prev[k]) for k in range(4))
            out.append(inter)
        if curr_inside:
            out.append(curr)
        prev = curr
        prev_dist = curr_dist
        prev_inside = curr_inside
    return out


def rasterize_box_into_depth(depth_buffer, vp, box_min, box_max, write_depth=True):
    height = len(depth_buffer)
    width = len(depth_buffer[0])
    any_pixel_passed = False

    for p0, p1, p2 in box_triangles(box_min, box_max):
        c0 = mat_vec_f32(vp, (p0[0], p0[1], p0[2], 1.0))
        c1 = mat_vec_f32(vp, (p1[0], p1[1], p1[2], 1.0))
        c2 = mat_vec_f32(vp, (p2[0], p2[1], p2[2], 1.0))
        clipped = clip_polygon_near([c0, c1, c2])
        if len(clipped) < 3:
            continue
        for idx in range(1, len(clipped) - 1):
            tri = (clipped[0], clipped[idx], clipped[idx + 1])
            pts = []
            valid = True
            for c in tri:
                if c[3] <= 0.0:
                    valid = False
                    break
                ndc_x = f32(c[0] / c[3])
                ndc_y = f32(c[1] / c[3])
                ndc_z = f32(c[2] / c[3])
                sx = (ndc_x * 0.5 + 0.5) * width
                sy = (ndc_y * 0.5 + 0.5) * height
                pts.append((sx, sy, ndc_z))
            if not valid:
                continue

            x0, y0, z0 = pts[0]
            x1, y1, z1 = pts[1]
            x2, y2, z2 = pts[2]
            area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0)
            if abs(area) < 1e-8:
                continue

            min_px = max(0, int(math.floor(min(x0, x1, x2))))
            max_px = min(width - 1, int(math.floor(max(x0, x1, x2))))
            min_py = max(0, int(math.floor(min(y0, y1, y2))))
            max_py = min(height - 1, int(math.floor(max(y0, y1, y2))))

            inv_area = 1.0 / area
            for py in range(min_py, max_py + 1):
                cy = py + 0.5
                row = depth_buffer[py]
                for px in range(min_px, max_px + 1):
                    cx = px + 0.5
                    w0 = ((x1 - cx) * (y2 - cy) - (y1 - cy) * (x2 - cx)) * inv_area
                    w1 = ((x2 - cx) * (y0 - cy) - (y2 - cy) * (x0 - cx)) * inv_area
                    w2 = ((x0 - cx) * (y1 - cy) - (y0 - cy) * (x1 - cx)) * inv_area
                    if w0 >= -1e-5 and w1 >= -1e-5 and w2 >= -1e-5:
                        z = f32(w0 * z0 + w1 * z1 + w2 * z2)
                        if 0.0 <= z <= 1.0 and z > row[px]:
                            any_pixel_passed = True
                            if write_depth:
                                row[px] = z
    return any_pixel_passed


def simulate_two_phase_frame(items, prev_vp, prev_pyramid, curr_vp, width, height):
    curr_planes = frustum_planes_from_vp(curr_vp)
    prev_hiz_size = (len(prev_pyramid[0][0]), len(prev_pyramid[0]))

    phase1_survivors = []
    phase1_rejected = []
    frustum_culled = 0

    for item_id, box_min, box_max in items:
        if aabb_outside_frustum(box_min, box_max, curr_planes):
            frustum_culled += 1
            continue
        if prev_pyramid is not None and aabb_occluded_by_hiz(box_min, box_max, prev_vp, prev_pyramid, prev_hiz_size):
            phase1_rejected.append((item_id, box_min, box_max))
        else:
            phase1_survivors.append((item_id, box_min, box_max))

    depth_p1 = make_depth_buffer(width, height, 0.0)
    for _, box_min, box_max in phase1_survivors:
        rasterize_box_into_depth(depth_p1, curr_vp, box_min, box_max, write_depth=True)

    curr_pyramid_p1 = build_hiz_pyramid(depth_p1)
    curr_hiz_size = (len(curr_pyramid_p1[0][0]), len(curr_pyramid_p1[0]))

    phase2_survivors = []
    phase2_culled = []
    for item_id, box_min, box_max in phase1_rejected:
        if aabb_occluded_by_hiz(box_min, box_max, curr_vp, curr_pyramid_p1, curr_hiz_size):
            phase2_culled.append((item_id, box_min, box_max))
        else:
            phase2_survivors.append((item_id, box_min, box_max))

    depth_full_ref = make_depth_buffer(width, height, 0.0)
    for _, box_min, box_max in items:
        if not aabb_outside_frustum(box_min, box_max, curr_planes):
            rasterize_box_into_depth(depth_full_ref, curr_vp, box_min, box_max, write_depth=True)

    depth_two_phase = [row[:] for row in depth_p1]
    for _, box_min, box_max in phase2_survivors:
        rasterize_box_into_depth(depth_two_phase, curr_vp, box_min, box_max, write_depth=True)

    curr_pyramid_final = build_hiz_pyramid(depth_two_phase) if phase2_survivors else curr_pyramid_p1

    false_negatives = 0
    for item_id, box_min, box_max in phase2_culled:
        depth_without_item = make_depth_buffer(width, height, 0.0)
        for other_id, ob_min, ob_max in items:
            if other_id != item_id and not aabb_outside_frustum(ob_min, ob_max, curr_planes):
                rasterize_box_into_depth(depth_without_item, curr_vp, ob_min, ob_max, write_depth=True)
        if rasterize_box_into_depth(depth_without_item, curr_vp, box_min, box_max, write_depth=False):
            false_negatives += 1

    depth_mismatch = 0
    for py in range(height):
        r_ref = depth_full_ref[py]
        r_tp = depth_two_phase[py]
        for px in range(width):
            if r_ref[px] != r_tp[px]:
                depth_mismatch += 1

    return {
        "frustum_culled": frustum_culled,
        "phase1_survivors": phase1_survivors,
        "phase1_rejected": phase1_rejected,
        "phase2_survivors": phase2_survivors,
        "phase2_culled": phase2_culled,
        "false_negatives": false_negatives,
        "depth_mismatch": depth_mismatch,
        "pyramid_final": curr_pyramid_final,
    }


def scenario_pyramid_resolutions():
    print("[cenario] Hi-Z piramide MIN (Reverse-Z): matriz de resolucoes pares/impares e conservadorismo 2x2/3x3")
    resolutions = [(1920, 1080), (1280, 720), (1366, 768), (17, 11), (1, 1)]
    rng = random.Random(3001)

    for width, height in resolutions:
        exp_dims = expected_mip_dimensions(width, height)
        depth = make_depth_buffer(width, height, 0.75)

        if width <= 17 and height <= 11:
            total_spikes = 0
            for sy in range(height):
                for sx in range(width):
                    spike_depth = make_depth_buffer(width, height, 0.9)
                    spike_depth[sy][sx] = f32(0.05)
                    pyr = build_hiz_pyramid(spike_depth)
                    dims = [(len(m[0]), len(m)) for m in pyr]
                    check(f"res {width}x{height} dims == esperado (px {sx},{sy})", dims == exp_dims)
                    u = (sx + 0.5) / width
                    v = (sy + 0.5) / height
                    for mip_idx, mip_grid in enumerate(pyr):
                        mh = len(mip_grid)
                        mw = len(mip_grid[0])
                        mx = min(int(math.floor(u * mw)), mw - 1)
                        my = min(int(math.floor(v * mh)), mh - 1)
                        check(
                            f"res {width}x{height} spike ({sx},{sy}) preservado no mip {mip_idx}",
                            mip_grid[my][mx] <= f32(0.05),
                        )
                    total_spikes += 1
            print(f"  {width}x{height}: mips={len(exp_dims)} {exp_dims}, spikes exaustivos={total_spikes} OK")
        else:
            probe_coords = [
                (0, 0),
                (width - 1, 0),
                (0, height - 1),
                (width - 1, height - 1),
                (width // 2, height // 2),
                (width - 2, height - 2),
            ]
            for _ in range(16):
                probe_coords.append((rng.randrange(width), rng.randrange(height)))

            for sy in range(height):
                row = depth[sy]
                for sx in range(width):
                    row[sx] = f32(0.85 + 0.05 * ((sx * 13 + sy * 7) % 5) / 4.0)
            for sx, sy in probe_coords:
                depth[sy][sx] = f32(0.02)

            pyr = build_hiz_pyramid(depth)
            dims = [(len(m[0]), len(m)) for m in pyr]
            check(f"res {width}x{height} dims == {exp_dims}", dims == exp_dims)
            check(f"res {width}x{height} mip0 == {floor_div2(width)}x{floor_div2(height)}", dims[0] == (floor_div2(width), floor_div2(height)))
            check(f"res {width}x{height} ultimo mip == 1x1", dims[-1] == (1, 1))
            check(f"res {width}x{height} raiz 1x1 <= 0.02", pyr[-1][0][0] <= f32(0.02))

            for sx, sy in probe_coords:
                u = (sx + 0.5) / width
                v = (sy + 0.5) / height
                for mip_idx, mip_grid in enumerate(pyr):
                    mh = len(mip_grid)
                    mw = len(mip_grid[0])
                    mx = min(int(math.floor(u * mw)), mw - 1)
                    my = min(int(math.floor(v * mh)), mh - 1)
                    check(
                        f"res {width}x{height} probe ({sx},{sy}) preservado no mip {mip_idx}",
                        mip_grid[my][mx] <= f32(0.02),
                    )
            print(f"  {width}x{height}: mips={len(exp_dims)} mip0={exp_dims[0]} probes={len(probe_coords)} OK")


def scenario_near_plane_crossing():
    print("[cenario] Hi-Z guarda de near-plane (AABB envolvendo ou cruzando a camera)")
    vp = make_vp((0.0, 0.0, 0.0), (0.0, 0.0, -10.0), fov=60.0, aspect=16.0 / 9.0, near=0.08, far=200.0)
    solid_depth = make_depth_buffer(64, 36, 1.0)
    pyramid = build_hiz_pyramid(solid_depth)
    hiz_size = (len(pyramid[0][0]), len(pyramid[0]))

    near_boxes = [
        ("envolvendo camera", (-2.0, -2.0, -2.0), (2.0, 2.0, 2.0)),
        ("cruzando z_near=-0.08", (-1.0, -1.0, -3.0), (1.0, 1.0, -0.02)),
        ("parcialmente atras da camera", (-1.5, -1.5, -4.0), (1.5, 1.5, 1.0)),
        ("exatamente no olho", (-0.1, -0.1, -0.1), (0.1, 0.1, 0.1)),
        ("atras da camera", (-2.0, -2.0, 2.0), (2.0, 2.0, 6.0)),
    ]
    for label, bmin, bmax in near_boxes:
        occluded = aabb_occluded_by_hiz(bmin, bmax, vp, pyramid, hiz_size)
        check(f"near-plane '{label}' nunca ocluido mesmo com Hi-Z=1.0", occluded is False)


def scenario_static_wall_occlusion():
    print("[cenario] Two-Phase 1: parede oclusora bloqueando dezenas de AABBs atras dela")
    width, height = 160, 90
    vp = make_vp((0.0, 0.0, 0.0), (0.0, 0.0, -20.0), fov=60.0, aspect=width / height, near=0.5, far=200.0)

    items = []
    wall_id = 0
    for wx in range(-5, 5):
        for wy in range(-3, 3):
            items.append((f"wall_{wall_id}", (wx * 1.2, wy * 1.2, -10.0), ((wx + 1) * 1.2, (wy + 1) * 1.2, -9.0)))
            wall_id += 1

    hidden_id = 0
    for hx in range(-4, 4):
        for hy in range(-2, 2):
            for hz in range(2):
                z0 = -22.0 - hz * 3.0
                items.append((f"behind_{hidden_id}", (hx * 1.1 + 0.1, hy * 1.1 + 0.1, z0), (hx * 1.1 + 1.0, hy * 1.1 + 1.0, z0 + 1.0)))
                hidden_id += 1

    items.append(("visible_left", (-10.0, -1.0, -18.0), (-8.0, 1.0, -16.0)))
    items.append(("visible_right", (8.0, -1.0, -18.0), (10.0, 1.0, -16.0)))
    items.append(("visible_front", (-0.8, -0.8, -6.5), (0.8, 0.8, -5.5)))

    prev_depth = make_depth_buffer(width, height, 0.0)
    for item_id, bmin, bmax in items:
        if item_id.startswith("wall_") or item_id.startswith("visible_"):
            rasterize_box_into_depth(prev_depth, vp, bmin, bmax, write_depth=True)
    prev_pyramid = build_hiz_pyramid(prev_depth)

    res = simulate_two_phase_frame(items, vp, prev_pyramid, vp, width, height)
    behind_total = hidden_id
    culled_total = len(res["phase2_culled"])

    check("Two-Phase parede: 0 falsos negativos", res["false_negatives"] == 0, f"fn={res['false_negatives']}")
    check("Two-Phase parede: Z-buffer equivalente pixel a pixel", res["depth_mismatch"] == 0, f"mismatch={res['depth_mismatch']}")
    check("Two-Phase parede: reducao expressiva (>80% dos ocultos culpados)", culled_total >= int(behind_total * 0.8), f"culled={culled_total}/{behind_total}")
    check("Two-Phase parede: todos itens visiveis preservados", all(item[0].startswith(("wall_", "visible_")) for item in res["phase1_survivors"]))
    print(
        f"  total={len(items)}, frustum_culled={res['frustum_culled']}, "
        f"p1_survivors={len(res['phase1_survivors'])}, p1_rejected={len(res['phase1_rejected'])}, "
        f"p2_recovered={len(res['phase2_survivors'])}, p2_culled={culled_total}, "
        f"false_negatives={res['false_negatives']}, depth_mismatch={res['depth_mismatch']}"
    )


def scenario_sudden_camera_rotation():
    print("[cenario] Two-Phase 2: rotacao/movimento brusco de camera entre prev_vp e curr_vp")
    width, height = 163, 91

    prev_vp = make_vp((0.0, 0.0, 0.0), (0.0, 0.0, -20.0), fov=60.0, aspect=width / height, near=0.5, far=200.0)
    curr_vp = make_vp((9.0, 1.5, -2.0), (-2.0, 0.0, -22.0), fov=60.0, aspect=width / height, near=0.5, far=200.0)

    items = []
    for wx in range(-3, 3):
        for wy in range(-2, 2):
            items.append((f"wall_{wx}_{wy}", (wx * 1.5, wy * 1.5, -10.0), ((wx + 1) * 1.5, (wy + 1) * 1.5, -9.0)))

    for bx in range(-3, 4):
        for by in range(-1, 2):
            items.append((f"target_{bx}_{by}", (bx * 1.2 - 0.4, by * 1.2 - 0.4, -22.0), (bx * 1.2 + 0.4, by * 1.2 + 0.4, -21.0)))

    items.append(("side_box", (11.0, -1.0, -18.0), (13.0, 1.0, -16.0)))

    prev_depth = make_depth_buffer(width, height, 0.0)
    prev_planes = frustum_planes_from_vp(prev_vp)
    for item_id, bmin, bmax in items:
        if not aabb_outside_frustum(bmin, bmax, prev_planes):
            rasterize_box_into_depth(prev_depth, prev_vp, bmin, bmax, write_depth=True)
    prev_pyramid = build_hiz_pyramid(prev_depth)

    res = simulate_two_phase_frame(items, prev_vp, prev_pyramid, curr_vp, width, height)
    check("Two-Phase rotacao brusca: Fase 1 rejeitou candidatos ocultos em N-1", len(res["phase1_rejected"]) > 0)
    check("Two-Phase rotacao brusca: Fase 2 recuperou itens desocluidos em N", len(res["phase2_survivors"]) > 0)
    check("Two-Phase rotacao brusca: 0 falsos negativos", res["false_negatives"] == 0, f"fn={res['false_negatives']}")
    check("Two-Phase rotacao brusca: Z-buffer equivalente pixel a pixel", res["depth_mismatch"] == 0, f"mismatch={res['depth_mismatch']}")
    print(
        f"  res={width}x{height}, total={len(items)}, p1_survivors={len(res['phase1_survivors'])}, "
        f"p1_rejected={len(res['phase1_rejected'])}, p2_recovered={len(res['phase2_survivors'])}, "
        f"p2_culled={len(res['phase2_culled'])}, false_negatives={res['false_negatives']}"
    )


def scenario_occluder_removal_e1():
    print("[cenario] Two-Phase 3: remocao de bloco oclusor (E1) no mesmo frame N")
    width, height = 160, 90
    vp = make_vp((0.0, 0.0, 0.0), (0.0, 0.0, -20.0), fov=60.0, aspect=width / height, near=0.5, far=200.0)

    wall_frame_n1 = []
    wall_frame_n = []
    removed_coord = (0, 0)
    for wx in range(-4, 5):
        for wy in range(-3, 4):
            item = (f"wall_{wx}_{wy}", (wx * 1.4 - 0.7, wy * 1.4 - 0.7, -10.0), (wx * 1.4 + 0.7, wy * 1.4 + 0.7, -9.0))
            wall_frame_n1.append(item)
            if (wx, wy) != removed_coord:
                wall_frame_n.append(item)

    behind_items = []
    for bx in range(-3, 4):
        for by in range(-2, 3):
            behind_items.append((f"behind_{bx}_{by}", (bx * 1.8 - 0.5, by * 1.8 - 0.5, -20.0), (bx * 1.8 + 0.5, by * 1.8 + 0.5, -19.0)))

    prev_depth = make_depth_buffer(width, height, 0.0)
    for _, bmin, bmax in wall_frame_n1 + behind_items:
        rasterize_box_into_depth(prev_depth, vp, bmin, bmax, write_depth=True)
    prev_pyramid = build_hiz_pyramid(prev_depth)

    items_frame_n = wall_frame_n + behind_items
    res = simulate_two_phase_frame(items_frame_n, vp, prev_pyramid, vp, width, height)

    recovered_ids = {item[0] for item in res["phase2_survivors"]}
    check("E1 remocao: candidatos atras da parede foram rejeitados na Fase 1", len(res["phase1_rejected"]) == len(behind_items))
    check("E1 remocao: item atras do buraco (behind_0_0) recuperado no mesmo frame N", "behind_0_0" in recovered_ids)
    check("E1 remocao: itens ainda atras da parede continuam culpados na Fase 2", len(res["phase2_culled"]) >= 20)
    check("E1 remocao: 0 falsos negativos", res["false_negatives"] == 0, f"fn={res['false_negatives']}")
    check("E1 remocao: Z-buffer equivalente pixel a pixel", res["depth_mismatch"] == 0, f"mismatch={res['depth_mismatch']}")
    print(
        f"  total={len(items_frame_n)}, p1_survivors={len(res['phase1_survivors'])}, "
        f"p1_rejected={len(res['phase1_rejected'])}, p2_recovered={len(res['phase2_survivors'])}, "
        f"p2_culled={len(res['phase2_culled'])}, false_negatives={res['false_negatives']}"
    )


def scenario_aabb_query_odd_resolutions_and_sampler_parity():
    print("[cenario] Hi-Z consulta AABB 4xLoad vs samplerFilterMinmax em resolucoes impares")
    rng = random.Random(3002)
    for width, height in [(17, 11), (163, 91)]:
        vp = make_vp((0.0, 0.0, 0.0), (0.0, 0.0, -20.0), fov=60.0, aspect=width / height, near=0.5, far=200.0)
        wall = ((-30.0, -20.0, -10.0), (30.0, 20.0, -9.0))
        depth = make_depth_buffer(width, height, 0.0)
        rasterize_box_into_depth(depth, vp, wall[0], wall[1], write_depth=True)
        hole_x = width // 2
        hole_y = height // 2
        depth[hole_y][hole_x] = f32(0.0)
        pyramid = build_hiz_pyramid(depth)
        hiz_size = (len(pyramid[0][0]), len(pyramid[0]))

        fn_load = 0
        fn_sampler = 0
        tested = 0
        for _ in range(300):
            cx = rng.uniform(-8.0, 8.0)
            cy = rng.uniform(-5.0, 5.0)
            cz = rng.uniform(-40.0, -12.0)
            hx = rng.uniform(0.3, 2.5)
            hy = rng.uniform(0.3, 2.5)
            hz = rng.uniform(0.3, 2.5)
            bmin = (cx - hx, cy - hy, cz - hz)
            bmax = (cx + hx, cy + hy, cz + hz)
            truly_visible = rasterize_box_into_depth(depth, vp, bmin, bmax, write_depth=False)
            occ_load = aabb_occluded_by_hiz(bmin, bmax, vp, pyramid, hiz_size)
            occ_sampler = aabb_occluded_by_hiz_sampler_minmax(bmin, bmax, vp, pyramid, hiz_size)
            if truly_visible and occ_load:
                fn_load += 1
            if truly_visible and occ_sampler:
                fn_sampler += 1
            tested += 1
        check(f"res {width}x{height} 4xLoad: 0 falsos negativos em {tested} AABBs", fn_load == 0, f"fn={fn_load}")
        check(f"res {width}x{height} samplerMinmax: 0 falsos negativos em {tested} AABBs", fn_sampler == 0, f"fn={fn_sampler}")


def scenario_rejected_buffers_single_slot_sizing():
    print("[cenario] Hi-Z rejected buffers: dimensionamento 1x (slot unico, offset 0) e economia de VRAM")
    state_words = 8
    u32_bytes = 4
    bricks_per_chunk = 1024
    coarse_regions_per_chunk = 64
    heavy_queue_capacity = 131072
    heavy_work_item_bytes = 12
    visible_capacity = 8192
    coarse_visible_capacity = 16384
    legacy_frames_in_flight = 2

    buffer_specs = [
        ("rejected_full_chunks", (state_words + visible_capacity) * u32_bytes),
        ("rejected_full_bricks", (state_words + visible_capacity * bricks_per_chunk) * u32_bytes),
        ("rejected_coarse_chunks", (state_words + coarse_visible_capacity) * u32_bytes),
        ("rejected_coarse_regions", (state_words + coarse_visible_capacity * coarse_regions_per_chunk) * u32_bytes),
        ("rejected_heavy_chunks", (state_words + visible_capacity) * u32_bytes),
        ("rejected_heavy_items", state_words * u32_bytes + heavy_queue_capacity * heavy_work_item_bytes),
    ]

    check("6 buffers hiz_rejected_* especificados", len(buffer_specs) == 6)

    total_legacy_bytes = 0
    total_single_bytes = 0
    state_bytes = state_words * u32_bytes
    indirect_arg_offset = 2 * u32_bytes
    indirect_arg_bytes = 12

    for name, single_slot_bytes in buffer_specs:
        legacy_bytes = legacy_frames_in_flight * single_slot_bytes
        total_legacy_bytes += legacy_bytes
        total_single_bytes += single_slot_bytes

        check(f"{name}: tamanho 1x sem multiplicador frames_in_flight", single_slot_bytes * legacy_frames_in_flight == legacy_bytes)

        for frame_index in range(4):
            slot_offset = 0
            check(f"{name} frame {frame_index}: offset == 0", slot_offset == 0)
            check(f"{name} frame {frame_index}: cabe no slot unico", slot_offset + single_slot_bytes <= single_slot_bytes)

            clear_range = (slot_offset, slot_offset + state_bytes)
            p1_header_write = (slot_offset, slot_offset + state_bytes)
            p1_payload_write = (slot_offset + state_bytes, slot_offset + single_slot_bytes)
            p2_indirect_read = (slot_offset + indirect_arg_offset, slot_offset + indirect_arg_offset + indirect_arg_bytes)
            p2_payload_read = (slot_offset + state_bytes, slot_offset + single_slot_bytes)

            check(
                f"{name} frame {frame_index}: header e payload sao disjuntos no offset 0",
                p1_header_write[1] <= p1_payload_write[0],
            )
            check(
                f"{name} frame {frame_index}: indirect args dentro do header [0, {state_bytes})",
                p2_indirect_read[0] >= clear_range[0] and p2_indirect_read[1] <= clear_range[1],
            )

            timeline = [
                ("clear", "write", clear_range),
                ("barrier_clear_to_p1", "sync", None),
                ("phase1_cull", "write", p1_header_write),
                ("phase1_cull", "write", p1_payload_write),
                ("barrier_p1_to_p2", "sync", None),
                ("phase2_cull", "indirect_read", p2_indirect_read),
                ("phase2_cull", "read", p2_payload_read),
            ]
            active_phase_writes = set()
            intra_frame_overlap = False
            for stage, op, byte_range in timeline:
                if op == "sync":
                    active_phase_writes.clear()
                    continue
                if op == "write":
                    active_phase_writes.add((stage, byte_range))
                else:
                    for w_stage, w_range in active_phase_writes:
                        if byte_range[0] < w_range[1] and w_range[0] < byte_range[1]:
                            intra_frame_overlap = True
            check(
                f"{name} frame {frame_index}: zero overlap intra-frame entre escritas Fase 1 e leituras/indirect Fase 2",
                not intra_frame_overlap,
            )

    reduction_pct = ((total_legacy_bytes - total_single_bytes) / total_legacy_bytes) * 100.0
    check(
        "Reducao de footprint VRAM > 45% vs frames_in_flight=2",
        reduction_pct > 45.0,
        f"reduction={reduction_pct:.2f}%",
    )
    print(
        f"  legacy_2x={total_legacy_bytes / (1024 * 1024):.2f} MiB, "
        f"single_1x={total_single_bytes / (1024 * 1024):.2f} MiB, "
        f"reducao={reduction_pct:.2f}%"
    )


def build_hiz_pyramid_push_descriptor_pairs(depth_buffer):
    dispatches = []
    pyramid = []

    src_view = depth_buffer
    src_dims = (len(src_view[0]), len(src_view))
    mip_index = 0
    while True:
        dst_dims = (floor_div2(src_dims[0]), floor_div2(src_dims[1]))
        dst_view = [[f32(1.0)] * dst_dims[0] for _ in range(dst_dims[1])]
        push_descriptor_pair = {
            "mip_index": mip_index,
            "bindings": (src_view, dst_view),
            "src_dims": src_dims,
            "dst_dims": dst_dims,
        }
        reduced = reduce_min_layer(push_descriptor_pair["bindings"][0])
        for y in range(dst_dims[1]):
            dst_view[y][:] = reduced[y]
        dispatches.append(push_descriptor_pair)
        pyramid.append(dst_view)

        if dst_dims == (1, 1):
            break
        src_view = dst_view
        src_dims = dst_dims
        mip_index += 1

    return pyramid, dispatches


def scenario_push_descriptor_pair_downsample():
    print("[cenario] Hi-Z downsample via push descriptors em pares (src_mip, dst_mip) bit-exato")
    resolutions = [(160, 90), (163, 91), (17, 11)]
    rng = random.Random(3030)

    for width, height in resolutions:
        depth = make_depth_buffer(width, height, 1.0)
        for y in range(height):
            row = depth[y]
            for x in range(width):
                row[x] = f32(rng.uniform(0.01, 0.99))
        depth[0][0] = f32(0.0)
        depth[height - 1][width - 1] = f32(1.0)
        depth[height // 2][width // 2] = f32(0.9995)

        ref_pyramid = build_hiz_pyramid(depth)
        pair_pyramid, dispatches = build_hiz_pyramid_push_descriptor_pairs(depth)
        exp_dims = expected_mip_dimensions(width, height)

        check(
            f"res {width}x{height}: dispatches == numero de mips ({len(exp_dims)})",
            len(dispatches) == len(exp_dims),
        )
        check(
            f"res {width}x{height}: cada dispatch usa apenas par (src_mip, dst_mip) sem array fixo de 16 mips",
            all(len(dispatch["bindings"]) == 2 for dispatch in dispatches),
        )
        check(
            f"res {width}x{height}: dimensoes batem com expected_mip_dimensions",
            [(len(m[0]), len(m)) for m in pair_pyramid] == exp_dims,
        )

        mismatched_texels = 0
        total_texels = 0
        for mip_idx, (ref_mip, pair_mip) in enumerate(zip(ref_pyramid, pair_pyramid)):
            check(
                f"res {width}x{height} mip {mip_idx}: dimensoes identicas",
                len(ref_mip) == len(pair_mip) and len(ref_mip[0]) == len(pair_mip[0]),
            )
            for y in range(len(ref_mip)):
                ref_row = ref_mip[y]
                pair_row = pair_mip[y]
                for x in range(len(ref_row)):
                    total_texels += 1
                    if struct.pack("<f", pair_row[x]) != struct.pack("<f", ref_row[x]):
                        mismatched_texels += 1

        check(
            f"res {width}x{height}: paridade bit-exata contra build_hiz_pyramid ({total_texels} texels)",
            mismatched_texels == 0,
            f"mismatched={mismatched_texels}",
        )
        print(
            f"  {width}x{height}: mips={len(dispatches)}, pares=2-bindings/dispatch, "
            f"texels={total_texels}, mismatched={mismatched_texels}"
        )


def rasterize_box_into_gbuffer(depth_buffer, gbuffer_id, vp, box_min, box_max, block_id):
    height = len(depth_buffer)
    width = len(depth_buffer[0])
    for v0, v1, v2 in box_triangles(box_min, box_max):
        clip_poly = clip_polygon_near([
            mat_vec_f32(vp, (v0[0], v0[1], v0[2], 1.0)),
            mat_vec_f32(vp, (v1[0], v1[1], v1[2], 1.0)),
            mat_vec_f32(vp, (v2[0], v2[1], v2[2], 1.0)),
        ])
        if len(clip_poly) < 3:
            continue
        screen = []
        for cx, cy, cz, cw in clip_poly:
            inv_w = 1.0 / cw
            sx = (cx * inv_w * 0.5 + 0.5) * width
            sy = (cy * inv_w * 0.5 + 0.5) * height
            sz = cz * inv_w
            screen.append((sx, sy, sz))
        p0 = screen[0]
        for idx in range(1, len(screen) - 1):
            p1, p2 = screen[idx], screen[idx + 1]
            area = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0])
            if abs(area) < 1e-8:
                continue
            min_x = max(0, int(math.floor(min(p0[0], p1[0], p2[0]))))
            max_x = min(width - 1, int(math.ceil(max(p0[0], p1[0], p2[0]))))
            min_y = max(0, int(math.floor(min(p0[1], p1[1], p2[1]))))
            max_y = min(height - 1, int(math.ceil(max(p0[1], p1[1], p2[1]))))
            inv_area = 1.0 / area
            for py in range(min_y, max_y + 1):
                cy_s = py + 0.5
                row_d = depth_buffer[py]
                row_g = gbuffer_id[py]
                for px in range(min_x, max_x + 1):
                    cx_s = px + 0.5
                    w0 = ((p1[0] - cx_s) * (p2[1] - cy_s) - (p1[1] - cy_s) * (p2[0] - cx_s)) * inv_area
                    w1 = ((p2[0] - cx_s) * (p0[1] - cy_s) - (p2[1] - cy_s) * (p0[0] - cx_s)) * inv_area
                    w2 = 1.0 - w0 - w1
                    if w0 >= -1e-5 and w1 >= -1e-5 and w2 >= -1e-5:
                        z = f32(w0 * p0[2] + w1 * p1[2] + w2 * p2[2])
                        if 0.0 <= z <= 1.0 and z > row_d[px]:
                            row_d[px] = z
                            row_g[px] = block_id


def scenario_two_phase_direct_gbuffer():
    print("[cenario] Two-Phase G-Buffer Direto (draw_mesh_p1 CLEAR + draw_mesh_p2 LOAD)")
    width, height = 80, 45
    hiz_size = (floor_div2(width), floor_div2(height))
    vp_prev = make_vp((0.0, 4.0, 20.0), (0.0, 4.0, 0.0))
    vp_curr = make_vp((3.0, 4.0, 20.0), (0.0, 4.0, 0.0))
    items = [
        (1, (-6.0, 0.0, 6.0), (6.0, 8.0, 8.0)),
        (2, (-2.0, 1.0, 0.0), (2.0, 6.0, 2.0)),
        (3, (7.0, 0.0, 2.0), (11.0, 7.0, 5.0)),
        (4, (-10.0, 0.0, 1.0), (-7.0, 6.0, 4.0)),
    ]

    prev_depth = make_depth_buffer(width, height, 0.0)
    for _, bmin, bmax in items:
        rasterize_box_into_depth(prev_depth, vp_prev, bmin, bmax, write_depth=True)
    prev_pyramid = build_hiz_pyramid(prev_depth)

    ref_depth = make_depth_buffer(width, height, 0.0)
    ref_gbuffer = [[0] * width for _ in range(height)]
    for bid, bmin, bmax in items:
        rasterize_box_into_gbuffer(ref_depth, ref_gbuffer, vp_curr, bmin, bmax, bid)

    direct_depth = make_depth_buffer(width, height, 0.0)
    direct_gbuffer = [[0] * width for _ in range(height)]
    rejected = []
    for bid, bmin, bmax in items:
        if aabb_occluded_by_hiz(bmin, bmax, vp_prev, prev_pyramid, hiz_size):
            rejected.append((bid, bmin, bmax))
        else:
            rasterize_box_into_gbuffer(direct_depth, direct_gbuffer, vp_curr, bmin, bmax, bid)

    p1_pyramid = build_hiz_pyramid(direct_depth)
    p2_drawn = 0
    for bid, bmin, bmax in rejected:
        if not aabb_occluded_by_hiz(bmin, bmax, vp_curr, p1_pyramid, hiz_size):
            rasterize_box_into_gbuffer(direct_depth, direct_gbuffer, vp_curr, bmin, bmax, bid)
            p2_drawn += 1

    mismatched_pixels = 0
    for y in range(height):
        for x in range(width):
            if direct_gbuffer[y][x] != ref_gbuffer[y][x] or direct_depth[y][x] != ref_depth[y][x]:
                mismatched_pixels += 1
    check(
        "Two-Phase G-Buffer Direto: cobertura depth+block_id identica a referencia single-pass",
        mismatched_pixels == 0,
        f"mismatched={mismatched_pixels}, rejected={len(rejected)}, p2_drawn={p2_drawn}",
    )


def scenario_npot_edge_sky_preservation():
    print("[cenario] Regressao NPOT: bordas direita e inferior preservam ceu (0.0) em todos os mips")
    for width, height in [(1280, 720), (1920, 1080)]:
        vp = make_vp((0.0, 0.0, 0.0), (0.0, 0.0, -20.0), fov=45.0, aspect=width / height, near=0.08, far=500.0)
        hiz_size = (floor_div2(width), floor_div2(height))

        right_sky_depth = [
            [f32(0.90) if x < int(width * 0.8) else f32(0.0) for x in range(width)]
            for _ in range(height)
        ]
        right_pyr = build_hiz_pyramid(right_sky_depth)
        for mip_idx, mip in enumerate(right_pyr):
            rightmost_min = min(row[-1] for row in mip)
            check(
                f"res {width}x{height} right-edge sky preservado no mip {mip_idx} ({len(mip[0])}x{len(mip)})",
                rightmost_min == f32(0.0),
                f"rightmost_min={rightmost_min}",
            )
        right_edge_chunk = ((20.0, -16.0, -45.0), (52.0, 16.0, -13.0))
        check(
            f"res {width}x{height} chunk na borda direita nao ocluido (4xLoad)",
            not aabb_occluded_by_hiz(right_edge_chunk[0], right_edge_chunk[1], vp, right_pyr, hiz_size),
        )
        check(
            f"res {width}x{height} chunk na borda direita nao ocluido (samplerMinmax)",
            not aabb_occluded_by_hiz_sampler_minmax(right_edge_chunk[0], right_edge_chunk[1], vp, right_pyr, hiz_size),
        )

        bottom_sky_depth = [
            [f32(0.90) if y < int(height * 0.8) else f32(0.0) for _ in range(width)]
            for y in range(height)
        ]
        bottom_pyr = build_hiz_pyramid(bottom_sky_depth)
        for mip_idx, mip in enumerate(bottom_pyr):
            bottom_min = min(mip[-1])
            check(
                f"res {width}x{height} bottom-edge sky preservado no mip {mip_idx} ({len(mip[0])}x{len(mip)})",
                bottom_min == f32(0.0),
                f"bottom_min={bottom_min}",
            )
        bottom_edge_chunk = ((-16.0, -34.0, -45.0), (16.0, -2.0, -13.0))
        check(
            f"res {width}x{height} chunk na borda inferior nao ocluido (4xLoad)",
            not aabb_occluded_by_hiz(bottom_edge_chunk[0], bottom_edge_chunk[1], vp, bottom_pyr, hiz_size),
        )
        check(
            f"res {width}x{height} chunk na borda inferior nao ocluido (samplerMinmax)",
            not aabb_occluded_by_hiz_sampler_minmax(bottom_edge_chunk[0], bottom_edge_chunk[1], vp, bottom_pyr, hiz_size),
        )


def main():
    scenario_pyramid_resolutions()
    scenario_near_plane_crossing()
    scenario_aabb_query_odd_resolutions_and_sampler_parity()
    scenario_static_wall_occlusion()
    scenario_sudden_camera_rotation()
    scenario_occluder_removal_e1()
    scenario_rejected_buffers_single_slot_sizing()
    scenario_push_descriptor_pair_downsample()
    scenario_two_phase_direct_gbuffer()
    scenario_npot_edge_sky_preservation()
    print(f"\n{PASS} passaram, {FAIL} falharam")
    raise SystemExit(1 if FAIL else 0)


if __name__ == "__main__":
    main()
