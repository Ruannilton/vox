import heapq
import math
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
SHADER = ROOT / "src/assets/shaders/fluid_render.slang"
SETTLEMENT = ROOT / "crates/vox-engine/src/voxel_water_settlement.rs"
BRIDGE = ROOT / "crates/vox-engine/src/render_graph_bridge/mod.rs"
CHUNK_SIZE = 32
CELLS_PER_SIDE = 8
GROUPS_PER_SIDE = 4
FINE_CHUNK_RADIUS = 6
FINE_DISTANCE = 192.0
LEVELS_PER_VOXEL = 64
MIN_FILM_LEVELS = LEVELS_PER_VOXEL // 16
MIN_POOL_VOLUME = 2 * LEVELS_PER_VOXEL
SEA_LEVEL = 32
WORLD_SIDE = 160
MAX_VERTICES = 256
MAX_TRIANGLES = 128


def terrain_top(world_x, world_z):
    wave_x = math.sin(world_x * 0.06) * 8 + math.sin(world_x * 0.31) * 2
    wave_z = math.cos(world_z * 0.05) * 7 + math.sin(world_z * 0.27) * 2
    return int(SEA_LEVEL + 5 + wave_x + wave_z)


def neighbors(index):
    column_x, column_z = index % WORLD_SIDE, index // WORLD_SIDE
    if column_x > 0:
        yield index - 1
    if column_x + 1 < WORLD_SIDE:
        yield index + 1
    if column_z > 0:
        yield index - WORLD_SIDE
    if column_z + 1 < WORLD_SIDE:
        yield index + WORLD_SIDE


def is_edge(index):
    column_x, column_z = index % WORLD_SIDE, index // WORLD_SIDE
    return column_x in (0, WORLD_SIDE - 1) or column_z in (0, WORLD_SIDE - 1)


def flood_ocean(tops):
    lowest = min(range(len(tops)), key=lambda index: tops[index])
    ocean = {lowest}
    pending = [lowest]
    while pending:
        for neighbor in neighbors(pending.pop()):
            if neighbor not in ocean and tops[neighbor] < SEA_LEVEL - 1:
                ocean.add(neighbor)
                pending.append(neighbor)
    return ocean


def map_drainage(tops, ocean):
    spill, downstream, order = list(tops), {}, []
    visited = set(ocean)
    frontier = [(tops[index], index) for index in ocean]
    for index in range(len(tops)):
        if is_edge(index) and index not in ocean:
            visited.add(index)
            frontier.append((tops[index], index))
    heapq.heapify(frontier)
    while frontier:
        spill_top, index = heapq.heappop(frontier)
        if index not in ocean:
            order.append(index)
        for neighbor in neighbors(index):
            if neighbor not in visited:
                visited.add(neighbor)
                downstream[neighbor] = index
                spill[neighbor] = max(tops[neighbor], spill_top)
                heapq.heappush(frontier, (spill[neighbor], neighbor))
    return spill, downstream, order


def collect_basins(tops, ocean, spill, order):
    basin_of, basins = {}, []
    for start in order:
        if start in basin_of or spill[start] <= tops[start]:
            continue
        columns = [start]
        basin_of[start] = len(basins)
        for index in columns:
            for neighbor in neighbors(index):
                if (
                    neighbor not in basin_of
                    and neighbor not in ocean
                    and spill[neighbor] > tops[neighbor]
                    and spill[neighbor] == spill[index]
                ):
                    basin_of[neighbor] = len(basins)
                    columns.append(neighbor)
        basins.append(columns)
    return basin_of, basins


def fill_basin(columns, tops, spill_top, volume, surfaces):
    if volume < MIN_POOL_VOLUME:
        return 0
    floors = sorted((tops[index] + 1) * LEVELS_PER_VOXEL for index in columns)
    spill_level = (spill_top + 1) * LEVELS_PER_VOXEL
    level, open_columns, remaining = floors[0], 0, volume
    for floor in floors:
        if open_columns * (floor - level) > remaining:
            break
        remaining -= open_columns * (floor - level)
        level = floor
        open_columns += 1
    rise = min(remaining // open_columns, spill_level - level)
    remaining -= rise * open_columns
    level += rise
    for index in columns:
        if level >= (tops[index] + 1) * LEVELS_PER_VOXEL + MIN_FILM_LEVELS:
            surfaces[index] = level
    return remaining if level == spill_level else 0


def settle(tops, volumes):
    ocean = flood_ocean(tops)
    surfaces = [SEA_LEVEL * LEVELS_PER_VOXEL if index in ocean else 0 for index in range(len(tops))]
    spill, downstream, order = map_drainage(tops, ocean)
    basin_of, basins = collect_basins(tops, ocean, spill, order)
    missing = [len(columns) for columns in basins]
    basin_volumes = [0] * len(basins)
    volumes = list(volumes)
    for index in reversed(order):
        outgoing = volumes[index]
        basin = basin_of.get(index)
        if basin is not None:
            basin_volumes[basin] += outgoing
            missing[basin] -= 1
            if missing[basin]:
                continue
            outgoing = fill_basin(basins[basin], tops, spill[index], basin_volumes[basin], surfaces)
        target = downstream.get(index)
        if target is not None and target not in ocean:
            volumes[target] += outgoing
    return ocean, surfaces


def hanging_columns(tops, surfaces):
    count = 0
    for index, surface in enumerate(surfaces):
        if surface == 0 or is_edge(index):
            continue
        for neighbor in neighbors(index):
            blocked_level = max(surfaces[neighbor], (tops[neighbor] + 1) * LEVELS_PER_VOXEL)
            if surface - blocked_level >= MIN_FILM_LEVELS:
                count += 1
                break
    return count


def group_quads(surfaces, chunk_x, chunk_z, group, simulated_layers):
    origin_x = chunk_x * CHUNK_SIZE + group % GROUPS_PER_SIDE * CELLS_PER_SIDE
    origin_z = chunk_z * CHUNK_SIZE + group // GROUPS_PER_SIDE * CELLS_PER_SIDE
    levels = []
    for cell in range(CELLS_PER_SIDE**2):
        world_x = origin_x + cell % CELLS_PER_SIDE
        world_z = origin_z + cell // CELLS_PER_SIDE
        level = surfaces[world_x + world_z * WORLD_SIDE]
        if level and (level - 1) // LEVELS_PER_VOXEL // CHUNK_SIZE in simulated_layers:
            level = 0
        levels.append((world_x, world_z, level))
    if levels[0][2] and all(level == levels[0][2] for _, _, level in levels):
        return [(origin_x, origin_z, CELLS_PER_SIDE, levels[0][2])]
    return [(world_x, world_z, 1, level) for world_x, world_z, level in levels if level]


def check_mesh(surfaces, simulated_layers):
    covered = {}
    largest_group = 0
    for chunk_z in range(WORLD_SIDE // CHUNK_SIZE):
        for chunk_x in range(WORLD_SIDE // CHUNK_SIZE):
            for group in range(GROUPS_PER_SIDE**2):
                quads = group_quads(surfaces, chunk_x, chunk_z, group, simulated_layers)
                largest_group = max(largest_group, len(quads))
                for quad_x, quad_z, size, level in quads:
                    for offset in range(size * size):
                        column = quad_x + offset % size + (quad_z + offset // size) * WORLD_SIDE
                        assert column not in covered, "coluna desenhada duas vezes"
                        covered[column] = level
    expected = {
        index: level
        for index, level in enumerate(surfaces)
        if level and (level - 1) // LEVELS_PER_VOXEL // CHUNK_SIZE not in simulated_layers
    }
    assert covered == expected, "malha difere da superficie assentada"
    assert largest_group * 4 <= MAX_VERTICES and largest_group * 2 <= MAX_TRIANGLES
    return largest_group


def check_constants():
    shader = SHADER.read_text(encoding="utf-8")
    settlement = SETTLEMENT.read_text(encoding="utf-8")
    bridge = BRIDGE.read_text(encoding="utf-8")
    expected = (
        (shader, r"SETTLED_LEVELS_PER_VOXEL = (\d+)u", LEVELS_PER_VOXEL),
        (shader, r"MACRO_CELLS_PER_SIDE = (\d+)u", CELLS_PER_SIDE),
        (shader, r"MACRO_GROUPS_PER_SIDE = (\d+)u", GROUPS_PER_SIDE),
        (settlement, r"SETTLED_LEVELS_PER_VOXEL: i32 = (\d+)", LEVELS_PER_VOXEL),
        (shader, r"MACRO_FINE_CHUNK_RADIUS = (\d+);", FINE_CHUNK_RADIUS),
        (shader, r"MACRO_FINE_DISTANCE = (\d+)", int(FINE_DISTANCE)),
        (bridge, r"FLUID_MACRO_FINE_GRID_SIDE: u32 = (\d+)", FINE_CHUNK_RADIUS * 2 + 1),
        (bridge, r"FLUID_MACRO_GROUPS_PER_CHUNK: u32 = (\d+)", GROUPS_PER_SIDE**2),
    )
    for source, pattern, value in expected:
        assert int(re.search(pattern, source).group(1)) == value, pattern


def check_fine_grid():
    for step in range(64):
        camera = (step * 0.5, 31.99 - step * 0.5)
        for chunk_z in range(-12, 13):
            for chunk_x in range(-12, 13):
                center = (chunk_x * CHUNK_SIZE + 16, chunk_z * CHUNK_SIZE + 16)
                if math.dist(center, camera) < FINE_DISTANCE:
                    assert max(abs(chunk_x), abs(chunk_z)) <= FINE_CHUNK_RADIUS, "chunk perto fora da grade fina"


def main():
    check_constants()
    check_fine_grid()
    tops = [terrain_top(index % WORLD_SIDE, index // WORLD_SIDE) for index in range(WORLD_SIDE**2)]
    volumes = [
        3 * LEVELS_PER_VOXEL if (index % WORLD_SIDE // 12 + index // WORLD_SIDE // 12) % 3 == 0 else 0
        for index in range(WORLD_SIDE**2)
    ]
    generated = [
        SEA_LEVEL * LEVELS_PER_VOXEL
        if top < SEA_LEVEL - 1
        else ((top + 1) * LEVELS_PER_VOXEL + volume if volume else 0)
        for top, volume in zip(tops, volumes)
    ]
    ocean, surfaces = settle(tops, volumes)
    before, after = hanging_columns(tops, generated), hanging_columns(tops, surfaces)
    pools = sum(1 for index, level in enumerate(surfaces) if level and index not in ocean)
    print(f"colunas penduradas: {before} -> {after} | oceano {len(ocean)} | lagos e pocas {pools}")
    assert before > 0 and after == 0 and ocean and pools
    print(f"maior grupo de malha: {check_mesh(surfaces, set())} quads")
    sea_layer = (SEA_LEVEL - 1) // CHUNK_SIZE
    print(f"com a camada do mar simulada: {check_mesh(surfaces, {sea_layer})} quads")
    print("OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
