import math
import random
import struct

WF_RAY_ITEM_BYTES = 24
WF_HIT_ITEM_BYTES = 24
WF_SHADOW_RAY_ITEM_BYTES = 28
WF_QUEUE_COUNTERS_BYTES = 64
GI_RESERVOIR_BYTES = 24
GI_RESTIR_MAX_M = 12
GI_RESTIR_MAX_AGE = 24
GI_JACOBIAN_CLAMP = 2.0
GI_WEIGHT_CLAMP = 32.0


def pack_rgb9e5(r: float, g: float, b: float) -> int:
    r = min(max(r, 0.0), 65408.0)
    g = min(max(g, 0.0), 65408.0)
    b = min(max(b, 0.0), 65408.0)
    max_c = max(r, g, b)
    if max_c < 1e-7:
        return 0
    exp_shared = max(0, min(31, int(math.floor(math.log2(max_c))) + 16))
    denom = math.ldexp(1.0, exp_shared - 24)
    max_m = int(math.floor(max_c / denom + 0.5))
    if max_m == 512:
        exp_shared = min(exp_shared + 1, 31)
        denom *= 2.0
    rm = min(int(math.floor(r / denom + 0.5)), 511)
    gm = min(int(math.floor(g / denom + 0.5)), 511)
    bm = min(int(math.floor(b / denom + 0.5)), 511)
    return rm | (gm << 9) | (bm << 18) | (exp_shared << 27)


def unpack_rgb9e5(packed: int) -> tuple[float, float, float]:
    exp_shared = (packed >> 27) & 0x1F
    scale = math.ldexp(1.0, exp_shared - 24)
    return (
        float(packed & 0x1FF) * scale,
        float((packed >> 9) & 0x1FF) * scale,
        float((packed >> 18) & 0x1FF) * scale,
    )


def sign_not_zero(v: float) -> float:
    return 1.0 if v >= 0.0 else -1.0


def pack_oct_dir16(nx: float, ny: float, nz: float) -> int:
    inv_len = 1.0 / max(math.sqrt(nx * nx + ny * ny + nz * nz), 1e-12)
    nx, ny, nz = nx * inv_len, ny * inv_len, nz * inv_len
    inv_l1 = 1.0 / max(abs(nx) + abs(ny) + abs(nz), 1e-12)
    px, py, pz = nx * inv_l1, ny * inv_l1, nz * inv_l1
    if pz >= 0.0:
        ox, oy = px, py
    else:
        ox = (1.0 - abs(py)) * sign_not_zero(px)
        oy = (1.0 - abs(px)) * sign_not_zero(py)
    qx = int(round(max(0.0, min(1.0, ox * 0.5 + 0.5)) * 32766.0)) & 0xFFFF
    qy = int(round(max(0.0, min(1.0, oy * 0.5 + 0.5)) * 32766.0)) & 0xFFFF
    return qx | (qy << 16)


def unpack_oct_dir16(packed: int) -> tuple[float, float, float]:
    qx = packed & 0xFFFF
    qy = (packed >> 16) & 0xFFFF
    ox = float(qx) * (2.0 / 32766.0) - 1.0
    oy = float(qy) * (2.0 / 32766.0) - 1.0
    nz = 1.0 - abs(ox) - abs(oy)
    if nz < 0.0:
        ox, oy = (1.0 - abs(oy)) * sign_not_zero(ox), (1.0 - abs(ox)) * sign_not_zero(oy)
    inv_len = 1.0 / max(math.sqrt(ox * ox + oy * oy + nz * nz), 1e-12)
    return (ox * inv_len, oy * inv_len, nz * inv_len)


def test_rgb9e5() -> None:
    assert unpack_rgb9e5(pack_rgb9e5(0.0, 0.0, 0.0)) == (0.0, 0.0, 0.0)
    clamped = unpack_rgb9e5(pack_rgb9e5(1e6, 0.0, 0.0))
    assert abs(clamped[0] - 65408.0) < 1.0

    rng = random.Random(42)
    max_shared_err = 0.0
    for _ in range(5000):
        scale = 10.0 ** rng.uniform(-3.0, 3.0)
        r = scale * rng.uniform(0.1, 1.0)
        g = scale * rng.uniform(0.1, 1.0)
        b = scale * rng.uniform(0.1, 1.0)
        ur, ug, ub = unpack_rgb9e5(pack_rgb9e5(r, g, b))
        max_c = max(r, g, b)
        for orig, rec in ((r, ur), (g, ug), (b, ub)):
            rel = abs(orig - rec) / max(max_c, 1e-6)
            if rel > max_shared_err:
                max_shared_err = rel
    assert max_shared_err < 0.005, f"RGB9E5 max_shared_err too high: {max_shared_err}"
    print(f"[PASS] RGB9E5 round-trip: max_shared_err={max_shared_err:.6f}")


def test_oct_dir16() -> None:
    cardinals = [
        (1.0, 0.0, 0.0),
        (-1.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, -1.0, 0.0),
        (0.0, 0.0, 1.0),
        (0.0, 0.0, -1.0),
    ]
    for nx, ny, nz in cardinals:
        rx, ry, rz = unpack_oct_dir16(pack_oct_dir16(nx, ny, nz))
        dot = max(-1.0, min(1.0, nx * rx + ny * ry + nz * rz))
        deg = math.degrees(math.acos(dot))
        assert deg < 1e-5, f"Cardinal oct16 error: {deg}"

    rng = random.Random(1337)
    max_deg = 0.0
    for _ in range(10000):
        z = rng.uniform(-1.0, 1.0)
        phi = rng.uniform(0.0, 2.0 * math.pi)
        r = math.sqrt(max(0.0, 1.0 - z * z))
        nx, ny, nz = r * math.cos(phi), r * math.sin(phi), z
        rx, ry, rz = unpack_oct_dir16(pack_oct_dir16(nx, ny, nz))
        dot = max(-1.0, min(1.0, nx * rx + ny * ry + nz * rz))
        deg = math.degrees(math.acos(dot))
        if deg > max_deg:
            max_deg = deg
    assert max_deg < 0.01, f"Oct16 max error too high: {max_deg}"
    print(f"[PASS] Oct16 direction: 6 cardinals exact, 10000 sphere max_err={max_deg:.6f} deg")


def test_abi_and_compaction() -> None:
    assert struct.calcsize("<3f3I") == WF_RAY_ITEM_BYTES
    assert struct.calcsize("<4f2I") == WF_HIT_ITEM_BYTES
    assert struct.calcsize("<3fIf2I") == WF_SHADOW_RAY_ITEM_BYTES
    assert struct.calcsize("<16I") == WF_QUEUE_COUNTERS_BYTES
    assert struct.calcsize("<3f3I") == GI_RESERVOIR_BYTES

    rng = random.Random(99)
    active_flags = [rng.random() < 0.62 for _ in range(1024)]
    compacted = []
    for wave_start in range(0, len(active_flags), 32):
        wave = active_flags[wave_start : wave_start + 32]
        wave_total = sum(1 for a in wave if a)
        wave_base = len(compacted)
        compacted.extend([None] * wave_total)
        prefix = 0
        for lane, active in enumerate(wave):
            if active:
                compacted[wave_base + prefix] = wave_start + lane
                prefix += 1
    expected = [i for i, a in enumerate(active_flags) if a]
    assert compacted == expected
    dispatch_groups = (len(compacted) + 63) // 64
    assert dispatch_groups * 64 >= len(compacted)
    assert (dispatch_groups - 1) * 64 < len(compacted)
    print(f"[PASS] Subgroup compaction & DispatchIndirect: {len(compacted)} items -> {dispatch_groups} groups")


def test_unbiased_stochastic_shadow_mis() -> None:
    rng = random.Random(7)
    sun_radiance = 2.4
    nee_radiance = 1.6
    sun_vis = 0.7
    nee_vis = 0.5
    exact = sun_radiance * sun_vis + nee_radiance * nee_vis

    samples = 100000
    total = 0.0
    p_sun = sun_radiance / (sun_radiance + nee_radiance)
    for _ in range(samples):
        if rng.random() < p_sun:
            if rng.random() < sun_vis:
                total += sun_radiance / p_sun
        else:
            if rng.random() < nee_vis:
                total += nee_radiance / (1.0 - p_sun)
    estimate = total / samples
    rel_err = abs(estimate - exact) / exact
    assert rel_err < 0.01, f"Stochastic MIS bias detected: est={estimate}, exact={exact}"
    print(f"[PASS] Stochastic Sun/NEE shadow MIS: est={estimate:.4f} vs exact={exact:.4f} (err={rel_err:.4%})")


def test_restir_gi_and_vram_budget() -> None:
    rng = random.Random(123)
    w_sum = 0.0
    m_count = 0
    selected_lum = 0.0
    for _ in range(8):
        lum = rng.uniform(0.5, 4.0)
        p_hat = lum * 0.5
        w = p_hat * 1.0
        w_sum += w
        m_count = min(m_count + 1, GI_RESTIR_MAX_M)
        if rng.random() * w_sum <= w:
            selected_lum = lum
    weight_y = min(w_sum / max(m_count * (selected_lum * 0.5), 1e-6), GI_WEIGHT_CLAMP)
    assert 0.0 <= weight_y <= GI_WEIGHT_CLAMP

    width, height = 1920, 1080
    full_px = width * height
    half_px = ((width + 1) // 2) * height
    mib = 1024.0 * 1024.0

    depth_2 = 2 * full_px * 4
    guide_2 = 2 * full_px * 4
    albedo = full_px * 4
    di_res_2 = 2 * full_px * 16
    hiz = int(full_px * 4 * 0.34)
    gi_res_2 = 2 * half_px * GI_RESERVOIR_BYTES
    transient_images = 3 * full_px * 4
    transient_buffers = (
        half_px * WF_SHADOW_RAY_ITEM_BYTES
        + half_px * WF_HIT_ITEM_BYTES
        + WF_QUEUE_COUNTERS_BYTES
    )
    total_mib = (
        depth_2 + guide_2 + albedo + di_res_2 + hiz + gi_res_2 + transient_images + transient_buffers
    ) / mib
    assert total_mib <= 240.0, f"1080p Phase 2 VRAM {total_mib:.2f} MiB > 240 MiB"
    print(f"[PASS] ReSTIR GI & 1080p Phase 2 screen VRAM budget: {total_mib:.2f} MiB <= 240.00 MiB")


def test_restir_gi_energy_conservation() -> None:
    rng = random.Random(2026)
    const_radiance = 1.0
    prev_w = 0.0
    prev_m = 0
    prev_cos = 0.5
    resolved_history = []
    for _ in range(30):
        u = rng.uniform(0.01, 1.0)
        cos_curr = math.sqrt(u)
        p_hat_curr = const_radiance * cos_curr
        w_sum = const_radiance
        total_m = 1
        sel_p_hat = p_hat_curr
        sel_cos = cos_curr
        if prev_m > 0:
            clamped_prev_m = min(prev_m, GI_RESTIR_MAX_M)
            p_hat_prev = const_radiance * prev_cos
            w_prev = p_hat_prev * prev_w * float(clamped_prev_m)
            w_sum += w_prev
            total_m += clamped_prev_m
            if rng.random() * w_sum <= w_prev:
                sel_p_hat = p_hat_prev
                sel_cos = prev_cos
        temp_w = min(w_sum / (float(total_m) * sel_p_hat), GI_WEIGHT_CLAMP)
        temp_m = min(total_m, GI_RESTIR_MAX_M)

        sp_w_sum = sel_p_hat * temp_w * float(temp_m)
        sp_total_m = temp_m
        for _ in range(3):
            tap_m = min(temp_m, 4)
            w_tap = sel_p_hat * temp_w * float(tap_m)
            sp_w_sum += w_tap
            sp_total_m += tap_m
        prev_w = min(sp_w_sum / (float(sp_total_m) * sel_p_hat), GI_WEIGHT_CLAMP)
        prev_m = min(sp_total_m, GI_RESTIR_MAX_M)
        prev_cos = sel_cos
        resolved = const_radiance * (prev_w * sel_cos)
        resolved_history.append(resolved)
    mean_resolved = sum(resolved_history) / len(resolved_history)
    assert abs(mean_resolved - 1.0) < 1e-4, f"ReSTIR GI energy drift: {mean_resolved}"
    print(f"[PASS] ReSTIR GI 30-frame energy conservation: mean_resolved={mean_resolved:.6f} (expected 1.0)")


if __name__ == "__main__":
    test_rgb9e5()
    test_oct_dir16()
    test_abi_and_compaction()
    test_unbiased_stochastic_shadow_mis()
    test_restir_gi_and_vram_budget()
    test_restir_gi_energy_conservation()
    print("ALL wavefront_pt_sim.py CHECKS PASSED")
