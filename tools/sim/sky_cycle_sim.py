import math

from shader_constants import ENGINE, expect, read_constant

CLOCK = ENGINE / "world_clock.rs"
TYPES = ENGINE / "voxel_types.rs"
STEPS = 4000


def rust(name):
    return read_constant(CLOCK, name)


SUN_DIRECTION, SUN_COLOR, SKY_ZENITH = (
    read_constant(TYPES, name) for name in ("LIGHT_SUN_DIRECTION", "LIGHT_SUN_COLOR", "LIGHT_SKY_ZENITH")
)


def smoothstep(start, end, value):
    amount = min(max((value - start) / (end - start), 0.0), 1.0)
    return amount * amount * (3.0 - 2.0 * amount)


def mix(first, second, amount):
    return [a + (b - a) * amount for a, b in zip(first, second)]


def sun_direction(day_fraction):
    angle = (day_fraction - rust("SUNRISE_FRACTION")) * math.tau
    height = math.hypot(SUN_DIRECTION[1], SUN_DIRECTION[2])
    return [
        math.cos(angle),
        math.sin(angle) * SUN_DIRECTION[1] / height,
        math.sin(angle) * SUN_DIRECTION[2] / height,
    ]


def sky_state(day_fraction, day_index):
    sun = sun_direction(day_fraction)
    elevation = sun[1]
    daylight = smoothstep(rust("DAYLIGHT_START_ELEVATION"), rust("DAYLIGHT_FULL_ELEVATION"), elevation)
    full_elevation = rust("SUN_FULL_ELEVATION")
    if elevation >= 0.0:
        intensity = smoothstep(0.0, full_elevation, elevation)
        warmth = smoothstep(0.0, rust("SUN_WHITE_ELEVATION"), elevation)
        color = mix(rust("SUN_LOW_COLOR"), SUN_COLOR[:3], warmth)
        direction = sun
    else:
        phase = (day_index % rust("MOON_PHASE_COUNT")) / rust("MOON_PHASE_COUNT")
        minimum = rust("MOON_NEW_PHASE_LIGHT")
        fullness = 0.5 + 0.5 * math.cos(phase * math.tau)
        intensity = smoothstep(0.0, full_elevation, -elevation) * (minimum + (1.0 - minimum) * fullness)
        color = rust("MOON_COLOR")
        direction = [-axis for axis in sun]
    return {
        "direction": direction,
        "color": [channel * intensity for channel in color],
        "ambient": mix(rust("NIGHT_AMBIENT_ZENITH"), SKY_ZENITH[:3], daylight),
        "elevation": elevation,
    }


def main():
    largest_jump = 0.0
    darkest_ambient = math.inf
    darkest_direct = math.inf
    for day_index in (0, 4):
        previous = sky_state(0.0, day_index)
        for step in range(1, STEPS + 1):
            current = sky_state(step / STEPS % 1.0, day_index)
            jump = max(abs(a - b) for a, b in zip(current["color"], previous["color"]))
            largest_jump = max(largest_jump, jump)
            alignment = sum(a * b for a, b in zip(current["direction"], previous["direction"]))
            if alignment < 0.99 and sum(current["color"]) > 0.01:
                raise SystemExit(f"FALHOU: a sombra salta no passo {step}")
            darkest_ambient = min(darkest_ambient, sum(current["ambient"]))
            previous = current
        darkest_direct = min(darkest_direct, sum(sky_state(0.0, day_index)["color"]))
    expect(largest_jump < 0.02, f"maior variação de luz entre passos: {largest_jump:.4f}")
    expect(True, "a troca entre sol e lua acontece sem luz direta")
    expect(darkest_ambient > 0.3 and darkest_direct > 0.2, "a noite nunca fica totalmente preta, nem na lua nova")
    expect(sky_state(0.5, 0)["elevation"] > 0.5, "sol alto ao meio-dia")


if __name__ == "__main__":
    main()
