import common;
import worldgen;

[[vk::constant_id(0)]] const uint MESH_PASS_PHASE = 0u;

groupshared uint shared_occupied_count;

[shader("compute")]
[numthreads(128, 1, 1)]
void lod_generate(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    CoarseGenerationJob job = coarse_generation_jobs[push_constants.batch_job_offset + group_id.x];
    uint slot = job.storage_slot_index;
    uint occupancy_base = slot * COARSE_OCCUPANCY_WORDS_PER_SLOT;
    uint material_base = slot * COARSE_CELL_COUNT;

    if (local_id.x < COARSE_OCCUPANCY_WORDS_PER_SLOT) {
        coarse_occupancy_pool[occupancy_base + local_id.x] = 0u;
    }
    if (local_id.x == 0u) {
        shared_occupied_count = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    for (uint step = 0; step < COARSE_CELL_COUNT / 128u; step++) {
        uint cell = local_id.x + step * 128u;
        int3 cell_coord = int3(int(cell & 7u), int(cell >> 6u), int((cell >> 3u) & 7u));

        uint sample_ids[64];
        uint occupied_samples = 0u;
        if (job.source_full_slot != 0xFFFFFFFFu) {
            for (uint sx = 0; sx < uint(COARSE_VOXEL_SCALE); sx++) {
                for (uint sy = 0; sy < uint(COARSE_VOXEL_SCALE); sy++) {
                    for (uint sz = 0; sz < uint(COARSE_VOXEL_SCALE); sz++) {
                        int3 local = cell_coord * COARSE_VOXEL_SCALE + int3(int(sx), int(sy), int(sz));
                        uint block_id = read_block_identifier_fast(job.source_full_slot, local);
                        if (block_id == 0u || !block_is_opaque(block_id)) continue;
                        uint template_index = global_block_registry[block_id].mesh_template_index;
                        if ((mesh_templates[template_index].flags & TEMPLATE_FLAG_FULL_CUBE) == 0u) continue;
                        sample_ids[occupied_samples] = block_id;
                        occupied_samples++;
                    }
                }
            }
        } else {
            int3 base_world = job.chunk_world_origin + cell_coord * COARSE_VOXEL_SCALE;
            for (uint sx = 0; sx < uint(COARSE_VOXEL_SCALE); sx++) {
                for (uint sz = 0; sz < uint(COARSE_VOXEL_SCALE); sz++) {
                    int world_x = base_world.x + int(sx);
                    int world_z = base_world.z + int(sz);
                    uint column_height;
                    uint column_biome;
                    worldgen_column(world_x, world_z, column_height, column_biome);
                    BiomeDefinition biome = biome_definitions[column_biome];
                    for (uint sy = 0; sy < uint(COARSE_VOXEL_SCALE); sy++) {
                        int3 world = int3(world_x, base_world.y + int(sy), world_z);
                        uint block_id = worldgen_block_at(biome, column_height, world);
                        if (block_id == 0u || !block_is_opaque(block_id)) continue;
                        uint template_index = global_block_registry[block_id].mesh_template_index;
                        if ((mesh_templates[template_index].flags & TEMPLATE_FLAG_FULL_CUBE) == 0u) continue;
                        sample_ids[occupied_samples] = block_id;
                        occupied_samples++;
                    }
                }
            }
        }

        if (occupied_samples == 0u) {
            coarse_material_pool[material_base + cell] = uint16_t(0);
            continue;
        }

        uint best_id = 0u;
        uint best_count = 0u;
        for (uint a = 0; a < occupied_samples; a++) {
            uint candidate = sample_ids[a];
            bool seen = false;
            for (uint b = 0; b < a; b++) {
                if (sample_ids[b] == candidate) { seen = true; break; }
            }
            if (seen) continue;
            uint count = 0u;
            for (uint b = a; b < occupied_samples; b++) {
                if (sample_ids[b] == candidate) count++;
            }
            if (count > best_count || (count == best_count && candidate < best_id)) {
                best_id = candidate;
                best_count = count;
            }
        }

        coarse_material_pool[material_base + cell] = uint16_t(best_id);
        InterlockedOr(coarse_occupancy_pool[occupancy_base + (cell >> 5u)], 1u << (cell & 31u));
        InterlockedAdd(shared_occupied_count, 1u);
    }
    GroupMemoryBarrierWithGroupSync();

    if (local_id.x == 0u) {
        CoarseChunkHeader header;
        header.flags = shared_occupied_count == 0u ? CHUNK_FLAG_EMPTY : 0u;
        header.occupied_count = shared_occupied_count;
        header.revision = job.revision;
        header.reserved = 0u;
        coarse_chunk_headers[slot] = header;
    }
}

groupshared uint shared_stamp_added_count;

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
    uint capacity_items = push_constants.visible_chunk_capacity * COARSE_REGIONS_PER_CHUNK;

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
    uint capacity_items = push_constants.visible_chunk_capacity * COARSE_REGIONS_PER_CHUNK;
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
    uint capacity_items = push_constants.visible_chunk_capacity * COARSE_REGIONS_PER_CHUNK;
    coarse_append_surviving_regions(visible_index, region, emit_region, queue_base, capacity_items);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void build_coarse_work_queue_p2_regions(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint* rejected_regions_ptr = hiz_rejected_coarse_regions_ptr();
    uint capacity_items = push_constants.visible_chunk_capacity * COARSE_REGIONS_PER_CHUNK;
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
    uint capacity_items = push_constants.visible_chunk_capacity * COARSE_REGIONS_PER_CHUNK;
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

groupshared uint shared_plane_vertex_count[12];
groupshared uint shared_plane_triangle_count[12];
groupshared uint shared_total_vertices;
groupshared uint shared_total_triangles;

MeshVertex coarse_make_vertex(float3 world_position, uint block_id, uint transition) {
    MeshVertex v;
    v.world_position = world_position;
    v.clip_position = mul(push_constants.view_projection_matrix, float4(world_position, 1.0));
    v.block_id = block_id;
    v.uv = float2(-1.0, -1.0);
    v.color = 0u;
    v.transition = transition;
    return v;
}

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
    uint visible_index = item & COARSE_ITEM_VISIBLE_MASK;
    uint region = (item >> COARSE_ITEM_REGION_SHIFT) & COARSE_ITEM_REGION_MASK;
    VisibleCoarseChunk chunk = coarse_visible_chunks[push_constants.batch_job_offset + visible_index];
    uint slot = chunk.storage_slot_index;
    int3 region_base = int3(int(region & 3u), int(region >> 4u), int((region >> 2u) & 3u)) * COARSE_REGION_SIZE;

    uint plane = local_id.x;
    bool active = plane < 12u;

    int plane_direction = 0;
    int plane_axis = 0;
    bool plane_positive = true;
    int3 plane_cell_base = int3(0);
    uint plane_exposed_mask = 0u;
    uint plane_materials[4] = { 0u, 0u, 0u, 0u };
    uint plane_quad_count = 0u;
    bool plane_merged = false;
    uint plane_merged_material = 0u;

    if (active) {
        plane_direction = int(plane >> 1u);
        int layer = int(plane & 1u);
        plane_axis = plane_direction >> 1;
        plane_positive = (plane_direction & 1) == 0;
        int axis_u = (plane_axis + 1) % 3;
        int axis_v = (plane_axis + 2) % 3;
        plane_cell_base[plane_axis] = region_base[plane_axis] + layer;
        plane_cell_base[axis_u] = region_base[axis_u];
        plane_cell_base[axis_v] = region_base[axis_v];
        int3 face_offset = FACE_NORMALS[plane_direction];

        for (uint i = 0u; i < 4u; i++) {
            int3 cell = plane_cell_base;
            cell[axis_u] += int(i & 1u);
            cell[axis_v] += int(i >> 1u);
            uint material;
            if (!coarse_grid_cell(slot, cell, chunk.neighbor_slots, material)) continue;
            uint neighbor_material;
            if (coarse_grid_cell(slot, cell + face_offset, chunk.neighbor_slots, neighbor_material)) continue;
            plane_exposed_mask |= 1u << i;
            plane_materials[i] = material;
        }

        if (plane_exposed_mask == 0xFu &&
            plane_materials[0] == plane_materials[1] &&
            plane_materials[1] == plane_materials[2] &&
            plane_materials[2] == plane_materials[3]) {
            plane_merged = true;
            plane_merged_material = plane_materials[0];
            plane_quad_count = 1u;
        } else {
            plane_quad_count = uint(countbits(plane_exposed_mask));
        }
    }

    shared_plane_vertex_count[min(plane, 11u)] = plane_quad_count * 4u;
    shared_plane_triangle_count[min(plane, 11u)] = plane_quad_count * 2u;
    GroupMemoryBarrierWithGroupSync();

    if (local_id.x == 0u) {
        uint vertex_accumulator = 0u;
        uint triangle_accumulator = 0u;
        for (uint i = 0u; i < 12u; i++) {
            uint v = shared_plane_vertex_count[i];
            uint t = shared_plane_triangle_count[i];
            shared_plane_vertex_count[i] = vertex_accumulator;
            shared_plane_triangle_count[i] = triangle_accumulator;
            vertex_accumulator += v;
            triangle_accumulator += t;
        }
        shared_total_vertices = vertex_accumulator;
        shared_total_triangles = triangle_accumulator;
    }
    GroupMemoryBarrierWithGroupSync();

    SetMeshOutputCounts(shared_total_vertices, shared_total_triangles);
    if (!active || plane_quad_count == 0u) return;

    uint vertex_cursor = shared_plane_vertex_count[plane];
    uint triangle_cursor = shared_plane_triangle_count[plane];
    uint chunk_transition = (chunk.transition_flags & 3u) | ((chunk.transition_param & 0xFFu) << 8u);
    int axis_u = (plane_axis + 1) % 3;
    int axis_v = (plane_axis + 2) % 3;
    float plane_world = float(chunk.chunk_world_origin[plane_axis]) +
        float(plane_cell_base[plane_axis] + (plane_positive ? 1 : 0)) * float(COARSE_VOXEL_SCALE);

    for (uint q = 0u; q < plane_quad_count; q++) {
        int3 cell = plane_cell_base;
        uint material = plane_merged_material;
        float quad_size = float(COARSE_VOXEL_SCALE) * 2.0;
        if (plane_merged) {
            cell[axis_u] = region_base[axis_u];
            cell[axis_v] = region_base[axis_v];
        } else {
            uint seen = 0u;
            for (uint i = 0u; i < 4u; i++) {
                if ((plane_exposed_mask & (1u << i)) == 0u) continue;
                if (seen == q) {
                    cell[axis_u] += int(i & 1u);
                    cell[axis_v] += int(i >> 1u);
                    material = plane_materials[i];
                    break;
                }
                seen++;
            }
            quad_size = float(COARSE_VOXEL_SCALE);
        }

        float u0 = float(chunk.chunk_world_origin[axis_u]) + float(cell[axis_u]) * float(COARSE_VOXEL_SCALE);
        float v0 = float(chunk.chunk_world_origin[axis_v]) + float(cell[axis_v]) * float(COARSE_VOXEL_SCALE);
        float u1 = u0 + quad_size;
        float v1 = v0 + quad_size;

        float3 c00 = float3(0.0); c00[plane_axis] = plane_world; c00[axis_u] = u0; c00[axis_v] = v0;
        float3 c10 = float3(0.0); c10[plane_axis] = plane_world; c10[axis_u] = u1; c10[axis_v] = v0;
        float3 c11 = float3(0.0); c11[plane_axis] = plane_world; c11[axis_u] = u1; c11[axis_v] = v1;
        float3 c01 = float3(0.0); c01[plane_axis] = plane_world; c01[axis_u] = u0; c01[axis_v] = v1;

        verts[vertex_cursor + 0u] = coarse_make_vertex(c00, material, chunk_transition);
        verts[vertex_cursor + 1u] = coarse_make_vertex(c10, material, chunk_transition);
        verts[vertex_cursor + 2u] = coarse_make_vertex(c11, material, chunk_transition);
        verts[vertex_cursor + 3u] = coarse_make_vertex(c01, material, chunk_transition);

        if (plane_positive) {
            tris[triangle_cursor + 0u] = uint3(vertex_cursor + 0u, vertex_cursor + 1u, vertex_cursor + 2u);
            tris[triangle_cursor + 1u] = uint3(vertex_cursor + 0u, vertex_cursor + 2u, vertex_cursor + 3u);
        } else {
            tris[triangle_cursor + 0u] = uint3(vertex_cursor + 0u, vertex_cursor + 2u, vertex_cursor + 1u);
            tris[triangle_cursor + 1u] = uint3(vertex_cursor + 0u, vertex_cursor + 3u, vertex_cursor + 2u);
        }
        vertex_cursor += 4u;
        triangle_cursor += 2u;
    }
}
