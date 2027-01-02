import common;
import lib.culling;
import lib.foliage;
import lib.geometry_vertices;
import lib.brick_geometry;
import lib.geometry_list;
import lib.terrain_faces;

[[vk::constant_id(0)]] const uint MESH_PASS_PHASE = 0u;
[[vk::constant_id(2)]] const uint MESH_PASS_TRANSLUCENT = 0u;

GeometryList terrain_faces() {
    return geometry_list_at(push_constants.geometry_address, TERRAIN_FACE_CAPACITY, MESH_PASS_PHASE);
}

uint queued_item_count() {
    uint count_word = MESH_PASS_PHASE == 0u ? WORK_QUEUE_INDIRECT_X_WORD : HIZ_P2_INDIRECT_X_WORD;
    return work_queue[work_queue_base_words() + count_word];
}

[shader("compute")]
[numthreads(1, 1, 1)]
void prepare_terrain_faces() {
    terrain_faces().prepare(queued_item_count());
}

[shader("compute")]
[numthreads(32, 1, 1)]
void expand_terrain_faces(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint item_index = geometry_list_item(group_id);
    if (item_index >= queued_item_count()) return;

    uint base_item = MESH_PASS_PHASE == 0u ? 0u : hiz_rejected_full_bricks_ptr()[5u];
    BrickItem brick = unpack_brick_item(
        work_queue[work_queue_base_words() + WORK_QUEUE_STATE_WORDS + base_item + item_index]);
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + brick.visible_index];
    load_shared_brick(chunk, brick, local_id.x);
    GroupMemoryBarrierWithGroupSync();

    if (MESH_PASS_TRANSLUCENT != 0u
        && !shared_brick_has_translucent(chunk.storage_slot_index, local_id.x)) return;

    BrickVoxel voxel = resolve_brick_voxel(chunk, brick, local_id.x, MESH_PASS_TRANSLUCENT != 0u);
    uint face_count = 0u;
    if (voxel.is_fast_cube) {
        face_count = cube_quad_count(voxel);
    } else if (voxel.is_drawn) {
        face_count = template_visible_triangle_count(voxel);
    }

    uint first_face = terrain_faces().allocate(face_count);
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
    terrain_faces().finalize_quads();
}

[shader("vertex")]
MeshVertex terrain_face_vertex(uint vertex_index : SV_VulkanVertexID) {
    uint face_index = vertex_index >> 2u;
    uint quad_corner = vertex_index & 3u;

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
        transition | cube_face_transition(definition, cube_face, MESH_PASS_TRANSLUCENT != 0u));
}
