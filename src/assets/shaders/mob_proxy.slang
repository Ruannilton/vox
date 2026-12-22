import lib.gbuffer_guides;

struct MobProxyInstance {
    float3 center_world;
    float  yaw_radians;
    float3 half_extents;
    uint   body_color_rgba;
    uint   heading_color_rgba;
    uint   flags;
    uint   reserved0;
    uint   reserved1;
    uint   reserved2;
    uint   reserved3;
    uint   reserved4;
    uint   reserved5;
};

struct MobProxyPushConstants {
    column_major float4x4 view_projection_matrix;
    uint64_t instances_address;
    uint     instance_count;
    uint     padding;
};

struct MobProxyVertex {
    float4 clip_position : SV_Position;
    float3 world_normal  : NORMAL;
    float4 color         : COLOR0;
};

struct MobProxyGBufferOutput {
    uint   guide_normal_block : SV_Target0;
    float4 albedo_roughness   : SV_Target1;
};

[[vk::push_constant]] MobProxyPushConstants mob_push;

static const float3 UNIT_CUBE_FACE_CORNERS[24] = {
    float3( 1.0, -1.0, -1.0), float3( 1.0, -1.0,  1.0), float3( 1.0,  1.0,  1.0), float3( 1.0,  1.0, -1.0),
    float3(-1.0, -1.0,  1.0), float3(-1.0, -1.0, -1.0), float3(-1.0,  1.0, -1.0), float3(-1.0,  1.0,  1.0),
    float3(-1.0,  1.0,  1.0), float3( 1.0,  1.0,  1.0), float3( 1.0,  1.0, -1.0), float3(-1.0,  1.0, -1.0),
    float3(-1.0, -1.0, -1.0), float3( 1.0, -1.0, -1.0), float3( 1.0, -1.0,  1.0), float3(-1.0, -1.0,  1.0),
    float3(-1.0, -1.0,  1.0), float3( 1.0, -1.0,  1.0), float3( 1.0,  1.0,  1.0), float3(-1.0,  1.0,  1.0),
    float3( 1.0, -1.0, -1.0), float3(-1.0, -1.0, -1.0), float3(-1.0,  1.0, -1.0), float3( 1.0,  1.0, -1.0),
};

static const float3 UNIT_CUBE_FACE_NORMALS[6] = {
    float3( 1.0,  0.0,  0.0),
    float3(-1.0,  0.0,  0.0),
    float3( 0.0,  1.0,  0.0),
    float3( 0.0, -1.0,  0.0),
    float3( 0.0,  0.0,  1.0),
    float3( 0.0,  0.0, -1.0),
};

static const uint3 UNIT_CUBE_FACE_TRIS[2] = {
    uint3(0u, 1u, 2u),
    uint3(0u, 2u, 3u),
};

float4 unpack_mob_rgba8(uint packed_color) {
    return float4(
        float(packed_color & 0xFFu) / 255.0,
        float((packed_color >> 8u) & 0xFFu) / 255.0,
        float((packed_color >> 16u) & 0xFFu) / 255.0,
        float((packed_color >> 24u) & 0xFFu) / 255.0
    );
}

float3 rotate_yaw(float3 value, float cos_yaw, float sin_yaw) {
    return float3(
        value.x * cos_yaw + value.z * sin_yaw,
        value.y,
        -value.x * sin_yaw + value.z * cos_yaw
    );
}

[shader("mesh")]
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void build_mob_proxy_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    out indices uint3 tris[24],
    out vertices MobProxyVertex verts[48]
) {
    uint instance_index = group_id.x;
    if (instance_index >= mob_push.instance_count) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }

    MobProxyInstance* instances = (MobProxyInstance*)mob_push.instances_address;
    MobProxyInstance inst = instances[instance_index];
    SetMeshOutputCounts(48u, 24u);

    float cos_yaw = cos(inst.yaw_radians);
    float sin_yaw = sin(inst.yaw_radians);
    float4 body_color = unpack_mob_rgba8(inst.body_color_rgba);
    float4 heading_color = unpack_mob_rgba8(inst.heading_color_rgba);
    float3 heading_half = float3(
        max(inst.half_extents.x * 0.45, 0.10),
        max(inst.half_extents.y * 0.25, 0.10),
        max(inst.half_extents.z * 0.35, 0.10)
    );
    float3 heading_offset_local = float3(
        0.0,
        inst.half_extents.y * 0.35,
        inst.half_extents.z + heading_half.z * 0.65
    );

    for (uint vertex_index = local_id.x; vertex_index < 48u; vertex_index += 32u) {
        bool is_heading = vertex_index >= 24u;
        uint local_vertex = is_heading ? (vertex_index - 24u) : vertex_index;
        uint face_index = local_vertex >> 2u;
        float3 corner = UNIT_CUBE_FACE_CORNERS[local_vertex];
        float3 local_pos = is_heading
            ? (heading_offset_local + corner * heading_half)
            : (corner * inst.half_extents);
        float3 world_pos = inst.center_world + rotate_yaw(local_pos, cos_yaw, sin_yaw);
        float3 world_normal = rotate_yaw(UNIT_CUBE_FACE_NORMALS[face_index], cos_yaw, sin_yaw);

        MobProxyVertex v;
        v.clip_position = mul(mob_push.view_projection_matrix, float4(world_pos, 1.0));
        v.world_normal = world_normal;
        v.color = is_heading ? heading_color : body_color;
        verts[vertex_index] = v;
    }

    for (uint tri_index = local_id.x; tri_index < 24u; tri_index += 32u) {
        uint face = tri_index >> 1u;
        uint tri_in_face = tri_index & 1u;
        uint base_vertex = face * 4u;
        tris[tri_index] = UNIT_CUBE_FACE_TRIS[tri_in_face] + base_vertex;
    }
}

[shader("fragment")]
MobProxyGBufferOutput shade_mob_proxy(MobProxyVertex input) {
    MobProxyGBufferOutput output;
    output.guide_normal_block = pack_guide_normal_block(normalize(input.world_normal), GUIDE_BLOCK_ID_DYNAMIC_ENTITY);
    output.albedo_roughness = float4(input.color.rgb, 0.85);
    return output;
}
