import random

MASK_X0 = 0x11111111
MASK_X3 = 0x88888888
MASK_Z0 = 0x000F000F
MASK_Z3 = 0xF000F000
MASK_Y0 = 0x0000FFFF
MASK_Y1 = 0xFFFF0000
U32_MAX = 0xFFFFFFFF


def bit_index(lx, ly, lz):
    return lx | (lz << 2) | (ly << 4)


def compute_exposed_bitwise(occ, solid, occ_py, s_ny, s_px, s_nx, s_pz, s_nz):
    s = (occ | solid) & U32_MAX
    has_py = (((occ >> 16) & MASK_Y0) | ((occ_py & MASK_Y0) << 16)) & U32_MAX
    has_ny = (((s << 16) & MASK_Y1) | ((s_ny >> 16) & MASK_Y0)) & U32_MAX
    has_px = (((s & ~MASK_X0) >> 1) | ((s_px & MASK_X0) << 3)) & U32_MAX
    has_nx = (((s & ~MASK_X3) << 1) | ((s_nx & MASK_X3) >> 3)) & U32_MAX
    has_pz = (((s & ~MASK_Z0) >> 4) | ((s_pz & MASK_Z0) << 12)) & U32_MAX
    has_nz = (((s & ~MASK_Z3) << 4) | ((s_nz & MASK_Z3) >> 12)) & U32_MAX
    occluded = has_py & has_ny & has_px & has_nx & has_pz & has_nz
    return occ & (~occluded & U32_MAX)


def bit_set(word, x, y, z):
    return ((word >> bit_index(x, y, z)) & 1) != 0


def compute_exposed_bruteforce(occ, solid, occ_py, s_ny, s_px, s_nx, s_pz, s_nz):
    s = (occ | solid) & U32_MAX
    exposed = 0
    for ly in range(2):
        for lz in range(4):
            for lx in range(4):
                bi = bit_index(lx, ly, lz)
                if not ((occ >> bi) & 1):
                    continue
                has_py = bit_set(occ, lx, 1, lz) if ly == 0 else bit_set(occ_py, lx, 0, lz)
                has_ny = bit_set(s, lx, 0, lz) if ly == 1 else bit_set(s_ny, lx, 1, lz)
                has_px = bit_set(s, lx + 1, ly, lz) if lx < 3 else bit_set(s_px, 0, ly, lz)
                has_nx = bit_set(s, lx - 1, ly, lz) if lx > 0 else bit_set(s_nx, 3, ly, lz)
                has_pz = bit_set(s, lx, ly, lz + 1) if lz < 3 else bit_set(s_pz, lx, ly, 0)
                has_nz = bit_set(s, lx, ly, lz - 1) if lz > 0 else bit_set(s_nz, lx, ly, 3)
                if not (has_py and has_ny and has_px and has_nx and has_pz and has_nz):
                    exposed |= 1 << bi
    return exposed


def test_random_equivalence():
    rng = random.Random(42)
    for _ in range(1000):
        args = [rng.getrandbits(32) for _ in range(8)]
        got = compute_exposed_bitwise(*args)
        exp = compute_exposed_bruteforce(*args)
        assert got == exp, f"Mismatch: got={got:#010x} exp={exp:#010x} args={args}"
    print("OK random_equivalence (1000 cases)")


def test_edge_cases():
    full = U32_MAX
    assert compute_exposed_bitwise(full, 0, 0, full, full, full, full, full) == 0xFFFF0000
    assert compute_exposed_bitwise(full, 0, full, full, full, full, full, full) == 0
    assert compute_exposed_bitwise(full, 0, full, 0, full, full, full, full) == 0x0000FFFF
    assert compute_exposed_bitwise(full, 0, 0, full, full, full, full, full) != 0
    print("OK edge_cases (solid ceiling, fully enclosed, missing neighbor)")


def test_deep_lake_chunk():
    total_quarters = 0
    kept_quarters = 0
    for by in range(16):
        for bz in range(8):
            for bx in range(8):
                occ = U32_MAX
                occ_py = U32_MAX if by < 15 else 0
                s_ny = U32_MAX
                s_px = U32_MAX
                s_nx = U32_MAX
                s_pz = U32_MAX
                s_nz = U32_MAX
                exposed = compute_exposed_bitwise(occ, 0, occ_py, s_ny, s_px, s_nx, s_pz, s_nz)
                for q in range(4):
                    if ((occ >> (q * 8)) & 0xFF) != 0:
                        total_quarters += 1
                    if ((exposed >> (q * 8)) & 0xFF) != 0:
                        kept_quarters += 1
    reduction = 100.0 * (1.0 - kept_quarters / total_quarters)
    assert total_quarters == 4096 and kept_quarters == 128, (total_quarters, kept_quarters)
    print(f"OK deep_lake_chunk: {total_quarters} -> {kept_quarters} workgroups (-{reduction:.1f}%)")


def test_macro_simulated_layers():
    grid_origin = (-8, -8)
    grid_side = 17
    coords = [
        (0, 0, 0),
        (0, 3, 0),
        (0, 40, 0),
        (-8, -5, 8),
        (8, 31, -8),
        (9, 2, 0),
        (-9, 2, 0),
    ]
    masks = [0] * (grid_side * grid_side)
    for cx, cy, cz in coords:
        dx = cx - grid_origin[0]
        dz = cz - grid_origin[1]
        if 0 <= dx < grid_side and 0 <= dz < grid_side:
            bit = max(0, min(31, cy))
            masks[dx + dz * grid_side] |= 1 << bit

    for gz in range(grid_origin[1], grid_origin[1] + grid_side):
        for gx in range(grid_origin[0], grid_origin[0] + grid_side):
            expected = 0
            for cx, cy, cz in coords:
                if cx == gx and cz == gz:
                    expected |= 1 << max(0, min(31, cy))
            got = masks[(gx - grid_origin[0]) + (gz - grid_origin[1]) * grid_side]
            assert got == expected, (gx, gz, got, expected)
    print("OK macro_simulated_layers (O(1) == O(N))")


def main():
    test_random_equivalence()
    test_edge_cases()
    test_deep_lake_chunk()
    test_macro_simulated_layers()


if __name__ == "__main__":
    main()
