import random
import sys

from mob_world_model import World, add_mob, check, load_species, step_world

HUNTS = 200
HUNT_SECONDS = 60.0
STEP_SECONDS = 0.3
START_DISTANCES = (6.0, 10.0, 14.0)


def run_hunt(seed, distance, hunger):
    fox = load_species("raposa")
    sheep = load_species("herbivore_pilot")
    world = World([fox, sheep], random.Random(seed), spawns_naturally=False)
    world.seconds = 400.0
    hunter = add_mob(world, fox, (96, 96), hunger=hunger)
    add_mob(world, sheep, (96 + distance, 96), hunger=0.1)
    start = world.seconds
    while world.seconds - start < HUNT_SECONDS and world.kills == 0:
        step_world(world, STEP_SECONDS)
    return world.kills > 0, world.seconds - start, hunter


def main():
    checks = []
    for distance in START_DISTANCES:
        outcomes = [run_hunt(seed, distance, 0.6) for seed in range(HUNTS)]
        caught = [seconds for is_caught, seconds, _ in outcomes if is_caught]
        share = len(caught) / HUNTS
        average = sum(caught) / max(1, len(caught))
        print(f"distância {distance:.0f}: captura {share:.0%}, tempo médio {average:.1f} s")
        checks.append(check(f"a caçada a {distance:.0f} blocos pode dar certo e pode falhar", 0.05 < share <= 1.0))
    fed = [run_hunt(seed, 6.0, 0.05)[0] for seed in range(40)]
    checks.append(check("predador alimentado não caça", not any(fed)))
    hunter = run_hunt(3, 6.0, 0.9)
    checks.append(check("a caça reduz a fome do predador", not hunter[0] or hunter[2].hunger < 0.5))
    return 0 if all(checks) else 1


if __name__ == "__main__":
    sys.exit(main())
