import heapq
import math
import re
import struct
import sys
from pathlib import Path

MACRO_STEP = 8
INTERIOR_CELLS = 65
HALO_CELLS = 16
GRID_DIM = INTERIOR_CELLS + 2 * HALO_CELLS
TILE_RES = 128
SEA_LEVEL = 28
MIN_LAKE_CELLS = 6
SPRING_AREA_THRESHOLD = 18

KIND_DRY = 0
KIND_OCEAN = 1
KIND_LAKE = 2
KIND_RIVER = 3

D8_OFFSETS = (
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
)


def clamp_int(value, low, high):
    if value < low:
        return low
    if value > high:
        return high
    return value


def synthetic_height(gx, gz, seed):
    wx = (gx - HALO_CELLS) * MACRO_STEP
    wz = (gz - HALO_CELLS) * MACRO_STEP
    phase = (seed % 997) * 0.01
    ridge = 30.0 * math.sin(wx * 0.008 + phase) * math.cos(wz * 0.007 - phase)
    slope = (wx - 256.0) * -0.06
    height = 58.0 + ridge + slope
    dist_lake = math.hypot(wx - 180.0, wz - 220.0)
    if dist_lake < 75.0:
        depth = (1.0 - dist_lake / 75.0) * 24.0
        height -= depth
    dist_ocean = wx - 420.0
    if dist_ocean > 0.0:
        height -= dist_ocean * 0.65
    return int(round(max(2.0, height)))


def priority_flood(heights):
    dim = GRID_DIM
    filled = [[h for h in row] for row in heights]
    visited = [[False] * dim for _ in range(dim)]
    heap = []

    for x in range(dim):
        for z in range(dim):
            is_edge = x == 0 or z == 0 or x == dim - 1 or z == dim - 1
            if is_edge or heights[x][z] < SEA_LEVEL:
                visited[x][z] = True
                heapq.heappush(heap, (heights[x][z], x, z))

    pit_cells = []
    while heap:
        h, x, z = heapq.heappop(heap)
        for dx, dz in D8_OFFSETS:
            nx, nz = x + dx, z + dz
            if not (0 <= nx < dim and 0 <= nz < dim) or visited[nx][nz]:
                continue
            visited[nx][nz] = True
            nh = heights[nx][nz]
            if nh < h:
                filled[nx][nz] = h
                if h >= SEA_LEVEL:
                    pit_cells.append((nx, nz))
            else:
                filled[nx][nz] = nh
            heapq.heappush(heap, (filled[nx][nz], nx, nz))
    return filled, pit_cells


def classify_lakes(filled, heights):
    dim = GRID_DIM
    lake_water_y = {}
    seen = set()
    for x in range(1, dim - 1):
        for z in range(1, dim - 1):
            if filled[x][z] <= heights[x][z] or filled[x][z] < SEA_LEVEL or (x, z) in seen:
                continue
            target_y = filled[x][z]
            comp = []
            stack = [(x, z)]
            seen.add((x, z))
            while stack:
                cx, cz = stack.pop()
                comp.append((cx, cz))
                for dx, dz in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                    nx, nz = cx + dx, cz + dz
                    if (nx, nz) in seen or not (0 <= nx < dim and 0 <= nz < dim):
                        continue
                    if filled[nx][nz] == target_y and filled[nx][nz] > heights[nx][nz]:
                        seen.add((nx, nz))
                        stack.append((nx, nz))
            if len(comp) >= MIN_LAKE_CELLS:
                for cell in comp:
                    lake_water_y[cell] = target_y
    return lake_water_y


def compute_d8_and_accumulation(filled):
    dim = GRID_DIM
    flow_dir = [[None] * dim for _ in range(dim)]
    order = []

    for x in range(dim):
        for z in range(dim):
            order.append((filled[x][z], x, z))
            if x == 0 or z == 0 or x == dim - 1 or z == dim - 1:
                continue
            if filled[x][z] < SEA_LEVEL:
                continue
            best_drop = -1
            best_target = None
            for dx, dz in D8_OFFSETS:
                nx, nz = x + dx, z + dz
                drop = filled[x][z] - filled[nx][nz]
                if drop > best_drop:
                    best_drop = drop
                    best_target = (nx, nz)
            if best_target is not None and best_drop >= 0:
                flow_dir[x][z] = best_target

    order.sort(reverse=True)
    accum = [[1] * dim for _ in range(dim)]
    for _, x, z in order:
        tgt = flow_dir[x][z]
        if tgt is not None:
            accum[tgt[0]][tgt[1]] += accum[x][z]
    return flow_dir, accum


def leopold_maddock_width_depth(area):
    width = clamp_int(int(round(3.0 + 0.55 * (area ** 0.4))), 3, 18)
    depth = clamp_int(int(round(2.0 + 0.25 * (area ** 0.3))), 2, 7)
    return width, depth


def run_hydrology_region(seed):
    heights = [[synthetic_height(x, z, seed) for z in range(GRID_DIM)] for x in range(GRID_DIM)]
    filled, _ = priority_flood(heights)
    lake_water_y = classify_lakes(filled, heights)
    flow_dir, accum = compute_d8_and_accumulation(filled)

    river_cells = set()
    for x in range(HALO_CELLS, HALO_CELLS + INTERIOR_CELLS):
        for z in range(HALO_CELLS, HALO_CELLS + INTERIOR_CELLS):
            if filled[x][z] >= SEA_LEVEL and accum[x][z] >= SPRING_AREA_THRESHOLD and (x, z) not in lake_water_y:
                river_cells.add((x, z))

    inflow_count = {cell: 0 for cell in river_cells}
    for cell in river_cells:
        tgt = flow_dir[cell[0]][cell[1]]
        if tgt in inflow_count:
            inflow_count[tgt] += 1

    springs = []
    for (x, z), count in sorted(inflow_count.items()):
        if count == 0:
            world_x = (x - HALO_CELLS) * MACRO_STEP
            world_z = (z - HALO_CELLS) * MACRO_STEP
            springs.append((world_x, world_z, filled[x][z], 256))

    tile_bytes = bytearray()
    for tz in range(TILE_RES):
        gz = HALO_CELLS + (tz * (INTERIOR_CELLS - 1)) // (TILE_RES - 1)
        for tx in range(TILE_RES):
            gx = HALO_CELLS + (tx * (INTERIOR_CELLS - 1)) // (TILE_RES - 1)
            h = heights[gx][gz]
            fy = filled[gx][gz]
            if h < SEA_LEVEL:
                kind = KIND_OCEAN
                bed_y = h
                surf_y = SEA_LEVEL
                fdx, fdz = 0, 0
                fluid_id = 1
            elif (gx, gz) in lake_water_y:
                kind = KIND_LAKE
                bed_y = h
                surf_y = lake_water_y[(gx, gz)]
                fdx, fdz = 0, 0
                fluid_id = 1
            elif (gx, gz) in river_cells:
                kind = KIND_RIVER
                _, depth = leopold_maddock_width_depth(accum[gx][gz])
                bed_y = max(1, fy - depth)
                surf_y = fy
                tgt = flow_dir[gx][gz]
                if tgt is not None:
                    fdx = clamp_int((tgt[0] - gx) * 100, -127, 127)
                    fdz = clamp_int((tgt[1] - gz) * 100, -127, 127)
                else:
                    fdx, fdz = 0, 0
                fluid_id = 1
            else:
                kind = KIND_DRY
                bed_y = h
                surf_y = 0
                fdx, fdz = 0, 0
                fluid_id = 0
            kind_and_bank = kind & 0x03
            tile_bytes.extend(struct.pack("<hhbbBB", bed_y, surf_y, fdx, fdz, kind_and_bank, fluid_id))

    return bytes(tile_bytes), lake_water_y, river_cells, flow_dir, filled, springs


def truncated_division(numerator, denominator):
    quotient = abs(numerator) // abs(denominator)
    return quotient if (numerator >= 0) == (denominator >= 0) else -quotient


def region_of(world_axis, region_size):
    if world_axis >= 0:
        return truncated_division(world_axis, region_size)
    return truncated_division(world_axis - region_size + 1, region_size)


def check_window_axis():
    for window_side in (1, 3, 5, 7, 9):
        for region_axis in range(-200, 201):
            slot = region_axis - region_of(region_axis, window_side) * window_side
            assert slot == region_axis % window_side, (region_axis, window_side, slot)
    shader = Path(__file__).resolve().parents[2] / "src/assets/shaders/lib/hydrology_table.slang"
    assert not re.search(r"\s%\s", shader.read_text(encoding="utf-8")), (
        "hydrology_table.slang must not use % because Vulkan leaves negative operands undefined"
    )


def main():
    check_window_axis()
    tile_a, lakes_a, rivers_a, flow_dir, filled, springs = run_hydrology_region(1337)
    tile_b, _, _, _, _, _ = run_hydrology_region(1337)

    assert tile_a == tile_b, "Hydrology output must be deterministic"
    assert len(tile_a) == TILE_RES * TILE_RES * 8, f"Unexpected tile size: {len(tile_a)}"

    lake_levels = set(lakes_a.values())
    assert len(lake_levels) >= 1, "Expected at least one flat lake above sea level"
    assert len(rivers_a) >= 1, "Expected at least one river cell"
    assert len(springs) >= 1, "Expected at least one spring source"

    for x, z in rivers_a:
        tgt = flow_dir[x][z]
        if tgt is not None:
            nx, nz = tgt
            assert filled[nx][nz] <= filled[x][z], (
                f"Uphill river inversion from {(x, z)} ({filled[x][z]}) to {(nx, nz)} ({filled[nx][nz]})"
            )

    ocean_texels = 0
    for offset in range(0, len(tile_a), 8):
        _, _, _, _, kb, _ = struct.unpack_from("<hhbbBB", tile_a, offset)
        if (kb & 0x03) == KIND_OCEAN:
            ocean_texels += 1
    assert ocean_texels > 0, "Expected ocean coverage in test region"

    print(
        f"[OK] hydrology_sim.py (lakes={len(lakes_a)} cells/{len(lake_levels)} levels, "
        f"rivers={len(rivers_a)} cells, springs={len(springs)}, ocean_texels={ocean_texels}, "
        f"tile_bytes={len(tile_a)})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
