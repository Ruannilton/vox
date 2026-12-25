import math


def fibonacci_sphere_directions(count: int):
    dirs = []
    golden_angle = math.pi * (3.0 - math.sqrt(5.0))
    for i in range(count):
        y = 1.0 - (i / float(count - 1)) * 2.0
        radius = math.sqrt(max(0.0, 1.0 - y * y))
        theta = golden_angle * i
        dirs.append((math.cos(theta) * radius, y, math.sin(theta) * radius))
    return dirs


def simulate_explosion(world, origin, power, radius, resistance_map, ray_count=128):
    destroyed = set()
    ox, oy, oz = origin
    for dx, dy, dz in fibonacci_sphere_directions(ray_count):
        energy = power
        dist = 0.0
        step = 0.35
        while dist <= radius and energy > 0.0:
            vx = int(math.floor(ox + dx * dist))
            vy = int(math.floor(oy + dy * dist))
            vz = int(math.floor(oz + dz * dist))
            block = world.get((vx, vy, vz), 0)
            if block != 0:
                res = resistance_map.get(block, 1.0)
                if energy >= res:
                    destroyed.add((vx, vy, vz))
                energy -= (res * 0.5 + 0.3) * step
            else:
                energy -= 0.25 * step
            dist += step
    return destroyed


def run_tests() -> None:
    world = {}
    for x in range(-5, 6):
        for y in range(-5, 6):
            for z in range(-5, 6):
                world[(x, y, z)] = 1
    for y in range(-3, 4):
        for z in range(-3, 4):
            world[(2, y, z)] = 2
            world[(3, y, z)] = 1

    resistance = {1: 1.0, 2: 100.0}
    destroyed = simulate_explosion(world, (0.5, 0.5, 0.5), 4.0, 4.5, resistance)
    assert (1, 0, 0) in destroyed
    assert (2, 0, 0) not in destroyed
    assert (3, 0, 0) not in destroyed
    assert (-1, 0, 0) in destroyed

    print(f"explosion_sim: OK (destroyed={len(destroyed)} voxels, shielded behind wall)")


if __name__ == "__main__":
    run_tests()
