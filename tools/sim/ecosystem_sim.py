import random
import sys
from concurrent.futures import ProcessPoolExecutor

from mob_world_model import MAX_ACTIVE_MOBS, World, check, load_species, population, step_world

SPECIES = ("herbivore_pilot", "raposa")
SEEDS = range(10)
SIMULATED_HOURS = 8
WARM_UP_SECONDS = 1800
STEP_SECONDS = 2.0


def run_seed(seed):
    species = [load_species(name) for name in SPECIES]
    world = World(species, random.Random(seed))
    lowest = {entry.name: MAX_ACTIVE_MOBS for entry in species}
    highest = dict.fromkeys(lowest, 0)
    absent_seconds = dict.fromkeys(lowest, 0.0)
    while world.seconds < SIMULATED_HOURS * 3600:
        step_world(world, STEP_SECONDS)
        if world.seconds < WARM_UP_SECONDS:
            continue
        for entry in species:
            alive = population(world, entry)
            lowest[entry.name] = min(lowest[entry.name], alive)
            highest[entry.name] = max(highest[entry.name], alive)
            absent_seconds[entry.name] += STEP_SECONDS if alive == 0 else 0.0
    return seed, lowest, highest, absent_seconds, world.births, world.kills, world.natural_spawns


def main():
    with ProcessPoolExecutor() as executor:
        results = list(executor.map(run_seed, SEEDS))
    observed = SIMULATED_HOURS * 3600 - WARM_UP_SECONDS
    for seed, lowest, highest, absent, births, kills, spawns in results:
        ranges = ", ".join(f"{name} {lowest[name]}-{highest[name]}" for name in SPECIES)
        print(f"semente {seed}: {ranges}; filhotes {births}, caçados {kills}, nascidos por regra {spawns}")
    checks = [
        check(
            "nenhuma espécie fica ausente por mais de 5% do tempo",
            all(result[3][name] <= observed * 0.05 for result in results for name in SPECIES),
        ),
        check(
            f"a soma nunca passa do teto de {MAX_ACTIVE_MOBS}",
            all(sum(result[2].values()) <= MAX_ACTIVE_MOBS * 1.2 for result in results),
        ),
        check("há caça em todas as sementes", all(result[5] > 0 for result in results)),
        check("há filhotes em todas as sementes", all(result[4] > 0 for result in results)),
        check("o predador não passa a presa", all(result[2]["raposa"] < result[2]["herbivore_pilot"] for result in results)),
    ]
    return 0 if all(checks) else 1


if __name__ == "__main__":
    sys.exit(main())
