import math
import sys


def mat4_mul(a, b):
    out = [[0.0] * 4 for _ in range(4)]
    for r in range(4):
        for c in range(4):
            out[r][c] = sum(a[r][k] * b[k][c] for k in range(4))
    return out


def mat4_mul_vec4(m, v):
    return [sum(m[r][c] * v[c] for c in range(4)) for r in range(4)]


def mat4_inv(m):
    a = [row[:] + [1.0 if i == j else 0.0 for j in range(4)] for i, row in enumerate(m)]
    for col in range(4):
        pivot = max(range(col, 4), key=lambda r: abs(a[r][col]))
        a[col], a[pivot] = a[pivot], a[col]
        div = a[col][col]
        a[col] = [x / div for x in a[col]]
        for r in range(4):
            if r != col:
                factor = a[r][col]
                a[r] = [a[r][c] - factor * a[col][c] for c in range(8)]
    return [row[4:] for row in a]


def perspective_rh_gl(fov_y_rad, aspect, near, far):
    f = 1.0 / math.tan(fov_y_rad * 0.5)
    return [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, (far + near) / (near - far), (2.0 * far * near) / (near - far)],
        [0.0, 0.0, -1.0, 0.0],
    ]


def normalize3(v):
    length = math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
    return (v[0] / length, v[1] / length, v[2] / length)


def cross3(a, b):
    return (
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    )


def dot3(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def look_at_rh(eye, target, up):
    f = normalize3((target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]))
    s = normalize3(cross3(f, up))
    u = cross3(s, f)
    return [
        [s[0], s[1], s[2], -dot3(s, eye)],
        [u[0], u[1], u[2], -dot3(u, eye)],
        [-f[0], -f[1], -f[2], dot3(f, eye)],
        [0.0, 0.0, 0.0, 1.0],
    ]


OPENGL_TO_VULKAN_CLIP = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, -1.0, 0.0, 0.0],
    [0.0, 0.0, 0.5, 0.5],
    [0.0, 0.0, 0.0, 1.0],
]


def sign_not_zero(v):
    return 1.0 if v >= 0.0 else -1.0


def pack_guide_normal_block(normal, block_id):
    nx, ny, nz = normalize3(normal)
    inv_l1 = 1.0 / (abs(nx) + abs(ny) + abs(nz))
    px = nx * inv_l1
    py = ny * inv_l1
    pz = nz * inv_l1
    if pz < 0.0:
        ox = (1.0 - abs(py)) * sign_not_zero(px)
        oy = (1.0 - abs(px)) * sign_not_zero(py)
    else:
        ox = px
        oy = py
    qx = int(round(max(0.0, min(1.0, ox * 0.5 + 0.5)) * 1022.0)) & 0x3FF
    qy = int(round(max(0.0, min(1.0, oy * 0.5 + 0.5)) * 1022.0)) & 0x3FF
    bid = int(block_id) & 0xFFF
    return qx | (qy << 10) | (bid << 20)


def unpack_guide_normal_block(packed):
    qx = packed & 0x3FF
    qy = (packed >> 10) & 0x3FF
    bid = (packed >> 20) & 0xFFF
    ox = (qx / 1022.0) * 2.0 - 1.0
    oy = (qy / 1022.0) * 2.0 - 1.0
    oz = 1.0 - abs(ox) - abs(oy)
    if oz < 0.0:
        old_ox = ox
        ox = (1.0 - abs(oy)) * sign_not_zero(old_ox)
        oy = (1.0 - abs(old_ox)) * sign_not_zero(oy)
    return normalize3((ox, oy, oz)), bid


def test_octahedral_and_block_id():
    cardinals = [
        (1.0, 0.0, 0.0),
        (-1.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, -1.0, 0.0),
        (0.0, 0.0, 1.0),
        (0.0, 0.0, -1.0),
    ]
    for i, n in enumerate(cardinals):
        bid = i + 1
        packed = pack_guide_normal_block(n, bid)
        dec_n, dec_bid = unpack_guide_normal_block(packed)
        assert dec_bid == bid, f"cardinal block_id mismatch: {dec_bid} != {bid}"
        err = math.sqrt(sum((a - b) ** 2 for a, b in zip(n, dec_n)))
        assert err < 1e-6, f"cardinal normal {n} not exact: got {dec_n} (err={err})"

    max_angle_deg = 0.0
    sum_angle_deg = 0.0
    samples = 10000
    golden = math.pi * (3.0 - math.sqrt(5.0))
    for i in range(samples):
        y = 1.0 - (i / float(samples - 1)) * 2.0
        r = math.sqrt(max(0.0, 1.0 - y * y))
        theta = golden * i
        n = (math.cos(theta) * r, y, math.sin(theta) * r)
        bid = i % 4096
        packed = pack_guide_normal_block(n, bid)
        dec_n, dec_bid = unpack_guide_normal_block(packed)
        assert dec_bid == bid, f"block_id mismatch at {i}: {dec_bid} != {bid}"
        cos_ang = max(-1.0, min(1.0, dot3(n, dec_n)))
        ang_deg = math.degrees(math.acos(cos_ang))
        sum_angle_deg += ang_deg
        if ang_deg > max_angle_deg:
            max_angle_deg = ang_deg
    mean_angle_deg = sum_angle_deg / float(samples)
    assert mean_angle_deg < 0.1, f"octahedral mean angular error {mean_angle_deg:.4f} deg >= 0.1 deg"
    assert max_angle_deg < 0.25, f"octahedral max angular error {max_angle_deg:.4f} deg >= 0.25 deg"
    print(f"OK octahedral+block_id: 6 cardinals exact, {samples} sphere normals mean_err={mean_angle_deg:.4f} deg, max_err={max_angle_deg:.4f} deg")


def test_depth_reconstruction():
    width, height = 1920, 1080
    eye = (128.3, 92.7, -45.2)
    target = (150.0, 80.0, 10.0)
    proj = perspective_rh_gl(math.radians(45.0), width / float(height), 0.5, 864.0)
    view = look_at_rh(eye, target, (0.0, 1.0, 0.0))
    vp = mat4_mul(OPENGL_TO_VULKAN_CLIP, mat4_mul(proj, view))
    inv_vp = mat4_inv(vp)

    forward = normalize3((target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]))
    right = normalize3(cross3(forward, (0.0, 1.0, 0.0)))
    up = cross3(right, forward)

    max_err = 0.0
    tested = 0
    for dist in (0.6, 1.5, 5.0, 20.0, 100.0, 300.0, 600.0, 800.0):
        for ox in (-0.25, 0.0, 0.25):
            for oy in (-0.2, 0.0, 0.2):
                wpos = (
                    eye[0] + forward[0] * dist + right[0] * (dist * ox) + up[0] * (dist * oy),
                    eye[1] + forward[1] * dist + right[1] * (dist * ox) + up[1] * (dist * oy),
                    eye[2] + forward[2] * dist + right[2] * (dist * ox) + up[2] * (dist * oy),
                )
                clip = mat4_mul_vec4(vp, [wpos[0], wpos[1], wpos[2], 1.0])
                ndc_x = clip[0] / clip[3]
                ndc_y = clip[1] / clip[3]
                depth = clip[2] / clip[3]
                assert 0.0 <= depth <= 1.0, f"depth out of range: {depth}"
                world_h = mat4_mul_vec4(inv_vp, [ndc_x, ndc_y, depth, 1.0])
                rec = (world_h[0] / world_h[3], world_h[1] / world_h[3], world_h[2] / world_h[3])
                err = math.sqrt(sum((a - b) ** 2 for a, b in zip(wpos, rec)))
                if err > max_err:
                    max_err = err
                tested += 1
    assert max_err < 1e-3, f"depth reconstruction max_err={max_err} >= 1e-3"
    print(f"OK depth_reconstruction: {tested} points up to 800u, max_err={max_err:.2e}")


if __name__ == "__main__":
    test_octahedral_and_block_id()
    test_depth_reconstruction()
    sys.exit(0)
