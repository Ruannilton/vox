import json
import math
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import png_min

ROOT = pathlib.Path(__file__).resolve().parents[2]
SHADER = ROOT / "src/assets/shaders/fluid_render.slang"
PARTICLES = ROOT / "src/assets/shaders/fluid_particles.slang"
SUN_COLOR = (1.0, 0.98, 0.92)
SKY_ZENITH = (0.35, 0.5, 0.8)
SKY_REFLECT = (0.42, 0.68, 0.92)
FOAM_COLOR = (0.45, 0.88, 0.96)
MAX_SURFACE_ALPHA = 0.95
SHALLOW_TINT_SCALE = 1.3
SKY_REFLECTION_SCALE = 0.35
DEEP_TINT_SCALE = 0.6
MIN_VISIBLE_DELTA_E = 20.0
SKY_BACKGROUND = (0.0, 0.14, 1.0)
FOG_START = 457.6
FOG_END = 704.0
MAX_EDGE_DELTA_E = 0.5


def saturate(value):
    return max(0.0, min(1.0, value))


def mix(first, second, weight):
    return first + (second - first) * weight


def aces(value):
    return saturate((value * (2.51 * value + 0.03)) / (value * (2.43 * value + 0.59) + 0.14))


def srgb_to_linear(value):
    return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4


def to_lab(linear):
    red, green, blue = linear
    x = (0.4124 * red + 0.3576 * green + 0.1805 * blue) / 0.9505
    y = 0.2126 * red + 0.7152 * green + 0.0722 * blue
    z = (0.0193 * red + 0.1192 * green + 0.9505 * blue) / 1.089

    def curve(value):
        return value ** (1 / 3) if value > 0.008856 else 7.787 * value + 16 / 116

    return 116 * curve(y) - 16, 500 * (curve(x) - curve(y)), 200 * (curve(y) - curve(z))


def average_texture(name):
    width, height, pixels = png_min.decode_png((ROOT / f"mods/core/textures/{name}.png").read_bytes())
    count = width * height
    return tuple(
        sum(srgb_to_linear(pixels[index * 4 + channel] / 255) for index in range(count)) / count
        for channel in range(3)
    )


def lit_ground(albedo):
    return tuple(
        color * (1.4 * sun * 0.8 / math.pi + 0.5 * sky)
        for color, sun, sky in zip(albedo, SUN_COLOR, SKY_ZENITH)
    )


def water_surface(definition, angle_cosine, distance, corrected):
    fresnel = 0.02 + 0.98 * (1 - angle_cosine) ** 5
    depth = max(0.4, min(8.0, distance * 0.08 + 0.6))
    if corrected:
        absorption = definition["absorption_rgb"]
        shallow = [value * SHALLOW_TINT_SCALE for value in definition["scattering_tint"]]
        deep = [value * DEEP_TINT_SCALE for value in definition["scattering_tint"]]
        base_alpha = definition["alpha"]
        reflection_scale = SKY_REFLECTION_SCALE
    else:
        absorption = (0.45, 0.14, 0.08)
        shallow = (0.10, 0.62, 0.78)
        deep = (0.02, 0.14, 0.28)
        base_alpha = 0.68
        reflection_scale = 0.75
    transmittance = [math.exp(-value * depth) for value in absorption]
    color = [
        mix(mix(deep[i], shallow[i], transmittance[i]) * 0.88, SKY_REFLECT[i], fresnel * reflection_scale)
        for i in range(3)
    ]
    alpha = mix(base_alpha, MAX_SURFACE_ALPHA, saturate(fresnel + (1 - transmittance[2]) * 0.35))
    return color, alpha


def composite(ground, color, alpha, reveal_output):
    revealage = 1 - reveal_output
    return [mix(water, below, revealage) for water, below in zip(color, ground)]


def delta_e(first, second):
    lab_first = to_lab([aces(value) for value in first])
    lab_second = to_lab([aces(value) for value in second])
    return math.dist(lab_first, lab_second)


def fog_amount(distance):
    position = saturate((distance - FOG_START) / (FOG_END - FOG_START))
    return position * position * (3 - 2 * position)


def fogged_water(definition, floor, water_distance, floor_distance, fog_before_water):
    color, alpha = water_surface(definition, 0.35, water_distance, True)
    alpha *= 1 - fog_amount(water_distance)
    floor_fog = fog_amount(floor_distance)
    if fog_before_water:
        background = [mix(below, sky, floor_fog) for below, sky in zip(floor, SKY_BACKGROUND)]
        return composite(background, color, alpha, alpha)
    blended = composite(floor, color, alpha, alpha)
    return [mix(value, sky, floor_fog) for value, sky in zip(blended, SKY_BACKGROUND)]


def check_distance_fog(definition):
    floor = lit_ground((0.5, 0.45, 0.35))
    old_worst = 0.0
    new_worst = 0.0
    for water_distance in range(100, 720, 20):
        color, alpha = water_surface(definition, 0.35, water_distance, True)
        alpha *= 1 - fog_amount(water_distance)
        over_sky = composite(SKY_BACKGROUND, color, alpha, alpha)
        old_worst = max(old_worst, delta_e(over_sky, fogged_water(definition, floor, water_distance, FOG_END, False)))
        new_worst = max(new_worst, delta_e(over_sky, fogged_water(definition, floor, water_distance, FOG_END, True)))
    at_border = delta_e(SKY_BACKGROUND, fogged_water(definition, floor, FOG_END, FOG_END, True))
    print(f"neblina: degrau entre agua sobre fundo apagado e sobre o ceu {old_worst:.1f} -> {new_worst:.1f}, borda {at_border:.1f}")
    assert old_worst > MIN_VISIBLE_DELTA_E
    assert new_worst < MAX_EDGE_DELTA_E and at_border < MAX_EDGE_DELTA_E


def check_shader_contract():
    source = SHADER.read_text(encoding="utf-8")
    assert "output.reveal = alpha;" in source
    assert "1.0 - alpha;" not in source
    for name, expected in (
        ("FLUID_MAX_SURFACE_ALPHA", MAX_SURFACE_ALPHA),
        ("FLUID_SHALLOW_TINT_SCALE", SHALLOW_TINT_SCALE),
        ("FLUID_DEEP_TINT_SCALE", DEEP_TINT_SCALE),
        ("FLUID_SKY_REFLECTION_SCALE", SKY_REFLECTION_SCALE),
    ):
        found = re.search(rf"{name} = ([0-9.]+);", source)
        assert found and float(found.group(1)) == expected, name
    for path in (SHADER, PARTICLES):
        assert "output.reveal = 1.0;" not in path.read_text(encoding="utf-8")


def main():
    check_shader_contract()
    definition = json.loads(next((ROOT / "mods/core").rglob("water.json")).read_text(encoding="utf-8"))
    check_distance_fog(definition)
    failures = 0
    for ground_name in ("snow", "stone", "dirt", "sand"):
        if not (ROOT / f"mods/core/textures/{ground_name}.png").exists():
            continue
        ground = lit_ground(average_texture(ground_name))
        for angle_cosine in (1.0, 0.7, 0.35, 0.15):
            for distance in (2.0, 12.0, 40.0):
                results = []
                for corrected in (False, True):
                    color, alpha = water_surface(definition, angle_cosine, distance, corrected)
                    reveal_output = alpha if corrected else 1 - alpha
                    visible_ground = 1 - reveal_output
                    results.append((visible_ground, delta_e(ground, composite(ground, color, alpha, reveal_output))))
                (old_ground, old_delta), (new_ground, new_delta) = results
                if ground_name == "snow" and (new_delta < MIN_VISIBLE_DELTA_E or new_delta <= old_delta):
                    failures += 1
                print(
                    f"{ground_name:6} cos {angle_cosine:.2f} dist {distance:4.0f} | fundo visivel "
                    f"{old_ground:4.0%} -> {new_ground:4.0%} | contraste {old_delta:5.1f} -> {new_delta:5.1f}"
                )
    if failures:
        print(f"FALHA: {failures} casos sobre neve sem contraste suficiente")
        return 1
    print("OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
