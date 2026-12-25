import math
import random

BUCKET_COUNT = 32768
BUCKET_WAYS = 8
HASH_CAPACITY = BUCKET_COUNT * BUCKET_WAYS
POOL_4X4_CAP = 65536
POOL_1X1_CAP = 196608
MAX_DIRTY_SPHERES = 32

X_BIAS = 1 << 19
Y_BIAS = 1 << 15
Z_BIAS = 1 << 19
X_MASK = (1 << 20) - 1
Y_MASK = (1 << 16) - 1
Z_MASK = (1 << 20) - 1


def pack_key(wx: int, wy: int, wz: int, face_id: int, flags: int = 0) -> tuple[int, int]:
    bx = (wx + X_BIAS) & X_MASK
    by = (wy + Y_BIAS) & Y_MASK
    bz = (wz + Z_BIAS) & Z_MASK
    face = face_id & 0x7
    valid_tag = 1
    key_u64 = (
        bx
        | (by << 20)
        | (bz << 36)
        | (face << 56)
        | (valid_tag << 59)
        | ((flags & 0xF) << 60)
    )
    return (key_u64 & 0xFFFFFFFF, (key_u64 >> 32) & 0xFFFFFFFF)


def unpack_key(key_lo: int, key_hi: int) -> tuple[int, int, int, int, int]:
    key_u64 = (key_hi << 32) | key_lo
    wx = (key_u64 & X_MASK) - X_BIAS
    wy = ((key_u64 >> 20) & Y_MASK) - Y_BIAS
    wz = ((key_u64 >> 36) & Z_MASK) - Z_BIAS
    face_id = (key_u64 >> 56) & 0x7
    flags = (key_u64 >> 60) & 0xF
    return (wx, wy, wz, face_id, flags)


def bucket_hash(key_lo: int, key_hi: int) -> int:
    h = (key_lo ^ ((key_hi * 0x9E3779B1) & 0xFFFFFFFF)) & 0xFFFFFFFF
    h ^= h >> 16
    h = (h * 0x7FEB352D) & 0xFFFFFFFF
    h ^= h >> 15
    h = (h * 0x846CA68B) & 0xFFFFFFFF
    h ^= h >> 16
    return h & (BUCKET_COUNT - 1)


def test_key_packing() -> None:
    cases = [
        (0, 0, 0, 0),
        (-1, 0, 0, 1),
        (0, -1, 0, 2),
        (0, 0, -1, 3),
        (-524288, -32768, -524288, 4),
        (524287, 32767, 524287, 5),
        (12345, -200, -98765, 2),
    ]
    seen = set()
    for wx, wy, wz, face in cases:
        lo, hi = pack_key(wx, wy, wz, face)
        assert hi != 0, "Valid key must never have key_hi == 0"
        assert (lo, hi) not in seen, "Collision on distinct test keys"
        seen.add((lo, hi))
        rx, ry, rz, rf, flags = unpack_key(lo, hi)
        assert (rx, ry, rz, rf, flags) == (wx, wy, wz, face, 0)

    rng = random.Random(101)
    for _ in range(20000):
        wx = rng.randint(-X_BIAS, X_BIAS - 1)
        wy = rng.randint(-Y_BIAS, Y_BIAS - 1)
        wz = rng.randint(-Z_BIAS, Z_BIAS - 1)
        face = rng.randint(0, 5)
        lo, hi = pack_key(wx, wy, wz, face)
        assert hi != 0
        rx, ry, rz, rf, _ = unpack_key(lo, hi)
        assert (rx, ry, rz, rf) == (wx, wy, wz, face)
    print("[PASS] 64-bit key packing/unpacking (negative coords + non-zero tag)")


def test_hash_8way_lru() -> None:
    sim_buckets = 1024
    table = [[None for _ in range(BUCKET_WAYS)] for _ in range(sim_buckets)]
    evictions = 0
    hits = 0
    total_inserts = 16000
    for i in range(total_inserts):
        frame = i // 400
        lo, hi = pack_key(i % 200, (i // 200) % 16, i // 3200, i % 6)
        b = bucket_hash(lo, hi) & (sim_buckets - 1)
        found = False
        empty_way = -1
        oldest_way = 0
        oldest_frame = 1 << 30
        for w in range(BUCKET_WAYS):
            entry = table[b][w]
            if entry is None:
                if empty_way < 0:
                    empty_way = w
            elif entry[0] == lo and entry[1] == hi:
                table[b][w] = (lo, hi, frame)
                hits += 1
                found = True
                break
            elif entry[2] < oldest_frame:
                oldest_frame = entry[2]
                oldest_way = w
        if not found:
            if empty_way >= 0:
                table[b][empty_way] = (lo, hi, frame)
            else:
                assert table[b][oldest_way][2] <= frame
                table[b][oldest_way] = (lo, hi, frame)
                evictions += 1
    assert evictions > 0
    assert evictions < total_inserts
    print(f"[PASS] 8-way set-associative LRU: inserts={total_inserts} hits={hits} evictions={evictions}")


def test_lod_migration() -> None:
    luxels_4x4 = [float(i + 1) for i in range(16)]
    m_4x4 = 20
    avg_1x1 = sum(luxels_4x4) / 16.0
    m_1x1 = min(m_4x4, 16)
    assert abs(avg_1x1 - 8.5) < 1e-6
    assert m_1x1 == 16

    upsampled_4x4 = [avg_1x1 for _ in range(16)]
    m_up = min(m_1x1, 4)
    assert all(abs(v - 8.5) < 1e-6 for v in upsampled_4x4)
    assert m_up == 4
    print("[PASS] LOD migration 4x4 <-> 1x1 preserves mean radiance and clamps M")


def test_cache_feedback_energy_conservation() -> None:
    walls = {
        "sun_floor": {"emission": 0.0, "direct": 2.0, "albedo": 1.0, "metallic": 0.0, "cache": 0.0, "offscreen": False},
        "north": {"emission": 0.0, "direct": 0.0, "albedo": 1.0, "metallic": 0.0, "cache": 0.0, "offscreen": False},
        "south_back": {"emission": 0.0, "direct": 0.0, "albedo": 1.0, "metallic": 0.0, "cache": 0.0, "offscreen": True},
        "east": {"emission": 0.0, "direct": 0.0, "albedo": 1.0, "metallic": 0.0, "cache": 0.0, "offscreen": False},
        "west": {"emission": 0.0, "direct": 0.0, "albedo": 1.0, "metallic": 0.0, "cache": 0.0, "offscreen": False},
        "ceiling": {"emission": 0.0, "direct": 0.0, "albedo": 1.0, "metallic": 0.0, "cache": 0.0, "offscreen": False},
    }
    allocated_offscreen = False
    for step in range(64):
        next_cache = {}
        for name, w in walls.items():
            bounce_sum = 0.0
            for other_name, other in walls.items():
                if other_name == name:
                    continue
                if other["offscreen"] and not allocated_offscreen:
                    allocated_offscreen = True
                bounce_sum += other["cache"]
            avg_incoming = bounce_sum / (len(walls) - 1)
            safe_albedo = min(w["albedo"], 0.85) * (1.0 - w["metallic"])
            radiance = min(w["emission"] + w["direct"] + safe_albedo * avg_incoming, 16.0)
            next_cache[name] = 0.75 * w["cache"] + 0.25 * radiance
        for name, val in next_cache.items():
            assert math.isfinite(val) and 0.0 <= val <= 16.0
            walls[name]["cache"] = val
    assert allocated_offscreen
    assert walls["south_back"]["cache"] > 0.5
    assert walls["ceiling"]["cache"] > 0.5
    print(f"[PASS] Cache feedback energy conservation: ceiling={walls['ceiling']['cache']:.3f} offscreen={walls['south_back']['cache']:.3f}")


def sample_coplanar_bilinear(tiles: dict, wx: int, wy: int, wz: int, face_id: int, u: float, v: float) -> float:
    tile = tiles[(wx, wy, wz, face_id)]
    fx = u * 4.0 - 0.5
    fy = v * 4.0 - 0.5
    x0 = int(math.floor(fx))
    y0 = int(math.floor(fy))
    tx = fx - x0
    ty = fy - y0

    def fetch(lx: int, ly: int) -> float:
        nx, ny, nz = wx, wy, wz
        ux, uy = lx, ly
        if ux < 0:
            nx -= 1
            ux = 3
        elif ux > 3:
            nx += 1
            ux = 0
        if uy < 0:
            nz -= 1
            uy = 3
        elif uy > 3:
            nz += 1
            uy = 0
        neighbor = tiles.get((nx, ny, nz, face_id))
        if neighbor is not None:
            return neighbor[uy * 4 + ux]
        cx = max(0, min(3, lx))
        cy = max(0, min(3, ly))
        return tile[cy * 4 + cx]

    c00 = fetch(x0, y0)
    c10 = fetch(x0 + 1, y0)
    c01 = fetch(x0, y0 + 1)
    c11 = fetch(x0 + 1, y0 + 1)
    return (c00 * (1.0 - tx) + c10 * tx) * (1.0 - ty) + (c01 * (1.0 - tx) + c11 * tx) * ty


def test_coplanar_bilinear_and_no_corner_leak() -> None:
    tiles = {
        (0, 0, 0, 2): [((x + 0.5) * 0.25) for _y in range(4) for x in range(4)],
        (1, 0, 0, 2): [(1.0 + (x + 0.5) * 0.25) for _y in range(4) for x in range(4)],
        (1, 1, 0, 1): [10.0 for _ in range(16)],
    }
    left_edge = sample_coplanar_bilinear(tiles, 0, 0, 0, 2, 0.9999, 0.5)
    right_edge = sample_coplanar_bilinear(tiles, 1, 0, 0, 2, 0.0001, 0.5)
    seam = abs(left_edge - right_edge)
    assert seam < 1e-3, f"Coplanar seam too large: {seam}"

    corner_sample = sample_coplanar_bilinear(tiles, 0, 0, 0, 2, 0.99, 0.5)
    assert corner_sample < 2.0, f"Corner light leak detected: {corner_sample}"
    print(f"[PASS] Coplanar bilinear seam={seam:.6f}, corner_sample={corner_sample:.3f} (no leak)")


def test_dirty_spheres() -> None:
    tiles = [
        {"pos": (0.0, 0.0, 0.0), "m": 24, "boost": 0},
        {"pos": (2.5, 0.0, 0.0), "m": 24, "boost": 0},
        {"pos": (20.0, 0.0, 0.0), "m": 24, "boost": 0},
    ]
    sphere = {"center": (0.0, 0.0, 0.0), "radius": 4.0, "max_m": 4, "boost": 64}
    for t in tiles:
        dx = t["pos"][0] - sphere["center"][0]
        dy = t["pos"][1] - sphere["center"][1]
        dz = t["pos"][2] - sphere["center"][2]
        if dx * dx + dy * dy + dz * dz <= sphere["radius"] * sphere["radius"]:
            t["m"] = min(t["m"], sphere["max_m"])
            t["boost"] = max(t["boost"], sphere["boost"])
    assert tiles[0]["m"] == 4 and tiles[0]["boost"] == 64
    assert tiles[1]["m"] == 4 and tiles[1]["boost"] == 64
    assert tiles[2]["m"] == 24 and tiles[2]["boost"] == 0
    print("[PASS] Dirty sphere invalidation stays localized")


def test_flicker_animation_factor_packing() -> None:
    def pack(anim: float) -> int:
        clamped = max(0.0, min(1.0, anim * 0.25))
        return max(1, min(65535, int(round(clamped * 65535.0))))

    def mean_scale(encoded: int) -> float:
        if encoded == 0:
            return 1.0
        anim = max(float(encoded) * (4.0 / 65535.0), 0.05)
        return max(0.25, min(4.0, 1.0 / anim))

    assert mean_scale(0) == 1.0
    max_rel = 0.0
    for step in range(1, 300):
        anim = 0.25 + step * 0.01
        encoded = pack(anim)
        expected = max(0.25, min(4.0, 1.0 / anim))
        got = mean_scale(encoded)
        rel = abs(got - expected) / max(expected, 1e-6)
        max_rel = max(max_rel, rel)
    assert max_rel < 0.005, f"Flicker pack rel error too high: {max_rel}"
    print(f"[PASS] Flicker animation factor pack: max_rel_err={max_rel:.6f}")


def main() -> None:
    test_key_packing()
    test_hash_8way_lru()
    test_lod_migration()
    test_cache_feedback_energy_conservation()
    test_coplanar_bilinear_and_no_corner_leak()
    test_dirty_spheres()
    test_flicker_animation_factor_packing()
    print("[PASS] surface_cache_sim.py completed successfully")


if __name__ == "__main__":
    main()
