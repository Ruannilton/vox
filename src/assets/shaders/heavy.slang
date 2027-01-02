import common;
import lib.wind;
import lib.geometry_vertices;
import lib.geometry_list;

[[vk::binding(32, 0)]] StructuredBuffer<HeavyWorkItem> readable_heavy_queue_items;

[[vk::constant_id(0)]] const uint MESH_PASS_PHASE = 0u;
[[vk::constant_id(2)]] const uint MESH_PASS_TRANSLUCENT = 0u;

static const uint HEAVY_REJECTED_PHASE1_COUNT_WORD = 5u;

groupshared uint shared_heavy_chunk_rejected;

uint heavy_batch_index() {
    return push_constants.visible_chunk_offset / push_constants.visible_chunk_capacity;
}

uint heavy_state_base() {
    return heavy_batch_index() * WORK_QUEUE_STATE_WORDS;
}

uint heavy_items_base() {
    return heavy_batch_index() * HEAVY_QUEUE_CAPACITY;
}

void write_heavy_indirect_dispatch(uint state_base, uint word_offset, uint item_count) {
    if (item_count == 0u) {
        heavy_queue_state[state_base + word_offset] = 0u;
        heavy_queue_state[state_base + word_offset + 1u] = 1u;
        heavy_queue_state[state_base + word_offset + 2u] = 1u;
        return;
    }
    if (item_count <= HEAVY_DISPATCH_STRIDE_X) {
        heavy_queue_state[state_base + word_offset] = item_count;
        heavy_queue_state[state_base + word_offset + 1u] = 1u;
        heavy_queue_state[state_base + word_offset + 2u] = 1u;
        return;
    }
    uint groups_y = (item_count + HEAVY_DISPATCH_STRIDE_X - 1u) / HEAVY_DISPATCH_STRIDE_X;
    heavy_queue_state[state_base + word_offset] = HEAVY_DISPATCH_STRIDE_X;
    heavy_queue_state[state_base + word_offset + 1u] = groups_y;
    heavy_queue_state[state_base + word_offset + 2u] = 1u;
}

uint rotate_cull_mask(uint mask, uint rotation) {
    uint result = mask & CULL_MASK_NEVER_BIT;
    [unroll]
    for (uint face = 0u; face < 6u; face++) {
        if ((mask & (1u << face)) != 0u) {
            result |= 1u << ROTATED_FACE[(rotation & 3u) * 6u + face];
        }
    }
    return result;
}

bool meshlet_survives(uint cull_mask, uint rotation, uint face_mask) {
    if ((cull_mask & CULL_MASK_NEVER_BIT) != 0u) return true;
    return (rotate_cull_mask(cull_mask, rotation) & face_mask) != 0u;
}

void append_heavy_work_item(uint state_base, uint items_base, HeavyWorkItem item) {
    uint position;
    InterlockedAdd(heavy_queue_state[state_base + WORK_QUEUE_APPEND_COUNT_WORD], 1u, position);
    if (position < HEAVY_QUEUE_CAPACITY) {
        heavy_queue_items[items_base + position] = item;
    } else {
        InterlockedOr(heavy_queue_state[state_base + WORK_QUEUE_OVERFLOW_WORD], 1u);
    }
}

void append_rejected_heavy_item(uint state_base, uint items_base, HeavyWorkItem item) {
    uint* rejected_items_ptr = hiz_rejected_heavy_items_ptr();
    uint position;
    InterlockedAdd(rejected_items_ptr[0u], 1u, position);
    if (position < HEAVY_QUEUE_CAPACITY) {
        uint write_word_offset = HIZ_REJECTED_STATE_WORDS + position * 3u;
        rejected_items_ptr[write_word_offset] = item.chunk_voxel;
        rejected_items_ptr[write_word_offset + 1u] = item.meshlet;
        rejected_items_ptr[write_word_offset + 2u] = item.block_id;
    } else {
        append_heavy_work_item(state_base, items_base, item);
    }
}

void process_heavy_chunk_bricks(
    uint visible_index,
    VisibleChunk chunk,
    uint slot,
    uint thread_index,
    float4 planes[6],
    bool hiz_active,
    column_major float4x4 hiz_view_projection,
    bool route_occluded_to_rejected
) {
    uint occupancy_base = slot * OCCUPANCY_WORDS_PER_CHUNK;
    uint state_base = heavy_state_base();
    uint items_base = heavy_items_base();

    for (uint step = 0u; step < BRICKS_PER_CHUNK / 128u; step++) {
        uint brick_index = thread_index + step * 128u;
        uint flagged = occupancy_pool[occupancy_base + HEAVY_BRICK_WORD_BASE + (brick_index >> 5u)];
        if (((flagged >> (brick_index & 31u)) & 1u) == 0u) continue;

        int3 brick_coordinate = brick_coordinate_from_index(brick_index);
        float3 brick_min = float3(chunk.chunk_world_origin + brick_coordinate * BRICK_SIZE);
        float3 brick_sway = wind_sway_margin(brick_min, float3(BRICK_SIZE));
        if (aabb_outside_frustum(brick_min - brick_sway, brick_min + float3(BRICK_SIZE) + brick_sway, planes)) continue;

        bool brick_occluded = hiz_active && aabb_occluded_by_hiz(brick_min - brick_sway, brick_min + float3(BRICK_SIZE) + brick_sway, hiz_view_projection);
        if (brick_occluded && !route_occluded_to_rejected) continue;

        uint occupancy_word = occupancy_pool[occupancy_base + brick_index];
        for (uint bit = 0u; bit < VOXELS_PER_BRICK; bit++) {
            if (((occupancy_word >> bit) & 1u) == 0u) continue;
            int3 coordinate = brick_coordinate * BRICK_SIZE + local_coordinate_from_bit_index(bit);

            uint block_id = read_block_identifier_fast(slot, coordinate);
            BlockDefinition definition = global_block_registry[block_id];
            MeshTemplate mesh_template = mesh_templates[definition.mesh_template_index];
            if ((mesh_template.flags & TEMPLATE_FLAG_HEAVY) == 0u) continue;

            bool voxel_occluded = brick_occluded;
            if (!voxel_occluded && hiz_active) {
                float3 voxel_min = float3(chunk.chunk_world_origin + coordinate);
                float3 voxel_sway = wind_sway_margin(voxel_min, float3(1.0));
                voxel_occluded = aabb_occluded_by_hiz(voxel_min - voxel_sway, voxel_min + float3(1.0) + voxel_sway, hiz_view_projection);
            }
            if (voxel_occluded && !route_occluded_to_rejected) continue;

            uint face_mask = 0u;
            if ((mesh_template.flags & TEMPLATE_FLAG_HAS_FLUSH_FACES) != 0u) {
                face_mask = compute_visible_face_mask(
                    slot,
                    coordinate,
                    chunk.chunk_world_origin,
                    push_constants.camera_position,
                    chunk.neighbor_slots,
                    block_id,
                    definition.flags
                );
            }

            HeavyTemplate heavy_template = heavy_templates[mesh_template.heavy_index];
            for (uint meshlet_offset = 0u; meshlet_offset < heavy_template.meshlet_count; meshlet_offset++) {
                uint meshlet_index = heavy_template.meshlet_base + meshlet_offset;
                if (!meshlet_survives(template_meshlets[meshlet_index].cull_mask, definition.rotation, face_mask)) continue;

                HeavyWorkItem item;
                item.chunk_voxel = (visible_index & 0xFFFFu) | (dense_index_from_coordinate(coordinate) << 16u);
                item.meshlet = meshlet_index;
                item.block_id = block_id;

                if (voxel_occluded) {
                    append_rejected_heavy_item(state_base, items_base, item);
                } else {
                    append_heavy_work_item(state_base, items_base, item);
                }
            }
        }
    }
}

[shader("compute")]
[numthreads(128, 1, 1)]
void build_heavy_queue(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint visible_index = group_id.x;
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];
    uint slot = chunk.storage_slot_index;
    if ((chunk_headers[slot].flags & CHUNK_FLAG_EMPTY) != 0u) return;

    float4 planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    float3 chunk_min = float3(chunk.chunk_world_origin);
    float3 chunk_sway = wind_sway_margin(chunk_min, float3(CHUNK_SIZE));
    if (aabb_outside_frustum(chunk_min - chunk_sway, chunk_min + float3(CHUNK_SIZE) + chunk_sway, planes)) return;

    bool hiz_active = hiz_is_active();
    if (local_id.x == 0u) {
        shared_heavy_chunk_rejected = 0u;
        if (hiz_active && aabb_occluded_by_hiz(chunk_min - chunk_sway, chunk_min + float3(CHUNK_SIZE) + chunk_sway, hiz_globals.prev_view_projection)) {
            uint* rejected_chunks = hiz_rejected_heavy_chunks_ptr();
            uint position;
            InterlockedAdd(rejected_chunks[0u], 1u, position);
            if (position < push_constants.visible_chunk_capacity) {
                rejected_chunks[HIZ_REJECTED_STATE_WORDS + position] = visible_index;
                shared_heavy_chunk_rejected = 1u;
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (shared_heavy_chunk_rejected != 0u) return;

    process_heavy_chunk_bricks(
        visible_index,
        chunk,
        slot,
        local_id.x,
        planes,
        hiz_active,
        hiz_globals.prev_view_projection,
        true
    );
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_heavy_queue() {
    uint state_base = heavy_state_base();
    uint* rejected_chunks_ptr = hiz_rejected_heavy_chunks_ptr();
    uint* rejected_items_ptr = hiz_rejected_heavy_items_ptr();

    uint phase1_count = min(heavy_queue_state[state_base + WORK_QUEUE_APPEND_COUNT_WORD], HEAVY_QUEUE_CAPACITY);
    write_heavy_indirect_dispatch(state_base, WORK_QUEUE_INDIRECT_X_WORD, phase1_count);

    rejected_items_ptr[HEAVY_REJECTED_PHASE1_COUNT_WORD] = phase1_count;

    uint rejected_chunks = min(rejected_chunks_ptr[0u], push_constants.visible_chunk_capacity);
    rejected_chunks_ptr[HIZ_REJECTED_INDIRECT_X_WORD] = rejected_chunks;
    rejected_chunks_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 1u] = 1u;
    rejected_chunks_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 2u] = 1u;

    uint rejected_items = min(rejected_items_ptr[0u], HEAVY_QUEUE_CAPACITY);
    rejected_items_ptr[HIZ_REJECTED_INDIRECT_X_WORD] = (rejected_items + 63u) >> 6u;
    rejected_items_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 1u] = 1u;
    rejected_items_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 2u] = 1u;
}

[shader("compute")]
[numthreads(128, 1, 1)]
void build_heavy_queue_p2_chunks(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint* rejected_chunks_ptr = hiz_rejected_heavy_chunks_ptr();
    uint rejected_chunks_count = min(rejected_chunks_ptr[0u], push_constants.visible_chunk_capacity);
    if (group_id.x >= rejected_chunks_count) return;

    uint visible_index = rejected_chunks_ptr[HIZ_REJECTED_STATE_WORDS + group_id.x];
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];
    uint slot = chunk.storage_slot_index;
    if ((chunk_headers[slot].flags & CHUNK_FLAG_EMPTY) != 0u) return;

    float4 planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    float3 chunk_min = float3(chunk.chunk_world_origin);
    float3 chunk_sway = wind_sway_margin(chunk_min, float3(CHUNK_SIZE));
    if (aabb_outside_frustum(chunk_min - chunk_sway, chunk_min + float3(CHUNK_SIZE) + chunk_sway, planes)) return;

    bool hiz_active = hiz_is_active();
    if (hiz_active && aabb_occluded_by_hiz(chunk_min - chunk_sway, chunk_min + float3(CHUNK_SIZE) + chunk_sway, push_constants.view_projection_matrix)) return;

    process_heavy_chunk_bricks(
        visible_index,
        chunk,
        slot,
        local_id.x,
        planes,
        hiz_active,
        push_constants.view_projection_matrix,
        false
    );
}

[shader("compute")]
[numthreads(64, 1, 1)]
void build_heavy_queue_p2_items(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint* rejected_items_ptr = hiz_rejected_heavy_items_ptr();
    uint rejected_count = min(rejected_items_ptr[0u], HEAVY_QUEUE_CAPACITY);
    uint item_index = group_id.x * 64u + local_id.x;
    if (item_index >= rejected_count) return;

    uint read_word_offset = HIZ_REJECTED_STATE_WORDS + item_index * 3u;
    HeavyWorkItem item;
    item.chunk_voxel = rejected_items_ptr[read_word_offset];
    item.meshlet = rejected_items_ptr[read_word_offset + 1u];
    item.block_id = rejected_items_ptr[read_word_offset + 2u];

    uint visible_index = item.chunk_voxel & 0xFFFFu;
    int3 coordinate = coordinate_from_dense_index(item.chunk_voxel >> 16u);
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];
    float3 voxel_min = float3(chunk.chunk_world_origin + coordinate);
    float3 voxel_sway = wind_sway_margin(voxel_min, float3(1.0));
    if (hiz_is_active() && aabb_occluded_by_hiz(voxel_min - voxel_sway, voxel_min + float3(1.0) + voxel_sway, push_constants.view_projection_matrix)) return;

    append_heavy_work_item(heavy_state_base(), heavy_items_base(), item);
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_heavy_queue_p2() {
    uint state_base = heavy_state_base();
    uint* rejected_items_ptr = hiz_rejected_heavy_items_ptr();

    uint total_count = min(heavy_queue_state[state_base + WORK_QUEUE_APPEND_COUNT_WORD], HEAVY_QUEUE_CAPACITY);
    uint phase1_count = rejected_items_ptr[HEAVY_REJECTED_PHASE1_COUNT_WORD];
    uint phase2_count = total_count > phase1_count ? (total_count - phase1_count) : 0u;

    write_heavy_indirect_dispatch(state_base, WORK_QUEUE_INDIRECT_X_WORD, total_count);
    write_heavy_indirect_dispatch(state_base, HIZ_P2_INDIRECT_X_WORD, phase2_count);
}

[shader("mesh")]
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void build_heavy_meshlet(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    out indices uint3 tris[HEAVY_MESHLET_MAX_TRIANGLES],
    out vertices MeshVertex verts[HEAVY_MESHLET_MAX_VERTICES]
) {
    uint total_count = min(heavy_queue_state[heavy_state_base() + WORK_QUEUE_APPEND_COUNT_WORD], HEAVY_QUEUE_CAPACITY);
    uint dispatch_index = group_id.y * HEAVY_DISPATCH_STRIDE_X + group_id.x;
    uint item_index = 0u;
    if (MESH_PASS_PHASE == 0u) {
        if (dispatch_index >= total_count) {
            SetMeshOutputCounts(0u, 0u);
            return;
        }
        item_index = dispatch_index;
    } else {
        uint phase1_count = hiz_rejected_heavy_items_ptr()[HEAVY_REJECTED_PHASE1_COUNT_WORD];
        uint phase2_count = total_count > phase1_count ? (total_count - phase1_count) : 0u;
        if (dispatch_index >= phase2_count) {
            SetMeshOutputCounts(0u, 0u);
            return;
        }
        item_index = phase1_count + dispatch_index;
    }
    HeavyWorkItem item = heavy_queue_items[heavy_items_base() + item_index];
    uint visible_index = item.chunk_voxel & 0xFFFFu;
    int3 coordinate = coordinate_from_dense_index(item.chunk_voxel >> 16u);

    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];
    uint chunk_transition = chunk_transition_bits(chunk.transition_flags, chunk.transition_param);
    TemplateMeshlet meshlet = template_meshlets[item.meshlet];
    BlockDefinition definition = global_block_registry[item.block_id];
    bool is_translucent = (definition.flags & BLOCK_DEFINITION_FLAG_TRANSLUCENT) != 0u;
    if ((MESH_PASS_TRANSLUCENT != 0u) != is_translucent) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }

    uint vertex_count = min(meshlet.vertex_count, HEAVY_MESHLET_MAX_VERTICES);
    uint triangle_count = min(meshlet.triangle_count, HEAVY_MESHLET_MAX_TRIANGLES);
    SetMeshOutputCounts(vertex_count, triangle_count);

    float3 voxel_min_world = float3(chunk.chunk_world_origin + coordinate);
    for (uint vertex_index = local_id.x; vertex_index < vertex_count; vertex_index += 32u) {
        verts[vertex_index] = meshlet_vertex(
            definition, item.block_id, voxel_min_world, meshlet.vertex_offset + vertex_index, chunk_transition);
    }
    for (uint triangle_index = local_id.x; triangle_index < triangle_count; triangle_index += 32u) {
        tris[triangle_index] = unpack_triangle_indices(template_triangles[meshlet.triangle_offset + triangle_index]);
    }
}

// bits 0..16 = item da fila pesada | bits 17..23 = triângulo do meshlet
static const uint HEAVY_TRIANGLE_ITEM_MASK = 0x1FFFFu;
static const uint HEAVY_TRIANGLE_SHIFT = 17u;

GeometryList heavy_triangles() {
    return geometry_list_at(push_constants.geometry_address, HEAVY_TRIANGLE_CAPACITY, MESH_PASS_PHASE);
}

uint first_queued_heavy_item() {
    return MESH_PASS_PHASE == 0u ? 0u : hiz_rejected_heavy_items_ptr()[HEAVY_REJECTED_PHASE1_COUNT_WORD];
}

uint queued_heavy_item_count() {
    uint total_count = min(heavy_queue_state[heavy_state_base() + WORK_QUEUE_APPEND_COUNT_WORD], HEAVY_QUEUE_CAPACITY);
    return total_count - min(first_queued_heavy_item(), total_count);
}

[shader("compute")]
[numthreads(1, 1, 1)]
void prepare_heavy_triangles() {
    heavy_triangles().prepare((queued_heavy_item_count() + 31u) / 32u);
}

[shader("compute")]
[numthreads(32, 1, 1)]
void expand_heavy_triangles(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint local_item = geometry_list_item(group_id) * 32u + local_id.x;
    uint item_index = first_queued_heavy_item() + local_item;
    uint triangle_count = 0u;
    if (local_item < queued_heavy_item_count()) {
        HeavyWorkItem item = heavy_queue_items[heavy_items_base() + item_index];
        bool is_translucent = (global_block_registry[item.block_id].flags & BLOCK_DEFINITION_FLAG_TRANSLUCENT) != 0u;
        if ((MESH_PASS_TRANSLUCENT != 0u) == is_translucent) {
            triangle_count = min(template_meshlets[item.meshlet].triangle_count, HEAVY_MESHLET_MAX_TRIANGLES);
        }
    }
    uint first_record = heavy_triangles().allocate(triangle_count);
    uint last_record = min(first_record + triangle_count, HEAVY_TRIANGLE_CAPACITY);
    uint* records = heavy_triangles().records();
    for (uint record = first_record; record < last_record; record++) {
        records[record] = item_index | ((record - first_record) << HEAVY_TRIANGLE_SHIFT);
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_heavy_triangles() {
    heavy_triangles().finalize_triangles();
}

[shader("vertex")]
MeshVertex heavy_triangle_vertex(uint vertex_index : SV_VulkanVertexID) {
    uint record = heavy_triangles().records()[vertex_index / 3u];
    HeavyWorkItem item = readable_heavy_queue_items[heavy_items_base() + (record & HEAVY_TRIANGLE_ITEM_MASK)];
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + (item.chunk_voxel & 0xFFFFu)];
    TemplateMeshlet meshlet = template_meshlets[item.meshlet];
    uint3 corners = unpack_triangle_indices(template_triangles[meshlet.triangle_offset + (record >> HEAVY_TRIANGLE_SHIFT)]);
    return meshlet_vertex(
        global_block_registry[item.block_id],
        item.block_id,
        float3(chunk.chunk_world_origin + coordinate_from_dense_index(item.chunk_voxel >> 16u)),
        meshlet.vertex_offset + corners[vertex_index % 3u],
        chunk_transition_bits(chunk.transition_flags, chunk.transition_param));
}
