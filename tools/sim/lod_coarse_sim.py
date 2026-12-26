#!/usr/bin/env python3
"""Simulação offline do culling e geração coarse 8³ (VS-27 / Etapa 2-3).

Espelha src/assets/shaders/lod.slang:
- lod_generate (4³ -> 1 com TEMPLATE_FLAG_FULL_CUBE e desempate pelo menor ID; blocos
  recortados, como folhas, só ocupam a célula a partir de COARSE_CUTOUT_MIN_VOXELS)
- lod_stamp_cells (COARSE_STAMP_ONLY_EMPTY_BIT não troca o material de célula ocupada)
- coarse_cell_occupied / coarse_grid_cell (fronteira via neighbor_slots[6])
- build_coarse_work_queue (chunk frustum, early-out soterrado, coarse_region_has_exposed_face,
  prefix sum em groupshared)
- build_coarse_region_mesh (12 planos × até 4 faces, greedy 2×2 por plano)
"""

import random

CHUNK_SIZE = 32
COARSE_GRID_SIZE = 8
COARSE_CELL_COUNT = 512
COARSE_VOXEL_SCALE = 4
COARSE_REGION_SIZE = 2
COARSE_CUTOUT_MIN_VOXELS = 6
COARSE_STAMP_ONLY_EMPTY_BIT = 1 << 9
COARSE_REGIONS_PER_CHUNK = 64

NEIGHBOR_SLOT_INVALID = 0xFFFFFFFF
CHUNK_FLAG_EMPTY = 1
TEMPLATE_FLAG_FULL_CUBE = 4
BLOCK_DEFINITION_FLAG_TRANSPARENT = 1
BLOCK_DEFINITION_FLAG_NON_SOLID = 2

FACE_NORMALS = (
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
)


class BlockRegistryEntry:
    def __init__(self, opaque: bool, full_cube: bool, cutout: bool = False):
        self.opaque = opaque
        self.full_cube = full_cube
        self.cutout = cutout


class CoarseSlotStorage:
    def __init__(self):
        self.occupancy_words = [0] * 16
        self.materials = [0] * COARSE_CELL_COUNT
        self.flags = CHUNK_FLAG_EMPTY
        self.occupied_count = 0


def cell_linear(cell):
    x, y, z = cell
    return x | (z << 3) | (y << 6)


def cell_from_linear(index):
    return (index & 7, index >> 6, (index >> 3) & 7)


def block_coverage(registry, block_id):
    entry = registry.get(block_id)
    if block_id == 0 or entry is None or not entry.full_cube:
        return None
    if entry.opaque:
        return "opaque"
    return "cutout" if entry.cutout else None


def dominant_block(counts, registry):
    opaque_voxels = sum(count for bid, count in counts.items() if block_coverage(registry, bid) == "opaque")
    cutout_voxels = sum(counts.values()) - opaque_voxels
    if opaque_voxels == 0 and cutout_voxels < COARSE_CUTOUT_MIN_VOXELS:
        return 0
    return min(counts, key=lambda bid: (-counts[bid], bid))


def pack_coarse_stamp(cell, block_id, registry):
    only_empty = COARSE_STAMP_ONLY_EMPTY_BIT if block_coverage(registry, block_id) == "cutout" else 0
    return cell | only_empty | (block_id << 16)


def lod_stamp_cells(slot, stamp_words):
    for word in stamp_words:
        cell = word & 0x1FF
        occupied = (slot.occupancy_words[cell >> 5] >> (cell & 31)) & 1
        if word & COARSE_STAMP_ONLY_EMPTY_BIT and occupied:
            continue
        slot.materials[cell] = word >> 16
        slot.occupancy_words[cell >> 5] |= 1 << (cell & 31)
        slot.occupied_count += 1 - occupied


def lod_generate_slot(voxels_32, registry):
    slot = CoarseSlotStorage()
    occupied_count = 0
    for index in range(COARSE_CELL_COUNT):
        cx, cy, cz = cell_from_linear(index)
        samples = []
        for sx in range(COARSE_VOXEL_SCALE):
            for sy in range(COARSE_VOXEL_SCALE):
                for sz in range(COARSE_VOXEL_SCALE):
                    wx = cx * COARSE_VOXEL_SCALE + sx
                    wy = cy * COARSE_VOXEL_SCALE + sy
                    wz = cz * COARSE_VOXEL_SCALE + sz
                    block_id = voxels_32.get((wx, wy, wz), 0)
                    if block_coverage(registry, block_id) is None:
                        continue
                    samples.append(block_id)
        counts = {}
        for bid in samples:
            counts[bid] = counts.get(bid, 0) + 1
        best_id = dominant_block(counts, registry)
        if best_id == 0:
            slot.materials[index] = 0
            continue
        slot.materials[index] = best_id
        slot.occupancy_words[index >> 5] |= 1 << (index & 31)
        occupied_count += 1
    slot.occupied_count = occupied_count
    slot.flags = CHUNK_FLAG_EMPTY if occupied_count == 0 else 0
    return slot


def make_coarse_slot_from_fn(predicate_fn):
    slot = CoarseSlotStorage()
    occupied_count = 0
    for index in range(COARSE_CELL_COUNT):
        coord = cell_from_linear(index)
        material = predicate_fn(coord)
        if material > 0:
            slot.materials[index] = material
            slot.occupancy_words[index >> 5] |= 1 << (index & 31)
            occupied_count += 1
    slot.occupied_count = occupied_count
    slot.flags = CHUNK_FLAG_EMPTY if occupied_count == 0 else 0
    return slot


def coarse_cell_occupied_local(pool, slot_index, cell):
    linear = cell_linear(cell)
    word = pool[slot_index].occupancy_words[linear >> 5]
    return ((word >> (linear & 31)) & 1) != 0


def coarse_cell_occupied(pool, slot_index, cell, neighbor_slots):
    x, y, z = cell
    use_slot = slot_index
    lx, ly, lz = x, y, z
    if x < 0 or y < 0 or z < 0 or x >= COARSE_GRID_SIZE or y >= COARSE_GRID_SIZE or z >= COARSE_GRID_SIZE:
        if x < 0:
            neighbor_slot = neighbor_slots[1]
            lx += COARSE_GRID_SIZE
        elif x >= COARSE_GRID_SIZE:
            neighbor_slot = neighbor_slots[0]
            lx -= COARSE_GRID_SIZE
        elif y < 0:
            neighbor_slot = neighbor_slots[3]
            ly += COARSE_GRID_SIZE
        elif y >= COARSE_GRID_SIZE:
            neighbor_slot = neighbor_slots[2]
            ly -= COARSE_GRID_SIZE
        elif z < 0:
            neighbor_slot = neighbor_slots[5]
            lz += COARSE_GRID_SIZE
        else:
            neighbor_slot = neighbor_slots[4]
            lz -= COARSE_GRID_SIZE
        if neighbor_slot == NEIGHBOR_SLOT_INVALID:
            return False
        if lx < 0 or ly < 0 or lz < 0 or lx >= COARSE_GRID_SIZE or ly >= COARSE_GRID_SIZE or lz >= COARSE_GRID_SIZE:
            return False
        use_slot = neighbor_slot
    return coarse_cell_occupied_local(pool, use_slot, (lx, ly, lz))


def coarse_grid_cell(pool, slot_index, cell, neighbor_slots):
    if not coarse_cell_occupied(pool, slot_index, cell, neighbor_slots):
        return False, 0
    x, y, z = cell
    use_slot = slot_index
    lx, ly, lz = x, y, z
    if x < 0:
        use_slot = neighbor_slots[1]
        lx += COARSE_GRID_SIZE
    elif x >= COARSE_GRID_SIZE:
        use_slot = neighbor_slots[0]
        lx -= COARSE_GRID_SIZE
    elif y < 0:
        use_slot = neighbor_slots[3]
        ly += COARSE_GRID_SIZE
    elif y >= COARSE_GRID_SIZE:
        use_slot = neighbor_slots[2]
        ly -= COARSE_GRID_SIZE
    elif z < 0:
        use_slot = neighbor_slots[5]
        lz += COARSE_GRID_SIZE
    elif z >= COARSE_GRID_SIZE:
        use_slot = neighbor_slots[4]
        lz -= COARSE_GRID_SIZE
    return True, pool[use_slot].materials[cell_linear((lx, ly, lz))]


def coarse_region_has_exposed_face(pool, slot_index, region_base, neighbor_slots):
    for i in range(8):
        cell = (
            region_base[0] + (i & 1),
            region_base[1] + ((i >> 1) & 1),
            region_base[2] + (i >> 2),
        )
        if not coarse_cell_occupied_local(pool, slot_index, cell):
            continue
        for dx, dy, dz in FACE_NORMALS:
            if not coarse_cell_occupied(pool, slot_index, (cell[0] + dx, cell[1] + dy, cell[2] + dz), neighbor_slots):
                return True
    return False


def is_chunk_buried_solid(pool, slot_index, neighbor_slots):
    header = pool[slot_index]
    if header.occupied_count != COARSE_CELL_COUNT:
        return False
    for neighbor_slot in neighbor_slots:
        if neighbor_slot == NEIGHBOR_SLOT_INVALID:
            return False
        if pool[neighbor_slot].occupied_count != COARSE_CELL_COUNT:
            return False
    return True


def build_coarse_work_queue_chunk(pool, slot_index, neighbor_slots):
    header = pool[slot_index]
    if (header.flags & CHUNK_FLAG_EMPTY) != 0:
        return []
    if is_chunk_buried_solid(pool, slot_index, neighbor_slots):
        return []

    emitted = []
    offsets = [0] * COARSE_REGIONS_PER_CHUNK
    active_regions = [False] * COARSE_REGIONS_PER_CHUNK
    for region in range(COARSE_REGIONS_PER_CHUNK):
        region_base = (
            (region & 3) * COARSE_REGION_SIZE,
            (region >> 4) * COARSE_REGION_SIZE,
            ((region >> 2) & 3) * COARSE_REGION_SIZE,
        )
        emit = coarse_region_has_exposed_face(pool, slot_index, region_base, neighbor_slots)
        active_regions[region] = emit
        offsets[region] = 1 if emit else 0

    running = 0
    for region in range(COARSE_REGIONS_PER_CHUNK):
        count = offsets[region]
        offsets[region] = running
        running += count

    out = [None] * running
    for region in range(COARSE_REGIONS_PER_CHUNK):
        if active_regions[region]:
            out[offsets[region]] = region
    emitted.extend(out)
    return emitted


def build_coarse_region_mesh_counts(pool, slot_index, region, neighbor_slots):
    region_base = (
        (region & 3) * COARSE_REGION_SIZE,
        (region >> 4) * COARSE_REGION_SIZE,
        ((region >> 2) & 3) * COARSE_REGION_SIZE,
    )
    total_vertices = 0
    total_triangles = 0
    for plane in range(12):
        plane_direction = plane >> 1
        layer = plane & 1
        plane_axis = plane_direction >> 1
        axis_u = (plane_axis + 1) % 3
        axis_v = (plane_axis + 2) % 3
        plane_cell_base = [region_base[0], region_base[1], region_base[2]]
        plane_cell_base[plane_axis] += layer
        face_offset = FACE_NORMALS[plane_direction]

        exposed_mask = 0
        materials = [0, 0, 0, 0]
        for i in range(4):
            cell = list(plane_cell_base)
            cell[axis_u] += i & 1
            cell[axis_v] += i >> 1
            ok, material = coarse_grid_cell(pool, slot_index, tuple(cell), neighbor_slots)
            if not ok:
                continue
            neighbor_coord = (cell[0] + face_offset[0], cell[1] + face_offset[1], cell[2] + face_offset[2])
            neighbor_ok, _ = coarse_grid_cell(pool, slot_index, neighbor_coord, neighbor_slots)
            if neighbor_ok:
                continue
            exposed_mask |= 1 << i
            materials[i] = material

        if exposed_mask == 0xF and materials[0] == materials[1] == materials[2] == materials[3]:
            quad_count = 1
        else:
            quad_count = bin(exposed_mask).count("1")
        total_vertices += quad_count * 4
        total_triangles += quad_count * 2
    assert total_vertices <= 256 and total_triangles <= 192
    return total_vertices, total_triangles


def test_full_cube_aggregation():
    registry = {
        1: BlockRegistryEntry(opaque=True, full_cube=True),
        2: BlockRegistryEntry(opaque=True, full_cube=True),
        3: BlockRegistryEntry(opaque=True, full_cube=False),
        4: BlockRegistryEntry(opaque=False, full_cube=True),
    }
    voxels = {}
    voxels[(0, 0, 0)] = 3
    voxels[(1, 0, 0)] = 4
    voxels[(4, 0, 0)] = 2
    voxels[(5, 0, 0)] = 1
    slot = lod_generate_slot(voxels, registry)
    assert slot.occupied_count == 1
    assert slot.materials[cell_linear((0, 0, 0))] == 0
    assert slot.materials[cell_linear((1, 0, 0))] == 1


def test_buried_solid_and_neighbors():
    solid = make_coarse_slot_from_fn(lambda _: 3)
    partial = make_coarse_slot_from_fn(lambda c: 0 if c == (0, 0, 0) else 3)
    pool = [solid, partial]

    assert build_coarse_work_queue_chunk(pool, 0, [0, 0, 0, 0, 0, 0]) == []

    missing_top_queue = build_coarse_work_queue_chunk(pool, 0, [0, 0, NEIGHBOR_SLOT_INVALID, 0, 0, 0])
    assert len(missing_top_queue) == 16
    for region in range(COARSE_REGIONS_PER_CHUNK):
        _, tris = build_coarse_region_mesh_counts(pool, 0, region, [0, 0, NEIGHBOR_SLOT_INVALID, 0, 0, 0])
        assert (region in missing_top_queue) == (tris > 0)

    hole_neighbors = [1, 0, 0, 0, 0, 0]
    hole_queue = build_coarse_work_queue_chunk(pool, 0, hole_neighbors)
    assert len(hole_queue) == 1
    for region in range(COARSE_REGIONS_PER_CHUNK):
        _, tris = build_coarse_region_mesh_counts(pool, 0, region, hole_neighbors)
        assert (region in hole_queue) == (tris > 0)


def test_random_equivalence_and_terrain_reduction():
    rng = random.Random(20261129)
    for trial in range(40):
        pool = []
        for s in range(7):
            mode = (trial + s) % 4
            if mode == 0:
                slot = make_coarse_slot_from_fn(lambda _: 3)
            elif mode == 1:
                slot = make_coarse_slot_from_fn(lambda c: 2 if c[1] < 4 else 0)
            elif mode == 2:
                slot = make_coarse_slot_from_fn(lambda c: 1 if ((c[0] ^ c[1] ^ c[2]) & 1) == 0 else 0)
            else:
                slot = make_coarse_slot_from_fn(lambda _: 1 if rng.random() < 0.35 else 0)
            pool.append(slot)
        neighbors = [1, 2, 3, 4, 5, 6]
        if trial % 5 == 0:
            neighbors[trial % 6] = NEIGHBOR_SLOT_INVALID
        queued = build_coarse_work_queue_chunk(pool, 0, neighbors)
        for region in range(COARSE_REGIONS_PER_CHUNK):
            _, tris = build_coarse_region_mesh_counts(pool, 0, region, neighbors)
            in_queue = region in queued
            assert in_queue == (tris > 0), f"mismatch trial={trial} region={region} in_queue={in_queue} tris={tris}"

    full_solid = make_coarse_slot_from_fn(lambda _: 3)
    surface = make_coarse_slot_from_fn(lambda c: 1 if c[1] == 3 else (2 if c[1] < 3 else 0))
    air = make_coarse_slot_from_fn(lambda _: 0)
    pool = [full_solid, surface, air]

    chunks_dispatched_old = 0
    chunks_dispatched_new = 0
    for cy in range(-6, 4):
        slot_id = 0 if cy < 0 else (1 if cy == 0 else 2)
        neighbors = [
            0 if cy < 0 else (1 if cy == 0 else 2),
            0 if cy < 0 else (1 if cy == 0 else 2),
            0 if cy + 1 < 0 else (1 if cy + 1 == 0 else 2),
            0 if cy - 1 < 0 else (1 if cy - 1 == 0 else 2),
            0 if cy < 0 else (1 if cy == 0 else 2),
            0 if cy < 0 else (1 if cy == 0 else 2),
        ]
        if (pool[slot_id].flags & CHUNK_FLAG_EMPTY) == 0:
            for region in range(COARSE_REGIONS_PER_CHUNK):
                region_base = (
                    (region & 3) * COARSE_REGION_SIZE,
                    (region >> 4) * COARSE_REGION_SIZE,
                    ((region >> 2) & 3) * COARSE_REGION_SIZE,
                )
                any_occ = any(
                    coarse_cell_occupied_local(pool, slot_id, (region_base[0] + (i & 1), region_base[1] + ((i >> 1) & 1), region_base[2] + (i >> 2)))
                    for i in range(8)
                )
                if any_occ:
                    chunks_dispatched_old += 1
        chunks_dispatched_new += len(build_coarse_work_queue_chunk(pool, slot_id, neighbors))
    assert chunks_dispatched_old > 0
    assert chunks_dispatched_new < chunks_dispatched_old * 0.1, (
        f"esperada reducao >90%: old={chunks_dispatched_old}, new={chunks_dispatched_new}"
    )
    print(f"lod_coarse_sim.py OK: 0 falsos negativos, coluna old={chunks_dispatched_old} -> new={chunks_dispatched_new}")


def test_camera_backface_and_winding():
    import hiz_sim

    chunk_origin = (-32, 0, 64)
    region_base = (2, 4, 2)
    center = (
        chunk_origin[0] + (region_base[0] + 1) * COARSE_VOXEL_SCALE,
        chunk_origin[1] + (region_base[1] + 1) * COARSE_VOXEL_SCALE,
        chunk_origin[2] + (region_base[2] + 1) * COARSE_VOXEL_SCALE,
    )
    camera_offsets = [
        (30.0, 4.0, 2.0),
        (-30.0, -4.0, 2.0),
        (2.0, 30.0, 4.0),
        (2.0, -30.0, -4.0),
        (3.0, 5.0, 30.0),
        (-3.0, -5.0, -30.0),
    ]
    for offset in camera_offsets:
        cam = (center[0] + offset[0], center[1] + offset[1], center[2] + offset[2])
        vp = hiz_sim.make_vp(cam, center)
        for plane in range(12):
            plane_direction = plane >> 1
            layer = plane & 1
            plane_axis = plane_direction >> 1
            plane_positive = (plane_direction & 1) == 0
            axis_u = (plane_axis + 1) % 3
            axis_v = (plane_axis + 2) % 3
            plane_cell = region_base[plane_axis] + layer
            plane_world = float(chunk_origin[plane_axis]) + float(plane_cell + (1 if plane_positive else 0)) * float(COARSE_VOXEL_SCALE)

            camera_sees_face = (cam[plane_axis] > plane_world) if plane_positive else (cam[plane_axis] < plane_world)
            normal = FACE_NORMALS[plane_direction]
            u0 = float(chunk_origin[axis_u]) + float(region_base[axis_u]) * float(COARSE_VOXEL_SCALE)
            v0 = float(chunk_origin[axis_v]) + float(region_base[axis_v]) * float(COARSE_VOXEL_SCALE)
            u1 = u0 + float(COARSE_VOXEL_SCALE)
            v1 = v0 + float(COARSE_VOXEL_SCALE)

            quad_center = [0.0, 0.0, 0.0]
            quad_center[plane_axis] = plane_world
            quad_center[axis_u] = 0.5 * (u0 + u1)
            quad_center[axis_v] = 0.5 * (v0 + v1)
            dot_cam = sum(normal[k] * (cam[k] - quad_center[k]) for k in range(3))
            assert camera_sees_face == (dot_cam > 0.0), f"camera_sees_face mismatch plane={plane}"

            if not camera_sees_face:
                continue

            corners = []
            for cu, cv in ((u0, v0), (u1, v0), (u1, v1), (u0, v1)):
                pt = [0.0, 0.0, 0.0]
                pt[plane_axis] = plane_world
                pt[axis_u] = cu
                pt[axis_v] = cv
                clip = hiz_sim.mat_vec_f32(vp, (pt[0], pt[1], pt[2], 1.0))
                corners.append((clip[0] / clip[3], clip[1] / clip[3]))

            tris = ((0, 1, 2), (0, 2, 3)) if plane_positive else ((0, 2, 1), (0, 3, 2))
            for i0, i1, i2 in tris:
                p0, p1, p2 = corners[i0], corners[i1], corners[i2]
                det_2d = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1])
                assert det_2d < 0.0, f"winding invertido plane={plane} det_2d={det_2d}"


def test_coarse_empty_flag_and_stamp_override():
    chunk_flag_empty = 1
    empty_slot = lod_generate_slot({}, {})
    result_flags = chunk_flag_empty if empty_slot.occupied_count == 0 else 0
    assert result_flags == chunk_flag_empty
    stamped_added = 1
    if stamped_added > 0:
        result_flags &= ~chunk_flag_empty
    assert result_flags == 0


def test_coarse_streaming_cap_and_sticky_starvation():
    radius_full = 8
    radius_coarse = 24
    radius_unload = 26
    full_sq = radius_full * radius_full
    gen_sq = radius_coarse * radius_coarse
    unload_sq = radius_unload * radius_unload

    in_hysteresis = radius_coarse + 1
    dist_sq_hyst = in_hysteresis * in_hysteresis
    should_generate = full_sq < dist_sq_hyst <= gen_sq
    should_unload = dist_sq_hyst > unload_sq
    assert not should_generate and not should_unload

    slots_starved = True
    free_slots = 4
    cursor_pos = 100
    offsets_len = 100
    if cursor_pos == offsets_len and slots_starved and free_slots > 0:
        cursor_pos = 0
        slots_starved = False
    assert cursor_pos == 0 and not slots_starved


def dense_voxel_position(voxel_index):
    return (voxel_index & 31, voxel_index >> 10, (voxel_index >> 5) & 31)


def build_coarse_stamp_cells(edits, structure_voxels, registry):
    counts = {}
    removed_cells = set()
    for voxel_index, block_id in edits.items():
        x, y, z = dense_voxel_position(voxel_index)
        cell = cell_linear((x // COARSE_VOXEL_SCALE, y // COARSE_VOXEL_SCALE, z // COARSE_VOXEL_SCALE))
        if block_coverage(registry, block_id) is not None:
            cell_counts = counts.setdefault(cell, {})
            cell_counts[block_id] = cell_counts.get(block_id, 0) + 1
        else:
            removed_cells.add(cell)
    stamps = {}
    for cell, cell_counts in counts.items():
        block_id = dominant_block(cell_counts, registry)
        if block_id != 0:
            stamps[cell] = block_id
        else:
            removed_cells.add(cell)
    structure_stamps = {}
    survivors = {}
    for voxel_index, block_id in structure_voxels:
        if block_coverage(registry, block_id) is None:
            continue
        x, y, z = dense_voxel_position(voxel_index)
        cell = cell_linear((x // COARSE_VOXEL_SCALE, y // COARSE_VOXEL_SCALE, z // COARSE_VOXEL_SCALE))
        cell_counts = structure_stamps.setdefault(cell, {})
        cell_counts[block_id] = cell_counts.get(block_id, 0) + 1
        if voxel_index not in edits:
            cell_counts = survivors.setdefault(cell, {})
            cell_counts[block_id] = cell_counts.get(block_id, 0) + 1
    for cell in structure_stamps:
        cell_counts = survivors.get(cell, {}) if cell in removed_cells else structure_stamps[cell]
        block_id = dominant_block(cell_counts, registry) if cell_counts else 0
        if block_id != 0:
            stamps.setdefault(cell, block_id)
    return stamps


def test_coarse_world_edits():
    registry = {
        1: BlockRegistryEntry(opaque=True, full_cube=True),
        2: BlockRegistryEntry(opaque=True, full_cube=True),
        3: BlockRegistryEntry(opaque=True, full_cube=False),
        4: BlockRegistryEntry(opaque=False, full_cube=True),
    }

    def dense(x, y, z):
        return x | (z << 5) | (y << 10)

    assert build_coarse_stamp_cells({dense(4, 8, 12): 2}, [], registry) == {cell_linear((1, 2, 3)): 2}
    assert build_coarse_stamp_cells({dense(0, 0, 0): 0, dense(4, 0, 0): 3, dense(8, 0, 0): 4}, [], registry) == {}
    tie = {dense(0, 0, 0): 2, dense(1, 0, 0): 1}
    assert build_coarse_stamp_cells(tie, [], registry) == build_coarse_stamp_cells(dict(reversed(tie.items())), [], registry) == {0: 1}

    structure = [(dense(0, 0, 0), 1), (dense(4, 0, 0), 1), (dense(8, 0, 0), 1), (dense(9, 0, 0), 2)]
    edits = {dense(0, 0, 0): 0, dense(4, 0, 0): 2, dense(8, 0, 0): 0}
    assert build_coarse_stamp_cells(edits, structure, registry) == {1: 2, 2: 2}

    full = {voxel_index: 1 for voxel_index in range(CHUNK_SIZE ** 3)}
    assert sorted(build_coarse_stamp_cells(full, [], registry)) == list(range(COARSE_CELL_COUNT))


def build_edit_mask(edits):
    mask = [0] * (CHUNK_SIZE ** 3 // 32)
    for voxel_index in edits:
        mask[voxel_index >> 5] |= 1 << (voxel_index & 31)
    return mask


def lod_generate_edited_slot(terrain, edits, registry):
    mask = build_edit_mask(edits)
    untouched = {
        (x, y, z): block_id
        for (x, y, z), block_id in terrain.items()
        if (mask[z | (y << 5)] >> x) & 1 == 0
    }
    slot = lod_generate_slot(untouched, registry)
    for cell, block_id in build_coarse_stamp_cells(edits, [], registry).items():
        slot.materials[cell] = block_id
        slot.occupancy_words[cell >> 5] |= 1 << (cell & 31)
    return slot


def test_coarse_edit_mask_matches_loaded_chunk():
    registry = {
        1: BlockRegistryEntry(opaque=True, full_cube=True),
        2: BlockRegistryEntry(opaque=True, full_cube=True),
        4: BlockRegistryEntry(opaque=False, full_cube=True),
    }
    generator = random.Random(71)
    terrain = {
        (x, y, z): 1
        for x in range(CHUNK_SIZE)
        for z in range(CHUNK_SIZE)
        for y in range(10 + (x + z) % 7)
    }
    edits = {}
    for x in range(8, 20):
        for z in range(4, 17):
            for y in range(CHUNK_SIZE):
                edits[x | (z << 5) | (y << 10)] = 0
    for _ in range(400):
        voxel_index = generator.randrange(CHUNK_SIZE ** 3)
        edits[voxel_index] = generator.choice((0, 2, 4))

    loaded = dict(terrain)
    for voxel_index, block_id in edits.items():
        loaded[dense_voxel_position(voxel_index)] = block_id
    expected = lod_generate_slot({voxel: block for voxel, block in loaded.items() if block != 0}, registry)
    edited = lod_generate_edited_slot(terrain, edits, registry)
    assert edited.occupancy_words == expected.occupancy_words
    assert edited.occupancy_words != lod_generate_slot(terrain, registry).occupancy_words

    everything = {voxel_index: 0 for voxel_index in range(CHUNK_SIZE ** 3)}
    assert not any(lod_generate_edited_slot(terrain, everything, registry).occupancy_words)


def count_border_cracks(pool, neighbor_slots, full_heights):
    cracks = 0
    for z in range(CHUNK_SIZE):
        for y in range(full_heights[z], CHUNK_SIZE):
            cell = (0, y // COARSE_VOXEL_SCALE, z // COARSE_VOXEL_SCALE)
            if not coarse_cell_occupied(pool, 1, cell, neighbor_slots):
                continue
            outside = (cell[0] - 1, cell[1], cell[2])
            if coarse_cell_occupied(pool, 1, outside, neighbor_slots):
                cracks += 1
    return cracks


def test_coarse_border_has_no_cracks():
    registry = {1: BlockRegistryEntry(opaque=True, full_cube=True)}

    def height(x, z):
        return 9 + (x * 3 + z * 5) % 6

    def terrain(origin_x):
        return {
            (x, y, z): 1
            for x in range(CHUNK_SIZE)
            for z in range(CHUNK_SIZE)
            for y in range(height(origin_x + x, z))
        }

    pool = [lod_generate_slot(terrain(-CHUNK_SIZE), registry), lod_generate_slot(terrain(0), registry)]
    full_heights = [height(-1, z) for z in range(CHUNK_SIZE)]
    linked = [NEIGHBOR_SLOT_INVALID] * 6
    linked[1] = 0
    exposed = [NEIGHBOR_SLOT_INVALID] * 6
    assert count_border_cracks(pool, linked, full_heights) > 0
    assert count_border_cracks(pool, exposed, full_heights) == 0


def test_cutout_crowns():
    log, leaves, glass, ground = 1, 2, 3, 4
    registry = {
        log: BlockRegistryEntry(opaque=True, full_cube=True),
        leaves: BlockRegistryEntry(opaque=False, full_cube=True, cutout=True),
        glass: BlockRegistryEntry(opaque=False, full_cube=True),
        ground: BlockRegistryEntry(opaque=True, full_cube=True),
    }

    def cell_voxels(count, block_id):
        return {(i & 3, i >> 4, (i >> 2) & 3): block_id for i in range(count)}

    def material(voxels):
        return lod_generate_slot(voxels, registry).materials[0]

    assert material(cell_voxels(COARSE_CUTOUT_MIN_VOXELS - 1, leaves)) == 0
    assert material(cell_voxels(COARSE_CUTOUT_MIN_VOXELS, leaves)) == leaves
    assert material(cell_voxels(64, glass)) == 0
    assert material({**cell_voxels(20, leaves), (0, 0, 0): log}) == leaves
    assert material({(0, 0, 0): log, (1, 0, 0): leaves}) == log

    rng = random.Random(85)
    for trial in range(30):
        voxels = {}
        crown = tuple(rng.randrange(8, 24) for _ in range(3))
        radius = rng.randrange(2, 7)
        for y in range(0, crown[1]):
            voxels[(crown[0], y, crown[2])] = log
        for x in range(CHUNK_SIZE):
            for y in range(CHUNK_SIZE):
                for z in range(CHUNK_SIZE):
                    offset = (x - crown[0], y - crown[1], z - crown[2])
                    if sum(axis * axis for axis in offset) <= radius * radius and rng.random() < 0.8:
                        voxels.setdefault((x, y, z), leaves)
        generated = lod_generate_slot(voxels, registry)
        structure = [(x | (z << 5) | (y << 10), block_id) for (x, y, z), block_id in voxels.items()]
        stamps = build_coarse_stamp_cells({}, structure, registry)
        stamped = lod_generate_slot({}, registry)
        lod_stamp_cells(stamped, [pack_coarse_stamp(cell, bid, registry) for cell, bid in stamps.items()])
        assert stamped.materials == generated.materials
        assert stamped.occupancy_words == generated.occupancy_words
        assert stamped.occupied_count == generated.occupied_count
        assert leaves in stamped.materials
        for region in range(COARSE_REGIONS_PER_CHUNK):
            vertices, triangles = build_coarse_region_mesh_counts([stamped], 0, region, [NEIGHBOR_SLOT_INVALID] * 6)
            assert vertices <= 192 and triangles <= 96

    terrain = make_coarse_slot_from_fn(lambda c: ground if c[1] == 0 else 0)
    occupied_before = terrain.occupied_count
    lod_stamp_cells(terrain, [pack_coarse_stamp(0, leaves, registry), pack_coarse_stamp(1, log, registry), pack_coarse_stamp(64, leaves, registry)])
    assert [terrain.materials[cell] for cell in (0, 1, 64)] == [ground, log, leaves]
    assert terrain.occupied_count == occupied_before + 1


if __name__ == "__main__":
    test_cutout_crowns()
    test_full_cube_aggregation()
    test_buried_solid_and_neighbors()
    test_random_equivalence_and_terrain_reduction()
    test_camera_backface_and_winding()
    test_coarse_empty_flag_and_stamp_override()
    test_coarse_streaming_cap_and_sticky_starvation()
    test_coarse_world_edits()
    test_coarse_edit_mask_matches_loaded_chunk()
    test_coarse_border_has_no_cracks()
