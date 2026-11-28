import common;

// O índice do lote precisa coincidir com o frame_index usado na CPU (Tasks 4 e 18).
uint heavy_batch_index() { return push_constants.visible_chunk_offset / push_constants.visible_chunk_capacity; }
uint heavy_state_base()  { return heavy_batch_index() * WORK_QUEUE_STATE_WORDS; }
uint heavy_items_base()  { return heavy_batch_index() * HEAVY_QUEUE_CAPACITY; }

uint rotate_cull_mask(uint mask, uint rotation) {
    uint result = mask & CULL_MASK_NEVER_BIT;
    [unroll] for (uint f = 0; f < 6; f++) {
        if ((mask & (1u << f)) != 0u) {
            result |= 1u << ROTATED_FACE[(rotation & 3u) * 6u + f];
        }
    }
    return result;
}

bool meshlet_survives(uint cull_mask, uint rotation, uint face_mask) {
    if ((cull_mask & CULL_MASK_NEVER_BIT) != 0u) return true;
    return (rotate_cull_mask(cull_mask, rotation) & face_mask) != 0u;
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
    if (aabb_outside_frustum(chunk_min, chunk_min + float3(CHUNK_SIZE), planes)) return;

    uint occupancy_base = slot * OCCUPANCY_WORDS_PER_CHUNK;
    uint state_base = heavy_state_base();
    uint items_base = heavy_items_base();

    for (uint step = 0; step < BRICKS_PER_CHUNK / 128u; step++) {
        uint brick_index = local_id.x + step * 128u;
        uint flagged = occupancy_pool[occupancy_base + HEAVY_BRICK_WORD_BASE + (brick_index >> 5u)];
        if (((flagged >> (brick_index & 31u)) & 1u) == 0u) continue;

        int3 brick_coord = brick_coordinate_from_index(brick_index);
        float3 brick_min = float3(chunk.chunk_world_origin + brick_coord * BRICK_SIZE);
        if (aabb_outside_frustum(brick_min, brick_min + float3(BRICK_SIZE), planes)) continue;

        uint occupancy_word = occupancy_pool[occupancy_base + brick_index];
        for (uint bit = 0; bit < VOXELS_PER_BRICK; bit++) {
            if (((occupancy_word >> bit) & 1u) == 0u) continue;
            int3 coord = brick_coord * BRICK_SIZE + local_coordinate_from_bit_index(bit);

            uint block_id = read_block_identifier_fast(slot, coord);
            BlockDefinition def = global_block_registry[block_id];
            MeshTemplate tmpl = mesh_templates[def.mesh_template_index];
            if ((tmpl.flags & TEMPLATE_FLAG_HEAVY) == 0u) continue;

            uint face_mask = 0u;
            if ((tmpl.flags & TEMPLATE_FLAG_HAS_FLUSH_FACES) != 0u) {
                face_mask = compute_visible_face_mask(slot, coord, chunk.chunk_world_origin,
                                push_constants.camera_position, chunk.neighbor_slots);
            }

            // Sem LOD nesta etapa: sempre o LOD 0 em tmpl.heavy_index
            HeavyTemplate heavy = heavy_templates[tmpl.heavy_index];
            for (uint m = 0; m < heavy.meshlet_count; m++) {
                uint meshlet_index = heavy.meshlet_base + m;
                if (!meshlet_survives(template_meshlets[meshlet_index].cull_mask, def.rotation, face_mask)) continue;

                uint position;
                InterlockedAdd(heavy_queue_state[state_base + WORK_QUEUE_APPEND_COUNT_WORD], 1u, position);
                if (position < HEAVY_QUEUE_CAPACITY) {
                    HeavyWorkItem item;
                    item.chunk_voxel = (visible_index & 0xFFFFu) | (dense_index_from_coordinate(coord) << 16u);
                    item.meshlet     = meshlet_index;
                    item.block_id    = block_id;
                    heavy_queue_items[items_base + position] = item;
                } else {
                    InterlockedOr(heavy_queue_state[state_base + WORK_QUEUE_OVERFLOW_WORD], 1u);
                }
            }
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_heavy_queue() {
    uint base = heavy_state_base();
    heavy_queue_state[base + WORK_QUEUE_INDIRECT_X_WORD]     =
        min(heavy_queue_state[base + WORK_QUEUE_APPEND_COUNT_WORD], HEAVY_QUEUE_CAPACITY);
    heavy_queue_state[base + WORK_QUEUE_INDIRECT_X_WORD + 1] = 1u;
    heavy_queue_state[base + WORK_QUEUE_INDIRECT_X_WORD + 2] = 1u;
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
    HeavyWorkItem item = heavy_queue_items[heavy_items_base() + group_id.x];
    uint visible_index = item.chunk_voxel & 0xFFFFu;
    int3 coord = coordinate_from_dense_index(item.chunk_voxel >> 16u);

    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];
    uint chunk_transition = (chunk.transition_flags & 3u) | ((chunk.transition_param & 0xFFu) << 8u);
    TemplateMeshlet meshlet = template_meshlets[item.meshlet];
    BlockDefinition def = global_block_registry[item.block_id];

    uint vertex_count   = min(meshlet.vertex_count,   HEAVY_MESHLET_MAX_VERTICES);
    uint triangle_count = min(meshlet.triangle_count, HEAVY_MESHLET_MAX_TRIANGLES);
    SetMeshOutputCounts(vertex_count, triangle_count);

    float3 voxel_min_world = float3(chunk.chunk_world_origin + coord);

    for (uint i = local_id.x; i < vertex_count; i += 32u) {
        uint src = meshlet.vertex_offset + i;
        float3 local_pos = rotate_vertex_yaw(template_vertices[src].xyz, def.rotation);

        MeshVertex v;
        v.world_position = voxel_min_world + local_pos;
        v.clip_position  = mul(push_constants.view_projection_matrix, float4(v.world_position, 1.0));
        v.block_id       = item.block_id;
        v.uv             = float2(-1.0, -1.0);          // heavy usa cor por vértice, sem UV (evita leitura fora do pool)
        v.color          = template_colors[src];
        v.transition     = chunk_transition;
        verts[i] = v;
    }
    for (uint t = local_id.x; t < triangle_count; t += 32u) {
        uint packed_tri = template_triangles[meshlet.triangle_offset + t];
        tris[t] = uint3(packed_tri & 0xFFu, (packed_tri >> 8u) & 0xFFu, (packed_tri >> 16u) & 0xFFu);
    }
}
