import json
import math
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = (ROOT / "crates/vox-engine/src/mob_aquatic.rs").read_text(encoding="utf-8")
TICKS_PER_SECOND = 60
FAST_TICKS = 3
STEP_SECONDS = FAST_TICKS / TICKS_PER_SECOND
SIMULATED_SECONDS = 3600
FISH_COUNT = 4
LAKE_RADIUS = 11
WATER_SURFACE = 20.8


def rust_constant(name):
    return float(re.search(rf"const {name}: \w+ = ([\d.]+);", SOURCE).group(1))


VERTICAL_RESPONSE = rust_constant("VERTICAL_RESPONSE")
BOTTOM_CLEARANCE = rust_constant("BOTTOM_CLEARANCE")
SURFACE_CLEARANCE = rust_constant("SURFACE_CLEARANCE")
WANDER_TURN = rust_constant("WANDER_RADIANS_PER_TICK")
DEPTH_TURN = rust_constant("DEPTH_VARIATION_RADIANS_PER_TICK")
WANDER_SPEED_FACTOR = rust_constant("WANDER_SPEED_FACTOR")
HEADING_ATTEMPTS = int(rust_constant("HEADING_ATTEMPTS"))


def lake_floor(world_x, world_z):
    radius = math.hypot(world_x + 0.5, world_z + 0.5)
    if radius > LAKE_RADIUS + 1.5 * math.sin(3 * math.atan2(world_z + 0.5, world_x + 0.5)):
        return None
    return int(20 - 9 * (1 - (radius / (LAKE_RADIUS + 2)) ** 2))


def is_water_at(position):
    floor = lake_floor(math.floor(position[0]), math.floor(position[2]))
    return floor is not None and floor <= position[1] < WATER_SURFACE


def heading_inside_water(position, horizontal, probe_distance):
    speed = math.hypot(*horizontal)
    base_angle = math.atan2(horizontal[1], horizontal[0])
    step = math.tau / (HEADING_ATTEMPTS * 2)
    for attempt in range(HEADING_ATTEMPTS + 1):
        for signed in (attempt, -attempt):
            angle = base_angle + signed * step
            probe = (
                position[0] + math.cos(angle) * probe_distance,
                position[1],
                position[2] + math.sin(angle) * probe_distance,
            )
            if is_water_at(probe):
                return [math.cos(angle) * speed, math.sin(angle) * speed]
    return [0.0, 0.0]


def keep_inside_water(position, half_extents, desired):
    velocity = list(desired)
    for axis in range(3):
        if velocity[axis] == 0.0:
            continue
        probe = list(position)
        margin = half_extents[1] * 0.5 if axis == 1 else half_extents[axis]
        probe[axis] += velocity[axis] * STEP_SECONDS + math.copysign(margin, velocity[axis])
        if not is_water_at(probe):
            velocity[axis] = 0.0
    combined = [value + speed * STEP_SECONDS for value, speed in zip(position, velocity)]
    return velocity if is_water_at(combined) else [0.0, 0.0, 0.0]


def simulate_fish(identity, components):
    aquatic = components["vox:mob_aquatic_locomotion"]
    half_extents = components["vox:mob_movement_config"]["half_extents"]
    phase = (identity & 0xFF) * 0.37
    position = [identity - 1.5, 19.0, 0.5]
    seconds_outside = 0.0
    travelled = 0.0
    lowest, highest = position[1], position[1]
    for tick in range(0, SIMULATED_SECONDS * TICKS_PER_SECOND, FAST_TICKS):
        is_wandering = (tick // 600 + identity) % 3 != 0
        horizontal = [0.0, 0.0]
        if is_wandering:
            angle = tick * WANDER_TURN + phase
            speed = aquatic["swim_speed"] * WANDER_SPEED_FACTOR
            horizontal = heading_inside_water(
                position,
                [math.cos(angle) * speed, math.sin(angle) * speed],
                max(aquatic["obstacle_avoid_radius"], 1.0),
            )
        floor = lake_floor(math.floor(position[0]), math.floor(position[2]))
        bottom = position[1] if floor is None else floor
        height = max(0.0, WATER_SURFACE - bottom)
        usable_depth = min(aquatic["max_depth"], height)
        middle = 0.5 * (aquatic["min_depth"] + usable_depth)
        span = 0.4 * max(0.0, usable_depth - aquatic["min_depth"])
        lowest_y = bottom + half_extents[1] + BOTTOM_CLEARANCE
        highest_y = max(lowest_y, WATER_SURFACE - half_extents[1] - SURFACE_CLEARANCE)
        desired_y = WATER_SURFACE - (middle + math.sin(tick * DEPTH_TURN + phase) * span)
        desired_y = min(max(desired_y, lowest_y), highest_y)
        vertical = (desired_y - position[1]) * VERTICAL_RESPONSE
        vertical = min(max(vertical, -aquatic["vertical_speed"]), aquatic["vertical_speed"])
        velocity = keep_inside_water(position, half_extents, [horizontal[0], vertical, horizontal[1]])
        position = [value + speed * STEP_SECONDS for value, speed in zip(position, velocity)]
        travelled += math.hypot(velocity[0], velocity[2]) * STEP_SECONDS
        seconds_outside += 0.0 if is_water_at(position) else STEP_SECONDS
        lowest, highest = min(lowest, position[1]), max(highest, position[1])
    return seconds_outside, travelled, lowest, highest


def main():
    document = json.loads((ROOT / "mods/core/mobs/peixe_prateado.json").read_text(encoding="utf-8"))
    is_valid = True
    for identity in range(FISH_COUNT):
        outside, travelled, lowest, highest = simulate_fish(identity, document["components"])
        is_good = outside == 0.0 and travelled > 300.0 and highest - lowest > 0.5 and highest < WATER_SURFACE
        is_valid &= is_good
        print(
            f"{'OK  ' if is_good else 'FALHA'} peixe {identity}: {outside:.1f} s fora d'água, "
            f"{travelled:.0f} blocos nadados, altura {lowest:.1f} a {highest:.1f}"
        )
    return 0 if is_valid else 1


if __name__ == "__main__":
    sys.exit(main())
