import math
import random

MASK = 0xFFFFFFFF
TILE_SIZE = 32
HASH_UNIT = 1.0 / 16777216.0
DENSITY_SALT = 0x5EED0001
GROUP_SALT = 0x5EED0002
EDGE_SALT = 0x5EED0003
RANK_SALT = 0x5EED0004
EDGE_LATTICE = 4
EDGE_STRENGTH = 0.35
WATER_LIMIT = 32.0
SEED = 13388


class Species:
    def __init__(self, name, density, priority=0, spacing=1, group=None, avoid=(), near=(), water_depth=(0.0, 0.0)):
        self.name = name
        self.identity = fnv1a_64(name.encode()) & MASK
        self.density = density
        self.priority = priority
        self.spacing = spacing
        self.group = group
        self.avoid = dict(avoid)
        self.near = dict(near)
        self.water_depth = water_depth


def fnv1a_64(data):
    value = 0xCBF29CE484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value


def wang_hash(value):
    value = ((value ^ 61) ^ (value >> 16)) & MASK
    value = (value + (value << 3)) & MASK
    value ^= value >> 4
    value = (value * 0x27D4EB2D) & MASK
    return value ^ (value >> 15)


def position_hash(seed, salt, x, z):
    return wang_hash(wang_hash(wang_hash(seed ^ salt) ^ (x & MASK)) ^ (z & MASK))


def hash_unit(value):
    return (value >> 8) * HASH_UNIT


def smooth(value):
    return value * value * (3.0 - 2.0 * value)


def value_noise(seed, x, z):
    cell_x, cell_z = x // EDGE_LATTICE, z // EDGE_LATTICE
    blend_x = smooth((x % EDGE_LATTICE) / EDGE_LATTICE)
    blend_z = smooth((z % EDGE_LATTICE) / EDGE_LATTICE)
    corners = [
        hash_unit(position_hash(seed, EDGE_SALT, cell_x + offset_x, cell_z + offset_z))
        for offset_z in (0, 1)
        for offset_x in (0, 1)
    ]
    near_edge = corners[0] + (corners[1] - corners[0]) * blend_x
    far_edge = corners[2] + (corners[3] - corners[2]) * blend_x
    return near_edge + (far_edge - near_edge) * blend_z


def group_factor(species, x, z):
    if species.group is None:
        return 1.0
    group_radius, distance, outside = species.group
    seed = SEED ^ GROUP_SALT ^ species.identity
    edge = value_noise(seed, x, z) * EDGE_STRENGTH
    strongest = 0.0
    for offset_z in (-1, 0, 1):
        for offset_x in (-1, 0, 1):
            cell_x, cell_z = x // distance + offset_x, z // distance + offset_z
            center_hash = position_hash(seed, GROUP_SALT, cell_x, cell_z)
            center_x = cell_x * distance + center_hash % distance
            center_z = cell_z * distance + (center_hash >> 16) % distance
            radius = group_radius * (0.6 + 0.4 * hash_unit(wang_hash(center_hash)))
            depth = (1.0 - math.hypot(x - center_x, z - center_z) / radius - edge) * 2.0
            strongest = max(strongest, smooth(min(max(depth, 0.0), 1.0)))
    return outside + (1.0 - outside) * strongest


def candidates(all_species, first, last):
    found = []
    for index, species in enumerate(all_species):
        for z in range(first, last):
            for x in range(first, last):
                draw = hash_unit(position_hash(SEED ^ DENSITY_SALT, species.identity, x, z))
                if draw < species.density * group_factor(species, x, z):
                    rank = (species.priority, position_hash(SEED ^ RANK_SALT, species.identity, x, z), index, x, z)
                    found.append(rank)
    return found


def conflict_limit(all_species, first, second):
    if first == second:
        return all_species[first].spacing ** 2
    radius = max(
        all_species[first].avoid.get(all_species[second].name, 0),
        all_species[second].avoid.get(all_species[first].name, 0),
    )
    return radius * radius + 1 if radius else 1


def squared_distance(first, second):
    return (first[3] - second[3]) ** 2 + (first[4] - second[4]) ** 2


def greedy_winners(all_species, found):
    winners = []
    for rank in sorted(found, reverse=True):
        blocked = any(
            squared_distance(rank, winner) < conflict_limit(all_species, rank[2], winner[2]) for winner in winners
        )
        supported = all(
            any(all_species[winner[2]].name == name and squared_distance(rank, winner) <= radius**2 for winner in winners)
            for name, radius in all_species[rank[2]].near.items()
        )
        if not blocked and supported:
            winners.append(rank)
    return set(winners)


class LocalChoice:
    def __init__(self, all_species, found):
        self.species = all_species
        self.columns = {}
        self.decided = {}
        for rank in found:
            self.columns.setdefault((rank[3], rank[4]), []).append(rank)

    def around(self, rank, reach):
        for z in range(rank[4] - reach, rank[4] + reach + 1):
            for x in range(rank[3] - reach, rank[3] + reach + 1):
                yield from self.columns.get((x, z), ())

    def survives(self, rank):
        if rank not in self.decided:
            self.decided[rank] = self.evaluate(rank)
        return self.decided[rank]

    def evaluate(self, rank):
        limits = [conflict_limit(self.species, rank[2], other) for other in range(len(self.species))]
        reach = math.isqrt(max(limits) - 1)
        for rival in sorted(self.around(rank, reach), reverse=True):
            if rival > rank and squared_distance(rank, rival) < limits[rival[2]] and self.survives(rival):
                return False
        return all(
            any(
                self.species[provider[2]].name == name
                and squared_distance(rank, provider) <= radius**2
                and self.survives(provider)
                for provider in self.around(rank, radius)
            )
            for name, radius in self.species[rank[2]].near.items()
        )


def texel_distance(position, texel):
    gaps = [max(abs(coordinate + 0.5 - (cell * 4 + 2)) - 2.0, 0.0) for coordinate, cell in zip(position, texel)]
    return math.hypot(*gaps)


def check_local_choice_matches_global_order():
    all_species = [
        Species("arvore", 0.05, priority=100, spacing=7),
        Species("flor", 0.3, spacing=2, avoid={"arvore": 3}),
        Species("cogumelo", 0.4, near={"arvore": 4}),
        Species("junco", 0.5, group=(8, 20, 0.0)),
    ]
    found = candidates(all_species, -24, 24)
    expected = greedy_winners(all_species, found)
    for order_seed in range(3):
        shuffled = list(found)
        random.Random(order_seed).shuffle(shuffled)
        choice = LocalChoice(all_species, found)
        assert {rank for rank in shuffled if choice.survives(rank)} == expected
    assert {rank[2] for rank in expected} == {0, 1, 2, 3}


def check_equal_priority_shares():
    all_species = [Species(name, 1.0) for name in ("a", "b", "c")]
    winners = greedy_by_column(candidates(all_species, 0, 96))
    for index in range(3):
        share = sum(1 for rank in winners if rank[2] == index) / len(winners)
        assert abs(share - 1.0 / 3.0) < 0.03, share


def greedy_by_column(found):
    best = {}
    for rank in found:
        position = (rank[3], rank[4])
        best[position] = max(best.get(position, rank), rank)
    return list(best.values())


def check_group_shape():
    species = Species("flor", 1.0, group=(8, 40, 0.0))
    factors = [group_factor(species, x, z) for z in range(-80, 80) for x in range(-80, 80)]
    coverage = sum(factors) / len(factors)
    assert 0.01 < coverage < 0.12, coverage
    assert max(factors) == 1.0


def lake_depth(x, z):
    return max(0.0, 12.0 - math.hypot(x, z) * 0.75)


def restrict_to_water(all_species, found):
    return [
        rank
        for rank in found
        if all_species[rank[2]].water_depth[0] <= lake_depth(rank[3], rank[4]) <= all_species[rank[2]].water_depth[1]
    ]


def check_water_depth_bands():
    all_species = [
        Species("flor", 0.6, spacing=2, avoid={"junco": 2}),
        Species("junco", 0.5, priority=5, water_depth=(0.0, 2.0)),
        Species("coral", 0.5, spacing=2, avoid={"alga": 2}, water_depth=(2.0, 8.0)),
        Species("alga", 0.4, priority=10, water_depth=(4.0, math.inf)),
    ]
    found = restrict_to_water(all_species, candidates(all_species, -24, 24))
    winners = greedy_winners(all_species, found)
    choice = LocalChoice(all_species, found)
    assert {rank for rank in found if choice.survives(rank)} == winners
    assert {rank[2] for rank in winners} == {0, 1, 2, 3}
    assert all(lake_depth(rank[3], rank[4]) == 0.0 for rank in winners if rank[2] == 0)
    assert all(lake_depth(rank[3], rank[4]) >= 4.0 for rank in winners if rank[2] == 3)


def check_water_window():
    wet_texels = [(random.Random(17).randrange(-40, 40), random.Random(29).randrange(-40, 40)) for _ in range(1)]
    wet_texels += [(3, -9), (15, 15), (-8, 4)]
    for z in range(TILE_SIZE):
        for x in range(TILE_SIZE):
            exact = min(WATER_LIMIT, min(texel_distance((x, z), texel) for texel in wet_texels))
            inside = [texel for texel in wet_texels if all(-8 <= cell < 16 for cell in texel)]
            windowed = min([WATER_LIMIT] + [texel_distance((x, z), texel) for texel in inside])
            assert exact == windowed, (x, z, exact, windowed)


def check_structure_margin_and_road_exclusion():
    blocked = set()
    for x in range(4, 10):
        for z in range(4, 10):
            blocked.add((x, z))
    for x in range(10, 20):
        for z in range(6, 9):
            blocked.add((x, z))
    all_species = [Species("arvore", 0.5, priority=10, spacing=2)]
    found = [rank for rank in candidates(all_species, 0, 24) if (rank[3], rank[4]) not in blocked]
    winners = greedy_winners(all_species, found)
    assert winners, "deve haver arvores fora de estrutura/caminho"
    assert all((rank[3], rank[4]) not in blocked for rank in winners)


def main():
    check_local_choice_matches_global_order()
    check_equal_priority_shares()
    check_group_shape()
    check_water_window()
    check_water_depth_bands()
    check_structure_margin_and_road_exclusion()
    print("vegetation_sim OK")


if __name__ == "__main__":
    main()
