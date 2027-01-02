import common;
import lib.geometry_vertices;
import lib.geometry_list;

[[vk::binding(36, 0)]] StructuredBuffer<uint16_t> readable_coarse_material_pool;

[[vk::constant_id(0)]] const uint MESH_PASS_PHASE = 0u;

groupshared uint shared_stamp_added_count;

static const uint COARSE_PLANES_PER_REGION = 12u;

struct CoarsePlane {
    int3 cell_base;
    int axis;
    bool is_positive;
    bool is_merged;
    uint exposed_mask;
    uint quad_count;
    uint materials[4];
};

[shader("compute")]
[numthreads(64, 1, 1)]
void lod_stamp_cells(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    if (group_id.x >= push_constants.stamp_job_count) return;

    if (local_id.x == 0u) {
        shared_stamp_added_count = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    CoarseStampJob job = coarse_stamp_jobs[push_constants.edit_job_offset + group_id.x];
    uint slot = job.storage_slot_index;
    uint occupancy_base = slot * COARSE_OCCUPANCY_WORDS_PER_SLOT;
    uint material_base = slot * COARSE_CELL_COUNT;

    for (uint i = local_id.x; i < job.cell_count; i += 64u) {
        uint cell_word = coarse_stamp_cells[job.first_cell + i];
        uint cell_index = cell_word & COARSE_STAMP_CELL_INDEX_MASK;
        uint block_id = cell_word >> 16u;
        if (block_id == 0u) continue;
        if ((cell_word & COARSE_STAMP_ONLY_EMPTY_BIT) != 0u &&
            ((coarse_occupancy_pool[occupancy_base + (cell_index >> 5u)] >> (cell_index & 31u)) & 1u) != 0u) {
            continue;
        }

        coarse_material_pool[material_base + cell_index] = uint16_t(block_id);

        uint bit_mask = 1u << (cell_index & 31u);
        uint prev_word = 0u;
        InterlockedOr(coarse_occupancy_pool[occupancy_base + (cell_index >> 5u)], bit_mask, prev_word);
        if ((prev_word & bit_mask) == 0u) {
            InterlockedAdd(shared_stamp_added_count, 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();

    if (local_id.x == 0u && shared_stamp_added_count > 0u) {
        InterlockedAdd(coarse_chunk_headers[slot].occupied_count, shared_stamp_added_count);
        InterlockedAnd(coarse_chunk_headers[slot].flags, ~CHUNK_FLAG_EMPTY);
        InterlockedAnd(coarse_generation_jobs[job.batch_job_index].result_flags, ~CHUNK_FLAG_EMPTY);
    }
}

bool coarse_cell_occupied_local(uint slot, int3 cell) {
    uint linear = uint(cell.x) | (uint(cell.z) << 3u) | (uint(cell.y) << 6u);
    return ((coarse_occupancy_pool[slot * COARSE_OCCUPANCY_WORDS_PER_SLOT + (linear >> 5u)] >> (linear & 31u)) & 1u) != 0u;
}

bool coarse_cell_occupied(uint slot, int3 cell, uint neighbor_slots[6]) {
    uint use_slot = slot;
    int3 local = cell;
    if (any(cell < 0) || any(cell >= COARSE_GRID_SIZE)) {
        uint neighbor_slot = NEIGHBOR_SLOT_INVALID;
        if (cell.x < 0)                         { neighbor_slot = neighbor_slots[1]; local.x += COARSE_GRID_SIZE; }
        else if (cell.x >= COARSE_GRID_SIZE)    { neighbor_slot = neighbor_slots[0]; local.x -= COARSE_GRID_SIZE; }
        else if (cell.y < 0)                    { neighbor_slot = neighbor_slots[3]; local.y += COARSE_GRID_SIZE; }
        else if (cell.y >= COARSE_GRID_SIZE)    { neighbor_slot = neighbor_slots[2]; local.y -= COARSE_GRID_SIZE; }
        else if (cell.z < 0)                    { neighbor_slot = neighbor_slots[5]; local.z += COARSE_GRID_SIZE; }
        else                                    { neighbor_slot = neighbor_slots[4]; local.z -= COARSE_GRID_SIZE; }
        if (neighbor_slot == NEIGHBOR_SLOT_INVALID) return false;
        if (any(local < 0) || any(local >= COARSE_GRID_SIZE)) return false;
        use_slot = neighbor_slot;
    }
    return coarse_cell_occupied_local(use_slot, local);
}

bool coarse_region_has_exposed_face(uint slot, int3 region_base, uint neighbor_slots[6]) {
    for (uint i = 0u; i < 8u; i++) {
        int3 cell = region_base + int3(int(i & 1u), int((i >> 1u) & 1u), int(i >> 2u));
        if (!coarse_cell_occupied_local(slot, cell)) continue;
        [unroll]
        for (uint direction = 0u; direction < 6u; direction++) {
            if (!coarse_cell_occupied(slot, cell + FACE_NORMALS[direction], neighbor_slots)) {
                return true;
            }
        }
    }
    return false;
}

bool coarse_grid_cell(uint slot, int3 cell, uint neighbor_slots[6], out uint material) {
    uint use_slot = slot;
    int3 local = cell;
    material = 0u;
    if (any(cell < 0) || any(cell >= COARSE_GRID_SIZE)) {
        uint neighbor_slot = NEIGHBOR_SLOT_INVALID;
        if (cell.x < 0)                         { neighbor_slot = neighbor_slots[1]; local.x += COARSE_GRID_SIZE; }
        else if (cell.x >= COARSE_GRID_SIZE)    { neighbor_slot = neighbor_slots[0]; local.x -= COARSE_GRID_SIZE; }
        else if (cell.y < 0)                    { neighbor_slot = neighbor_slots[3]; local.y += COARSE_GRID_SIZE; }
        else if (cell.y >= COARSE_GRID_SIZE)    { neighbor_slot = neighbor_slots[2]; local.y -= COARSE_GRID_SIZE; }
        else if (cell.z < 0)                    { neighbor_slot = neighbor_slots[5]; local.z += COARSE_GRID_SIZE; }
        else                                    { neighbor_slot = neighbor_slots[4]; local.z -= COARSE_GRID_SIZE; }
        if (neighbor_slot == NEIGHBOR_SLOT_INVALID) return false;
        if (any(local < 0) || any(local >= COARSE_GRID_SIZE)) return false;
        use_slot = neighbor_slot;
    }
    uint linear = uint(local.x) | (uint(local.z) << 3u) | (uint(local.y) << 6u);
    if (((coarse_occupancy_pool[use_slot * COARSE_OCCUPANCY_WORDS_PER_SLOT + (linear >> 5u)] >> (linear & 31u)) & 1u) == 0u) {
        return false;
    }
    material = uint(coarse_material_pool[use_slot * COARSE_CELL_COUNT + linear]);
    return true;
}

groupshared uint shared_coarse_region_offsets[COARSE_REGIONS_PER_CHUNK];
groupshared uint shared_coarse_item_total;
groupshared uint shared_coarse_item_base;
groupshared uint shared_coarse_chunk_rejected;

uint pack_coarse_work_item(uint visible_index, uint region) {
    return (visible_index & COARSE_ITEM_VISIBLE_MASK) |
        ((region & COARSE_ITEM_REGION_MASK) << COARSE_ITEM_REGION_SHIFT);
}

bool coarse_chunk_completely_buried(VisibleCoarseChunk chunk, CoarseChunkHeader header) {
    if (header.occupied_count != COARSE_CELL_COUNT) return false;
    [unroll]
    for (uint direction = 0u; direction < 6u; direction++) {
        uint neighbor_slot = chunk.neighbor_slots[direction];
        if (neighbor_slot == NEIGHBOR_SLOT_INVALID ||
            coarse_chunk_headers[neighbor_slot].occupied_count != COARSE_CELL_COUNT) {
            return false;
        }
    }
    return true;
}

void coarse_append_surviving_regions(uint visible_index, uint region, bool emit_region, uint queue_base, uint capacity_items) {
    shared_coarse_region_offsets[region] = emit_region ? 1u : 0u;
    GroupMemoryBarrierWithGroupSync();

    if (region == 0u) {
        uint running_total = 0u;
        for (uint i = 0u; i < COARSE_REGIONS_PER_CHUNK; i++) {
            uint count = shared_coarse_region_offsets[i];
            shared_coarse_region_offsets[i] = running_total;
            running_total += count;
        }
        shared_coarse_item_total = running_total;
        if (running_total > 0u) {
            uint chunk_base;
            InterlockedAdd(coarse_work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], running_total, chunk_base);
            shared_coarse_item_base = chunk_base;
            if (chunk_base + running_total > capacity_items) {
                InterlockedOr(coarse_work_queue[queue_base + WORK_QUEUE_OVERFLOW_WORD], 1u);
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();

    if (emit_region) {
        uint position = shared_coarse_item_base + shared_coarse_region_offsets[region];
        if (position < capacity_items) {
            coarse_work_queue[queue_base + COARSE_WORK_QUEUE_STATE_WORDS + position] =
                pack_coarse_work_item(visible_index, region);
        }
    }
}

[shader("compute")]
[numthreads(64, 1, 1)]
void build_coarse_work_queue(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint visible_index = group_id.x;
    VisibleCoarseChunk chunk = coarse_visible_chunks[push_constants.batch_job_offset + visible_index];
    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    float3 chunk_min = float3(chunk.chunk_world_origin);
    if (aabb_outside_frustum(chunk_min, chunk_min + float3(CHUNK_SIZE), frustum_planes)) return;

    CoarseChunkHeader header = coarse_chunk_headers[chunk.storage_slot_index];
    if ((header.flags & CHUNK_FLAG_EMPTY) != 0u) return;
    if (coarse_chunk_completely_buried(chunk, header)) return;

    uint* rejected_chunks = hiz_rejected_coarse_chunks_ptr();
    uint* rejected_regions = hiz_rejected_coarse_regions_ptr();
    bool hiz_active = (hiz_globals.hiz_dims.w & HIZ_FLAG_VALID) != 0u;

    if (hiz_active && aabb_occluded_by_hiz(chunk_min, chunk_min + float3(CHUNK_SIZE), hiz_globals.prev_view_projection)) {
        if (local_id.x == 0u) {
            uint rejected_position;
            InterlockedAdd(rejected_chunks[0u], 1u, rejected_position);
            if (rejected_position < push_constants.visible_chunk_capacity) {
                rejected_chunks[HIZ_REJECTED_STATE_WORDS + rejected_position] = visible_index;
                shared_coarse_chunk_rejected = 1u;
            } else {
                shared_coarse_chunk_rejected = 0u;
            }
        }
        GroupMemoryBarrierWithGroupSync();
        if (shared_coarse_chunk_rejected != 0u) return;
    }

    uint queue_base = push_constants.edit_job_offset;
    uint capacity_items = coarse_work_item_capacity();

    uint region = local_id.x;
    int3 region_base = int3(int(region & 3u), int(region >> 4u), int((region >> 2u) & 3u)) * COARSE_REGION_SIZE;
    float3 region_min = chunk_min + float3(region_base * COARSE_VOXEL_SCALE);
    float3 region_max = region_min + float3(COARSE_REGION_SIZE * COARSE_VOXEL_SCALE);

    bool emit_region = false;
    if (!aabb_outside_frustum(region_min, region_max, frustum_planes) &&
        coarse_region_has_exposed_face(chunk.storage_slot_index, region_base, chunk.neighbor_slots)) {
        if (hiz_active && aabb_occluded_by_hiz(region_min, region_max, hiz_globals.prev_view_projection)) {
            uint rejected_position;
            InterlockedAdd(rejected_regions[0u], 1u, rejected_position);
            if (rejected_position < capacity_items) {
                rejected_regions[HIZ_REJECTED_STATE_WORDS + rejected_position] =
                    pack_coarse_work_item(visible_index, region);
            } else {
                emit_region = true;
            }
        } else {
            emit_region = true;
        }
    }

    coarse_append_surviving_regions(visible_index, region, emit_region, queue_base, capacity_items);
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_coarse_work_queue() {
    uint queue_base = push_constants.edit_job_offset;
    uint capacity_items = coarse_work_item_capacity();
    uint phase1_count = min(coarse_work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], capacity_items);
    coarse_work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD]     = phase1_count;
    coarse_work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 1] = 1u;
    coarse_work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 2] = 1u;

    uint* rejected_chunks_ptr = hiz_rejected_coarse_chunks_ptr();
    uint* rejected_regions_ptr = hiz_rejected_coarse_regions_ptr();

    rejected_regions_ptr[5u] = phase1_count;

    uint rejected_chunks = min(rejected_chunks_ptr[0u], push_constants.visible_chunk_capacity);
    rejected_chunks_ptr[HIZ_REJECTED_INDIRECT_X_WORD]     = rejected_chunks;
    rejected_chunks_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 1] = 1u;
    rejected_chunks_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 2] = 1u;

    uint rejected_regions = min(rejected_regions_ptr[0u], capacity_items);
    rejected_regions_ptr[HIZ_REJECTED_INDIRECT_X_WORD]     = (rejected_regions + 63u) >> 6u;
    rejected_regions_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 1] = 1u;
    rejected_regions_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 2] = 1u;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void build_coarse_work_queue_p2_chunks(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint* rejected_chunks_ptr = hiz_rejected_coarse_chunks_ptr();
    uint rejected_chunks = min(rejected_chunks_ptr[0u], push_constants.visible_chunk_capacity);
    if (group_id.x >= rejected_chunks) return;

    uint visible_index = rejected_chunks_ptr[HIZ_REJECTED_STATE_WORDS + group_id.x];
    VisibleCoarseChunk chunk = coarse_visible_chunks[push_constants.batch_job_offset + visible_index];
    float3 chunk_min = float3(chunk.chunk_world_origin);
    if (aabb_occluded_by_hiz(chunk_min, chunk_min + float3(CHUNK_SIZE), push_constants.view_projection_matrix)) return;

    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    uint region = local_id.x;
    int3 region_base = int3(int(region & 3u), int(region >> 4u), int((region >> 2u) & 3u)) * COARSE_REGION_SIZE;
    float3 region_min = chunk_min + float3(region_base * COARSE_VOXEL_SCALE);
    float3 region_max = region_min + float3(COARSE_REGION_SIZE * COARSE_VOXEL_SCALE);

    bool emit_region =
        !aabb_outside_frustum(region_min, region_max, frustum_planes) &&
        coarse_region_has_exposed_face(chunk.storage_slot_index, region_base, chunk.neighbor_slots) &&
        !aabb_occluded_by_hiz(region_min, region_max, push_constants.view_projection_matrix);

    uint queue_base = push_constants.edit_job_offset;
    uint capacity_items = coarse_work_item_capacity();
    coarse_append_surviving_regions(visible_index, region, emit_region, queue_base, capacity_items);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void build_coarse_work_queue_p2_regions(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint* rejected_regions_ptr = hiz_rejected_coarse_regions_ptr();
    uint capacity_items = coarse_work_item_capacity();
    uint rejected_regions = min(rejected_regions_ptr[0u], capacity_items);
    uint item_index = group_id.x * 64u + local_id.x;
    if (item_index >= rejected_regions) return;

    uint packed_item = rejected_regions_ptr[HIZ_REJECTED_STATE_WORDS + item_index];
    uint visible_index = packed_item & COARSE_ITEM_VISIBLE_MASK;
    uint region = (packed_item >> COARSE_ITEM_REGION_SHIFT) & COARSE_ITEM_REGION_MASK;
    VisibleCoarseChunk chunk = coarse_visible_chunks[push_constants.batch_job_offset + visible_index];
    int3 region_base = int3(int(region & 3u), int(region >> 4u), int((region >> 2u) & 3u)) * COARSE_REGION_SIZE;
    float3 region_min = float3(chunk.chunk_world_origin) + float3(region_base * COARSE_VOXEL_SCALE);
    float3 region_max = region_min + float3(COARSE_REGION_SIZE * COARSE_VOXEL_SCALE);
    if (aabb_occluded_by_hiz(region_min, region_max, push_constants.view_projection_matrix)) return;

    uint queue_base = push_constants.edit_job_offset;
    uint position;
    InterlockedAdd(coarse_work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], 1u, position);
    if (position < capacity_items) {
        coarse_work_queue[queue_base + COARSE_WORK_QUEUE_STATE_WORDS + position] = packed_item;
    } else {
        InterlockedOr(coarse_work_queue[queue_base + WORK_QUEUE_OVERFLOW_WORD], 1u);
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_coarse_work_queue_p2() {
    uint queue_base = push_constants.edit_job_offset;
    uint capacity_items = coarse_work_item_capacity();
    uint total_count = min(coarse_work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], capacity_items);

    uint phase1_count = hiz_rejected_coarse_regions_ptr()[5u];
    uint phase2_count = total_count > phase1_count ? (total_count - phase1_count) : 0u;

    coarse_work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD]     = total_count;
    coarse_work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 1] = 1u;
    coarse_work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 2] = 1u;

    coarse_work_queue[queue_base + HIZ_P2_INDIRECT_X_WORD]     = phase2_count;
    coarse_work_queue[queue_base + HIZ_P2_INDIRECT_X_WORD + 1] = 1u;
    coarse_work_queue[queue_base + HIZ_P2_INDIRECT_X_WORD + 2] = 1u;
}

int3 coarse_region_base(uint region) {
    return int3(int(region & 3u), int(region >> 4u), int((region >> 2u) & 3u)) * COARSE_REGION_SIZE;
}

CoarsePlane coarse_plane_at(uint region, uint plane_index) {
    int3 region_base = coarse_region_base(region);
    int direction = int(plane_index >> 1u);
    CoarsePlane plane = {};
    plane.axis = direction >> 1;
    plane.is_positive = (direction & 1) == 0;
    plane.cell_base = region_base;
    plane.cell_base[plane.axis] += int(plane_index & 1u);
    return plane;
}

int3 coarse_plane_cell(CoarsePlane plane, uint cell_index) {
    int3 cell = plane.cell_base;
    cell[(plane.axis + 1) % 3] += int(cell_index & 1u);
    cell[(plane.axis + 2) % 3] += int(cell_index >> 1u);
    return cell;
}

CoarsePlane resolve_coarse_plane(VisibleCoarseChunk chunk, uint region, uint plane_index) {
    CoarsePlane plane = coarse_plane_at(region, plane_index);
    float plane_world = coarse_plane_position(
        chunk.chunk_world_origin, plane.axis, plane.cell_base[plane.axis], plane.is_positive);
    bool camera_sees_face = plane.is_positive
        ? (push_constants.camera_position[plane.axis] > plane_world)
        : (push_constants.camera_position[plane.axis] < plane_world);
    if (!camera_sees_face) return plane;

    uint slot = chunk.storage_slot_index;
    int3 face_offset = FACE_NORMALS[plane_index >> 1u];
    for (uint cell_index = 0u; cell_index < 4u; cell_index++) {
        int3 cell = coarse_plane_cell(plane, cell_index);
        uint material;
        if (!coarse_grid_cell(slot, cell, chunk.neighbor_slots, material)) continue;
        uint neighbor_material;
        if (coarse_grid_cell(slot, cell + face_offset, chunk.neighbor_slots, neighbor_material)) continue;
        plane.exposed_mask |= 1u << cell_index;
        plane.materials[cell_index] = material;
    }
    plane.is_merged = plane.exposed_mask == 0xFu
        && plane.materials[0] == plane.materials[1]
        && plane.materials[1] == plane.materials[2]
        && plane.materials[2] == plane.materials[3];
    plane.quad_count = plane.is_merged ? 1u : uint(countbits(plane.exposed_mask));
    return plane;
}

MeshVertex coarse_plane_vertex(
    VisibleCoarseChunk chunk, CoarsePlane plane, uint cell_index, bool is_merged, uint corner, uint material
) {
    int axis_u = (plane.axis + 1) % 3;
    int axis_v = (plane.axis + 2) % 3;
    int3 cell = coarse_plane_cell(plane, cell_index);
    float plane_world = coarse_plane_position(
        chunk.chunk_world_origin, plane.axis, plane.cell_base[plane.axis], plane.is_positive);
    float quad_size = float(COARSE_VOXEL_SCALE) * (is_merged ? 2.0 : 1.0);
    bool is_far_u = corner == 1u || corner == 2u;
    bool is_far_v = corner >= 2u;
    float along_u = coarse_cell_position(chunk.chunk_world_origin, axis_u, cell[axis_u]) + (is_far_u ? quad_size : 0.0);
    float along_v = coarse_cell_position(chunk.chunk_world_origin, axis_v, cell[axis_v]) + (is_far_v ? quad_size : 0.0);
    uint transition = chunk_transition_bits(chunk.transition_flags, chunk.transition_param) | TRANSITION_COARSE_MESH_BIT;
    return coarse_vertex(
        coarse_quad_corner(plane.axis, axis_u, axis_v, plane_world, along_u, along_v), material, transition);
}

groupshared uint shared_plane_quad_count[COARSE_PLANES_PER_REGION];

[shader("mesh")]
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void build_coarse_region_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    out indices uint3 tris[MESH_TRIANGLE_MAXIMUM],
    out vertices MeshVertex verts[MESH_VERTEX_MAXIMUM]
) {
    uint base_item = (MESH_PASS_PHASE == 0u) ? 0u : hiz_rejected_coarse_regions_ptr()[5u];
    uint item = coarse_work_queue[push_constants.edit_job_offset + COARSE_WORK_QUEUE_STATE_WORDS + base_item + group_id.x];
    uint region = (item >> COARSE_ITEM_REGION_SHIFT) & COARSE_ITEM_REGION_MASK;
    VisibleCoarseChunk chunk = coarse_visible_chunks[push_constants.batch_job_offset + (item & COARSE_ITEM_VISIBLE_MASK)];

    uint plane_index = local_id.x;
    bool active = plane_index < COARSE_PLANES_PER_REGION;
    CoarsePlane plane = {};
    if (active) {
        plane = resolve_coarse_plane(chunk, region, plane_index);
        shared_plane_quad_count[plane_index] = plane.quad_count;
    }
    GroupMemoryBarrierWithGroupSync();

    uint quad = 0u;
    uint total_quads = 0u;
    for (uint other_plane = 0u; other_plane < COARSE_PLANES_PER_REGION; other_plane++) {
        if (other_plane == plane_index) quad = total_quads;
        total_quads += shared_plane_quad_count[other_plane];
    }
    SetMeshOutputCounts(total_quads * 4u, total_quads * 2u);
    if (!active || plane.quad_count == 0u) return;

    uint remaining_cells = plane.is_merged ? 1u : plane.exposed_mask;
    while (remaining_cells != 0u) {
        uint cell_index = firstbitlow(remaining_cells);
        remaining_cells &= remaining_cells - 1u;
        uint first_vertex = quad * 4u;
        [unroll]
        for (uint corner = 0u; corner < 4u; corner++) {
            verts[first_vertex + corner] = coarse_plane_vertex(
                chunk, plane, cell_index, plane.is_merged, corner, plane.materials[cell_index]);
        }
        tris[quad * 2u + 0u] = first_vertex + (plane.is_positive ? uint3(0u, 1u, 2u) : uint3(0u, 2u, 1u));
        tris[quad * 2u + 1u] = first_vertex + (plane.is_positive ? uint3(0u, 2u, 3u) : uint3(0u, 3u, 2u));
        quad++;
    }
}

// bits 0..15 = índice visível | bits 16..21 = região | bits 22..25 = plano | bits 26..27 = célula | bit 28 = plano inteiro
static const uint COARSE_FACE_ITEM_MASK = 0x3FFFFFu;
static const uint COARSE_FACE_PLANE_SHIFT = 22u;
static const uint COARSE_FACE_CELL_SHIFT = 26u;
static const uint COARSE_FACE_MERGED_BIT = 1u << 28u;

GeometryList coarse_faces() {
    return geometry_list_at(push_constants.geometry_address, COARSE_FACE_CAPACITY, MESH_PASS_PHASE);
}

uint queued_coarse_region_count() {
    uint count_word = MESH_PASS_PHASE == 0u ? WORK_QUEUE_INDIRECT_X_WORD : HIZ_P2_INDIRECT_X_WORD;
    return coarse_work_queue[push_constants.edit_job_offset + count_word];
}

[shader("compute")]
[numthreads(1, 1, 1)]
void prepare_coarse_faces() {
    coarse_faces().prepare(queued_coarse_region_count());
}

[shader("compute")]
[numthreads(12, 1, 1)]
void expand_coarse_faces(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint item_index = geometry_list_item(group_id);
    if (item_index >= queued_coarse_region_count()) return;
    uint base_item = MESH_PASS_PHASE == 0u ? 0u : hiz_rejected_coarse_regions_ptr()[5u];
    uint item = coarse_work_queue[push_constants.edit_job_offset + COARSE_WORK_QUEUE_STATE_WORDS + base_item + item_index];
    uint region = (item >> COARSE_ITEM_REGION_SHIFT) & COARSE_ITEM_REGION_MASK;
    VisibleCoarseChunk chunk = coarse_visible_chunks[push_constants.batch_job_offset + (item & COARSE_ITEM_VISIBLE_MASK)];

    CoarsePlane plane = resolve_coarse_plane(chunk, region, local_id.x);
    uint face = coarse_faces().allocate(plane.quad_count);
    if (plane.quad_count == 0u) return;

    uint record = (item & COARSE_FACE_ITEM_MASK) | (local_id.x << COARSE_FACE_PLANE_SHIFT);
    uint* records = coarse_faces().records();
    if (plane.is_merged) {
        if (face < COARSE_FACE_CAPACITY) records[face] = record | COARSE_FACE_MERGED_BIT;
        return;
    }
    uint remaining_cells = plane.exposed_mask;
    while (remaining_cells != 0u && face < COARSE_FACE_CAPACITY) {
        records[face++] = record | (firstbitlow(remaining_cells) << COARSE_FACE_CELL_SHIFT);
        remaining_cells &= remaining_cells - 1u;
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_coarse_faces() {
    coarse_faces().finalize_quads();
}

[shader("vertex")]
MeshVertex coarse_face_vertex(uint vertex_index : SV_VulkanVertexID) {
    uint record = coarse_faces().records()[vertex_index >> 2u];
    uint region = (record >> COARSE_ITEM_REGION_SHIFT) & COARSE_ITEM_REGION_MASK;
    uint cell_index = (record >> COARSE_FACE_CELL_SHIFT) & 3u;
    VisibleCoarseChunk chunk = coarse_visible_chunks[push_constants.batch_job_offset + (record & COARSE_ITEM_VISIBLE_MASK)];
    CoarsePlane plane = coarse_plane_at(region, (record >> COARSE_FACE_PLANE_SHIFT) & 15u);

    int3 cell = coarse_plane_cell(plane, cell_index);
    uint linear = uint(cell.x) | (uint(cell.z) << 3u) | (uint(cell.y) << 6u);
    uint material = uint(readable_coarse_material_pool[chunk.storage_slot_index * COARSE_CELL_COUNT + linear]);
    uint quad_corner = vertex_index & 3u;
    return coarse_plane_vertex(
        chunk, plane, cell_index, (record & COARSE_FACE_MERGED_BIT) != 0u,
        plane.is_positive ? quad_corner : (4u - quad_corner) & 3u, material);
}
