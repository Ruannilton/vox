import math
import sys


def test_groupshared_tile_indexing():
    configs = [
        ("rt_denoise_0", 8, 8, 1, 2, 10, 12),
        ("rt_denoise_1", 8, 8, 2, 4, 12, 16),
        ("rt_denoise_2", 8, 8, 1, 1, 10, 10),
    ]
    for name, wg_w, wg_h, pad_x, pad_y, expected_w, expected_h in configs:
        tile_w = wg_w + 2 * pad_x
        tile_h = wg_h + 2 * pad_y
        assert tile_w == expected_w, f"{name}: tile_w={tile_w} != {expected_w}"
        assert tile_h == expected_h, f"{name}: tile_h={tile_h} != {expected_h}"
        total = tile_w * tile_h
        seen = set()
        for tid in range(wg_w * wg_h):
            for idx in range(tid, total, wg_w * wg_h):
                lx = idx % tile_w
                ly = idx // tile_w
                assert 0 <= lx < tile_w and 0 <= ly < tile_h
                seen.add((lx, ly))
        assert len(seen) == total, f"{name}: uncovered tile cells"


def pack_own_voxel_delta(dx: int, dy: int, dz: int) -> int:
    sx = max(-1, min(1, dx)) + 1
    sy = max(-1, min(1, dy)) + 1
    sz = max(-1, min(1, dz)) + 1
    return (sx & 0x3) | ((sy & 0x3) << 2) | ((sz & 0x3) << 4)


def unpack_own_voxel_delta(packed: int):
    dx = (packed & 0x3) - 1
    dy = ((packed >> 2) & 0x3) - 1
    dz = ((packed >> 4) & 0x3) - 1
    return dx, dy, dz


def test_own_voxel_delta_packing():
    for dx in (-1, 0, 1):
        for dy in (-1, 0, 1):
            for dz in (-1, 0, 1):
                packed = pack_own_voxel_delta(dx, dy, dz)
                assert 0 <= packed < 64
                assert unpack_own_voxel_delta(packed) == (dx, dy, dz)


def direction_octant(dx: float, dy: float, dz: float) -> int:
    return (1 if dx >= 0.0 else 0) | ((1 if dy >= 0.0 else 0) << 1) | ((1 if dz >= 0.0 else 0) << 2)


def test_workgroup_octant_binning():
    dirs = [
        (math.cos(i * 0.7), math.sin(i * 1.1), math.cos(i * 0.3 + 0.5))
        for i in range(64)
    ]
    active = [i for i in range(64) if i % 3 != 0]
    counts = [0] * 8
    ray_octs = {}
    for i in active:
        octant = direction_octant(*dirs[i])
        ray_octs[i] = octant
        counts[octant] += 1
    offsets = [0] * 8
    running = 0
    for b in range(8):
        offsets[b] = running
        running += counts[b]
    assert running == len(active)
    cursors = list(offsets)
    out = [None] * running
    for i in active:
        b = ray_octs[i]
        out[cursors[b]] = i
        cursors[b] += 1
    assert all(x is not None for x in out)
    assert set(out) == set(active)
    prev_oct = -1
    for item in out:
        octant = ray_octs[item]
        assert octant >= prev_oct
        prev_oct = octant


def test_checkerboard_bilateral_resolve():
    w, h = 16, 16
    half_w, half_h = w // 2, h // 2
    mask = [[0.0 for _ in range(half_w)] for _ in range(half_h)]
    depths = [[10.0 for _ in range(half_w)] for _ in range(half_h)]
    for hy in range(half_h):
        for hx in range(half_w):
            mask[hy][hx] = 1.0 if hx >= 4 else 0.0
    for y in range(h):
        for x in range(w):
            center_d = 10.0
            hx = min(half_w - 1, x // 2)
            hy = min(half_h - 1, y // 2)
            wsum = 0.0
            vsum = 0.0
            for oy in (0, 1):
                for ox in (0, 1):
                    sx = min(half_w - 1, max(0, hx + ox - (x % 2 == 0 and ox or 0)))
                    sy = min(half_h - 1, max(0, hy + oy - (y % 2 == 0 and oy or 0)))
                    dd = abs(depths[sy][sx] - center_d)
                    wt = math.exp(-dd * 2.0)
                    wsum += wt
                    vsum += wt * mask[sy][sx]
            resolved = vsum / max(wsum, 1e-6)
            assert 0.0 <= resolved <= 1.0


def main():
    test_groupshared_tile_indexing()
    test_own_voxel_delta_packing()
    test_workgroup_octant_binning()
    test_checkerboard_bilateral_resolve()
    print("OK: gpu_opt_sim passed all 4 checks")


if __name__ == "__main__":
    sys.exit(main())
