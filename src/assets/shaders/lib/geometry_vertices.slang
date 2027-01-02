import common;
import wind;
import foliage;

static const uint COARSE_QUAD_VERTEX_COUNT = 4u;

static const float3 CUBE_FACE_CORNERS[24] = {
    float3(1.0, 0.0, 0.0), float3(1.0, 0.0, 1.0), float3(1.0, 1.0, 1.0), float3(1.0, 1.0, 0.0),
    float3(0.0, 0.0, 0.0), float3(0.0, 0.0, 1.0), float3(0.0, 1.0, 1.0), float3(0.0, 1.0, 0.0),
    float3(0.0, 1.0, 1.0), float3(1.0, 1.0, 1.0), float3(1.0, 1.0, 0.0), float3(0.0, 1.0, 0.0),
    float3(0.0, 0.0, 0.0), float3(1.0, 0.0, 0.0), float3(1.0, 0.0, 1.0), float3(0.0, 0.0, 1.0),
    float3(0.0, 0.0, 1.0), float3(1.0, 0.0, 1.0), float3(1.0, 1.0, 1.0), float3(0.0, 1.0, 1.0),
    float3(0.0, 0.0, 0.0), float3(0.0, 1.0, 0.0), float3(1.0, 0.0, 0.0), float3(1.0, 1.0, 0.0),
};

static const float2 CUBE_FACE_UVS[24] = {
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(0.0, 1.0), float2(1.0, 0.0), float2(1.0, 1.0),
};

static const uint3 CUBE_FACE_TRIANGLES[12] = {
    uint3(0u, 2u, 1u), uint3(0u, 3u, 2u),
    uint3(0u, 1u, 2u), uint3(0u, 2u, 3u),
    uint3(0u, 1u, 2u), uint3(0u, 2u, 3u),
    uint3(0u, 1u, 2u), uint3(0u, 2u, 3u),
    uint3(0u, 1u, 2u), uint3(0u, 2u, 3u),
    uint3(0u, 1u, 3u), uint3(0u, 3u, 2u),
};

uint chunk_transition_bits(uint transition_flags, uint transition_param) {
    return (transition_flags & 3u) | ((transition_param & 0xFFu) << 8u);
}

uint3 unpack_triangle_indices(uint packed_triangle) {
    return uint3(packed_triangle & 0xFFu, (packed_triangle >> 8u) & 0xFFu, (packed_triangle >> 16u) & 0xFFu);
}

float4 swayed_clip_position(uint biome_tint, float3 world_position, float height_in_block) {
    float3 sway = wind_sway(biome_tint, world_position, height_in_block);
    return mul(push_constants.view_projection_matrix, float4(world_position + sway, 1.0));
}

uint cube_face_transition(
    BlockDefinition definition,
    uint chunk_transition,
    uint face_index,
    bool is_tuft,
    float tuft_scale,
    bool is_translucent_pass
) {
    bool encodes_face = is_translucent_pass
        || (definition.flags & BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES) != 0u
        || block_has_tufts(definition);
    uint face_bits = encodes_face ? ((face_index + 1u) << TRANSITION_FACE_SHIFT) : 0u;
    return chunk_transition | face_bits | (is_tuft ? 0u : pack_foliage_shade(tuft_scale));
}

MeshVertex cube_face_vertex(
    BlockDefinition definition,
    uint block_id,
    int3 world_voxel,
    uint face_index,
    uint corner,
    bool is_tuft,
    float tuft_scale,
    bool has_uvs,
    uint transition
) {
    uint corner_index = face_index * 4u + corner;
    float2 corner_uv = CUBE_FACE_UVS[corner_index];
    float3 local_position = is_tuft
        ? foliage_tuft_corner(world_voxel, face_index, corner_uv, tuft_scale)
        : CUBE_FACE_CORNERS[corner_index];
    float2 foliage_uv = is_tuft
        ? foliage_tuft_uv(world_voxel, face_index, corner_uv)
        : foliage_inner_uv(definition, corner_uv);

    MeshVertex vertex;
    vertex.world_position = float3(world_voxel) + local_position;
    vertex.clip_position = swayed_clip_position(definition.biome_tint, vertex.world_position, local_position.y);
    vertex.block_id = block_id;
    vertex.uv = has_uvs ? foliage_uv : float2(-1.0, -1.0);
    vertex.color = 0u;
    vertex.transition = transition;
    return vertex;
}

MeshVertex template_vertex(
    BlockDefinition definition,
    uint block_id,
    int3 world_voxel,
    MeshTemplate mesh_template,
    uint vertex_index,
    uint transition
) {
    float3 local_position = template_vertices[mesh_template.vertex_offset + vertex_index].xyz;
    local_position = rotate_vertex_yaw(local_position, definition.rotation);
    if ((definition.flags & BLOCK_DEFINITION_FLAG_FOLIAGE_SCATTER) != 0u) {
        local_position = foliage_scattered_position(local_position, world_voxel);
    }
    bool has_uvs = mesh_template.uv_offset != NO_TEMPLATE_UV_OFFSET;

    MeshVertex vertex;
    vertex.world_position = float3(world_voxel) + local_position;
    vertex.clip_position = swayed_clip_position(definition.biome_tint, vertex.world_position, local_position.y);
    vertex.block_id = block_id;
    vertex.uv = has_uvs ? template_uvs[mesh_template.uv_offset + vertex_index] : float2(-1.0, -1.0);
    vertex.color = template_colors[mesh_template.vertex_offset + vertex_index];
    vertex.transition = transition;
    return vertex;
}

MeshVertex meshlet_vertex(
    BlockDefinition definition,
    uint block_id,
    int3 world_voxel,
    uint source_index,
    uint transition
) {
    float3 local_position = rotate_vertex_yaw(template_vertices[source_index].xyz, definition.rotation);

    MeshVertex vertex;
    vertex.world_position = float3(world_voxel) + local_position;
    vertex.clip_position = swayed_clip_position(definition.biome_tint, vertex.world_position, local_position.y);
    vertex.block_id = block_id;
    vertex.uv = float2(-1.0, -1.0);
    vertex.color = template_colors[source_index];
    vertex.transition = transition;
    return vertex;
}

float coarse_plane_position(int3 chunk_world_origin, int plane_axis, int layer_cell, bool is_positive) {
    return float(chunk_world_origin[plane_axis]) + float(layer_cell + (is_positive ? 1 : 0)) * float(COARSE_VOXEL_SCALE);
}

MeshVertex coarse_quad_vertex(
    int3 chunk_world_origin,
    int plane_direction,
    int3 cell,
    uint cell_span,
    uint corner,
    uint block_id,
    uint transition
) {
    int plane_axis = plane_direction >> 1;
    int axis_u = (plane_axis + 1) % 3;
    int axis_v = (plane_axis + 2) % 3;
    bool is_far_u = corner == 1u || corner == 2u;
    bool is_far_v = corner >= 2u;
    float quad_size = float(COARSE_VOXEL_SCALE) * float(cell_span);

    float3 world_position = float3(0.0);
    world_position[plane_axis] = coarse_plane_position(
        chunk_world_origin, plane_axis, cell[plane_axis], (plane_direction & 1) == 0);
    world_position[axis_u] = float(chunk_world_origin[axis_u]) + float(cell[axis_u]) * float(COARSE_VOXEL_SCALE)
        + (is_far_u ? quad_size : 0.0);
    world_position[axis_v] = float(chunk_world_origin[axis_v]) + float(cell[axis_v]) * float(COARSE_VOXEL_SCALE)
        + (is_far_v ? quad_size : 0.0);

    MeshVertex vertex;
    vertex.world_position = world_position;
    vertex.clip_position = mul(push_constants.view_projection_matrix, float4(world_position, 1.0));
    vertex.block_id = block_id;
    vertex.uv = float2(-1.0, -1.0);
    vertex.color = 0u;
    vertex.transition = transition;
    return vertex;
}

uint3 coarse_quad_triangle(int plane_direction, uint triangle_index) {
    bool is_positive = (plane_direction & 1) == 0;
    uint near_corner = triangle_index + 1u;
    uint far_corner = triangle_index + 2u;
    return is_positive ? uint3(0u, near_corner, far_corner) : uint3(0u, far_corner, near_corner);
}
