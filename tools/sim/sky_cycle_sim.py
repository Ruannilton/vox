import math
import sys

SOLAR_TILT_RADIANS = math.radians(22.0)
MOON_CYCLE_DAYS = 8
REPLAY_FIXED_DAY_FRACTION = 0.42
LEGACY_SUN_DIRECTION = (0.5016, 0.8025, 0.3010)

NIGHT_ZENITH_COLOR = (0.022, 0.036, 0.085)
TWILIGHT_ZENITH_COLOR = (0.11, 0.16, 0.34)
DAY_ZENITH_COLOR = (0.18, 0.42, 0.86)

NIGHT_HORIZON_COLOR = (0.055, 0.085, 0.155)
TWILIGHT_HORIZON_COLOR = (0.78, 0.38, 0.24)
DAY_HORIZON_COLOR = (0.46, 0.62, 0.82)

SUN_HORIZON_COLOR = (1.0, 0.52, 0.24)
SUN_HIGH_COLOR = (1.0, 0.98, 0.92)
MOON_LIGHT_COLOR = (0.16, 0.23, 0.38)

SKY_GLOW_COLOR = (1.0, 0.46, 0.18)
NIGHT_GROUND_COLOR = (0.025, 0.035, 0.065)
DAY_GROUND_COLOR = (0.18, 0.22, 0.24)


def clamp(x, low, high):
    return max(low, min(high, x))


def lerp(a, b, t):
    return a + (b - a) * t


def lerp3(a, b, t):
    return (lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t))


def scale3(v, s):
    return (v[0] * s, v[1] * s, v[2] * s)


def dot3(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def length3(v):
    return math.sqrt(dot3(v, v))


def normalize3(v):
    length = length3(v)
    if length <= 1e-12:
        return (0.0, 1.0, 0.0)
    inv = 1.0 / length
    return (v[0] * inv, v[1] * inv, v[2] * inv)


def smoothstep(edge0, edge1, x):
    denom = edge1 - edge0
    if abs(denom) <= 1e-6:
        return 1.0 if x >= edge1 else 0.0
    t = clamp((x - edge0) / denom, 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def luminance(color):
    return 0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]


def sky_state(day_fraction, day_index):
    fraction = day_fraction % 1.0
    sun_angle = (fraction - 0.25) * math.tau
    cos_tilt = math.cos(SOLAR_TILT_RADIANS)
    sin_tilt = math.sin(SOLAR_TILT_RADIANS)
    sun_sin = math.sin(sun_angle)
    sun_direction = normalize3((math.cos(sun_angle), sun_sin * cos_tilt, sun_sin * sin_tilt))
    moon_direction = (-sun_direction[0], -sun_direction[1], -sun_direction[2])

    sun_elevation = sun_direction[1]
    moon_elevation = moon_direction[1]

    moon_phase = (day_index % MOON_CYCLE_DAYS) / float(MOON_CYCLE_DAYS)
    moon_illumination = 0.5 + 0.5 * math.cos(moon_phase * math.tau)
    moon_phase_brightness = lerp(0.55, 1.0, moon_illumination)

    sun_intensity = smoothstep(0.02, 0.24, sun_elevation)
    moon_intensity = smoothstep(0.02, 0.24, moon_elevation)
    if sun_elevation >= 0.0:
        primary_light_direction = normalize3((sun_direction[0], max(sun_direction[1], 0.04), sun_direction[2]))
        high_factor = smoothstep(0.04, 0.45, sun_elevation)
        color = lerp3(SUN_HORIZON_COLOR, SUN_HIGH_COLOR, high_factor)
        primary_light_color = scale3(color, sun_intensity)
    else:
        primary_light_direction = normalize3((moon_direction[0], max(moon_direction[1], 0.04), moon_direction[2]))
        primary_light_color = scale3(MOON_LIGHT_COLOR, moon_intensity * moon_phase_brightness)

    day_weight = smoothstep(-0.08, 0.30, sun_elevation)
    twilight_weight = (1.0 - smoothstep(0.0, 0.26, abs(sun_elevation))) * smoothstep(-0.24, -0.02, sun_elevation)
    night_weight = smoothstep(0.04, -0.18, sun_elevation)

    base_zenith = lerp3(NIGHT_ZENITH_COLOR, DAY_ZENITH_COLOR, day_weight)
    sky_zenith = lerp3(base_zenith, TWILIGHT_ZENITH_COLOR, twilight_weight * 0.65)

    base_horizon = lerp3(NIGHT_HORIZON_COLOR, DAY_HORIZON_COLOR, day_weight)
    sky_horizon = lerp3(base_horizon, TWILIGHT_HORIZON_COLOR, twilight_weight * 0.85)

    sky_glow_strength = twilight_weight * 0.75
    ambient_ground = lerp3(NIGHT_GROUND_COLOR, DAY_GROUND_COLOR, day_weight)
    star_intensity = smoothstep(-0.02, -0.18, sun_elevation)
    exposure = lerp(1.0, 1.35, night_weight)

    return {
        "primary_light_direction": primary_light_direction,
        "primary_light_color": primary_light_color,
        "sun_direction": sun_direction,
        "moon_direction": moon_direction,
        "sky_zenith": sky_zenith,
        "sky_horizon": sky_horizon,
        "sky_glow_color": SKY_GLOW_COLOR,
        "sky_glow_strength": sky_glow_strength,
        "ambient_ground": ambient_ground,
        "exposure": exposure,
        "star_intensity": star_intensity,
        "moon_phase": moon_phase,
        "moon_illumination": moon_illumination,
        "sun_elevation": sun_elevation,
        "day_fraction": fraction,
    }


def main():
    steps = 1440
    max_primary_delta = 0.0
    max_horizon_delta = 0.0
    max_zenith_delta = 0.0
    max_exposure_delta = 0.0
    min_horizon_lum = float("inf")
    min_zenith_lum = float("inf")
    day_peak_lum = 0.0
    night_peak_lum = 0.0

    for day_index in range(MOON_CYCLE_DAYS):
        previous = sky_state(0.0, day_index)
        for step in range(1, steps + 1):
            current = sky_state((step % steps) / float(steps), day_index)
            for key in ("primary_light_direction", "sun_direction", "moon_direction"):
                norm = length3(current[key])
                assert abs(norm - 1.0) < 1e-5, f"{key} not unit length: {norm}"
            assert current["primary_light_direction"][1] > 0.0

            cur_lum = luminance(current["primary_light_color"])
            prev_lum = luminance(previous["primary_light_color"])
            if dot3(current["primary_light_direction"], previous["primary_light_direction"]) < 0.99:
                assert cur_lum == 0.0 and prev_lum == 0.0, (
                    f"shadow jump on day {day_index} step {step}: {prev_lum} -> {cur_lum}"
                )

            max_primary_delta = max(max_primary_delta, abs(cur_lum - prev_lum))
            max_horizon_delta = max(
                max_horizon_delta,
                length3(tuple(current["sky_horizon"][i] - previous["sky_horizon"][i] for i in range(3))),
            )
            max_zenith_delta = max(
                max_zenith_delta,
                length3(tuple(current["sky_zenith"][i] - previous["sky_zenith"][i] for i in range(3))),
            )
            max_exposure_delta = max(max_exposure_delta, abs(current["exposure"] - previous["exposure"]))

            min_horizon_lum = min(min_horizon_lum, luminance(current["sky_horizon"]))
            min_zenith_lum = min(min_zenith_lum, luminance(current["sky_zenith"]))
            if current["sun_elevation"] > 0.0:
                day_peak_lum = max(day_peak_lum, cur_lum)
            else:
                night_peak_lum = max(night_peak_lum, cur_lum)
            previous = current

    assert max_primary_delta < 0.05, f"primary delta too high: {max_primary_delta}"
    assert max_horizon_delta < 0.05, f"horizon delta too high: {max_horizon_delta}"
    assert max_zenith_delta < 0.05, f"zenith delta too high: {max_zenith_delta}"
    assert max_exposure_delta < 0.02, f"exposure delta too high: {max_exposure_delta}"
    assert min_horizon_lum >= 0.05, f"night horizon too dark: {min_horizon_lum}"
    assert min_zenith_lum >= 0.025, f"night zenith too dark: {min_zenith_lum}"
    assert day_peak_lum > 3.0 * night_peak_lum

    replay_sky = sky_state(REPLAY_FIXED_DAY_FRACTION, 0)
    legacy_dot = dot3(replay_sky["primary_light_direction"], normalize3(LEGACY_SUN_DIRECTION))
    assert legacy_dot > 0.99, f"replay sun mismatch: dot={legacy_dot}"

    print(
        f"sky_cycle_sim OK: max_primary_delta={max_primary_delta:.4f} "
        f"max_horizon_delta={max_horizon_delta:.4f} max_zenith_delta={max_zenith_delta:.4f} "
        f"min_horizon_lum={min_horizon_lum:.4f} min_zenith_lum={min_zenith_lum:.4f} "
        f"replay_sun_dot={legacy_dot:.5f}"
    )


if __name__ == "__main__":
    main()
