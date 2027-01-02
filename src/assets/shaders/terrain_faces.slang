import common;
import lib.culling;
import lib.foliage;
import lib.geometry_vertices;
import lib.brick_geometry;
import lib.terrain_faces;

[[vk::constant_id(0)]] const uint MESH_PASS_PHASE = 0u;
[[vk::constant_id(3)]] const uint TERRAIN_FACES_INDEXED = 1u;

static const uint UNINDEXED_QUAD_CORNERS[6] = { 0u, 1u, 2u, 0u, 2u, 3u };

uint queued_item_count() {
    uint count_word = MESH_PASS_PHASE == 0u ? WORK_QUEUE_INDIRECT_X_WORD : HIZ_P2_INDIRECT_X_WORD;
    return work_queue[work_queue_base_words() + count_word];
}

[shader("compute")]
[numthreads(1, 1, 1)]
void prepare_terrain_faces() {
    uint* state = terrain_face_state_ptr();
    if (MESH_PASS_PHASE == 0u) {
        state[TERRAIN_FACE_COUNT_WORD] = 0u;
        state[TERRAIN_FACE_OVERFLOW_WORD] = 0u;
        state[TERRAIN_FACE_FIRST_PHASE_WORD] = 0u;
    } else {
        state[TERRAIN_FACE_FIRST_PHASE_WORD] = min(state[TERRAIN_FACE_COUNT_WORD], TERRAIN_FACE_CAPACITY);
    }
    uint item_count = queued_item_count();
    state[TERRAIN_FACE_DISPATCH_WORD + 0u] = min(item_count, TERRAIN_FACE_GROUPS_PER_ROW);
    state[TERRAIN_FACE_DISPATCH_WORD + 1u] = (item_count + TERRAIN_FACE_GROUPS_PER_ROW - 1u) / TERRAIN_FACE_GROUPS_PER_ROW;
    state[TERRAIN_FACE_DISPATCH_WORD + 2u] = 1u;
}

[shader("compute")]
[numthreads(32, 1, 1)]
void expand_terrain_faces(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint item_index = group_id.y * TERRAIN_FACE_GROUPS_PER_ROW + group_id.x;
    if (item_index >= queued_item_count()) return;

    uint base_item = MESH_PASS_PHASE == 0u ? 0u : hiz_rejected_full_bricks_ptr()[5u];
    BrickItem brick = unpack_brick_item(
        work_queue[work_queue_base_words() + WORK_QUEUE_STATE_WORDS + base_item + item_index]);
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + brick.visible_index];
    load_shared_brick(chunk, brick, local_id.x);
    GroupMemoryBarrierWithGroupSync();

    BrickVoxel voxel = resolve_brick_voxel(chunk, brick, local_id.x, false);
    uint face_count = 0u;
    if (voxel.is_fast_cube) {
        face_count = cube_quad_count(voxel);
    } else if (voxel.is_drawn) {
        face_count = template_visible_triangle_count(voxel);
    }

    uint* state = terrain_face_state_ptr();
    uint first_face = WavePrefixSum(face_count);
    uint wave_face_count = WaveActiveSum(face_count);
    uint wave_first_face = 0u;
    if (WaveIsFirstLane() && wave_face_count > 0u) {
        InterlockedAdd(state[TERRAIN_FACE_COUNT_WORD], wave_face_count, wave_first_face);
        if (wave_first_face + wave_face_count > TERRAIN_FACE_CAPACITY) {
            InterlockedOr(state[TERRAIN_FACE_OVERFLOW_WORD], 1u);
        }
    }
    first_face += WaveReadLaneFirst(wave_first_face);
    if (face_count == 0u) return;

    uint2* records = terrain_face_records_ptr();
    uint last_face = min(first_face + face_count, TERRAIN_FACE_CAPACITY);
    if (voxel.is_fast_cube) {
        uint quads_per_face = cube_quads_per_face(voxel);
        uint remaining_faces = voxel.face_mask;
        while (remaining_faces != 0u) {
            uint face_index = firstbitlow(remaining_faces);
            remaining_faces &= ~(1u << face_index);
            for (uint quad_index = 0u; quad_index < quads_per_face; quad_index++) {
                if (first_face >= last_face) return;
                records[first_face++] = pack_terrain_face(brick, voxel, face_index | (quad_index << 3u));
            }
        }
        return;
    }
    for (uint triangle_index = 0u; triangle_index < voxel.mesh_template.triangle_count && first_face < last_face; triangle_index++) {
        uint packed_triangle = template_triangles[voxel.mesh_template.triangle_offset + triangle_index];
        if (!triangle_survives_culling(packed_triangle, voxel.definition.rotation, voxel.face_mask)) continue;
        records[first_face++] = pack_terrain_face(brick, voxel, triangle_index);
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_terrain_faces() {
    uint* state = terrain_face_state_ptr();
    uint first_face = state[TERRAIN_FACE_FIRST_PHASE_WORD];
    uint face_count = min(state[TERRAIN_FACE_COUNT_WORD], TERRAIN_FACE_CAPACITY) - first_face;
    uint* commands = state + TERRAIN_FACE_STATE_WORDS
        + MESH_PASS_PHASE * TERRAIN_FACE_DRAW_MAXIMUM * TERRAIN_FACE_COMMAND_WORDS;

    if (TERRAIN_FACES_INDEXED == 0u) {
        commands[0u] = face_count * 6u;
        commands[1u] = 1u;
        commands[2u] = first_face * 6u;
        commands[3u] = 0u;
        state[TERRAIN_FACE_DRAW_COUNT_WORD + MESH_PASS_PHASE] = min(face_count, 1u);
        return;
    }

    uint draw_count = (face_count + TERRAIN_FACES_PER_DRAW - 1u) / TERRAIN_FACES_PER_DRAW;
    for (uint draw = 0u; draw < draw_count; draw++) {
        uint drawn_faces = draw * TERRAIN_FACES_PER_DRAW;
        uint* command = commands + draw * TERRAIN_FACE_COMMAND_WORDS;
        command[0u] = min(face_count - drawn_faces, TERRAIN_FACES_PER_DRAW) * 6u;
        command[1u] = 1u;
        command[2u] = 0u;
        command[3u] = (first_face + drawn_faces) * 4u;
        command[4u] = 0u;
    }
    state[TERRAIN_FACE_DRAW_COUNT_WORD + MESH_PASS_PHASE] = draw_count;
}

[shader("vertex")]
MeshVertex terrain_face_vertex(uint vertex_index : SV_VulkanVertexID) {
    bool is_indexed = TERRAIN_FACES_INDEXED != 0u;
    uint face_index = is_indexed ? vertex_index >> 2u : vertex_index / 6u;
    uint quad_corner = is_indexed ? vertex_index & 3u : UNINDEXED_QUAD_CORNERS[vertex_index % 6u];

    TerrainFace face = unpack_terrain_face(terrain_face_records_ptr()[face_index]);
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + face.visible_index];
    BlockDefinition definition = global_block_registry[face.block_id];
    int3 voxel_coord = brick_coordinate_from_index(face.brick_index) * BRICK_SIZE
        + local_coordinate_from_bit_index(face.voxel_slot);
    int3 world_voxel = chunk.chunk_world_origin + voxel_coord;
    float3 voxel_min_world = float3(world_voxel);
    uint transition = chunk_transition_bits(chunk.transition_flags, chunk.transition_param);
    MeshTemplate mesh_template = mesh_templates[definition.mesh_template_index];

    if (face.is_template) {
        uint3 corners = unpack_triangle_indices(template_triangles[mesh_template.triangle_offset + face.primitive]);
        return template_vertex(
            definition, face.block_id, world_voxel, voxel_min_world, mesh_template, corners[min(quad_corner, 2u)], transition);
    }

    uint cube_face = face.primitive & 7u;
    bool is_tuft = (face.primitive & 8u) != 0u;
    float tuft_scale = block_has_tufts(definition) ? foliage_tuft_scale(voxel_min_world) : 0.0;
    bool has_uvs = mesh_template.uv_offset != NO_TEMPLATE_UV_OFFSET;
    return cube_face_vertex(
        definition, face.block_id, world_voxel, voxel_min_world, cube_face,
        cube_face_quad_corner(cube_face, quad_corner), is_tuft, tuft_scale, has_uvs,
        transition | cube_face_transition(definition, cube_face, false));
}
