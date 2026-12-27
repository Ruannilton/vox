import math
import re
import sys
from pathlib import Path

import numpy as np

SHADERS = Path(__file__).resolve().parents[2] / "src/assets/shaders"
PRIME_X = 501125321
PRIME_Y = 1136930381
PRIME_Z = 1720413743
HASH_MULTIPLIER = 0x27D4EB2D
UINT32_MASK = 0xFFFFFFFF
SEEDS = (13388, 1, 77, 4242, 987654)
AREA_SIDE = 160
WORLD_TOP = 208
SEA_LEVEL = 128
WALKING_HEIGHT = 3


def read_constants():
    source = (SHADERS / "worldgen_api.slang").read_text(encoding="utf-8")
    pairs = re.findall(r"public static const (?:float|int) (CAVE_\w+) = ([-\d.]+);", source)
    return {name: float(value) if "." in value else int(value) for name, value in pairs}


def read_gradients(name):
    source = (SHADERS / "lib/FastNoiseLite.slang").read_text(encoding="utf-8")
    body = re.search(r"static const float " + name + r"\[\] =\s*\{(.*?)\};", source, re.S).group(1)
    return np.array([float(value) for value in re.findall(r"-?\d*\.?\d+", body)], dtype=np.float32)


CAVE = read_constants()
GRADIENTS_3D = read_gradients("GRADIENTS_3D")
GRADIENTS_2D = read_gradients("GRADIENTS_2D")


def as_signed(value):
    value &= UINT32_MASK
    return value - (1 << 32) if value >= 1 << 31 else value


def hash_lattice(seed, primed):
    value = np.full(primed[0].shape, as_signed(seed), dtype=np.int32)
    for axis in primed:
        value = value ^ axis
    with np.errstate(over="ignore"):
        value = value * np.int32(HASH_MULTIPLIER)
    return value ^ (value >> 15)


def gradient_3d(seed, primed, offsets):
    index = hash_lattice(seed, primed) & (63 << 2)
    return sum(offsets[axis] * GRADIENTS_3D[index | axis] for axis in range(3))


def gradient_2d(seed, primed, offsets):
    index = hash_lattice(seed, primed) & (127 << 1)
    return offsets[0] * GRADIENTS_2D[index] + offsets[1] * GRADIENTS_2D[index | 1]


def fourth_power(value):
    clipped = np.maximum(value, 0)
    return (clipped * clipped) * (clipped * clipped)


def simplex_3d(seed, frequency, position):
    scaled = [np.asarray(axis, dtype=np.float32) * np.float32(frequency) for axis in position]
    rotation = sum(scaled) * np.float32(2.0 / 3.0)
    skewed = [rotation - axis for axis in scaled]
    cells = [np.where(axis >= 0, axis + 0.5, axis - 0.5).astype(np.int32) for axis in skewed]
    offsets = [axis - cell.astype(np.float32) for axis, cell in zip(skewed, cells)]
    signs = [np.where(axis >= 0, -1, 1).astype(np.int32) for axis in offsets]
    distances = [sign * -axis for sign, axis in zip(signs, offsets)]
    primes = [np.int32(PRIME_X), np.int32(PRIME_Y), np.int32(PRIME_Z)]
    value = np.zeros(scaled[0].shape, dtype=np.float32)
    with np.errstate(over="ignore"):
        lattice = [cell * prime for cell, prime in zip(cells, primes)]
        falloff = 0.6 - sum(axis * axis for axis in offsets)
        for turn in range(2):
            value += fourth_power(falloff) * gradient_3d(seed, lattice, offsets)
            first, second, third = distances
            takes_first = (first >= second) & (first >= third)
            takes_second = ~takes_first & (second > first) & (second >= third)
            takes = [takes_first, takes_second, ~takes_first & ~takes_second]
            near_offsets = [axis + take * sign for axis, take, sign in zip(offsets, takes, signs)]
            near_lattice = [
                axis - take * sign * prime for axis, take, sign, prime in zip(lattice, takes, signs, primes)
            ]
            near_falloff = falloff + 1 - sum(
                take * sign * 2 * axis for take, sign, axis in zip(takes, signs, near_offsets)
            )
            value += fourth_power(near_falloff) * gradient_3d(seed, near_lattice, near_offsets)
            if turn == 1:
                break
            distances = [0.5 - distance for distance in distances]
            offsets = [sign * distance for sign, distance in zip(signs, distances)]
            falloff = falloff + (0.75 - distances[0]) - (distances[1] + distances[2])
            lattice = [axis + ((sign >> 1) & prime) for axis, sign, prime in zip(lattice, signs, primes)]
            signs = [-sign for sign in signs]
            seed = ~seed
    return value * 32.69428253173828125


def simplex_2d(seed, frequency, world_x, world_z):
    root = math.sqrt(3.0)
    unskew = (3 - root) / 6
    scaled = [np.asarray(axis, dtype=np.float64) * frequency for axis in (world_x, world_z)]
    skew = sum(scaled) * 0.5 * (root - 1)
    skewed = [axis + skew for axis in scaled]
    cells = [np.floor(axis).astype(np.int32) for axis in skewed]
    fractions = [axis - cell for axis, cell in zip(skewed, cells)]
    shared = sum(fractions) * unskew
    first = [axis - shared for axis in fractions]
    middle_x = (first[0] >= first[1]).astype(np.int32)
    corners = [(0, 0), (middle_x, 1 - middle_x), (1, 1)]
    value = np.zeros(first[0].shape)
    with np.errstate(over="ignore"):
        for order, (corner_x, corner_z) in enumerate(corners):
            offsets = [
                first[0] - corner_x + order * unskew,
                first[1] - corner_z + order * unskew,
            ]
            lattice = [
                (cells[0] + corner_x).astype(np.int32) * np.int32(PRIME_X),
                (cells[1] + corner_z).astype(np.int32) * np.int32(PRIME_Y),
            ]
            falloff = 0.5 - offsets[0] ** 2 - offsets[1] ** 2
            value += fourth_power(falloff) * gradient_2d(seed, lattice, offsets)
    return value * 99.83685446303647


def tunnel_seed(seed, tunnel_index):
    return as_signed(seed ^ (((tunnel_index + 1) * 0x5BD1E995) & UINT32_MASK))


def terrain_heights(seed, world_x, world_z):
    hills = simplex_2d(seed + 501, 0.0035, world_x, world_z)
    detail = simplex_2d(seed + 502, 0.02, world_x, world_z)
    return np.clip(np.floor(150 + 34 * hills + 4 * detail), 90, WORLD_TOP - 1).astype(np.int32)


def wet_columns(seed, world_x, world_z, heights):
    river = np.abs(simplex_2d(seed + 503, 0.003, world_x, world_z)) < 0.02
    return river | (heights < SEA_LEVEL)


def grow_mask(mask, reach):
    padded = np.pad(mask, reach, mode="edge")
    grown = np.zeros_like(mask)
    size_x, size_z = mask.shape
    for offset_x in range(2 * reach + 1):
        for offset_z in range(2 * reach + 1):
            grown |= padded[offset_x:offset_x + size_x, offset_z:offset_z + size_z]
    return grown


def smoothstep(first, last, value):
    ratio = np.clip((value - first) / (last - first), 0, 1)
    return ratio * ratio * (3 - 2 * ratio)


def generate_caves(seed, origin=(0, 0), side=AREA_SIDE):
    world_x, world_z = np.meshgrid(
        np.arange(origin[0], origin[0] + side), np.arange(origin[1], origin[1] + side), indexing="ij"
    )
    heights = terrain_heights(seed, world_x, world_z)
    wet = wet_columns(seed, world_x, world_z, heights)
    reach = CAVE["CAVE_WATER_STEP"] * CAVE["CAVE_WATER_STEPS"]
    allowed = ~grow_mask(wet, reach) & (heights > SEA_LEVEL + CAVE["CAVE_SEA_MARGIN"])
    entrance_noise = simplex_2d(tunnel_seed(seed, 2), CAVE["CAVE_ENTRANCE_FREQUENCY"], world_x, world_z)
    opening = smoothstep(CAVE["CAVE_ENTRANCE_START"], CAVE["CAVE_ENTRANCE_FULL"], entrance_noise)
    roof = np.ceil(CAVE["CAVE_MINIMUM_ROOF"] * (1 - opening)).astype(np.int32)

    levels = np.arange(WORLD_TOP)
    depth = heights[:, :, None] - levels[None, None, :]
    underground = depth >= 0
    can_carve = (
        allowed[:, :, None]
        & underground
        & (depth <= CAVE["CAVE_MAXIMUM_DEPTH"])
        & (levels[None, None, :] >= CAVE["CAVE_WORLD_FLOOR"])
        & (depth >= roof[:, :, None])
    )
    width = CAVE["CAVE_TUNNEL_WIDTH"] + CAVE["CAVE_DEEP_WIDENING"] * depth / CAVE["CAVE_MAXIMUM_DEPTH"]
    position = np.broadcast_arrays(
        world_x[:, :, None], levels[None, None, :] * CAVE["CAVE_VERTICAL_STRETCH"], world_z[:, :, None]
    )
    carved = can_carve
    for tunnel_index in range(2):
        noise = simplex_3d(tunnel_seed(seed, tunnel_index), CAVE["CAVE_TUNNEL_FREQUENCY"], position)
        carved = carved & (np.abs(noise) <= width)
    return heights, wet, roof, depth, underground, carved


def connected_groups(cells):
    labels = np.where(cells, np.arange(1, cells.size + 1).reshape(cells.shape), 0)
    while True:
        previous = labels
        labels = labels.copy()
        for axis in range(3):
            for direction in (1, -1):
                shifted = np.moveaxis(labels, axis, 0)
                source = shifted[:-1] if direction == 1 else shifted[1:]
                target = shifted[1:] if direction == 1 else shifted[:-1]
                np.maximum(target, source, out=target, where=target > 0)
        if np.array_equal(previous, labels):
            return labels


def standing_cells(carved, levels_above=WALKING_HEIGHT):
    standing = carved.copy()
    for level in range(1, levels_above):
        standing[:, :, :-level] &= carved[:, :, level:]
        standing[:, :, -level:] = False
    floor = np.zeros_like(carved)
    floor[:, :, 1:] = ~carved[:, :, :-1]
    return standing & floor


def measure(seed):
    heights, wet, roof, depth, underground, carved = generate_caves(seed)
    dry = underground & (depth <= CAVE["CAVE_MAXIMUM_DEPTH"]) & ~wet[:, :, None]
    share = carved.sum() / dry.sum()
    under_water = int((carved & wet[:, :, None]).sum())
    thin_roof = int((carved & (depth < np.minimum(roof, CAVE["CAVE_MINIMUM_ROOF"])[:, :, None])).sum())
    entrances = int((carved & (depth == 0)).any(axis=2).sum())
    half = carved[::2, ::2, ::2]
    labels = connected_groups(half)
    sizes = np.bincount(labels[labels > 0]) if labels.any() else np.array([0])
    in_large_groups = sizes[sizes >= 100].sum() / max(1, half.sum())
    walkable = standing_cells(carved).sum() / max(1, (carved & ~np.pad(
        carved[:, :, :-1], ((0, 0), (0, 0), (1, 0)))).sum())
    return {
        "share": share,
        "under_water": under_water,
        "thin_roof": thin_roof,
        "entrances": entrances,
        "in_large_groups": in_large_groups,
        "walkable": walkable,
    }


def check(name, condition):
    print(f"{'OK  ' if condition else 'FALHA'} {name}")
    return bool(condition)


def main():
    results = []
    measures = {seed: measure(seed) for seed in SEEDS}
    for seed, values in measures.items():
        print(
            f"semente {seed}: volume {values['share']:.1%}, "
            f"em grupos grandes {values['in_large_groups']:.0%}, "
            f"piso com altura livre {values['walkable']:.0%}, colunas de entrada {values['entrances']}"
        )
    average = sum(values["share"] for values in measures.values()) / len(measures)
    results.append(check(f"volume medio entre 4% e 8% ({average:.1%})", 0.04 <= average <= 0.08))
    results.append(check("nenhuma caverna sob agua", all(value["under_water"] == 0 for value in measures.values())))
    results.append(check("teto minimo respeitado", all(value["thin_roof"] == 0 for value in measures.values())))
    results.append(check(
        "mais de 80% do volume em cavernas ligadas",
        all(value["in_large_groups"] > 0.8 for value in measures.values()),
    ))
    results.append(check(
        "mais da metade do piso tem altura para andar",
        all(value["walkable"] > 0.5 for value in measures.values()),
    ))
    results.append(check(
        "entradas em pelo menos 3 das 5 sementes",
        sum(value["entrances"] > 0 for value in measures.values()) >= 3,
    ))
    whole = generate_caves(SEEDS[0], (-32, -32), 96)[5]
    part = generate_caves(SEEDS[0], (0, 0), 64)[5]
    inner = slice(16, 48)
    results.append(check(
        "mesmo resultado em qualquer ordem de chunk",
        np.array_equal(whole[48:80, 48:80], part[inner, inner]),
    ))
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
