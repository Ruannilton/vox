import lib.gbuffer_guides;
import lib.constants;
import lib.geometry_list;

static const uint MOB_TEXTURE_INDEX_NONE = 0xFFFFFFFFu;
static const uint MOB_MESHLET_MAX_VERTICES = 64u;
static const uint MOB_MESHLET_MAX_TRIANGLES = 126u;
// bits 0..13 = meshlet visível | bits 14..20 = triângulo do meshlet
static const uint MOB_TRIANGLE_ITEM_MASK = 0x3FFFu;
static const uint MOB_TRIANGLE_SHIFT = 14u;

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
    uint64_t geometry_address;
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

MobMeshVertexOut mob_vertex(MobRenderInstance instance, uint vertex_index) {
    MobGpuTable* table = (MobGpuTable*)mob_push.atlas_table_address;
    MobVertex source = ((MobVertex*)table.vertices_address)[vertex_index];
    BoneTransform bone = ((BoneTransform*)mob_push.poses_address)[instance.pose_offset + source.bone_id];
    float3 world_position = bone.translation + rotate_by_quat(bone.rotation, source.position * bone.scale);

    MobMeshVertexOut vertex;
    vertex.clip_position = mul(mob_push.view_projection_matrix, float4(world_position, 1.0));
    vertex.world_normal = rotate_by_quat(bone.rotation, source.normal);
    vertex.color = unpack_mob_color(source.color_rgba);
    vertex.uv = source.uv;
    vertex.texture_index = source.texture_index;
    return vertex;
}

uint3 mob_triangle_corners(uint triangle_index) {
    MobGpuTable* table = (MobGpuTable*)mob_push.atlas_table_address;
    uint packed_triangle = ((uint*)table.triangles_address)[triangle_index];
    return uint3(packed_triangle & 0xFFu, (packed_triangle >> 8u) & 0xFFu, (packed_triangle >> 16u) & 0xFFu);
}

[shader("mesh")]
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void build_mob_meshlet(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    out indices uint3 tris[MOB_MESHLET_MAX_TRIANGLES],
    out vertices MobMeshVertexOut verts[MOB_MESHLET_MAX_VERTICES]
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

    MobVisibleMeshletItem item = visible_items[work_index];
    MobRenderInstance inst = instances[item.instance_index];
    MobMeshletHeader header = meshlets[item.meshlet_index];
    uint vertex_count = min(header.counts & 0xFFFFu, MOB_MESHLET_MAX_VERTICES);
    uint triangle_count = min(header.counts >> 16u, MOB_MESHLET_MAX_TRIANGLES);
    SetMeshOutputCounts(vertex_count, triangle_count);

    for (uint vertex_index = local_id.x; vertex_index < vertex_count; vertex_index += 32u) {
        verts[vertex_index] = mob_vertex(inst, header.vertex_offset + vertex_index);
    }
    for (uint triangle_index = local_id.x; triangle_index < triangle_count; triangle_index += 32u) {
        tris[triangle_index] = mob_triangle_corners(header.triangle_offset + triangle_index);
    }
}

GeometryList mob_triangles() {
    return geometry_list_at(mob_push.geometry_address, MOB_TRIANGLE_CAPACITY, 0u);
}

uint visible_mob_meshlet_count() {
    return min(((uint*)mob_push.indirect_cmd_address)[0u], mob_push.max_visible_items);
}

MobMeshletHeader visible_mob_meshlet(MobVisibleMeshletItem item) {
    MobGpuTable* table = (MobGpuTable*)mob_push.atlas_table_address;
    return ((MobMeshletHeader*)table.meshlets_address)[item.meshlet_index];
}

[shader("compute")]
[numthreads(1, 1, 1)]
void prepare_mob_triangles() {
    mob_triangles().prepare((visible_mob_meshlet_count() + 31u) / 32u);
}

[shader("compute")]
[numthreads(32, 1, 1)]
void expand_mob_triangles(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint item_index = geometry_list_item(group_id) * 32u + local_id.x;
    uint triangle_count = 0u;
    if (item_index < visible_mob_meshlet_count()) {
        MobVisibleMeshletItem item = ((MobVisibleMeshletItem*)mob_push.visible_items_address)[item_index];
        triangle_count = min(visible_mob_meshlet(item).counts >> 16u, MOB_MESHLET_MAX_TRIANGLES);
    }
    uint first_record = mob_triangles().allocate(triangle_count);
    uint last_record = min(first_record + triangle_count, MOB_TRIANGLE_CAPACITY);
    uint* records = mob_triangles().records();
    for (uint record = first_record; record < last_record; record++) {
        records[record] = item_index | ((record - first_record) << MOB_TRIANGLE_SHIFT);
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_mob_triangles() {
    mob_triangles().finalize_triangles();
}

[shader("vertex")]
MobMeshVertexOut mob_triangle_vertex(uint vertex_index : SV_VulkanVertexID) {
    uint record = mob_triangles().records()[vertex_index / 3u];
    MobVisibleMeshletItem item = ((MobVisibleMeshletItem*)mob_push.visible_items_address)[record & MOB_TRIANGLE_ITEM_MASK];
    MobMeshletHeader header = visible_mob_meshlet(item);
    uint3 corners = mob_triangle_corners(header.triangle_offset + (record >> MOB_TRIANGLE_SHIFT));
    MobRenderInstance instance = ((MobRenderInstance*)mob_push.instances_address)[item.instance_index];
    return mob_vertex(instance, header.vertex_offset + corners[vertex_index % 3u]);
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
