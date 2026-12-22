import lib.gbuffer_guides;

static const uint MOB_TEXTURE_INDEX_NONE = 0xFFFFFFFFu;

struct BoneTransform {
    float4 rotation;
    float3 translation;
    float  scale;
};

struct MobVertex {
    float3 position;
    uint   bone_id;
    float3 normal;
    uint   color_rgba;
    float2 uv;
    uint   texture_index;
    uint   reserved;
};

struct MobTextureDesc {
    uint width;
    uint height;
    uint pixel_offset;
    uint flags;
};

struct MobMeshletHeader {
    uint   vertex_offset;
    uint   triangle_offset;
    uint   counts;
    uint   single_bone_id;
    float3 bounds_center;
    float  bounds_radius;
};

struct MobPartFrameDesc {
    uint   first_meshlet;
    uint   meshlet_count;
    uint   bone_id;
    uint   flags;
    float3 bounds_center;
    float  bounds_radius;
};

struct MobArchetypeGpu {
    uint rigid_meshlet_offset;
    uint rigid_meshlet_count;
    uint stopmotion_slot_offset;
    uint stopmotion_slot_count;
    uint bone_count;
    uint flags;
    uint reserved0;
    uint reserved1;
};

struct MobRenderInstance {
    uint   pose_offset;
    uint   archetype_id;
    uint   packed_frames_0;
    uint   packed_frames_1;
    float3 world_bounds_center;
    float  world_bounds_radius;
    uint   tint_rgba;
    float  shadow_radius;
    float  ground_y;
    uint   flags;
};

struct MobVisibleMeshletItem {
    uint instance_index;
    uint meshlet_index;
};

struct MobGpuTable {
    uint64_t vertices_address;
    uint64_t triangles_address;
    uint64_t meshlets_address;
    uint64_t part_frames_address;
    uint64_t archetypes_address;
    uint64_t texture_descs_address;
    uint64_t texture_pixels_address;
    uint64_t reserved0;
};

struct MobPushConstants {
    column_major float4x4 view_projection_matrix;
    uint64_t atlas_table_address;
    uint64_t poses_address;
    uint64_t instances_address;
    uint64_t visible_items_address;
    uint64_t indirect_cmd_address;
    uint     instance_count;
    uint     max_visible_items;
};

struct MobMeshVertexOut {
    float4 clip_position : SV_Position;
    float3 world_normal  : NORMAL;
    float4 color         : COLOR0;
    float2 uv            : TEXCOORD0;
    nointerpolation uint texture_index : TEXCOORD1;
};

struct MobGBufferOutput {
    uint   guide_normal_block : SV_Target0;
    float4 albedo_roughness   : SV_Target1;
};

[[vk::push_constant]] MobPushConstants mob_push;

float3 rotate_by_quat(float4 q, float3 v) {
    float3 t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

float4 unpack_mob_color(uint packed_color) {
    return float4(
        float(packed_color & 0xFFu) / 255.0,
        float((packed_color >> 8u) & 0xFFu) / 255.0,
        float((packed_color >> 16u) & 0xFFu) / 255.0,
        float((packed_color >> 24u) & 0xFFu) / 255.0
    );
}

float4 normalize_plane(float4 plane) {
    float len = length(plane.xyz);
    return (len > 1e-6) ? (plane / len) : plane;
}

void extract_frustum_planes(float4x4 vp, out float4 planes[6]) {
    float4 r0 = vp[0];
    float4 r1 = vp[1];
    float4 r2 = vp[2];
    float4 r3 = vp[3];
    planes[0] = normalize_plane(r3 + r0);
    planes[1] = normalize_plane(r3 - r0);
    planes[2] = normalize_plane(r3 + r1);
    planes[3] = normalize_plane(r3 - r1);
    planes[4] = normalize_plane(r2);
    planes[5] = normalize_plane(r3 - r2);
}

bool sphere_outside_frustum(float3 center, float radius, float4 planes[6]) {
    for (uint i = 0u; i < 6u; i++) {
        if (dot(planes[i].xyz, center) + planes[i].w < -radius) {
            return true;
        }
    }
    return false;
}

void emit_visible_meshlet(
    uint instance_index,
    uint meshlet_index,
    uint* indirect_words,
    MobVisibleMeshletItem* visible_items
) {
    uint out_slot;
    InterlockedAdd(indirect_words[0], 1u, out_slot);
    if (out_slot < mob_push.max_visible_items) {
        MobVisibleMeshletItem item;
        item.instance_index = instance_index;
        item.meshlet_index = meshlet_index;
        visible_items[out_slot] = item;
    }
}

[shader("compute")]
[numthreads(64, 1, 1)]
void mob_cull(uint3 dispatch_id : SV_DispatchThreadID) {
    uint instance_index = dispatch_id.x;
    if (instance_index >= mob_push.instance_count) {
        return;
    }

    MobGpuTable* table = (MobGpuTable*)mob_push.atlas_table_address;
    MobRenderInstance* instances = (MobRenderInstance*)mob_push.instances_address;
    MobArchetypeGpu* archetypes = (MobArchetypeGpu*)table.archetypes_address;
    MobMeshletHeader* meshlets = (MobMeshletHeader*)table.meshlets_address;
    MobPartFrameDesc* part_frames = (MobPartFrameDesc*)table.part_frames_address;
    BoneTransform* poses = (BoneTransform*)mob_push.poses_address;
    MobVisibleMeshletItem* visible_items = (MobVisibleMeshletItem*)mob_push.visible_items_address;
    uint* indirect_words = (uint*)mob_push.indirect_cmd_address;

    float4 frustum_planes[6];
    extract_frustum_planes(mob_push.view_projection_matrix, frustum_planes);

    MobRenderInstance inst = instances[instance_index];
    if (sphere_outside_frustum(inst.world_bounds_center, inst.world_bounds_radius, frustum_planes)) {
        return;
    }

    MobArchetypeGpu arch = archetypes[inst.archetype_id];
    for (uint mi = 0u; mi < arch.rigid_meshlet_count; mi++) {
        uint meshlet_index = arch.rigid_meshlet_offset + mi;
        MobMeshletHeader header = meshlets[meshlet_index];
        if (header.single_bone_id < 255u) {
            BoneTransform bone = poses[inst.pose_offset + header.single_bone_id];
            float3 limb_center = bone.translation + rotate_by_quat(bone.rotation, header.bounds_center * bone.scale);
            float limb_radius = header.bounds_radius * bone.scale;
            if (sphere_outside_frustum(limb_center, limb_radius, frustum_planes)) {
                continue;
            }
        }
        emit_visible_meshlet(instance_index, meshlet_index, indirect_words, visible_items);
    }

    for (uint si = 0u; si < arch.stopmotion_slot_count; si++) {
        MobPartFrameDesc slot_desc = part_frames[arch.stopmotion_slot_offset + si];
        uint frame_count = slot_desc.meshlet_count;
        if (frame_count == 0u) {
            continue;
        }
        uint packed_word = (si < 4u) ? inst.packed_frames_0 : inst.packed_frames_1;
        uint frame_idx = (packed_word >> ((si & 3u) * 8u)) & 0xFFu;
        frame_idx = min(frame_idx, frame_count - 1u);
        MobPartFrameDesc frame_desc = part_frames[slot_desc.first_meshlet + frame_idx];
        for (uint mi = 0u; mi < frame_desc.meshlet_count; mi++) {
            emit_visible_meshlet(instance_index, frame_desc.first_meshlet + mi, indirect_words, visible_items);
        }
    }
}

[shader("mesh")]
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void build_mob_meshlet(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    out indices uint3 tris[126],
    out vertices MobMeshVertexOut verts[64]
) {
    uint work_index = group_id.x;
    if (work_index >= mob_push.max_visible_items) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }

    MobGpuTable* table = (MobGpuTable*)mob_push.atlas_table_address;
    MobVisibleMeshletItem* visible_items = (MobVisibleMeshletItem*)mob_push.visible_items_address;
    MobRenderInstance* instances = (MobRenderInstance*)mob_push.instances_address;
    MobMeshletHeader* meshlets = (MobMeshletHeader*)table.meshlets_address;
    BoneTransform* poses = (BoneTransform*)mob_push.poses_address;
    MobVertex* mob_vertices = (MobVertex*)table.vertices_address;
    uint* mob_triangles = (uint*)table.triangles_address;

    MobVisibleMeshletItem item = visible_items[work_index];
    MobRenderInstance inst = instances[item.instance_index];
    MobMeshletHeader header = meshlets[item.meshlet_index];
    uint vertex_count = min(header.counts & 0xFFFFu, 64u);
    uint triangle_count = min(header.counts >> 16u, 126u);
    SetMeshOutputCounts(vertex_count, triangle_count);

    for (uint vi = local_id.x; vi < vertex_count; vi += 32u) {
        MobVertex mv = mob_vertices[header.vertex_offset + vi];
        uint bone_idx = inst.pose_offset + mv.bone_id;
        BoneTransform bone = poses[bone_idx];
        float3 world_pos = bone.translation + rotate_by_quat(bone.rotation, mv.position * bone.scale);
        float3 world_norm = rotate_by_quat(bone.rotation, mv.normal);

        MobMeshVertexOut out_v;
        out_v.clip_position = mul(mob_push.view_projection_matrix, float4(world_pos, 1.0));
        out_v.world_normal = world_norm;
        out_v.color = unpack_mob_color(mv.color_rgba);
        out_v.uv = mv.uv;
        out_v.texture_index = mv.texture_index;
        verts[vi] = out_v;
    }

    for (uint ti = local_id.x; ti < triangle_count; ti += 32u) {
        uint packed_tri = mob_triangles[header.triangle_offset + ti];
        tris[ti] = uint3(
            packed_tri & 0xFFu,
            (packed_tri >> 8u) & 0xFFu,
            (packed_tri >> 16u) & 0xFFu
        );
    }
}

[shader("fragment")]
MobGBufferOutput shade_mob_meshlet(MobMeshVertexOut input) {
    float3 albedo = input.color.rgb;
    if (input.texture_index != MOB_TEXTURE_INDEX_NONE) {
        MobGpuTable* table = (MobGpuTable*)mob_push.atlas_table_address;
        if (table.texture_descs_address != 0ull && table.texture_pixels_address != 0ull) {
            MobTextureDesc* texture_descs = (MobTextureDesc*)table.texture_descs_address;
            uint* texture_pixels = (uint*)table.texture_pixels_address;
            MobTextureDesc desc = texture_descs[input.texture_index];
            if (desc.width > 0u && desc.height > 0u) {
                float2 uv_clamped = saturate(input.uv);
                uint tx = min(uint(floor(uv_clamped.x * float(desc.width))), desc.width - 1u);
                uint ty = min(uint(floor(uv_clamped.y * float(desc.height))), desc.height - 1u);
                uint packed_pixel = texture_pixels[desc.pixel_offset + ty * desc.width + tx];
                float4 texel = unpack_mob_color(packed_pixel);
                if (texel.a < 0.5) {
                    discard;
                }
                albedo = texel.rgb * input.color.rgb;
            }
        }
    }
    MobGBufferOutput output;
    output.guide_normal_block = pack_guide_normal_block(normalize(input.world_normal), GUIDE_BLOCK_ID_DYNAMIC_ENTITY);
    output.albedo_roughness = float4(albedo, 0.85);
    return output;
}
