import common;
import lighting;
import rt;

[[vk::constant_id(0)]] const uint MESH_PASS_PHASE = 0u;

groupshared uint shared_item_offsets[BRICKS_PER_CHUNK];
groupshared uint shared_surviving_bricks[32];
groupshared uint shared_chunk_item_total;
groupshared uint shared_chunk_item_base;
groupshared uint shared_chunk_rejected;

uint hiz_frame_index() {
    return push_constants.visible_chunk_offset / push_constants.visible_chunk_capacity;
}

uint hiz_rejected_chunks_base_words() {
    return hiz_frame_index() * (HIZ_REJECTED_STATE_WORDS + push_constants.visible_chunk_capacity);
}

uint hiz_rejected_bricks_base_words() {
    return hiz_frame_index() * (HIZ_REJECTED_STATE_WORDS + push_constants.visible_chunk_capacity * BRICKS_PER_CHUNK);
}

bool hiz_is_active() {
    return (hiz_globals.hiz_dims.w & HIZ_FLAG_VALID) != 0u;
}

void emit_surviving_bricks_to_work_queue(uint thread, uint visible_index, uint occupancy_base, uint queue_base, uint max_bricks) {
    if (thread == 0u) {
        uint running_total = 0u;
        for (uint brick_slot = 0u; brick_slot < BRICKS_PER_CHUNK; brick_slot++) {
            uint item_count = shared_item_offsets[brick_slot];
            shared_item_offsets[brick_slot] = running_total;
            running_total += item_count;
        }
        shared_chunk_item_total = running_total;
    }
    GroupMemoryBarrierWithGroupSync();

    if (shared_chunk_item_total == 0u) {
        return;
    }

    if (thread == 0u) {
        uint chunk_base;
        InterlockedAdd(work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], shared_chunk_item_total, chunk_base);
        shared_chunk_item_base = chunk_base;
        if (chunk_base + shared_chunk_item_total > max_bricks) {
            InterlockedOr(work_queue[queue_base + WORK_QUEUE_OVERFLOW_WORD], 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();

    uint step_count = BRICKS_PER_CHUNK / 128u;
    for (uint step = 0u; step < step_count; step++) {
        uint brick_index = thread + step * 128u;
        if ((shared_surviving_bricks[brick_index >> 5u] & (1u << (brick_index & 31u))) == 0u) {
            continue;
        }
        uint subdivision_word = occupancy_pool[occupancy_base + SUBDIVISION_WORD_BASE + (brick_index >> 4u)];
        uint subdivision = (subdivision_word >> ((brick_index & 15u) * 2u)) & 3u;
        uint parts = 1u << subdivision;

        for (uint part = 0u; part < parts; part++) {
            uint position = shared_chunk_item_base + shared_item_offsets[brick_index] + part;
            if (position < max_bricks) {
                work_queue[queue_base + WORK_QUEUE_STATE_WORDS + position] =
                    pack_work_item(visible_index, brick_index, part, subdivision);
            }
        }
    }
}

[shader("compute")]
[numthreads(128, 1, 1)]
void build_work_queue(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint thread = local_id.x;
    uint visible_index = group_id.x;
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];

    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    float3 chunk_min = float3(chunk.chunk_world_origin);
    if (aabb_outside_frustum(chunk_min, chunk_min + float3(CHUNK_SIZE), frustum_planes)) {
        return;
    }

    ChunkHeader header = chunk_headers[chunk.storage_slot_index];
    if ((header.flags & CHUNK_FLAG_EMPTY) != 0) {
        return;
    }

    uint rejected_chunks_base = hiz_rejected_chunks_base_words();
    bool hiz_active = hiz_is_active();
    if (hiz_active && aabb_occluded_by_hiz(chunk_min, chunk_min + float3(CHUNK_SIZE), hiz_globals.prev_view_projection)) {
        if (thread == 0u) {
            uint rejected_position = 0u;
            InterlockedAdd(hiz_rejected_full_chunks[rejected_chunks_base], 1u, rejected_position);
            if (rejected_position < push_constants.visible_chunk_capacity) {
                hiz_rejected_full_chunks[rejected_chunks_base + HIZ_REJECTED_STATE_WORDS + rejected_position] = visible_index;
                shared_chunk_rejected = 1u;
            } else {
                shared_chunk_rejected = 0u;
            }
        }
        GroupMemoryBarrierWithGroupSync();
        if (shared_chunk_rejected != 0u) {
            return;
        }
    }

    if (thread < 32u) {
        shared_surviving_bricks[thread] = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    uint occupancy_base = chunk.storage_slot_index * OCCUPANCY_WORDS_PER_CHUNK;
    uint queue_base = work_queue_base_words();
    uint rejected_bricks_base = hiz_rejected_bricks_base_words();
    uint max_bricks = push_constants.visible_chunk_capacity * BRICKS_PER_CHUNK;
    uint step_count = BRICKS_PER_CHUNK / 128u;

    for (uint step = 0u; step < step_count; step++) {
        uint brick_index = thread + step * 128u;
        uint occupancy_word = occupancy_pool[occupancy_base + brick_index];

        uint item_count = 0u;
        int3 brick_coord = brick_coordinate_from_index(brick_index);
        float3 brick_min = float3(chunk.chunk_world_origin + brick_coord * BRICK_SIZE);
        if (occupancy_word != 0u && !aabb_outside_frustum(brick_min, brick_min + float3(BRICK_SIZE), frustum_planes)) {
            bool rejected_by_hiz = false;
            if (hiz_active && aabb_occluded_by_hiz(brick_min, brick_min + float3(BRICK_SIZE), hiz_globals.prev_view_projection)) {
                uint rejected_position = 0u;
                InterlockedAdd(hiz_rejected_full_bricks[rejected_bricks_base], 1u, rejected_position);
                if (rejected_position < max_bricks) {
                    hiz_rejected_full_bricks[rejected_bricks_base + HIZ_REJECTED_STATE_WORDS + rejected_position] =
                        (visible_index & 0xFFFFu) | (brick_index << 16u);
                    rejected_by_hiz = true;
                }
            }
            if (!rejected_by_hiz && !is_brick_occluded(chunk.storage_slot_index, occupancy_word, brick_coord, chunk.neighbor_slots)) {
                InterlockedOr(shared_surviving_bricks[brick_index >> 5u], 1u << (brick_index & 31u));
                uint subdivision_word = occupancy_pool[occupancy_base + SUBDIVISION_WORD_BASE + (brick_index >> 4u)];
                item_count = 1u << ((subdivision_word >> ((brick_index & 15u) * 2u)) & 3u);
            }
        }
        shared_item_offsets[brick_index] = item_count;
    }
    GroupMemoryBarrierWithGroupSync();

    emit_surviving_bricks_to_work_queue(thread, visible_index, occupancy_base, queue_base, max_bricks);
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_work_queue() {
    uint queue_base = work_queue_base_words();
    uint rejected_chunks_base = hiz_rejected_chunks_base_words();
    uint rejected_bricks_base = hiz_rejected_bricks_base_words();
    uint max_bricks = push_constants.visible_chunk_capacity * BRICKS_PER_CHUNK;

    uint phase1_count = min(work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], max_bricks);
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD]     = phase1_count;
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 1] = 1u;
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 2] = 1u;

    hiz_rejected_full_bricks[rejected_bricks_base + 5u] = phase1_count;

    uint rejected_chunks = min(hiz_rejected_full_chunks[rejected_chunks_base], push_constants.visible_chunk_capacity);
    hiz_rejected_full_chunks[rejected_chunks_base + HIZ_REJECTED_INDIRECT_X_WORD]     = rejected_chunks;
    hiz_rejected_full_chunks[rejected_chunks_base + HIZ_REJECTED_INDIRECT_X_WORD + 1] = 1u;
    hiz_rejected_full_chunks[rejected_chunks_base + HIZ_REJECTED_INDIRECT_X_WORD + 2] = 1u;

    uint rejected_bricks = min(hiz_rejected_full_bricks[rejected_bricks_base], max_bricks);
    hiz_rejected_full_bricks[rejected_bricks_base + HIZ_REJECTED_INDIRECT_X_WORD]     = (rejected_bricks + 63u) >> 6u;
    hiz_rejected_full_bricks[rejected_bricks_base + HIZ_REJECTED_INDIRECT_X_WORD + 1] = 1u;
    hiz_rejected_full_bricks[rejected_bricks_base + HIZ_REJECTED_INDIRECT_X_WORD + 2] = 1u;
}

[shader("compute")]
[numthreads(128, 1, 1)]
void build_work_queue_p2_chunks(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint thread = local_id.x;
    uint rejected_chunks_base = hiz_rejected_chunks_base_words();
    uint visible_index = hiz_rejected_full_chunks[rejected_chunks_base + HIZ_REJECTED_STATE_WORDS + group_id.x];
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];

    float3 chunk_min = float3(chunk.chunk_world_origin);
    if (aabb_occluded_by_hiz(chunk_min, chunk_min + float3(CHUNK_SIZE), push_constants.view_projection_matrix)) {
        return;
    }

    if (thread < 32u) {
        shared_surviving_bricks[thread] = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    uint occupancy_base = chunk.storage_slot_index * OCCUPANCY_WORDS_PER_CHUNK;
    uint queue_base = work_queue_base_words();
    uint max_bricks = push_constants.visible_chunk_capacity * BRICKS_PER_CHUNK;
    uint step_count = BRICKS_PER_CHUNK / 128u;

    for (uint step = 0u; step < step_count; step++) {
        uint brick_index = thread + step * 128u;
        uint occupancy_word = occupancy_pool[occupancy_base + brick_index];

        uint item_count = 0u;
        int3 brick_coord = brick_coordinate_from_index(brick_index);
        float3 brick_min = float3(chunk.chunk_world_origin + brick_coord * BRICK_SIZE);
        if (occupancy_word != 0u
            && !aabb_outside_frustum(brick_min, brick_min + float3(BRICK_SIZE), frustum_planes)
            && !aabb_occluded_by_hiz(brick_min, brick_min + float3(BRICK_SIZE), push_constants.view_projection_matrix)
            && !is_brick_occluded(chunk.storage_slot_index, occupancy_word, brick_coord, chunk.neighbor_slots)) {
            InterlockedOr(shared_surviving_bricks[brick_index >> 5u], 1u << (brick_index & 31u));
            uint subdivision_word = occupancy_pool[occupancy_base + SUBDIVISION_WORD_BASE + (brick_index >> 4u)];
            item_count = 1u << ((subdivision_word >> ((brick_index & 15u) * 2u)) & 3u);
        }
        shared_item_offsets[brick_index] = item_count;
    }
    GroupMemoryBarrierWithGroupSync();

    emit_surviving_bricks_to_work_queue(thread, visible_index, occupancy_base, queue_base, max_bricks);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void build_work_queue_p2_bricks(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint rejected_index = group_id.x * 64u + local_id.x;
    uint max_bricks = push_constants.visible_chunk_capacity * BRICKS_PER_CHUNK;
    uint rejected_bricks_base = hiz_rejected_bricks_base_words();
    uint rejected_count = min(hiz_rejected_full_bricks[rejected_bricks_base], max_bricks);
    if (rejected_index >= rejected_count) {
        return;
    }

    uint packed_brick = hiz_rejected_full_bricks[rejected_bricks_base + HIZ_REJECTED_STATE_WORDS + rejected_index];
    uint visible_index = packed_brick & 0xFFFFu;
    uint brick_index = (packed_brick >> 16u) & 1023u;
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];

    int3 brick_coord = brick_coordinate_from_index(brick_index);
    float3 brick_min = float3(chunk.chunk_world_origin + brick_coord * BRICK_SIZE);
    if (aabb_occluded_by_hiz(brick_min, brick_min + float3(BRICK_SIZE), push_constants.view_projection_matrix)) {
        return;
    }

    uint occupancy_base = chunk.storage_slot_index * OCCUPANCY_WORDS_PER_CHUNK;
    uint occupancy_word = occupancy_pool[occupancy_base + brick_index];
    if (is_brick_occluded(chunk.storage_slot_index, occupancy_word, brick_coord, chunk.neighbor_slots)) {
        return;
    }

    uint subdivision_word = occupancy_pool[occupancy_base + SUBDIVISION_WORD_BASE + (brick_index >> 4u)];
    uint subdivision = (subdivision_word >> ((brick_index & 15u) * 2u)) & 3u;
    uint parts = 1u << subdivision;

    uint queue_base = work_queue_base_words();
    uint base_position = 0u;
    InterlockedAdd(work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], parts, base_position);
    if (base_position + parts > max_bricks) {
        InterlockedOr(work_queue[queue_base + WORK_QUEUE_OVERFLOW_WORD], 1u);
    }

    for (uint part = 0u; part < parts; part++) {
        uint position = base_position + part;
        if (position < max_bricks) {
            work_queue[queue_base + WORK_QUEUE_STATE_WORDS + position] =
                pack_work_item(visible_index, brick_index, part, subdivision);
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_work_queue_p2() {
    uint queue_base = work_queue_base_words();
    uint rejected_bricks_base = hiz_rejected_bricks_base_words();
    uint max_bricks = push_constants.visible_chunk_capacity * BRICKS_PER_CHUNK;

    uint total_count = min(work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], max_bricks);
    uint phase1_count = hiz_rejected_full_bricks[rejected_bricks_base + 5u];
    uint phase2_count = total_count > phase1_count ? (total_count - phase1_count) : 0u;

    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD]     = total_count;
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 1] = 1u;
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 2] = 1u;

    work_queue[queue_base + HIZ_P2_INDIRECT_X_WORD]     = phase2_count;
    work_queue[queue_base + HIZ_P2_INDIRECT_X_WORD + 1] = 1u;
    work_queue[queue_base + HIZ_P2_INDIRECT_X_WORD + 2] = 1u;
}

groupshared uint shared_v_count[VOXELS_PER_BRICK];
groupshared uint shared_t_count[VOXELS_PER_BRICK];
groupshared uint shared_face_mask[VOXELS_PER_BRICK];
groupshared uint shared_total_v;
groupshared uint shared_total_t;

struct AlbedoGradients {
    float2 uv_ddx;
    float2 uv_ddy;
    float3 world_pos_ddx;
    float3 world_pos_ddy;
};

AlbedoGradients compute_albedo_gradients(MeshVertex input) {
    AlbedoGradients gradients;
    gradients.uv_ddx = ddx(input.uv);
    gradients.uv_ddy = ddy(input.uv);
    gradients.world_pos_ddx = ddx(input.world_position);
    gradients.world_pos_ddy = ddy(input.world_position);
    return gradients;
}

float4 sample_triplanar_albedo(float3 world_pos, float3 world_normal, uint texture_index, AlbedoGradients gradients) {
    float3 blend_weights = abs(world_normal);
    blend_weights = blend_weights / (blend_weights.x + blend_weights.y + blend_weights.z);

    float4 x_projection = block_albedo_textures.SampleGrad(float3(world_pos.zy, float(texture_index)), gradients.world_pos_ddx.zy, gradients.world_pos_ddy.zy);
    float4 y_projection = block_albedo_textures.SampleGrad(float3(world_pos.xz, float(texture_index)), gradients.world_pos_ddx.xz, gradients.world_pos_ddy.xz);
    float4 z_projection = block_albedo_textures.SampleGrad(float3(world_pos.xy, float(texture_index)), gradients.world_pos_ddx.xy, gradients.world_pos_ddy.xy);

    return x_projection * blend_weights.x + y_projection * blend_weights.y + z_projection * blend_weights.z;
}

[shader("mesh")]
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void build_brick_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    out indices uint3 tris[MESH_TRIANGLE_MAXIMUM],
    out vertices MeshVertex verts[MESH_VERTEX_MAXIMUM]
) {
    uint base_item = (MESH_PASS_PHASE == 0u) ? 0u : hiz_rejected_full_bricks[hiz_rejected_bricks_base_words() + 5u];
    uint item             = work_queue[work_queue_base_words() + WORK_QUEUE_STATE_WORDS + base_item + group_id.x];
    uint visible_index    = item & 0xFFFFu;
    uint brick_idx        = (item >> 16u) & 1023u;
    uint part             = (item >> 26u) & 3u;
    uint subdivision_log2 = (item >> 28u) & 3u;

    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];
    uint slot = chunk.storage_slot_index;

    uint voxels_in_group  = VOXELS_PER_BRICK >> subdivision_log2;
    bool active           = local_id.x < voxels_in_group;
    uint voxel_slot       = part * voxels_in_group + min(local_id.x, voxels_in_group - 1u);
    int3 voxel_coord      = brick_coordinate_from_index(brick_idx) * BRICK_SIZE + local_coordinate_from_bit_index(voxel_slot);

    uint v_cnt = 0u;
    uint t_cnt = 0u;
    uint face_mask = 0u;
    MeshTemplate tmpl = {};
    BlockDefinition def = {};
    uint block_id = 0u;

    if (active) {
        ChunkHeader header = chunk_headers[slot];
        block_id = read_block_identifier(slot, header, voxel_coord);
        def = global_block_registry[block_id];
        tmpl = mesh_templates[def.mesh_template_index];

        if (tmpl.triangle_count > 0u) {
            if ((tmpl.flags & TEMPLATE_FLAG_HAS_FLUSH_FACES) != 0u) {
                face_mask = compute_visible_face_mask(slot, voxel_coord,
                    chunk.chunk_world_origin, push_constants.camera_position,
                    chunk.neighbor_slots);
            }

            for (uint t = 0; t < tmpl.triangle_count; t++) {
                uint packed_tri = template_triangles[tmpl.triangle_offset + t];
                if (triangle_survives_culling(packed_tri, def.rotation, face_mask)) {
                    t_cnt++;
                }
            }

            if (t_cnt > 0u) v_cnt = tmpl.vertex_count;
        }
    }

    shared_v_count[local_id.x] = v_cnt;
    shared_t_count[local_id.x] = t_cnt;
    shared_face_mask[local_id.x] = face_mask;
    GroupMemoryBarrierWithGroupSync();

    if (local_id.x == 0) {
        uint v_acc = 0u, t_acc = 0u;
        for (uint i = 0; i < VOXELS_PER_BRICK; i++) {
            uint vc = shared_v_count[i], tc = shared_t_count[i];
            shared_v_count[i] = v_acc; shared_t_count[i] = t_acc;
            v_acc += vc; t_acc += tc;
        }
        shared_total_v = v_acc;
        shared_total_t = t_acc;
    }
    GroupMemoryBarrierWithGroupSync();

    uint first_v = shared_v_count[local_id.x];
    uint first_t = shared_t_count[local_id.x];

    SetMeshOutputCounts(shared_total_v, shared_total_t);

    if (!active || v_cnt == 0u) return;


    bool has_uvs = tmpl.uv_offset != NO_TEMPLATE_UV_OFFSET;
    float3 voxel_min_world = float3(chunk.chunk_world_origin + voxel_coord);
    for (uint i = 0; i < tmpl.vertex_count; i++) {
        float3 local_pos = template_vertices[tmpl.vertex_offset + i].xyz;
        local_pos = rotate_vertex_yaw(local_pos, def.rotation);

        MeshVertex v;
        v.world_position = voxel_min_world + local_pos;
        v.clip_position = mul(push_constants.view_projection_matrix, float4(v.world_position, 1.0));
        v.block_id = block_id;
        v.uv = has_uvs ? template_uvs[tmpl.uv_offset + i] : float2(-1.0, -1.0);
        v.color = template_colors[tmpl.vertex_offset + i];
        v.transition = (chunk.transition_flags & 3u) | ((chunk.transition_param & 0xFFu) << 8u);
        verts[first_v + i] = v;
    }

    uint mask = shared_face_mask[local_id.x];
    uint t_cur = first_t;
    for (uint t = 0; t < tmpl.triangle_count; t++) {
        uint packed_tri = template_triangles[tmpl.triangle_offset + t];
        if (!triangle_survives_culling(packed_tri, def.rotation, mask)) continue;

        uint3 tri = uint3(packed_tri & 0xFFu, (packed_tri >> 8u) & 0xFFu, (packed_tri >> 16u) & 0xFFu);
        tris[t_cur++] = tri + first_v;
    }
}


float3 face_normal_from_derivatives(float3 world_pos_ddx, float3 world_pos_ddy, float3 world_position) {
    float3 normal = normalize(cross(world_pos_ddx, world_pos_ddy));
    float3 view_dir = normalize(push_constants.camera_position - world_position);
    return dot(normal, view_dir) < 0.0 ? -normal : normal;
}


float4 fetch_albedo(MeshVertex input, BlockDefinition def, float3 normal, AlbedoGradients gradients) {
    float3 an = abs(normal);
    uint face_index;
    if (an.y >= an.x && an.y >= an.z) {
        face_index = normal.y > 0.0 ? 2u : 3u;
    } else if (an.x >= an.z) {
        face_index = normal.x > 0.0 ? 0u : 1u;
    } else {
        face_index = normal.z > 0.0 ? 4u : 5u;
    }
    uint albedo_layer = def.albedo_faces[face_index];
    return input.uv.x >= 0.0
        ? block_albedo_textures.SampleGrad(float3(input.uv, float(albedo_layer)), gradients.uv_ddx, gradients.uv_ddy)
        : sample_triplanar_albedo(input.world_position, normal, albedo_layer, gradients);
}

float4 unpack_rgba8(uint c) {
    return float4(
        float(c & 0xFFu),
        float((c >> 8u) & 0xFFu),
        float((c >> 16u) & 0xFFu),
        float((c >> 24u) & 0xFFu)
    ) / 255.0;
}

static const uint LOD_BAYER4X4[16] = {
    0u, 8u, 2u, 10u,
    12u, 4u, 14u, 6u,
    3u, 11u, 1u, 9u,
    15u, 7u, 13u, 5u,
};

void lod_transition_discard(MeshVertex input) {
    uint mode = input.transition & 3u;
    if (mode == 0u) return;
    uint weight = (input.transition >> 8u) & 0xFFu;
    uint2 pixel = uint2(uint(input.clip_position.x), uint(input.clip_position.y)) & 3u;
    uint threshold = LOD_BAYER4X4[pixel.y * 4u + pixel.x] * 16u + 8u;
    if (mode == 1u) {
        if (threshold < weight) discard;
    } else {
        if (threshold >= weight) discard;
    }
}

float4 resolve_albedo(MeshVertex input, BlockDefinition def, float3 normal, AlbedoGradients gradients) {
    return (input.color != 0u) ? unpack_rgba8(input.color) : fetch_albedo(input, def, normal, gradients);
}

struct GBufferOutput {
    float4 gbuffer0 : SV_Target0;
    float4 gbuffer1 : SV_Target1;
    float4 gbuffer2 : SV_Target2;
};

[shader("fragment")]
GBufferOutput shade_voxel(MeshVertex input) {
    AlbedoGradients gradients = compute_albedo_gradients(input);
    float3 normal = face_normal_from_derivatives(gradients.world_pos_ddx, gradients.world_pos_ddy, input.world_position);
    lod_transition_discard(input);
    BlockDefinition def = global_block_registry[input.block_id];
    float4 albedo = resolve_albedo(input, def, normal, gradients);

    if ((def.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) != 0u && albedo.a < 0.5) {
        discard;
    }

    GBufferOutput output;
    output.gbuffer0 = float4(input.world_position, float(input.block_id));
    output.gbuffer1 = float4(normal, def.base_metallic);
    output.gbuffer2 = float4(albedo.rgb, def.base_roughness);
    return output;
}


[shader("fragment")]
void depth_prepass(MeshVertex input) {
    AlbedoGradients gradients = compute_albedo_gradients(input);
    float3 normal = face_normal_from_derivatives(gradients.world_pos_ddx, gradients.world_pos_ddy, input.world_position);
    lod_transition_discard(input);
    BlockDefinition def = global_block_registry[input.block_id];
    if ((def.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) == 0u) return;
    if (resolve_albedo(input, def, normal, gradients).a < 0.5) discard;
}

struct CompositeVertexOutput {
    float4 clip_position : SV_Position;
};

[shader("vertex")]
CompositeVertexOutput composite_vertex(uint vertex_index : SV_VertexID) {
    float2 corner = float2(float((vertex_index << 1) & 2), float(vertex_index & 2));
    CompositeVertexOutput output;
    output.clip_position = float4(corner * 2.0 - 1.0, 0.0, 1.0);
    return output;
}

[shader("fragment")]
float4 composite_image(CompositeVertexOutput input) : SV_Target {
    int2 pixel = int2(input.clip_position.xy);

    float4 gbuffer0 = gbuffer0_image[pixel];
    uint block_id = uint(gbuffer0.w);
    if (block_id == 0u) {
        return float4(0.0, 0.2, 0.8, 1.0);
    }

    float3 world_position = gbuffer0.xyz;
    float4 gbuffer1 = gbuffer1_image[pixel];
    float3 normal = normalize(gbuffer1.xyz);
    float4 gbuffer2 = gbuffer2_image[pixel];
    float3 albedo = gbuffer2.rgb;

    float3 final_color = shade_surface(world_position, normal, albedo, block_id, pixel);

    uint flags = uint(rt_globals.viewport_and_flags.w);
    bool gi_enabled = (flags & 1u) != 0u;
    uint debug_view = (flags >> 1u) & 3u;

    float maximum_distance = rt_globals.gi_parameters.w;
    float rt_weight = 0.0;
    if (gi_enabled && maximum_distance > 0.0) {
        float camera_distance = length(world_position - push_constants.camera_position);
        float fade_width = min(16.0, maximum_distance * 0.25);
        rt_weight = saturate((maximum_distance - camera_distance) / max(fade_width, 1e-3));
    }

    float3 indirect_radiance = float3(0.0);
    if (rt_weight > 0.0 || debug_view == 2u) {
        indirect_radiance = filtered_output_image[pixel].rgb * rt_weight;
    }
    if (gi_enabled && debug_view != 1u) {
        final_color += indirect_radiance * albedo;
    }
    if (debug_view == 2u) {
        final_color = indirect_radiance * albedo;
    }

    if (target_highlight.target_valid != 0u
        && all(int3(floor(world_position)) == target_highlight.target_voxel)) {
        final_color *= 1.4;
    }

    return float4(final_color, 1.0);
}
