import math
import pathlib
import re
import sys
from collections import Counter, deque

ROOT = pathlib.Path(__file__).resolve().parents[2]
SHADER = ROOT / "src/assets/shaders/fluid_render.slang"
FALLS = ROOT / "crates/vox-engine/src/voxel_river_falls.rs"
LEVELS_PER_VOXEL = 64
FILM_LEVELS = LEVELS_PER_VOXEL // 8
BLOCK_SIDE = 4
FULL_CELL_HEIGHT = 0.88
LIP = 0.06
MINIMUM_DROP = 0.02
MAX_VERTICES = 256
MAX_TRIANGLES = 128
WIDTH, DEPTH = 96, 48
RIVER_HALF_WIDTH = 5
POOL_LENGTH = 12
SILL_LENGTH = 4
DIRECTIONS = ((1, 0), (-1, 0), (0, 1), (0, -1))


def river_center(column_x):
    return DEPTH / 2 + math.sin(column_x * 0.09) * 8


def is_river(column_x, column_z):
    return 1 <= column_x < WIDTH - 1 and abs(column_z - river_center(column_x)) <= RIVER_HALF_WIDTH


def spill_top(pool):
    return 60 if pool < 2 else 66 - pool * 3 - pool * pool // 3


def build_valley():
    tops, levels, pools = {}, {}, {}
    for column_z in range(DEPTH):
        for column_x in range(WIDTH):
            column = (column_x, column_z)
            pool, offset = divmod(column_x, POOL_LENGTH)
            level_top = spill_top(pool)
            levels[column] = 0
            if not is_river(*column):
                tops[column] = 64
            elif offset < POOL_LENGTH - SILL_LENGTH:
                tops[column] = level_top - 2
                levels[column] = (level_top + 1) * LEVELS_PER_VOXEL
                pools[column] = pool
            else:
                progress = (offset - (POOL_LENGTH - SILL_LENGTH)) / SILL_LENGTH
                tops[column] = round(level_top + (spill_top(pool + 1) - level_top) * progress * progress)
    return tops, levels, pools


def neighbors(column):
    for direction, (offset_x, offset_z) in enumerate(DIRECTIONS):
        neighbor = (column[0] + offset_x, column[1] + offset_z)
        if 0 <= neighbor[0] < WIDTH and 0 <= neighbor[1] < DEPTH:
            yield direction, neighbor


def find_film(tops, levels, pools):
    source_of, pending = {}, deque()

    def visit(column, source):
        if column not in source_of and levels[column] == 0 and is_river(*column):
            source_of[column] = source
            pending.append(column)

    for source, pool in pools.items():
        for _, neighbor in neighbors(source):
            if tops[neighbor] == spill_top(pool):
                visit(neighbor, source)
    while pending:
        column = pending.popleft()
        for _, neighbor in neighbors(column):
            if tops[neighbor] <= tops[column]:
                visit(neighbor, source_of[column])
    fed, stack = set(), list(source_of)
    while stack:
        column = stack.pop()
        for _, neighbor in neighbors(column):
            if neighbor in source_of and neighbor not in fed:
                has_other_source = pools[source_of[neighbor]] != pools[source_of[column]]
                is_level = tops[neighbor] == tops[column]
                if tops[neighbor] < tops[column] or (is_level and (column in fed or has_other_source)):
                    fed.add(neighbor)
                    stack.append(neighbor)
    directions = {}

    def trace_back(receives_water):
        for column in source_of:
            if column in directions:
                continue
            for direction, neighbor in neighbors(column):
                if levels[neighbor] and receives_water(column, neighbor):
                    directions[column] = direction
                    pending.append(column)
                    break
        while pending:
            column = pending.popleft()
            for direction, neighbor in neighbors(column):
                if neighbor in source_of and neighbor not in directions and tops[neighbor] >= tops[column]:
                    directions[neighbor] = direction ^ 1
                    pending.append(neighbor)

    trace_back(lambda column, neighbor: levels[neighbor] < (tops[column] + 1) * LEVELS_PER_VOXEL)
    trace_back(
        lambda column, neighbor: levels[neighbor] == (tops[column] + 1) * LEVELS_PER_VOXEL
        and (
            pools[neighbor] != pools[source_of[column]]
            or column in fed
        )
    )
    return directions


def surface_height(level):
    cell = (level - 1) // LEVELS_PER_VOXEL
    return cell + (level - cell * LEVELS_PER_VOXEL) / LEVELS_PER_VOXEL * FULL_CELL_HEIGHT


def visible_levels(tops, levels, directions):
    return {
        column: (top + 1) * LEVELS_PER_VOXEL + FILM_LEVELS if column in directions else levels[column]
        for column, top in tops.items()
    }


def column_quads(column, visible):
    height = surface_height(visible[column])
    drops = {}
    for direction, neighbor in neighbors(column):
        if visible[neighbor] and height - surface_height(visible[neighbor]) > MINIMUM_DROP:
            drops[direction] = surface_height(visible[neighbor])
    minimum_x = column[0] - (LIP if 1 in drops else 0)
    maximum_x = column[0] + 1 + (LIP if 0 in drops else 0)
    minimum_z = column[1] - (LIP if 3 in drops else 0)
    maximum_z = column[1] + 1 + (LIP if 2 in drops else 0)
    corners = [(minimum_x, minimum_z), (maximum_x, minimum_z), (minimum_x, maximum_z), (maximum_x, maximum_z)]
    quads = [("top", [(x, height, z) for x, z in corners])]
    for direction, bottom in drops.items():
        edge = [corners[index] for index in ((1, 3), (0, 2), (2, 3), (0, 1))[direction]]
        quads.append(("fall", [(x, y, z) for y in (bottom, height) for x, z in edge]))
    return quads


def check_path(tops, levels, directions):
    for start in directions:
        column = start
        for _ in range(len(directions) + 1):
            offset_x, offset_z = DIRECTIONS[directions[column]]
            following = (column[0] + offset_x, column[1] + offset_z)
            if levels[following]:
                assert levels[following] <= (tops[column] + 1) * LEVELS_PER_VOXEL, "trilha termina em agua mais alta"
                break
            assert tops[following] <= tops[column], "trilha sobe"
            column = following
        else:
            raise AssertionError("trilha em circulo")


def check_mesh(visible, directions):
    blocks = Counter()
    drops = Counter()
    for column in directions:
        quads = column_quads(column, visible)
        blocks[column[0] // BLOCK_SIDE, column[1] // BLOCK_SIDE] += len(quads)
        top_corners = {(x, y, z) for x, y, z in quads[0][1]}
        for kind, vertices in quads[1:]:
            assert kind == "fall" and set(vertices[2:]) <= top_corners, "furo entre topo e queda"
            drops[round(vertices[2][1] - vertices[0][1])] += 1
    largest = max(blocks.values())
    assert largest * 4 <= MAX_VERTICES and largest * 2 <= MAX_TRIANGLES
    return len(blocks), largest, drops


def check_worst_block():
    internal_edges = 2 * BLOCK_SIDE * (BLOCK_SIDE - 1)
    border_edges = 4 * BLOCK_SIDE
    quads = BLOCK_SIDE**2 + internal_edges + border_edges
    assert quads * 4 <= MAX_VERTICES and quads * 2 <= MAX_TRIANGLES
    return quads


def check_constants():
    shader = SHADER.read_text(encoding="utf-8")
    falls = FALLS.read_text(encoding="utf-8")
    expected = (
        (shader, r"RIVER_FALL_BLOCK_SIDE = (\d+)u", BLOCK_SIDE),
        (shader, r"RIVER_FALL_LIP = ([\d.]+)", LIP),
        (shader, r"RIVER_FALL_MINIMUM_DROP = ([\d.]+)", MINIMUM_DROP),
        (shader, r"FLUID_FULL_CELL_HEIGHT = ([\d.]+)", FULL_CELL_HEIGHT),
        (falls, r"RIVER_FALL_BLOCK_SIDE: i32 = (\d+)", BLOCK_SIDE),
        (falls, r"RIVER_FALL_FILM_LEVELS: i32 = SETTLED_LEVELS_PER_VOXEL / (\d+)", LEVELS_PER_VOXEL // FILM_LEVELS),
    )
    for source, pattern, value in expected:
        assert float(re.search(pattern, source).group(1)) == value, pattern
    offsets = re.search(r"RIVER_FALL_DIRECTIONS\[4\] = \{(.*?)\};", shader).group(1)
    assert tuple((int(x), int(z)) for x, z in re.findall(r"int2\((-?\d+), (-?\d+)\)", offsets)) == DIRECTIONS
    offsets = re.search(r"FLOW_OFFSETS: \[\[i32; 2\]; 4\] = \[(.*?)\];", falls).group(1)
    assert tuple((int(x), int(z)) for x, z in re.findall(r"\[(-?\d+), (-?\d+)\]", offsets)) == DIRECTIONS


def main():
    check_constants()
    tops, levels, pools = build_valley()
    directions = find_film(tops, levels, pools)
    sills = [column for column in tops if is_river(*column) and not levels[column]]
    check_path(tops, levels, directions)
    visible = visible_levels(tops, levels, directions)
    blocks, largest, drops = check_mesh(visible, directions)
    print(f"soleiras com agua: {len(directions)} de {len(sills)} colunas | blocos {blocks}")
    print(f"quedas por altura: {sorted(drops.items())}")
    print(f"maior bloco: {largest} quads | limite teorico {check_worst_block()} quads")
    assert len(directions) > len(sills) * 0.8 and max(drops) >= 3
    print("OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
