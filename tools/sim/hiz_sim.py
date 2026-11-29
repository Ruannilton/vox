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


def perspective_gl(fov_y_deg, aspect, near, far):
    focal = 1.0 / math.tan(math.radians(fov_y_deg) / 2.0)
    return [
        [focal / aspect, 0.0, 0.0, 0.0],
        [0.0, focal, 0.0, 0.0],
        [0.0, 0.0, (far + near) / (near - far), (2.0 * far * near) / (near - far)],
        [0.0, 0.0, -1.0, 0.0],
    ]


def make_vp(eye, target, fov=60.0, aspect=16.0 / 9.0, near=0.5, far=500.0):
    vp = mat_mul(GL_TO_VK_CLIP, mat_mul(perspective_gl(fov, aspect, near, far), look_at(eye, target)))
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


def ceil_div2(n):
    return max(1, (n + 1) // 2)


def expected_mip_dimensions(width, height):
    dims = []
    mip_w = ceil_div2(width)
    mip_h = ceil_div2(height)
    while True:
        dims.append((mip_w, mip_h))
        if mip_w == 1 and mip_h == 1:
            break
        mip_w = ceil_div2(mip_w)
        mip_h = ceil_div2(mip_h)
    return dims


def reduce_max_layer(src):
    src_h = len(src)
    src_w = len(src[0])
    dst_w = ceil_div2(src_w)
    dst_h = ceil_div2(src_h)
    odd_x = (src_w & 1) != 0
    odd_y = (src_h & 1) != 0

    dx_offsets = (-1, 0, 1) if odd_x else (0, 1)
    dy_offsets = (-1, 0, 1) if odd_y else (0, 1)

    dst = []
    for y in range(dst_h):
        base_y = y * 2
        sy_list = [min(src_h - 1, max(0, base_y + dy)) for dy in dy_offsets]
        row_out = [f32(0.0)] * dst_w
        for x in range(dst_w):
            base_x = x * 2
            best = f32(0.0)
            for sy in sy_list:
                src_row = src[sy]
                for dx in dx_offsets:
                    sx = min(src_w - 1, max(0, base_x + dx))
                    val = src_row[sx]
                    if val > best:
                        best = val
            row_out[x] = best
        dst.append(row_out)
    return dst


def build_hiz_pyramid(depth_buffer):
    mip0 = reduce_max_layer(depth_buffer)
    pyramid = [mip0]
    current = mip0
    while len(current) > 1 or len(current[0]) > 1:
        current = reduce_max_layer(current)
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
    min_z = float("inf")

    for corner_index in range(8):
        corner = (
            box_max[0] if (corner_index & 1) else box_min[0],
            box_max[1] if (corner_index & 2) else box_min[1],
            box_max[2] if (corner_index & 4) else box_min[2],
            1.0,
        )
        clip = mat_vec_f32(vp, corner)
        if clip[3] <= 0.0 or clip[2] <= 0.0:
            return False
        ndc_x = f32(clip[0] / clip[3])
        ndc_y = f32(clip[1] / clip[3])
        ndc_z = f32(clip[2] / clip[3])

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
        if ndc_z < min_z:
            min_z = ndc_z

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
        y0 = min(int(math.floor(min_uv_y * mip_h)), mip_h - 1)

    x_hi = min(x0 + 1, mip_w - 1)
    y_hi = min(y0 + 1, mip_h - 1)
    hiz_max_z = max(
        mip_grid[y0][x0],
        mip_grid[y0][x_hi],
        mip_grid[y_hi][x0],
        mip_grid[y_hi][x_hi],
    )
    return min_z > hiz_max_z


def aabb_occluded_by_hiz_sampler_minmax(box_min, box_max, vp, pyramid, hiz_size):
    min_uv_x = f32(1.0)
    min_uv_y = f32(1.0)
    max_uv_x = f32(0.0)
    max_uv_y = f32(0.0)
    min_z = float("inf")

    for corner_index in range(8):
        corner = (
            box_max[0] if (corner_index & 1) else box_min[0],
            box_max[1] if (corner_index & 2) else box_min[1],
            box_max[2] if (corner_index & 4) else box_min[2],
            1.0,
        )
        clip = mat_vec_f32(vp, corner)
        if clip[3] <= 0.0 or clip[2] <= 0.0:
            return False
        ndc_x = f32(clip[0] / clip[3])
        ndc_y = f32(clip[1] / clip[3])
        ndc_z = f32(clip[2] / clip[3])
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
        if ndc_z < min_z:
            min_z = ndc_z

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

    center_u = f32(f32(min_uv_x + max_uv_x) * f32(0.5))
    center_v = f32(f32(min_uv_y + max_uv_y) * f32(0.5))
    sx0 = max(0, min(mip_w - 1, int(math.floor(center_u * mip_w - 0.5))))
    sy0 = max(0, min(mip_h - 1, int(math.floor(center_v * mip_h - 0.5))))
    sx1 = min(mip_w - 1, sx0 + 1)
    sy1 = min(mip_h - 1, sy0 + 1)
    hiz_max_z = max(
        mip_grid[sy0][sx0],
        mip_grid[sy0][sx1],
        mip_grid[sy1][sx0],
        mip_grid[sy1][sx1],
    )
    return min_z > hiz_max_z


def make_depth_buffer(width, height, clear_value=1.0):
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
    prev_inside = prev[2] >= 0.0 and prev[3] > 0.0
    for curr in poly:
        curr_inside = curr[2] >= 0.0 and curr[3] > 0.0
        if curr_inside != prev_inside:
            denom = prev[2] - curr[2]
            t = 0.0 if denom == 0.0 else prev[2] / denom
            inter = tuple(prev[k] + t * (curr[k] - prev[k]) for k in range(4))
            out.append(inter)
        if curr_inside:
            out.append(curr)
        prev = curr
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
                        if 0.0 <= z <= 1.0 and z < row[px]:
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

    depth_p1 = make_depth_buffer(width, height, 1.0)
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

    depth_full_ref = make_depth_buffer(width, height, 1.0)
    for _, box_min, box_max in items:
        if not aabb_outside_frustum(box_min, box_max, curr_planes):
            rasterize_box_into_depth(depth_full_ref, curr_vp, box_min, box_max, write_depth=True)

    depth_two_phase = [row[:] for row in depth_p1]
    for _, box_min, box_max in phase2_survivors:
        rasterize_box_into_depth(depth_two_phase, curr_vp, box_min, box_max, write_depth=True)

    curr_pyramid_final = build_hiz_pyramid(depth_two_phase) if phase2_survivors else curr_pyramid_p1

    false_negatives = 0
    for item_id, box_min, box_max in phase2_culled:
        depth_without_item = make_depth_buffer(width, height, 1.0)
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
    print("[cenario] Hi-Z piramide MAX: matriz de resolucoes pares/impares e conservadorismo 2x2/3x3")
    resolutions = [(1920, 1080), (1280, 720), (1366, 768), (17, 11), (1, 1)]
    rng = random.Random(3001)

    for width, height in resolutions:
        exp_dims = expected_mip_dimensions(width, height)
        depth = make_depth_buffer(width, height, 0.25)

        if width <= 17 and height <= 11:
            total_spikes = 0
            for sy in range(height):
                for sx in range(width):
                    spike_depth = make_depth_buffer(width, height, 0.1)
                    spike_depth[sy][sx] = f32(0.95)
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
                            mip_grid[my][mx] >= f32(0.95),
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
                    row[sx] = f32(0.05 + 0.05 * ((sx * 13 + sy * 7) % 5) / 4.0)
            for sx, sy in probe_coords:
                depth[sy][sx] = f32(0.98)

            pyr = build_hiz_pyramid(depth)
            dims = [(len(m[0]), len(m)) for m in pyr]
            check(f"res {width}x{height} dims == {exp_dims}", dims == exp_dims)
            check(f"res {width}x{height} mip0 == {ceil_div2(width)}x{ceil_div2(height)}", dims[0] == (ceil_div2(width), ceil_div2(height)))
            check(f"res {width}x{height} ultimo mip == 1x1", dims[-1] == (1, 1))
            check(f"res {width}x{height} raiz 1x1 >= 0.98", pyr[-1][0][0] >= f32(0.98))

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
                        mip_grid[my][mx] >= f32(0.98),
                    )
            print(f"  {width}x{height}: mips={len(exp_dims)} mip0={exp_dims[0]} probes={len(probe_coords)} OK")


def scenario_near_plane_crossing():
    print("[cenario] Hi-Z guarda de near-plane (AABB envolvendo ou cruzando a camera)")
    vp = make_vp((0.0, 0.0, 0.0), (0.0, 0.0, -10.0), fov=60.0, aspect=16.0 / 9.0, near=0.5, far=200.0)
    zero_depth = make_depth_buffer(64, 36, 0.0)
    pyramid = build_hiz_pyramid(zero_depth)
    hiz_size = (len(pyramid[0][0]), len(pyramid[0]))

    near_boxes = [
        ("envolvendo camera", (-2.0, -2.0, -2.0), (2.0, 2.0, 2.0)),
        ("cruzando z_near=-0.5", (-1.0, -1.0, -3.0), (1.0, 1.0, -0.2)),
        ("parcialmente atras da camera", (-1.5, -1.5, -4.0), (1.5, 1.5, 1.0)),
        ("exatamente no olho", (-0.1, -0.1, -0.1), (0.1, 0.1, 0.1)),
        ("atras da camera", (-2.0, -2.0, 2.0), (2.0, 2.0, 6.0)),
    ]
    for label, bmin, bmax in near_boxes:
        occluded = aabb_occluded_by_hiz(bmin, bmax, vp, pyramid, hiz_size)
        check(f"near-plane '{label}' nunca ocluido mesmo com Hi-Z=0.0", occluded is False)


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

    prev_depth = make_depth_buffer(width, height, 1.0)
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

    prev_depth = make_depth_buffer(width, height, 1.0)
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

    prev_depth = make_depth_buffer(width, height, 1.0)
    for _, bmin, bmax in wall_frame_n1 + behind_items:
        rasterize_box_into_depth(prev_depth, vp, bmin, bmax, write_depth=True)
    prev_pyramid = build_hiz_pyramid(prev_depth)

    items_frame_n = wall_frame_n + behind_items
    res = simulate_two_phase_frame(items_frame_n, vp, prev_pyramid, vp, width, height)

    recovered_ids = {item[0] for item in res["phase2_survivors"]}
    check("E1 remocao: candidatos atras da parede foram rejeitados na Fase 1", len(res["phase1_rejected"]) == len(behind_items))
    check("E1 remocao: item atras do buraco (behind_0_0) recuperado no mesmo frame N", "behind_0_0" in recovered_ids)
    check("E1 remocao: itens ainda atras da parede continuam culpados na Fase 2", len(res["phase2_culled"]) >= 25)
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
        depth = make_depth_buffer(width, height, 1.0)
        rasterize_box_into_depth(depth, vp, wall[0], wall[1], write_depth=True)
        hole_x = width // 2
        hole_y = height // 2
        depth[hole_y][hole_x] = f32(1.0)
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


def main():
    scenario_pyramid_resolutions()
    scenario_near_plane_crossing()
    scenario_aabb_query_odd_resolutions_and_sampler_parity()
    scenario_static_wall_occlusion()
    scenario_sudden_camera_rotation()
    scenario_occluder_removal_e1()
    print(f"\n{PASS} passaram, {FAIL} falharam")
    raise SystemExit(1 if FAIL else 0)


if __name__ == "__main__":
    main()
