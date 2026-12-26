#!/usr/bin/env python3
"""Simulação do volume de exposição ao céu: propagação por blocos 8³, janela toroidal e leitura nas faces.

Grade em (y, z, x). Espelha sky_exposure.slang e lib/sky_exposure_common.slang.
"""

import numpy as np

GROUP = 8
GROUPS_Y, GROUPS_Z, GROUPS_X = 4, 6, 6
WINDOW = np.array([GROUPS_Y, GROUPS_Z, GROUPS_X]) * GROUP
WORLD = np.array([WINDOW[0], WINDOW[1], WINDOW[2] * 3])
FULL = 15
SETTLE_SWEEPS = 16
NEIGHBOR_TOLERANCE = 3


class Volume:
    def __init__(self, opaque, initial_level=FULL):
        self.opaque = opaque
        self.origin_x = 0
        self.levels = np.full(tuple(WINDOW), initial_level, dtype=np.int32)

    def window(self, field):
        return field[:, :, self.origin_x:self.origin_x + WINDOW[2]]

    def toroidal_columns(self):
        return (np.arange(WINDOW[2]) + self.origin_x) % WINDOW[2]

    def update_layer(self, layer, discard_sides=False):
        bottom = (GROUPS_Y - 1 - layer) * GROUP
        columns = self.toroidal_columns()
        stored = np.zeros(tuple(WINDOW + 2), dtype=np.int32)
        stored[1:-1, 1:-1, 1:-1] = self.levels[:, :, columns]
        if discard_sides:
            stored[:bottom + GROUP + 1] = 0
        stored[-1] = FULL
        opaque = self.window(self.opaque)[bottom:bottom + GROUP]
        blocks = np.zeros((GROUPS_Z, GROUPS_X, GROUP + 2, GROUP + 2, GROUP + 2), dtype=np.int32)
        solid = np.zeros((GROUPS_Z, GROUPS_X, GROUP, GROUP, GROUP), dtype=bool)
        for row in range(GROUPS_Z):
            for column in range(GROUPS_X):
                z, x = row * GROUP, column * GROUP
                blocks[row, column] = stored[bottom:bottom + GROUP + 2, z:z + GROUP + 2, x:x + GROUP + 2]
                solid[row, column] = opaque[:, z:z + GROUP, x:x + GROUP]
        inside = (slice(None), slice(None), slice(1, -1), slice(1, -1), slice(1, -1))
        blocks[inside] = 0
        iterations = 0
        while True:
            above = blocks[:, :, 2:, 1:-1, 1:-1]
            best = np.maximum.reduce([
                above, blocks[:, :, :-2, 1:-1, 1:-1],
                blocks[:, :, 1:-1, 2:, 1:-1], blocks[:, :, 1:-1, :-2, 1:-1],
                blocks[:, :, 1:-1, 1:-1, 2:], blocks[:, :, 1:-1, 1:-1, :-2]])
            level = np.where(above == FULL, FULL, np.maximum(best - 1, 0))
            level = np.where(solid, 0, level)
            if np.array_equal(level, blocks[inside]):
                break
            blocks[inside] = level
            iterations += 1
        result = blocks[inside].transpose(2, 0, 3, 1, 4).reshape(GROUP, WINDOW[1], WINDOW[2])
        self.levels[bottom:bottom + GROUP][:, :, columns] = result
        return iterations

    def sweep(self, count=1, discard_sides=False):
        return max(self.update_layer(layer, discard_sides) for _ in range(count) for layer in range(GROUPS_Y))

    def view(self):
        return self.levels[:, :, self.toroidal_columns()]

    def level_at(self, y, z, x):
        return int(self.levels[y, z, x % WINDOW[2]])

    def sample(self, position, normal):
        position = np.asarray(position, dtype=np.float64)
        normal = np.asarray(normal, dtype=np.float64)
        point = position + normal * 0.5
        base = self.level_at(*np.floor(point).astype(int))
        if base == 0:
            point = position + normal * 0.95
            base = self.level_at(*np.floor(point).astype(int))
        lower = np.floor(point - 0.5).astype(int)
        fraction = point - 0.5 - lower
        total = 0.0
        for corner in range(8):
            step = np.array([(corner >> 2) & 1, (corner >> 1) & 1, corner & 1])
            weight = np.prod(np.where(step == 1, fraction, 1.0 - fraction))
            level = self.level_at(*(lower + step))
            total += weight * (level if abs(level - base) <= NEIGHBOR_TOLERANCE else base)
        return total / FULL


def exact_levels(opaque):
    """Referência independente: colunas abertas para o céu e busca em largura por nível."""
    levels = np.where(np.logical_or.accumulate(opaque[::-1], axis=0)[::-1], 0, FULL)
    frontier = list(zip(*np.nonzero(levels == FULL)))
    while frontier:
        following = []
        for cell in frontier:
            spread = levels[cell] - 1
            if spread <= 0:
                continue
            for axis in range(3):
                for direction in (-1, 1):
                    near = list(cell)
                    near[axis] += direction
                    if not 0 <= near[axis] < opaque.shape[axis]:
                        continue
                    near = tuple(near)
                    if not opaque[near] and levels[near] < spread:
                        levels[near] = spread
                        following.append(near)
        frontier = following
    return levels


def flat_world(ground=6):
    opaque = np.zeros(tuple(WORLD), dtype=bool)
    opaque[:ground] = True
    return opaque


def build_room(opaque, y, z, x, height, depth, width, corners=True):
    shell = np.ones((height + 2, depth + 2, width + 2), dtype=bool)
    shell[1:-1, 1:-1, 1:-1] = False
    if not corners:
        for row in (0, -1):
            for column in (0, -1):
                shell[1:-1, row, column] = False
    opaque[y:y + height + 2, z:z + depth + 2, x:x + width + 2] |= shell


def check(name, condition):
    assert condition, name
    print(f"ok: {name}")


def main():
    world = flat_world()
    build_room(world, 5, 10, 10, 4, 9, 12)
    volume = Volume(world)
    volume.sweep(SETTLE_SWEEPS)
    room = (slice(6, 10), slice(11, 20), slice(11, 23))
    check("sala fechada sem luz do céu", volume.view()[room].max() == 0)
    check("ar livre com exposição total", volume.view()[6, 2, 2] == FULL)

    world[6:8, 10, 15] = False
    volume.sweep(SETTLE_SWEEPS)
    row = volume.view()[6, 11:20, 15]
    check(f"porta ilumina e decai: {row.tolist()}", row[0] == 13 and np.all(np.diff(row) == -1))

    world[6:8, 10, 15] = True
    levels = []
    for _ in range(SETTLE_SWEEPS):
        volume.sweep()
        levels.append(int(volume.view()[room].max()))
    check(f"fechar a porta apaga a sala: {levels}", levels[-1] == 0)

    world[10, 14, 16] = False
    volume.sweep(2)
    check("furo no teto ilumina a coluna em duas voltas", volume.view()[6, 14, 16] == FULL)

    random_world = np.random.default_rng(3)
    cave = flat_world(2)
    cave[2:24] |= random_world.random((22, WORLD[1], WORLD[2])) < 0.42
    cave[20:22] |= random_world.random((2, WORLD[1], WORLD[2])) < 0.9
    volume = Volume(cave, initial_level=0)
    iterations = volume.sweep(SETTLE_SWEEPS)
    expected = exact_levels(cave[:, :, :WINDOW[2]])
    check(f"terreno aleatório igual à referência ({iterations} iterações no pior bloco)",
          np.array_equal(volume.view(), expected))
    volume = Volume(cave)
    sweeps = 0
    while not np.array_equal(volume.view(), expected):
        volume.sweep()
        sweeps += 1
        assert sweeps <= SETTLE_SWEEPS, "valor antigo sobrevive ao número de voltas previsto"
    check(f"valor antigo claro some em {sweeps} voltas", True)
    volume = Volume(cave)
    volume.sweep(discard_sides=True)
    check("volta de recomeço nunca passa do valor exato", np.all(volume.view() <= expected))
    sweeps = 1
    while not np.array_equal(volume.view(), expected):
        volume.sweep()
        sweeps += 1
        assert sweeps <= SETTLE_SWEEPS, "recomeço não converge"
    check(f"recomeço converge em {sweeps} voltas", True)

    volume.origin_x = 3 * GROUP
    volume.sweep(SETTLE_SWEEPS)
    expected = exact_levels(cave[:, :, volume.origin_x:volume.origin_x + WINDOW[2]])
    check("janela deslocada converge", np.array_equal(volume.view(), expected))

    world = flat_world()
    build_room(world, 5, 10, 10, 4, 9, 12, corners=False)
    volume = Volume(world)
    volume.sweep(SETTLE_SWEEPS)
    brightest = max(volume.sample((6.0, z, x), (1, 0, 0))
                    for z in np.linspace(11.02, 19.98, 40) for x in np.linspace(11.02, 22.98, 40))
    check("canto sem pilar não vaza luz para dentro", brightest == 0.0)
    outside = min(volume.sample((6.0, z, x), (1, 0, 0))
                  for z in np.linspace(4.0, 9.98, 30) for x in np.linspace(4.0, 9.98, 30))
    check(f"parede não escurece o piso de fora ({outside:.3f})", outside > 0.93)
    print("OK")


if __name__ == "__main__":
    main()
