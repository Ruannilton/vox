import itertools
import math
import sys

PBR_PI = 3.14159265359
PBR_MIN_ROUGHNESS = 0.04
TRANSLUCENT_EXTINCTION_LOG = 5.5214609
TRANSLUCENT_MAX_TRACE_DISTANCE = 16.0
TRANSLUCENT_EXIT_FACE_ALPHA_SCALE = 0.35
TRANSLUCENT_DEPTH_DARKEN_RATE = 0.22
TRANSLUCENT_DEPTH_DARKEN_FLOOR = 0.80
TRANSLUCENT_DDA_MAX_STEPS = 24
TRANSLUCENT_DDA_EPSILON = 1e-6
TRANSLUCENT_ENTRY_BIAS = 1e-3


def saturate(value):
    return max(0.0, min(1.0, value))


def clamp(value, low, high):
    return max(low, min(high, value))


def dot3(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def normalize3(v):
    length = math.sqrt(dot3(v, v))
    if length <= 1e-8:
        return (0.0, 0.0, 0.0)
    return (v[0] / length, v[1] / length, v[2] / length)


def lerp(a, b, t):
    return a + (b - a) * t


def lerp3(a, b, t):
    return (lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t))


def pbr_distribution_ggx(ndoth, roughness):
    r = clamp(roughness, PBR_MIN_ROUGHNESS, 1.0)
    a = r * r
    a2 = a * a
    ndoth_clamped = saturate(ndoth)
    denom = ndoth_clamped * ndoth_clamped * (a2 - 1.0) + 1.0
    return a2 / max(PBR_PI * denom * denom, 1e-6)


def pbr_geometry_schlick_ggx(ndotx, roughness):
    r = roughness + 1.0
    k = (r * r) / 8.0
    x = saturate(ndotx)
    return x / max(x * (1.0 - k) + k, 1e-6)


def pbr_geometry_smith(ndotv, ndotl, roughness):
    return pbr_geometry_schlick_ggx(ndotv, roughness) * pbr_geometry_schlick_ggx(ndotl, roughness)


def pbr_fresnel_schlick(cos_theta, f0):
    factor = (1.0 - saturate(cos_theta)) ** 5.0
    return (
        f0[0] + (1.0 - f0[0]) * factor,
        f0[1] + (1.0 - f0[1]) * factor,
        f0[2] + (1.0 - f0[2]) * factor,
    )


def pbr_fresnel_schlick_roughness(cos_theta, f0, roughness):
    factor = (1.0 - saturate(cos_theta)) ** 5.0
    max_f = (
        max(1.0 - roughness, f0[0]),
        max(1.0 - roughness, f0[1]),
        max(1.0 - roughness, f0[2]),
    )
    return (
        f0[0] + (max_f[0] - f0[0]) * factor,
        f0[1] + (max_f[1] - f0[1]) * factor,
        f0[2] + (max_f[2] - f0[2]) * factor,
    )


def pbr_direct_brdf(normal, view_dir, light_dir, light_radiance, albedo, roughness, metallic):
    r = clamp(roughness, PBR_MIN_ROUGHNESS, 1.0)
    m = saturate(metallic)
    f0 = lerp3((0.04, 0.04, 0.04), albedo, m)
    ndotl = saturate(dot3(normal, light_dir))
    ndotv = max(dot3(normal, view_dir), 1e-4)
    if ndotl <= 0.0:
        return (0.0, 0.0, 0.0), (0.0, 0.0, 0.0)
    half_vec = normalize3((view_dir[0] + light_dir[0], view_dir[1] + light_dir[1], view_dir[2] + light_dir[2]))
    ndoth = saturate(dot3(normal, half_vec))
    hdotv = saturate(dot3(half_vec, view_dir))
    d = pbr_distribution_ggx(ndoth, r)
    g = pbr_geometry_smith(ndotv, ndotl, r)
    f = pbr_fresnel_schlick(hdotv, f0)
    denom = max(4.0 * ndotv * ndotl, 1e-4)
    spec = ((d * g) / denom)
    specular = (spec * f[0], spec * f[1], spec * f[2])
    kd = (
        (1.0 - f[0]) * (1.0 - m),
        (1.0 - f[1]) * (1.0 - m),
        (1.0 - f[2]) * (1.0 - m),
    )
    diffuse = (kd[0] * albedo[0] / PBR_PI, kd[1] * albedo[1] / PBR_PI, kd[2] * albedo[2] / PBR_PI)
    scale = ndotl * PBR_PI
    diff_out = (diffuse[0] * light_radiance[0] * scale, diffuse[1] * light_radiance[1] * scale, diffuse[2] * light_radiance[2] * scale)
    spec_out = (specular[0] * light_radiance[0] * scale, specular[1] * light_radiance[1] * scale, specular[2] * light_radiance[2] * scale)
    return diff_out, spec_out


def wboit_weight(view_distance, alpha):
    z_norm = max(view_distance, 0.1) * 0.05
    weight = ((alpha + 0.01) ** 2.0) * (10.0 / (1e-5 + z_norm * z_norm + (z_norm * 0.1) ** 6.0))
    return clamp(weight, 1e-2, 128.0)


def translucent_absorption_coefficient(surface_alpha, volume_absorption):
    if volume_absorption > 0.0:
        return volume_absorption
    transmittance = max(1.0 - saturate(surface_alpha), 1e-4)
    return -math.log(transmittance)


def translucent_extinction_distance(absorption_coefficient):
    if absorption_coefficient <= 1e-4:
        return TRANSLUCENT_MAX_TRACE_DISTANCE
    return clamp(
        TRANSLUCENT_EXTINCTION_LOG / absorption_coefficient,
        1.0,
        TRANSLUCENT_MAX_TRACE_DISTANCE,
    )


def translucent_volumetric_alpha(surface_alpha, thickness, volume_absorption):
    clamped_alpha = saturate(surface_alpha)
    extra_thickness = max(thickness - 1.0, 0.0)
    if extra_thickness <= 0.0:
        return clamped_alpha
    sigma = translucent_absorption_coefficient(clamped_alpha, volume_absorption)
    transmittance = (1.0 - clamped_alpha) * math.exp(-sigma * extra_thickness)
    return saturate(1.0 - transmittance)


def translucent_depth_body_factor(thickness):
    extra_thickness = max(thickness - 1.0, 0.0)
    factor = 1.0 - math.exp(-TRANSLUCENT_DEPTH_DARKEN_RATE * extra_thickness)
    return lerp(1.0, TRANSLUCENT_DEPTH_DARKEN_FLOOR, factor)


def trace_same_block_thickness_sim(
    grid,
    entry_position,
    outward_normal,
    ray_direction,
    target_block_id,
    maximum_distance,
):
    safe_dir = [
        ray_direction[i] if abs(ray_direction[i]) >= TRANSLUCENT_DDA_EPSILON else TRANSLUCENT_DDA_EPSILON
        for i in range(3)
    ]
    inv_dir = [1.0 / safe_dir[i] for i in range(3)]
    step = [1 if safe_dir[i] > 0.0 else -1 for i in range(3)]
    t_delta = [abs(inv_dir[i]) for i in range(3)]

    start_pos = [entry_position[i] - outward_normal[i] * TRANSLUCENT_ENTRY_BIAS for i in range(3)]
    voxel = [math.floor(start_pos[i]) for i in range(3)]

    t_max = [
        ((voxel[i] + (1.0 if step[i] > 0 else 0.0)) - entry_position[i]) * inv_dir[i]
        for i in range(3)
    ]

    accumulated = 0.0
    for _ in range(TRANSLUCENT_DDA_MAX_STEPS):
        if grid.get((voxel[0], voxel[1], voxel[2]), 0) != target_block_id:
            break
        axis = 0 if (t_max[0] < t_max[1] and t_max[0] < t_max[2]) else (1 if t_max[1] < t_max[2] else 2)
        next_t = t_max[axis]
        if next_t >= maximum_distance:
            accumulated = maximum_distance
            break
        accumulated = max(next_t, accumulated)
        t_max[axis] += t_delta[axis]
        voxel[axis] += step[axis]
    return accumulated


def wboit_composite(layers, background):
    accum_r = accum_g = accum_b = accum_a = 0.0
    reveal = 1.0
    for color, alpha, view_distance in layers:
        w = wboit_weight(view_distance, alpha)
        accum_r += color[0] * alpha * w
        accum_g += color[1] * alpha * w
        accum_b += color[2] * alpha * w
        accum_a += alpha * w
        reveal *= 1.0 - alpha
    if reveal >= 0.9995:
        return background
    avg_r = accum_r / max(accum_a, 1e-4)
    avg_g = accum_g / max(accum_a, 1e-4)
    avg_b = accum_b / max(accum_a, 1e-4)
    r = saturate(reveal)
    return (
        lerp(avg_r, background[0], r),
        lerp(avg_g, background[1], r),
        lerp(avg_b, background[2], r),
    )


def main():
    failures = 0

    def check(name, cond, detail=""):
        nonlocal failures
        if not cond:
            failures += 1
            print(f"[FAIL] {name}: {detail}")
        else:
            print(f"[PASS] {name}")

    for roughness in [0.04, 0.1, 0.25, 0.5, 0.85, 1.0]:
        for ndoth in [0.0, 0.25, 0.5, 0.9, 1.0]:
            d = pbr_distribution_ggx(ndoth, roughness)
            check(f"D_GGX finite r={roughness} h={ndoth}", math.isfinite(d) and d >= 0.0, str(d))

    for roughness in [0.04, 0.2, 0.5, 1.0]:
        for ndotv in [0.0001, 0.1, 0.5, 1.0]:
            for ndotl in [0.0, 0.2, 1.0]:
                g = pbr_geometry_smith(ndotv, ndotl, roughness)
                check(f"G_Smith range r={roughness} v={ndotv} l={ndotl}", math.isfinite(g) and 0.0 <= g <= 1.0001, str(g))

    f0_dielectric = (0.04, 0.04, 0.04)
    f_norm = pbr_fresnel_schlick(1.0, f0_dielectric)
    f_grazing = pbr_fresnel_schlick(0.0, f0_dielectric)
    check("F_Schlick normal == F0", abs(f_norm[0] - 0.04) < 1e-6, str(f_norm))
    check("F_Schlick grazing == 1.0", abs(f_grazing[0] - 1.0) < 1e-6, str(f_grazing))

    f_r_smooth = pbr_fresnel_schlick_roughness(0.0, f0_dielectric, 0.04)[0]
    f_r_rough = pbr_fresnel_schlick_roughness(0.0, f0_dielectric, 0.9)[0]
    check("F_SchlickRoughness monotonic", f_r_smooth > f_r_rough, f"{f_r_smooth} <= {f_r_rough}")

    normal = (0.0, 1.0, 0.0)
    view_dir = normalize3((0.3, 0.8, 0.2))
    light_dir = normalize3((0.5016, 0.8025, 0.3010))
    albedo = (0.8, 0.6, 0.2)
    diff_metal, spec_metal = pbr_direct_brdf(normal, view_dir, light_dir, (1.4, 1.4, 1.4), albedo, 0.22, 1.0)
    check("Metal diffuse == 0", max(diff_metal) == 0.0, str(diff_metal))
    check("Metal specular > 0", max(spec_metal) > 0.0, str(spec_metal))

    diff_matte, spec_matte = pbr_direct_brdf(normal, view_dir, light_dir, (1.4, 1.4, 1.4), (0.5, 0.5, 0.5), 0.85, 0.0)
    lambert_ref = 0.5 * 1.4 * saturate(dot3(normal, light_dir))
    total_matte = diff_matte[0] + spec_matte[0]
    ratio = total_matte / max(lambert_ref, 1e-6)
    check("Matte exposure parity", 0.75 <= ratio <= 1.35, f"ratio={ratio:.3f}")

    layers = [
        ((0.2, 0.8, 1.0), 0.45, 2.0),
        ((0.1, 0.4, 0.9), 0.55, 8.0),
        ((0.9, 0.2, 0.5), 0.60, 20.0),
    ]
    bg = (0.3, 0.3, 0.3)
    ref = wboit_composite(layers, bg)
    max_err = 0.0
    for perm in itertools.permutations(layers):
        out = wboit_composite(list(perm), bg)
        max_err = max(max_err, abs(out[0] - ref[0]), abs(out[1] - ref[1]), abs(out[2] - ref[2]))
    check("WBOIT order independence (6 perms)", max_err < 1e-6, f"max_err={max_err}")

    near_red = ((1.0, 0.0, 0.0), 0.5, 1.0)
    far_blue = ((0.0, 0.0, 1.0), 0.5, 40.0)
    depth_out = wboit_composite([near_red, far_blue], (0.0, 0.0, 0.0))
    check("WBOIT depth priority near > far", depth_out[0] > depth_out[2], str(depth_out))

    identity_out = wboit_composite([], (0.12, 0.34, 0.56))
    check("WBOIT empty identity", identity_out == (0.12, 0.34, 0.56), str(identity_out))

    accum_hdr = 8 * 32.0 * 1.0 * wboit_weight(0.1, 1.0)
    accum_a_hdr = 8 * 1.0 * wboit_weight(0.1, 1.0)
    check("WBOIT fp16 safe accum", accum_hdr < 65504.0 and accum_a_hdr < 65504.0, f"accum={accum_hdr}, a={accum_a_hdr}")

    base_alpha = 0.4
    for ndotv in [1.0, 0.5, 0.1, 0.0]:
        fresnel_g = pbr_fresnel_schlick(ndotv, (0.04, 0.04, 0.04))[0]
        eff_alpha = saturate(base_alpha + fresnel_g * (1.0 - base_alpha))
        check(f"Fresnel alpha boost ndotv={ndotv}", base_alpha <= eff_alpha <= 1.0, str(eff_alpha))

    ice_alpha = (190.0 / 255.0) * 0.72
    frosted_ice_alpha = 190.0 / 255.0
    glass_alpha = 131.1 / 255.0

    check(
        "Single block parity (L <= 1.0)",
        abs(translucent_volumetric_alpha(ice_alpha, 1.0, 0.0) - ice_alpha) < 1e-6
        and abs(translucent_volumetric_alpha(glass_alpha, 0.1, 0.0) - glass_alpha) < 1e-6
        and abs(translucent_depth_body_factor(1.0) - 1.0) < 1e-6,
    )

    prev_ice = 0.0
    prev_frosted = 0.0
    for thickness in [1, 2, 3, 4, 5, 8]:
        a_ice = translucent_volumetric_alpha(ice_alpha, float(thickness), 0.0)
        a_frosted = translucent_volumetric_alpha(frosted_ice_alpha, float(thickness), 0.0)
        check(
            f"Monotonic opacity L={thickness}",
            a_ice > prev_ice and a_frosted > prev_frosted,
            f"ice={a_ice:.4f} frosted={a_frosted:.4f}",
        )
        prev_ice = a_ice
        prev_frosted = a_frosted
    check(
        "Deep pocket near-opaque ice L>=6",
        translucent_volumetric_alpha(ice_alpha, 6.0, 0.0) >= 0.99,
        f"{translucent_volumetric_alpha(ice_alpha, 6.0, 0.0):.5f}",
    )
    check(
        "Deep pocket near-opaque frosted_ice L>=4",
        translucent_volumetric_alpha(frosted_ice_alpha, 4.0, 0.0) >= 0.99,
        f"{translucent_volumetric_alpha(frosted_ice_alpha, 4.0, 0.0):.5f}",
    )

    for count in range(1, 7):
        t_contiguous = 1.0 - translucent_volumetric_alpha(ice_alpha, float(count), 0.0)
        t_separated = 1.0
        for _ in range(count):
            t_separated *= 1.0 - ice_alpha
        check(
            f"Contiguous == separated WBOIT N={count}",
            abs(t_contiguous - t_separated) < 1e-6,
            f"contig={t_contiguous:.8f} sep={t_separated:.8f}",
        )

    t_glass_1 = 1.0 - translucent_volumetric_alpha(glass_alpha, 1.0, 0.0)
    t_ice_3 = 1.0 - translucent_volumetric_alpha(ice_alpha, 3.0, 0.0)
    t_frosted_1 = 1.0 - translucent_volumetric_alpha(frosted_ice_alpha, 1.0, 0.0)
    t_mixed = t_glass_1 * t_ice_3 * t_frosted_1
    t_expected = (1.0 - glass_alpha) * ((1.0 - ice_alpha) ** 3) * (1.0 - frosted_ice_alpha)
    check("Mixed stack transmittance exact", abs(t_mixed - t_expected) < 1e-6, f"{t_mixed:.8f} vs {t_expected:.8f}")

    t_fern_opaque_pixel = 1.0 - translucent_volumetric_alpha(ice_alpha, 1.0, 0.0)
    t_fern_hole_pixel = (1.0 - translucent_volumetric_alpha(ice_alpha, 1.0, 0.0)) * t_ice_3
    check(
        "Cutout fern preserves opaque and hole transparency",
        t_fern_opaque_pixel > t_fern_hole_pixel and abs(t_fern_hole_pixel - (1.0 - ice_alpha) ** 4) < 1e-6,
        f"opaque={t_fern_opaque_pixel:.4f} hole={t_fern_hole_pixel:.4f}",
    )

    a_clear_glass = translucent_volumetric_alpha(0.2, 5.0, 0.05)
    a_dense_ice = translucent_volumetric_alpha(0.2, 5.0, 2.0)
    check("Explicit volume_absorption override", a_dense_ice > a_clear_glass, f"{a_clear_glass:.4f} vs {a_dense_ice:.4f}")

    grid_line = {(x, 0, 0): 10 for x in range(5)}
    grid_line[(5, 0, 0)] = 20
    d_single = trace_same_block_thickness_sim({(0, 0, 0): 10}, (0.0, 0.5, 0.5), (-1.0, 0.0, 0.0), (1.0, 0.0, 0.0), 10, 16.0)
    d_five = trace_same_block_thickness_sim(grid_line, (0.0, 0.5, 0.5), (-1.0, 0.0, 0.0), (1.0, 0.0, 0.0), 10, 16.0)
    check("DDA single block == 1.0", abs(d_single - 1.0) < 1e-4, f"{d_single:.4f}")
    check("DDA 5 contiguous blocks stops at different block", abs(d_five - 5.0) < 1e-4, f"{d_five:.4f}")

    grid_diag = {(0, 0, 0): 10, (0, 0, 1): 10, (1, 0, 1): 10}
    inv_sqrt2 = 1.0 / math.sqrt(2.0)
    d_diag = trace_same_block_thickness_sim(grid_diag, (0.0, 0.5, 0.25), (-1.0, 0.0, 0.0), (inv_sqrt2, 0.0, inv_sqrt2), 10, 16.0)
    check("DDA 45-deg diagonal ~2.475", abs(d_diag - (1.75 * math.sqrt(2.0))) < 1e-3, f"{d_diag:.4f}")

    grid_long = {(x, 0, 0): 10 for x in range(30)}
    d_clamped = trace_same_block_thickness_sim(grid_long, (0.0, 0.5, 0.5), (-1.0, 0.0, 0.0), (1.0, 0.0, 0.0), 10, 8.0)
    check("DDA clamps at maximum_distance", abs(d_clamped - 8.0) < 1e-4, f"{d_clamped:.4f}")

    dense_accum = 8 * 32.0 * 1.0 * wboit_weight(0.1, 1.0)
    dense_accum_a = 8 * 1.0 * wboit_weight(0.1, 1.0)
    check("WBOIT fp16 safe dense layers", dense_accum < 65504.0 and dense_accum_a < 65504.0, f"accum={dense_accum}")

    if failures:
        print(f"\nTOTAL: {failures} falha(s)")
        sys.exit(1)
    print("\nTOTAL: 0 falhas — PBR Cook-Torrance e WBOIT validados")


if __name__ == "__main__":
    main()
