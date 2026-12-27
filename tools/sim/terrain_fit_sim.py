import math
import random
from dataclasses import dataclass
from typing import Callable, Dict, Iterable, List, Optional, Set, Tuple

AIR_BLOCK = 0
TERRAIN_SURFACE_BLOCK = 1
TERRAIN_SUBSURFACE_BLOCK = 2
FOUNDATION_BLOCK = 3
STRUCTURE_WALL_BLOCK = 4
STRUCTURE_FLOOR_BLOCK = 5


@dataclass(frozen=True)
class TerrainFitSpec:
    mode: str = "none"
    max_fill: int = 6
    max_cut: int = 4
    margin: int = 3


@dataclass
class TerrainFitResult:
    vertical_shift: int
    terrain_voxels: Dict[Tuple[int, int, int], int]
    covered_columns: Dict[Tuple[int, int], int]


def smoothstep(value: float) -> float:
    clamped = max(0.0, min(1.0, value))
    return clamped * clamped * (3.0 - 2.0 * clamped)


def compute_terrain_fit(
    spec: TerrainFitSpec,
    footprint_columns: Dict[Tuple[int, int], int],
    anchor_y: int,
    ground_height_fn: Callable[[int, int], int],
    is_flooded_fn: Callable[[int, int], bool],
) -> Optional[TerrainFitResult]:
    if spec.mode == "none":
        return TerrainFitResult(
            vertical_shift=0,
            terrain_voxels={},
            covered_columns={col: top for col, top in footprint_columns.items()},
        )

    if not footprint_columns:
        return None

    min_ground = 10**9
    max_ground = -(10**9)
    column_grounds: Dict[Tuple[int, int], int] = {}
    for col_x, col_z in footprint_columns:
        if is_flooded_fn(col_x, col_z):
            return None
        height = ground_height_fn(col_x, col_z)
        column_grounds[(col_x, col_z)] = height
        min_ground = min(min_ground, height)
        max_ground = max(max_ground, height)

    if spec.mode == "foundation":
        vertical_shift = 0
        for (col_x, col_z), floor_y in footprint_columns.items():
            ground_y = column_grounds[(col_x, col_z)]
            fill_needed = (floor_y - 1) - ground_y
            cut_needed = ground_y - (floor_y - 1)
            if fill_needed > spec.max_fill:
                return None
            if spec.max_cut > 0 and cut_needed > spec.max_cut:
                return None
    elif spec.mode == "level":
        if max_ground - min_ground > spec.max_fill + spec.max_cut:
            return None
        low_target = max_ground - spec.max_cut
        high_target = min_ground + spec.max_fill
        target_y = max(low_target, min(high_target, anchor_y))
        min_floor = min(footprint_columns.values())
        vertical_shift = target_y - min_floor
    else:
        raise ValueError(f"modo terrain_fit desconhecido: {spec.mode}")

    terrain_voxels: Dict[Tuple[int, int, int], int] = {}
    target_heights: Dict[Tuple[int, int], int] = {}
    covered_columns: Dict[Tuple[int, int], int] = {}

    for (col_x, col_z), raw_floor_y in footprint_columns.items():
        floor_y = raw_floor_y + vertical_shift
        target_ground_y = floor_y - 1
        ground_y = column_grounds[(col_x, col_z)]
        target_heights[(col_x, col_z)] = target_ground_y
        covered_columns[(col_x, col_z)] = max(ground_y, target_ground_y)

        if target_ground_y > ground_y:
            for fill_y in range(ground_y + 1, target_ground_y + 1):
                terrain_voxels[(col_x, fill_y, col_z)] = FOUNDATION_BLOCK
        elif target_ground_y < ground_y:
            for cut_y in range(target_ground_y + 1, ground_y + 1):
                terrain_voxels[(col_x, cut_y, col_z)] = AIR_BLOCK

    if spec.margin > 0:
        margin_candidates: Dict[Tuple[int, int], Tuple[float, int]] = {}
        for (col_x, col_z), target_ground_y in target_heights.items():
            for offset_x in range(-spec.margin, spec.margin + 1):
                for offset_z in range(-spec.margin, spec.margin + 1):
                    neighbor = (col_x + offset_x, col_z + offset_z)
                    if neighbor in target_heights:
                        continue
                    distance = math.hypot(offset_x, offset_z)
                    if distance > spec.margin:
                        continue
                    existing = margin_candidates.get(neighbor)
                    if existing is None or distance < existing[0]:
                        margin_candidates[neighbor] = (distance, target_ground_y)

        for (col_x, col_z), (distance, target_ground_y) in margin_candidates.items():
            if is_flooded_fn(col_x, col_z):
                continue
            ground_y = ground_height_fn(col_x, col_z)
            weight = smoothstep(1.0 - distance / (spec.margin + 1.0))
            blended_y = round(ground_y + (target_ground_y - ground_y) * weight)
            covered_columns[(col_x, col_z)] = max(ground_y, blended_y)

            if blended_y > ground_y:
                for fill_y in range(ground_y + 1, blended_y):
                    terrain_voxels[(col_x, fill_y, col_z)] = TERRAIN_SUBSURFACE_BLOCK
                terrain_voxels[(col_x, blended_y, col_z)] = TERRAIN_SURFACE_BLOCK
            elif blended_y < ground_y:
                for cut_y in range(blended_y + 1, ground_y + 1):
                    terrain_voxels[(col_x, cut_y, col_z)] = AIR_BLOCK
                terrain_voxels[(col_x, blended_y, col_z)] = TERRAIN_SURFACE_BLOCK

    return TerrainFitResult(
        vertical_shift=vertical_shift,
        terrain_voxels=terrain_voxels,
        covered_columns=covered_columns,
    )


def build_hollow_house(
    origin_x: int,
    origin_y: int,
    origin_z: int,
    width: int = 5,
    height: int = 4,
    depth: int = 5,
    carve_air: bool = True,
) -> Dict[Tuple[int, int, int], int]:
    voxels: Dict[Tuple[int, int, int], int] = {}
    for local_y in range(height):
        for local_z in range(depth):
            for local_x in range(width):
                world = (origin_x + local_x, origin_y + local_y, origin_z + local_z)
                is_floor = local_y == 0
                is_roof = local_y == height - 1
                is_wall = local_x in (0, width - 1) or local_z in (0, depth - 1)
                if is_floor:
                    voxels[world] = STRUCTURE_FLOOR_BLOCK
                elif is_roof or is_wall:
                    voxels[world] = STRUCTURE_WALL_BLOCK
                elif carve_air:
                    voxels[world] = AIR_BLOCK
    return voxels


def footprint_from_voxels(
    voxels: Dict[Tuple[int, int, int], int],
) -> Dict[Tuple[int, int], int]:
    footprint: Dict[Tuple[int, int], int] = {}
    for (world_x, world_y, world_z), block_id in voxels.items():
        if block_id == AIR_BLOCK:
            continue
        col = (world_x, world_z)
        if col not in footprint or world_y < footprint[col]:
            footprint[col] = world_y
    return footprint


def apply_to_world(
    structure_voxels: Dict[Tuple[int, int, int], int],
    fit_result: TerrainFitResult,
    ground_height_fn: Callable[[int, int], int],
) -> Dict[Tuple[int, int, int], int]:
    world: Dict[Tuple[int, int, int], int] = {}
    for (col_x, col_z) in fit_result.covered_columns:
        ground_y = ground_height_fn(col_x, col_z)
        for world_y in range(ground_y - 10, ground_y + 1):
            world[(col_x, world_y, col_z)] = TERRAIN_SUBSURFACE_BLOCK
    for pos, block_id in fit_result.terrain_voxels.items():
        if block_id == AIR_BLOCK:
            world.pop(pos, None)
        else:
            world[pos] = block_id
    for (world_x, world_y, world_z), block_id in structure_voxels.items():
        shifted = (world_x, world_y + fit_result.vertical_shift, world_z)
        if block_id == AIR_BLOCK:
            world.pop(shifted, None)
        else:
            world[shifted] = block_id
    return world


def test_flat_ground() -> None:
    spec = TerrainFitSpec(mode="foundation", max_fill=6, max_cut=4, margin=3)
    house = build_hollow_house(0, 61, 0)
    footprint = footprint_from_voxels(house)
    result = compute_terrain_fit(spec, footprint, 61, lambda x, z: 60, lambda x, z: False)
    assert result is not None
    assert result.vertical_shift == 0
    assert result.terrain_voxels == {}


def test_foundation_on_gentle_slope() -> None:
    spec = TerrainFitSpec(mode="foundation", max_fill=6, max_cut=4, margin=3)
    ground_fn = lambda x, z: 60 + x // 2
    house = build_hollow_house(0, 63, 0)
    footprint = footprint_from_voxels(house)
    result = compute_terrain_fit(spec, footprint, 63, ground_fn, lambda x, z: False)
    assert result is not None
    world = apply_to_world(house, result, ground_fn)
    for (col_x, col_z), floor_y in footprint.items():
        assert (col_x, floor_y - 1, col_z) in world, f"flutuacao em {(col_x, col_z)}"


def test_level_on_slope_respects_water() -> None:
    spec = TerrainFitSpec(mode="level", max_fill=6, max_cut=4, margin=3)
    ground_fn = lambda x, z: 60 + (x - 2)
    flooded_fn = lambda x, z: x < -1
    house = build_hollow_house(0, 61, 0)
    footprint = footprint_from_voxels(house)
    result = compute_terrain_fit(spec, footprint, 61, ground_fn, flooded_fn)
    assert result is not None
    for (world_x, _world_y, world_z) in result.terrain_voxels:
        assert not flooded_fn(world_x, world_z), "coluna inundada foi alterada"
    world = apply_to_world(house, result, ground_fn)
    for (col_x, col_z), raw_floor_y in footprint.items():
        floor_y = raw_floor_y + result.vertical_shift
        assert (col_x, floor_y - 1, col_z) in world


def test_rejects_steep_cliff() -> None:
    spec = TerrainFitSpec(mode="foundation", max_fill=4, max_cut=3, margin=2)
    ground_fn = lambda x, z: 60 if x < 2 else 75
    house = build_hollow_house(0, 61, 0)
    footprint = footprint_from_voxels(house)
    result = compute_terrain_fit(spec, footprint, 61, ground_fn, lambda x, z: False)
    assert result is None


def test_carve_air_clears_house_interior() -> None:
    spec = TerrainFitSpec(mode="foundation", max_fill=6, max_cut=6, margin=2)
    ground_fn = lambda x, z: 62
    house = build_hollow_house(0, 61, 0, carve_air=True)
    footprint = footprint_from_voxels(house)
    result = compute_terrain_fit(spec, footprint, 61, ground_fn, lambda x, z: False)
    assert result is not None
    world = apply_to_world(house, result, ground_fn)
    for local_y in range(1, 3):
        for local_z in range(1, 4):
            for local_x in range(1, 4):
                assert (local_x, 61 + local_y, local_z) not in world


def test_hundred_houses_and_villages() -> None:
    rng = random.Random(42)
    spec_foundation = TerrainFitSpec(mode="foundation", max_fill=6, max_cut=6, margin=3)
    spec_level = TerrainFitSpec(mode="level", max_fill=6, max_cut=6, margin=3)

    for index in range(100):
        slope_x = rng.uniform(-0.6, 0.6)
        slope_z = rng.uniform(-0.6, 0.6)
        base_y = rng.randint(40, 80)
        ground_fn = lambda x, z, b=base_y, sx=slope_x, sz=slope_z: b + round(x * sx + z * sz)
        house = build_hollow_house(0, base_y + 1, 0, carve_air=True)
        footprint = footprint_from_voxels(house)
        result = compute_terrain_fit(spec_foundation, footprint, base_y + 1, ground_fn, lambda x, z: False)
        assert result is not None, f"casa {index} recusada inesperadamente"
        world = apply_to_world(house, result, ground_fn)
        for (col_x, col_z), floor_y in footprint.items():
            assert (col_x, floor_y - 1, col_z) in world
        for local_y in range(1, 3):
            for local_z in range(1, 4):
                for local_x in range(1, 4):
                    assert (local_x, base_y + 1 + local_y, local_z) not in world

    for index in range(100):
        slope_x = rng.uniform(-0.3, 0.3)
        slope_z = rng.uniform(-0.3, 0.3)
        base_y = rng.randint(40, 80)
        ground_fn = lambda x, z, b=base_y, sx=slope_x, sz=slope_z: b + round(x * sx + z * sz)
        village: Dict[Tuple[int, int, int], int] = {}
        for piece_x in (0, 8):
            for piece_z in (0, 8):
                village.update(build_hollow_house(piece_x, base_y + 1, piece_z, carve_air=True))
        footprint = footprint_from_voxels(village)
        result = compute_terrain_fit(spec_level, footprint, base_y + 1, ground_fn, lambda x, z: False)
        assert result is not None, f"povoado {index} recusado inesperadamente"
        world = apply_to_world(village, result, ground_fn)
        for (col_x, col_z), raw_floor_y in footprint.items():
            floor_y = raw_floor_y + result.vertical_shift
            assert (col_x, floor_y - 1, col_z) in world


def main() -> None:
    test_flat_ground()
    test_foundation_on_gentle_slope()
    test_level_on_slope_respects_water()
    test_rejects_steep_cliff()
    test_carve_air_clears_house_interior()
    test_hundred_houses_and_villages()
    print("terrain_fit_sim OK")


if __name__ == "__main__":
    main()
