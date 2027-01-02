import common;
import wind;
import foliage;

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

uint cube_face_quad_corner(uint face_index, uint quad_corner) {
    if (face_index == 0u) return (4u - quad_corner) & 3u;
    return face_index == 5u ? quad_corner ^ (quad_corner >> 1u) : quad_corner;
}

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

uint cube_face_transition(BlockDefinition definition, uint face_index, bool is_translucent_pass) {
    bool encodes_face = (definition.flags & BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES) != 0u || is_translucent_pass;
    return encodes_face || block_has_tufts(definition) ? ((face_index + 1u) << TRANSITION_FACE_SHIFT) : 0u;
}

MeshVertex cube_face_vertex(
    BlockDefinition definition,
    uint block_id,
    int3 world_voxel,
    float3 voxel_min_world,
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
    vertex.world_position = voxel_min_world + local_position;
    vertex.clip_position = swayed_clip_position(definition.biome_tint, vertex.world_position, local_position.y);
    vertex.block_id = block_id;
    vertex.uv = has_uvs ? foliage_uv : float2(-1.0, -1.0);
    vertex.color = 0u;
    vertex.transition = transition | (is_tuft ? 0u : pack_foliage_shade(tuft_scale));
    return vertex;
}

MeshVertex template_vertex(
    BlockDefinition definition,
    uint block_id,
    int3 world_voxel,
    float3 voxel_min_world,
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
    vertex.world_position = voxel_min_world + local_position;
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
    float3 voxel_min_world,
    uint source_index,
    uint transition
) {
    float3 local_position = rotate_vertex_yaw(template_vertices[source_index].xyz, definition.rotation);

    MeshVertex vertex;
    vertex.world_position = voxel_min_world + local_position;
    vertex.clip_position = swayed_clip_position(definition.biome_tint, vertex.world_position, local_position.y);
    vertex.block_id = block_id;
    vertex.uv = float2(-1.0, -1.0);
    vertex.color = template_colors[source_index];
    vertex.transition = transition;
    return vertex;
}

float coarse_cell_position(int3 chunk_world_origin, int axis, int cell) {
    return float(chunk_world_origin[axis]) + float(cell) * float(COARSE_VOXEL_SCALE);
}

float coarse_plane_position(int3 chunk_world_origin, int plane_axis, int layer_cell, bool is_positive) {
    return coarse_cell_position(chunk_world_origin, plane_axis, layer_cell + (is_positive ? 1 : 0));
}

float3 coarse_quad_corner(int plane_axis, int axis_u, int axis_v, float plane, float along_u, float along_v) {
    float3 corner = float3(0.0);
    corner[plane_axis] = plane;
    corner[axis_u] = along_u;
    corner[axis_v] = along_v;
    return corner;
}

MeshVertex coarse_vertex(float3 world_position, uint block_id, uint transition) {
    MeshVertex vertex;
    vertex.world_position = world_position;
    vertex.clip_position = mul(push_constants.view_projection_matrix, float4(world_position, 1.0));
    vertex.block_id = block_id;
    vertex.uv = float2(-1.0, -1.0);
    vertex.color = 0u;
    vertex.transition = transition;
    return vertex;
}
