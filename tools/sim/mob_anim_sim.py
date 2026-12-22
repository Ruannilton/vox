import math


def quat_from_euler_deg_xyz(deg):
    hx = math.radians(deg[0]) * 0.5
    hy = math.radians(deg[1]) * 0.5
    hz = math.radians(deg[2]) * 0.5
    sx, cx = math.sin(hx), math.cos(hx)
    sy, cy = math.sin(hy), math.cos(hy)
    sz, cz = math.sin(hz), math.cos(hz)
    return quat_normalize([
        sx * cy * cz + cx * sy * sz,
        cx * sy * cz - sx * cy * sz,
        cx * cy * sz + sx * sy * cz,
        cx * cy * cz - sx * sy * sz,
    ])


def quat_normalize(q):
    n = math.sqrt(sum(c * c for c in q))
    if n <= 1e-6:
        return [0.0, 0.0, 0.0, 1.0]
    return [c / n for c in q]


def quat_nlerp(a, b, t):
    dot = sum(x * y for x, y in zip(a, b))
    sign = -1.0 if dot < 0.0 else 1.0
    return quat_normalize([x + (y * sign - x) * t for x, y in zip(a, b)])


def pack_stop_motion(frames):
    words = [0, 0]
    for slot, frame in enumerate(frames[:8]):
        w = slot // 4
        s = (slot % 4) * 8
        words[w] |= (frame & 0xFF) << s
    return words


def unpack_stop_motion(words, slot):
    return (words[slot // 4] >> ((slot % 4) * 8)) & 0xFF


def test_shortest_arc_nlerp():
    q_pos = [0.0, 0.0, 0.0, 1.0]
    q_neg = [0.0, 0.0, 0.0, -1.0]
    mid = quat_nlerp(q_pos, q_neg, 0.5)
    assert abs(mid[3] - 1.0) < 1e-5, f"shortest-arc flip: {mid}"


def test_stop_motion_packing():
    frames = [0, 1, 2, 3, 4, 5, 6, 7]
    packed = pack_stop_motion(frames)
    for i, expected in enumerate(frames):
        assert unpack_stop_motion(packed, i) == expected


def test_spring_damper_stability():
    angle = 0.0
    vel = 0.0
    dt = 1.0 / 60.0
    for _ in range(180):
        accel = -36.0 * angle - 8.0 * vel
        vel += accel * dt
        angle += vel * dt
        assert abs(angle) < 1.0
    assert abs(angle) < 1e-3


def test_bbmodel_pivot_scale():
    px_origin = [0.0, 8.0, 0.0]
    voxel_origin = [v / 16.0 for v in px_origin]
    assert abs(voxel_origin[1] - 0.5) < 1e-6


if __name__ == "__main__":
    test_shortest_arc_nlerp()
    test_stop_motion_packing()
    test_spring_damper_stability()
    test_bbmodel_pivot_scale()
    print("mob_anim_sim: OK")
