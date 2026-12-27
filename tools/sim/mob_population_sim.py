import random
import sys

from mob_world_model import World, add_mob, check, count_near, load_species, population, step_world

SEEDS = range(6)
SIMULATED_SECONDS = 5400
STEP_SECONDS = 1.0


def area_density(world, species):
    radius = species.reproduction["area_radius"]
    counts = [count_near(world, species, mob.position, radius) for mob in world.mobs]
    return sum(counts) / max(1, len(counts))


def main():
    species = load_species("herbivore_pilot")
    limit = species.reproduction["max_per_area"]
    results = []
    for seed in SEEDS:
        world = World([species], random.Random(seed), spawns_naturally=False)
        for index in range(4):
            add_mob(world, species, (90 + index * 2, 96), hunger=0.2)
        peak = 0
        densities = []
        stable_from = None
        while world.seconds < SIMULATED_SECONDS:
            step_world(world, STEP_SECONDS)
            alive = population(world, species)
            peak = max(peak, alive)
            if world.seconds % 60 < STEP_SECONDS:
                densities.append(area_density(world, species))
            if stable_from is None and alive >= limit:
                stable_from = world.seconds
        reached = "não chegou" if stable_from is None else f"{stable_from / 60:.0f} min"
        settled = densities[len(densities) // 2 :]
        density = sum(settled) / len(settled)
        print(f"semente {seed}: média por área {density:.1f}, total final {population(world, species)}, limite em {reached}")
        results.append((peak, density, population(world, species), stable_from))
    checks = [
        check("a população cresce a partir de 4 em todas as sementes", all(peak > 4 for peak, _, _, _ in results)),
        check(
            f"a média por área fica até 25% acima do limite de {limit}",
            all(density <= limit * 1.25 for _, density, _, _ in results),
        ),
        check("a população chega ao limite", all(stable is not None for _, _, _, stable in results)),
        check("ninguém some por falta de reprodução", all(final >= 4 for _, _, final, _ in results)),
    ]
    return 0 if all(checks) else 1


if __name__ == "__main__":
    sys.exit(main())
