import math
import sys

ENTITY_LIGHT_GLOBAL_FLAG_ENABLED = 1 << 0
ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR = 1 << 1
ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT = 1 << 2
RENDER_FLAG_LIT = 1 << 5
RENDER_FLAG_SUN_SHADOWS = 1 << 6
RENDER_FLAG_ENTITY_SHADOWS = 1 << 7
RENDER_FLAG_VOXEL_AO = 1 << 8
RENDER_FLAG_DIRECT_GRID = 1 << 9
RENDER_FLAG_GI_BOUNCE_SHADOWS = 1 << 10

GRID_DIRECT_MAX_LIGHTS_PER_CELL = 16
GI_RADIANCE_CLAMP = 16.0


def build_flags(
    lit: bool,
    shadow_mode: str,
    ao_enabled: bool,
    direct_mode: str,
    gi_enabled: bool,
    gi_bounce_shadows: bool,
) -> int:
    needs_grid = lit and (direct_mode != "off" or gi_enabled)
    flags = 0
    if needs_grid:
        flags |= ENTITY_LIGHT_GLOBAL_FLAG_ENABLED
    if lit and direct_mode == "restir_di":
        flags |= ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR
    if lit:
        flags |= RENDER_FLAG_LIT
    if lit and shadow_mode in ("sun_only", "full"):
        flags |= RENDER_FLAG_SUN_SHADOWS
    if lit and shadow_mode == "full":
        flags |= RENDER_FLAG_ENTITY_SHADOWS
    if lit and ao_enabled:
        flags |= RENDER_FLAG_VOXEL_AO
    if lit and direct_mode == "grid_direct":
        flags |= RENDER_FLAG_DIRECT_GRID
    if lit and gi_enabled and gi_bounce_shadows:
        flags |= RENDER_FLAG_GI_BOUNCE_SHADOWS
    return flags


def composite_variant(flags: int) -> int:
    if (flags & RENDER_FLAG_LIT) == 0:
        return 0
    sun_shadows = (flags & RENDER_FLAG_SUN_SHADOWS) != 0
    direct_grid_shadows = (
        (flags & RENDER_FLAG_DIRECT_GRID) != 0
        and (flags & RENDER_FLAG_ENTITY_SHADOWS) != 0
    )
    if sun_shadows or direct_grid_shadows:
        return 2
    return 1


def simulate_direct_grid(
    flags: int,
    lights_in_cell: list[dict],
    bda_valid: bool,
) -> tuple[tuple[float, float, float], int, int]:
    if (flags & ENTITY_LIGHT_GLOBAL_FLAG_ENABLED) == 0:
        return (0.0, 0.0, 0.0), 0, 0
    assert bda_valid, "BDA nulo acessado no GridDirect"
    shadows_enabled = (flags & RENDER_FLAG_ENTITY_SHADOWS) != 0
    count = min(len(lights_in_cell), GRID_DIRECT_MAX_LIGHTS_PER_CELL)
    total = [0.0, 0.0, 0.0]
    shadow_rays = 0
    for index in range(count):
        light = lights_in_cell[index]
        visibility = 1.0
        if shadows_enabled and light["cast_shadows"]:
            shadow_rays += 1
            visibility = 0.0 if light["occluded"] else 1.0
        for channel in range(3):
            total[channel] += light["radiance"][channel] * visibility
    clamped = tuple(min(c, GI_RADIANCE_CLAMP) for c in total)
    return clamped, count, shadow_rays


def simulate_wf_hit_shade(
    flags: int,
    sun_contrib: tuple[float, float, float],
    nee_radiance: tuple[float, float, float],
    bda_valid: bool,
) -> tuple[tuple[float, float, float], int]:
    nee_contrib = (0.0, 0.0, 0.0)
    if (flags & ENTITY_LIGHT_GLOBAL_FLAG_ENABLED) != 0:
        assert bda_valid, "BDA nulo acessado no NEE do wf_hit_shade"
        nee_contrib = nee_radiance
    bounce_shadows = (flags & RENDER_FLAG_GI_BOUNCE_SHADOWS) != 0
    if not bounce_shadows:
        immediate = tuple(
            min(sun_contrib[c] + nee_contrib[c], GI_RADIANCE_CLAMP)
            for c in range(3)
        )
        return immediate, 0
    emitted = 1 if (sum(sun_contrib) + sum(nee_contrib)) > 1e-6 else 0
    return (0.0, 0.0, 0.0), emitted


def simulate_shade_surface(flags: int, variant: int, albedo, emission, sun_occluded: bool, ao_value: float):
    if variant == 0 or (flags & RENDER_FLAG_LIT) == 0:
        return tuple(albedo[c] + emission[c] for c in range(3)), 0, 0
    allow_ray_shadows = variant == 2
    sun_ray = 1 if (allow_ray_shadows and (flags & RENDER_FLAG_SUN_SHADOWS) != 0) else 0
    sun_vis = (0.0 if sun_occluded else 1.0) if sun_ray else 1.0
    ao_eval = 1 if (flags & RENDER_FLAG_VOXEL_AO) != 0 else 0
    ao = ao_value if ao_eval else 1.0
    color = tuple(albedo[c] * (sun_vis + 0.25 * ao) + emission[c] for c in range(3))
    return color, sun_ray, ao_eval


def main() -> int:
    many_lights = [
        {
            "radiance": (0.2, 0.1, 0.05),
            "cast_shadows": True,
            "occluded": (i % 2 == 0),
        }
        for i in range(40)
    ]

    unlit_flags = build_flags(False, "full", True, "restir_di", True, True)
    assert composite_variant(unlit_flags) == 0
    unlit_color, sun_rays, ao_evals = simulate_shade_surface(
        unlit_flags, 0, (0.5, 0.4, 0.3), (0.1, 0.0, 0.0), True, 0.3
    )
    assert unlit_color == (0.6, 0.4, 0.3)
    assert sun_rays == 0 and ao_evals == 0

    low_flags = build_flags(True, "off", True, "grid_direct", False, False)
    assert composite_variant(low_flags) == 1
    grid_rad, evaluated, grid_shadow_rays = simulate_direct_grid(low_flags, many_lights, True)
    assert evaluated == GRID_DIRECT_MAX_LIGHTS_PER_CELL
    assert grid_shadow_rays == 0
    assert all(c > 0.0 for c in grid_rad)

    med_flags = build_flags(True, "sun_only", True, "grid_direct", False, False)
    assert composite_variant(med_flags) == 2
    _, sun_rays, ao_evals = simulate_shade_surface(
        med_flags, 2, (0.5, 0.5, 0.5), (0.0, 0.0, 0.0), True, 0.5
    )
    assert sun_rays == 1 and ao_evals == 1
    _, _, med_grid_shadows = simulate_direct_grid(med_flags, many_lights, True)
    assert med_grid_shadows == 0

    full_grid_flags = build_flags(True, "full", False, "grid_direct", False, False)
    assert composite_variant(full_grid_flags) == 2
    _, _, full_grid_shadows = simulate_direct_grid(full_grid_flags, many_lights, True)
    assert full_grid_shadows == GRID_DIRECT_MAX_LIGHTS_PER_CELL

    no_grid_flags = build_flags(True, "off", False, "off", False, False)
    rad, count, s_rays = simulate_direct_grid(no_grid_flags, many_lights, bda_valid=False)
    assert rad == (0.0, 0.0, 0.0) and count == 0 and s_rays == 0

    pt_no_bounce_shadows = build_flags(True, "full", True, "restir_di", True, False)
    imm, emitted = simulate_wf_hit_shade(
        pt_no_bounce_shadows, (10.0, 8.0, 6.0), (12.0, 12.0, 12.0), bda_valid=True
    )
    assert emitted == 0
    assert all(math.isclose(c, GI_RADIANCE_CLAMP) for c in imm)

    pt_with_bounce_shadows = build_flags(True, "full", True, "restir_di", True, True)
    imm2, emitted2 = simulate_wf_hit_shade(
        pt_with_bounce_shadows, (1.0, 1.0, 1.0), (0.5, 0.5, 0.5), bda_valid=True
    )
    assert emitted2 == 1 and imm2 == (0.0, 0.0, 0.0)

    print("lighting_toggles_sim OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
