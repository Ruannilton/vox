import math
import random

import numpy as np

from shader_constants import ENGINE, SHADERS, expect, read_constant

CONSTANTS = SHADERS / "lib" / "constants.slang"
MAP_SIZE = read_constant(CONSTANTS, "CLOUD_MAP_SIZE")
CELL_WIDTH = read_constant(CONSTANTS, "CLOUD_CELL_WIDTH")
CELL_HEIGHT = read_constant(CONSTANTS, "CLOUD_CELL_HEIGHT")
MAX_STEPS = read_constant(CONSTANTS, "CLOUD_MAX_STEPS")
MAXIMUM_DISTANCE = read_constant(SHADERS / "clouds.slang", "CLOUD_MAXIMUM_DISTANCE")
OCTAVES = read_constant(ENGINE / "voxel_clouds.rs", "CLOUD_OCTAVES")
CLOUD_HEIGHT = 288.0
CLOUD_THICKNESS = 16.0
RUST_SAMPLES = [16, 186, 223, 50, 144, 133, 196, 169, 36]


def multiply(value, factor):
    return ((value.astype(np.uint64) * np.uint64(factor)) & np.uint64(0xFFFFFFFF)).astype(np.uint32)


def lattice_value(cell_x, cell_z, seed):
    value = np.uint32(seed) ^ multiply(cell_x, 0x8DA6B343) ^ multiply(cell_z, 0xD8163841)
    value = multiply(value ^ (value >> np.uint32(16)), 0x45D9F3B3)
    value = multiply(value ^ (value >> np.uint32(16)), 0x45D9F3B3)
    return ((value ^ (value >> np.uint32(16))) & np.uint32(0xFFFF)).astype(np.float32) / np.float32(65535.0)


def periodic_noise(frequency, seed):
    scaled = np.arange(MAP_SIZE, dtype=np.float32) * np.float32(frequency) / np.float32(MAP_SIZE)
    cell = scaled.astype(np.uint32)
    amount = scaled - np.floor(scaled)
    amount = amount * amount * (np.float32(3.0) - np.float32(2.0) * amount)
    cell_z, cell_x = np.meshgrid(cell, cell, indexing="ij")
    fraction_z, fraction_x = np.meshgrid(amount, amount, indexing="ij")

    def corner(step_x, step_z):
        return lattice_value((cell_x + step_x) % frequency, (cell_z + step_z) % frequency, seed)

    near_row = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * fraction_x
    far_row = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * fraction_x
    return near_row + (far_row - near_row) * fraction_z


def coverage_map(seed):
    values = np.zeros((MAP_SIZE, MAP_SIZE), dtype=np.float32)
    for octave, (frequency, amplitude) in enumerate(OCTAVES):
        octave_seed = (seed + octave * 0x9E3779B9) & 0xFFFFFFFF
        values += periodic_noise(frequency, octave_seed) * np.float32(amplitude)
    order = np.argsort(values.reshape(-1), kind="stable")
    coverage = np.zeros(MAP_SIZE * MAP_SIZE, dtype=np.uint8)
    coverage[order] = (np.arange(order.size) * 256 // order.size).astype(np.uint8)
    return coverage


def march(origin, direction):
    base, top = CLOUD_HEIGHT, CLOUD_HEIGHT + CLOUD_THICKNESS
    if abs(direction[1]) < 1e-5:
        interval = (0.0, MAXIMUM_DISTANCE) if base < origin[1] < top else (1.0, 0.0)
    else:
        first = (base - origin[1]) / direction[1]
        second = (top - origin[1]) / direction[1]
        interval = (max(min(first, second), 0.0), min(max(first, second), MAXIMUM_DISTANCE))
    if interval[0] >= interval[1]:
        return interval, []
    horizontal = (direction[0], direction[2])
    position = [origin[0] + horizontal[0] * interval[0], origin[2] + horizontal[1] * interval[0]]
    cell = [math.floor(axis / CELL_WIDTH) for axis in position]
    step = [1 if axis >= 0.0 else -1 for axis in horizontal]
    safe = [max(abs(axis), 1e-6) for axis in horizontal]
    crossing = [
        interval[0]
        + abs((cell[axis] + (1 if step[axis] > 0 else 0)) * CELL_WIDTH - position[axis]) / safe[axis]
        for axis in range(2)
    ]
    travelled = interval[0]
    visited = []
    while travelled < interval[1]:
        cell_end = min(crossing[0], crossing[1], interval[1])
        visited.append((tuple(cell), travelled, cell_end))
        axis = 0 if crossing[0] <= crossing[1] else 1
        cell[axis] += step[axis]
        crossing[axis] += CELL_WIDTH / safe[axis]
        travelled = cell_end
    return interval, visited


def check_map():
    coverage = coverage_map(1337)
    expect(np.array_equal(coverage, coverage_map(1337)), "mapa repetível com a mesma semente")
    counts = np.bincount(coverage, minlength=256)
    expect(counts.min() == counts.max() == 256, "cobertura uniforme: o limiar corta a fração pedida do céu")
    expect(coverage[::8191].tolist() == RUST_SAMPLES, "mesmas amostras conferidas no teste em Rust")


def check_march():
    generator = random.Random(97)
    most_steps = 0
    checked = 0
    for _ in range(20000):
        origin = (generator.uniform(-4000, 4000), generator.uniform(-32, 192), generator.uniform(-4000, 4000))
        height = generator.uniform(0.0, 1.0) ** 3
        angle = generator.uniform(0.0, math.tau)
        flat = math.sqrt(1.0 - height * height)
        direction = (flat * math.cos(angle), height, flat * math.sin(angle))
        interval, visited = march(origin, direction)
        if not visited:
            continue
        checked += 1
        most_steps = max(most_steps, len(visited))
        covered = 0.0
        for index, (cell, start, end) in enumerate(visited):
            covered += end - start
            if end - start > 1e-3:
                middle = (start + end) * 0.5
                expected = tuple(
                    math.floor((origin[axis] + direction[axis] * middle) / CELL_WIDTH) for axis in (0, 2)
                )
                if expected != cell:
                    raise SystemExit(f"FALHOU: célula {cell} no lugar de {expected}")
            if index:
                previous = visited[index - 1][0]
                if abs(previous[0] - cell[0]) + abs(previous[1] - cell[1]) != 1:
                    raise SystemExit("FALHOU: célula pulada")
        if abs(covered - (interval[1] - interval[0])) > 1e-6:
            raise SystemExit("FALHOU: trecho da camada sem cobertura")
    expect(checked > 5000, f"{checked} raios cruzam a camada sem pular célula")
    expect(most_steps <= MAX_STEPS, f"no máximo {most_steps} passos por raio abaixo da camada (limite {MAX_STEPS})")


if __name__ == "__main__":
    check_map()
    check_march()
