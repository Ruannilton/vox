import math
import sys

import numpy as np

CHUNK_SIZE = 32
GROUP_SIZE = 8
COARSE_CELL_SIZE = 4
FINE_DISTANCE = 192.0
GRID_RADIUS = 9
SUBPIXEL_STEPS = 256
VIEWPORT_WIDTH = 1280
VIEWPORT_HEIGHT = 720
FIELD_OF_VIEW_DEGREES = 70.0
WATER_HEIGHT = 151.88
LAKE_CENTER = (1728.0, 576.0)
SIMULATED_RADIUS = 2
LAND_CELLS = {(1700, 640), (1843, 571), (1620, 500), (1925, 600), (1926, 601), (1735, 380), (1540, 600)}


def view_projection(position, yaw_degrees, pitch_degrees):
    yaw, pitch = math.radians(yaw_degrees), math.radians(pitch_degrees)
    forward = np.array([math.cos(pitch) * math.sin(yaw), math.sin(pitch), -math.cos(pitch) * math.cos(yaw)])
    right = np.array([math.cos(yaw), 0.0, math.sin(yaw)])
    up = np.cross(right, forward)
    view = np.eye(4)
    for row, axis in enumerate((right, up, -forward)):
        view[row, :3] = axis
        view[row, 3] = -np.dot(axis, position)
    focal = 1.0 / math.tan(math.radians(FIELD_OF_VIEW_DEGREES) * 0.5)
    projection = np.zeros((4, 4))
    projection[0, 0] = focal * VIEWPORT_HEIGHT / VIEWPORT_WIDTH
    projection[1, 1] = -focal
    projection[2, 3] = 0.1
    projection[3, 2] = -1.0
    return (projection @ view).astype(np.float32)


def chunk_is_fine(chunk, camera_xz):
    center = (chunk[0] * CHUNK_SIZE + 16.0 - camera_xz[0], chunk[1] * CHUNK_SIZE + 16.0 - camera_xz[1])
    return math.hypot(*center) < FINE_DISTANCE


def quad(x, z, size):
    a, b, c, d = (x, z), (x + size, z), (x, z + size), (x + size, z + size)
    return [(a, d, b), (a, c, d)]


def fan(x, z, size, spacings):
    spacing_min_z, spacing_max_x, spacing_max_z, spacing_min_x = spacings
    ring = [(x + step, z) for step in range(0, size, spacing_min_z)]
    ring += [(x + size, z + step) for step in range(0, size, spacing_max_x)]
    ring += [(x + size - step, z + size) for step in range(0, size, spacing_max_z)]
    ring += [(x, z + size - step) for step in range(0, size, spacing_min_x)]
    center = (x + size // 2, z + size // 2)
    return [(center, ring[index], ring[(index + 1) % len(ring)]) for index in range(len(ring))]


def edge_spacings(fine_sides):
    return [1 if side else COARSE_CELL_SIZE for side in fine_sides]


def snap_to_coarse(value):
    return (value + COARSE_CELL_SIZE // 2) // COARSE_CELL_SIZE * COARSE_CELL_SIZE


def collapsed_cell(x, z, chunk, coarse_sides):
    minimum_x, minimum_z = chunk[0] * CHUNK_SIZE, chunk[1] * CHUNK_SIZE
    sides = (minimum_z, minimum_x + CHUNK_SIZE, minimum_z + CHUNK_SIZE, minimum_x)

    def move(corner):
        corner_x, corner_z = corner
        on_coarse_z = (corner_z == sides[0] and coarse_sides[0]) or (corner_z == sides[2] and coarse_sides[2])
        on_coarse_x = (corner_x == sides[1] and coarse_sides[1]) or (corner_x == sides[3] and coarse_sides[3])
        return (snap_to_coarse(corner_x) if on_coarse_z else corner_x, snap_to_coarse(corner_z) if on_coarse_x else corner_z)

    return [tuple(move(corner) for corner in triangle) for triangle in quad(x, z, 1)]


def block_cells(x, z, size, cell):
    count = size // cell
    return [(x + i * cell, z + j * cell) for j in range(count) for i in range(count)]


def cell_has_land(x, z):
    return (x, z) in LAND_CELLS


def build_mesh(camera_xz, stitched):
    triangles = []
    camera_chunk = tuple(int(math.floor(axis / CHUNK_SIZE)) for axis in camera_xz)
    for chunk_z in range(camera_chunk[1] - GRID_RADIUS, camera_chunk[1] + GRID_RADIUS + 1):
        for chunk_x in range(camera_chunk[0] - GRID_RADIUS, camera_chunk[0] + GRID_RADIUS + 1):
            chunk = (chunk_x, chunk_z)
            origin = (chunk_x * CHUNK_SIZE, chunk_z * CHUNK_SIZE)
            fine = chunk_is_fine(chunk, camera_xz)
            neighbors = ((chunk_x, chunk_z - 1), (chunk_x + 1, chunk_z), (chunk_x, chunk_z + 1), (chunk_x - 1, chunk_z))
            fine_sides = [fine and chunk_is_fine(neighbor, camera_xz) for neighbor in neighbors]
            simulated = max(abs(chunk_x - camera_chunk[0]), abs(chunk_z - camera_chunk[1])) <= SIMULATED_RADIUS
            if simulated:
                for x, z in block_cells(*origin, CHUNK_SIZE, 1):
                    if not cell_has_land(x, z):
                        triangles += quad(x, z, 1)
                continue
            if chunk_x < camera_chunk[0] - SIMULATED_RADIUS and chunk_z < camera_chunk[1]:
                triangles += fan(*origin, CHUNK_SIZE, edge_spacings(fine_sides)) if stitched else quad(*origin, CHUNK_SIZE)
                continue
            if not fine:
                mixed = any(cell_has_land(x, z) for x, z in block_cells(*origin, CHUNK_SIZE, 1))
                if mixed:
                    for x, z in block_cells(*origin, CHUNK_SIZE, COARSE_CELL_SIZE):
                        triangles += quad(x, z, COARSE_CELL_SIZE)
                elif stitched:
                    triangles += fan(*origin, CHUNK_SIZE, [COARSE_CELL_SIZE] * 4)
                else:
                    triangles += quad(*origin, CHUNK_SIZE)
                continue
            for group_x, group_z in block_cells(*origin, CHUNK_SIZE, GROUP_SIZE):
                cells = [cell for cell in block_cells(group_x, group_z, GROUP_SIZE, 1) if not cell_has_land(*cell)]
                if len(cells) == GROUP_SIZE * GROUP_SIZE:
                    if stitched:
                        on_side = (group_z == origin[1], group_x + GROUP_SIZE == origin[0] + CHUNK_SIZE,
                                   group_z + GROUP_SIZE == origin[1] + CHUNK_SIZE, group_x == origin[0])
                        spacings = edge_spacings([fine_sides[side] or not on_side[side] for side in range(4)])
                        triangles += fan(group_x, group_z, GROUP_SIZE, spacings)
                    else:
                        triangles += quad(group_x, group_z, GROUP_SIZE)
                    continue
                for cell in cells:
                    if stitched:
                        triangles += collapsed_cell(*cell, chunk, [not side for side in fine_sides])
                    else:
                        triangles += quad(*cell, 1)
    return np.array(triangles, dtype=np.float32)


def is_top_left(delta_x, delta_y):
    return (delta_y == 0 and delta_x > 0) or delta_y < 0


def coverage_image(triangles, matrix):
    corners = np.stack([triangles[..., 0], np.full(triangles.shape[:2], WATER_HEIGHT, np.float32),
                        triangles[..., 1], np.ones(triangles.shape[:2], np.float32)], axis=-1)
    clip = np.einsum("ij,tcj->tci", matrix, corners).astype(np.float32)
    visible = np.all(clip[..., 3] > 0.1, axis=1)
    clip = clip[visible]
    screen_x = (clip[..., 0] / clip[..., 3] * np.float32(0.5) + np.float32(0.5)) * np.float32(VIEWPORT_WIDTH)
    screen_y = (clip[..., 1] / clip[..., 3] * np.float32(0.5) + np.float32(0.5)) * np.float32(VIEWPORT_HEIGHT)
    fixed = np.stack([np.rint(screen_x * SUBPIXEL_STEPS), np.rint(screen_y * SUBPIXEL_STEPS)], axis=-1).astype(np.int64)
    coverage = np.zeros((VIEWPORT_HEIGHT, VIEWPORT_WIDTH), np.uint8)
    half = SUBPIXEL_STEPS // 2
    limits = np.array([VIEWPORT_WIDTH, VIEWPORT_HEIGHT])
    lowest = np.maximum((fixed.min(axis=1) - half) // SUBPIXEL_STEPS, 0)
    highest = np.minimum((fixed.max(axis=1) - half) // SUBPIXEL_STEPS + 1, limits - 1)
    for triangle, low, high in zip(fixed, lowest, highest):
        if np.any(low > high):
            continue
        a, b, c = triangle
        area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        if area == 0:
            continue
        if area < 0:
            b, c = c, b
        pixel_x = np.arange(low[0], high[0] + 1) * SUBPIXEL_STEPS + half
        pixel_y = (np.arange(low[1], high[1] + 1) * SUBPIXEL_STEPS + half)[:, None]
        inside = True
        for start, end in ((a, b), (b, c), (c, a)):
            delta_x, delta_y = end - start
            edge = delta_x * (pixel_y - start[1]) - delta_y * (pixel_x - start[0])
            inside = inside & (edge >= 0 if is_top_left(delta_x, delta_y) else edge > 0)
        coverage[low[1]:high[1] + 1, low[0]:high[0] + 1] += inside
    return coverage


def expected_mask(matrix):
    inverse = np.linalg.inv(matrix.astype(np.float64))
    columns, rows = np.meshgrid(np.arange(VIEWPORT_WIDTH) + 0.5, np.arange(VIEWPORT_HEIGHT) + 0.5)
    ndc = np.stack([columns / VIEWPORT_WIDTH * 2 - 1, rows / VIEWPORT_HEIGHT * 2 - 1], axis=-1)

    def unproject(depth):
        points = np.concatenate([ndc, np.full(ndc.shape[:2] + (1,), depth), np.ones(ndc.shape[:2] + (1,))], axis=-1)
        world = points @ inverse.T
        return world[..., :3] / world[..., 3:]

    near, far = unproject(0.9), unproject(0.001)
    direction = far - near
    with np.errstate(divide="ignore", invalid="ignore"):
        distance = (WATER_HEIGHT - near[..., 1]) / direction[..., 1]
    world = near + direction * distance[..., None]
    valid = (distance > 0) & np.isfinite(distance)
    valid &= np.hypot(world[..., 0] - LAKE_CENTER[0], world[..., 2] - LAKE_CENTER[1]) < (GRID_RADIUS - 2) * CHUNK_SIZE
    for land_x, land_z in LAND_CELLS:
        valid &= (np.abs(world[..., 0] - land_x - 0.5) > 5.0) | (np.abs(world[..., 2] - land_z - 0.5) > 5.0)
    return valid


def seam_defects(position, yaw, pitch, stitched):
    matrix = view_projection(np.array(position), yaw, pitch)
    coverage = coverage_image(build_mesh((position[0], position[2]), stitched), matrix)
    return coverage, expected_mask(matrix)


def main():
    random_source = np.random.default_rng(89)
    views = [((1728.0, height, 576.0), yaw, -89.0) for height in (175.0, 260.0) for yaw in (0.0, 30.0)]
    for _ in range(int(sys.argv[1]) if len(sys.argv) > 1 else 4):
        offset = random_source.uniform(-15.0, 15.0, 2)
        views.append(((1728.0 + offset[0], random_source.uniform(170.0, 400.0), 576.0 + offset[1]),
                      random_source.uniform(0.0, 360.0), random_source.uniform(-85.0, -25.0)))
    totals = {False: [0, 0], True: [0, 0]}
    for position, yaw, pitch in views:
        report = []
        for stitched in (False, True):
            coverage, valid = seam_defects(position, yaw, pitch, stitched)
            holes, overlaps = int(np.sum(valid & (coverage == 0))), int(np.sum(valid & (coverage > 1)))
            totals[stitched][0] += holes
            totals[stitched][1] += overlaps
            report.append((holes, overlaps))
        print(f"camera=({position[0]:.1f}, {position[1]:.1f}, {position[2]:.1f}) yaw={yaw:.0f} pitch={pitch:.0f} "
              f"furos/sobras antes={report[0]} depois={report[1]}")
    print(f"total antes={totals[False]} depois={totals[True]}")
    assert sum(totals[False]) > 0, "a malha antiga deveria mostrar o defeito"
    assert totals[True] == [0, 0], "a malha costurada deixou furo ou sobreposição"
    print("OK water_seam")


if __name__ == "__main__":
    main()
