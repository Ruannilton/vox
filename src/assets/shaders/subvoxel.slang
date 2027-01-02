import common;
import lighting;
import lib.subvoxel_dda;
import lib.atmospheric_fog;

[[vk::constant_id(0)]] const uint SUBVOXEL_MESH_MODE = 0u;

static const uint SUBVOXEL_PROXIES_PER_GROUP = 16u;
static const uint SUBVOXEL_MAX_VERTS = SUBVOXEL_PROXIES_PER_GROUP * 8u;
static const uint SUBVOXEL_MAX_TRIS = SUBVOXEL_PROXIES_PER_GROUP * 12u;

static const uint3 SUBVOXEL_BOX_TRIS[12] = {
    uint3(1u, 7u, 5u), uint3(1u, 3u, 7u),
    uint3(0u, 4u, 6u), uint3(0u, 6u, 2u),
    uint3(6u, 7u, 3u), uint3(6u, 3u, 2u),
    uint3(0u, 1u, 5u), uint3(0u, 5u, 4u),
    uint3(4u, 5u, 7u), uint3(4u, 7u, 6u),
    uint3(0u, 2u, 3u), uint3(0u, 3u, 1u),
};

struct SubvoxelVertex {
    float4 clip_position  : SV_Position;
    float3 world_position : WORLD_POSITION;
    nointerpolation uint instance_index : TEXCOORD0;
};

struct SubvoxelGBufferOutput {
    uint   guide_normal_block : SV_Target0;
    float4 albedo_roughness   : SV_Target1;
};

struct SubvoxelWboitOutput {
    float4 accum  : SV_Target0;
    float  reveal : SV_Target1;
};

[shader("compute")]
[numthreads(16, 1, 1)]
void subvoxel_cull_reset(uint3 dispatch_id : SV_DispatchThreadID) {
    if (rt_globals.subvoxel_globals_address == 0ull) return;
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    uint* indirect = (uint*)sg.indirect_cmds_address;
    if (dispatch_id.x < 16u) {
        indirect[dispatch_id.x] = 0u;
    }
}

[shader("compute")]
[numthreads(64, 1, 1)]
void subvoxel_cull(uint3 dispatch_id : SV_DispatchThreadID) {
    if (rt_globals.subvoxel_globals_address == 0ull) return;
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    uint instance_index = dispatch_id.x;
    if (instance_index >= sg.instance_count) return;

    SubvoxelRenderInstance* instances = (SubvoxelRenderInstance*)sg.instances_address;
    SubvoxelRenderInstance inst = instances[instance_index];
    uint flags = inst.packed_bounds_and_flags;
    if ((flags & (SUBVOXEL_HEADER_FLAG_HAS_OPAQUE | SUBVOXEL_HEADER_FLAG_HAS_TRANSLUCENT)) == 0u) {
        return;
    }

    float3 wmin;
    float3 wmax;
    subvoxel_world_tight_aabb(inst.world_voxel, flags, inst.rotation_and_meta & 3u, wmin, wmax);

    float3 center = (wmin + wmax) * 0.5;
    float3 to_cam = center - push_constants.camera_position;
    if (dot(to_cam, to_cam) > sg.render_distance_sq) return;

    float4 planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    if (aabb_outside_frustum(wmin, wmax, planes)) return;

    float3 cam = push_constants.camera_position;
    float3 margin = float3(0.15);
    bool cam_inside = all(cam >= (wmin - margin)) && all(cam <= (wmax + margin));

    if (!cam_inside && hiz_is_active() && aabb_occluded_by_hiz(wmin, wmax, hiz_globals.prev_view_projection)) {
        return;
    }

    uint* indirect = (uint*)sg.indirect_cmds_address;
    if ((flags & SUBVOXEL_HEADER_FLAG_HAS_OPAQUE) != 0u) {
        if (cam_inside) {
            uint pos;
            InterlockedAdd(indirect[10], 1u, pos);
            if (pos < sg.max_instances) {
                uint* items = (uint*)sg.opaque_inside_items_address;
                items[pos] = instance_index;
            }
        } else {
            uint pos;
            InterlockedAdd(indirect[9], 1u, pos);
            if (pos < sg.max_instances) {
                uint* items = (uint*)sg.opaque_outside_items_address;
                items[pos] = instance_index;
            }
        }
    }
    if ((flags & SUBVOXEL_HEADER_FLAG_HAS_TRANSLUCENT) != 0u) {
        uint pos;
        InterlockedAdd(indirect[11], 1u, pos);
        if (pos < sg.max_instances) {
            uint* items = (uint*)sg.translucent_items_address;
            items[pos] = instance_index;
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void subvoxel_cull_finalize() {
    if (rt_globals.subvoxel_globals_address == 0ull) return;
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    uint* indirect = (uint*)sg.indirect_cmds_address;

    uint count_outside = min(indirect[9], sg.max_instances);
    uint count_inside = min(indirect[10], sg.max_instances);
    uint count_translucent = min(indirect[11], sg.max_instances);

    uint counts[3] = { count_outside, count_inside, count_translucent };
    for (uint mode = 0u; mode < 3u; mode++) {
        indirect[mode * 3u + 0u] = (counts[mode] + SUBVOXEL_PROXIES_PER_GROUP - 1u) / SUBVOXEL_PROXIES_PER_GROUP;
        indirect[mode * 3u + 1u] = 1u;
        indirect[mode * 3u + 2u] = 1u;
        uint draw_word = SUBVOXEL_DRAW_WORD + mode * 4u;
        indirect[draw_word + 0u] = counts[mode] * SUBVOXEL_BOX_VERTICES;
        indirect[draw_word + 1u] = 1u;
        indirect[draw_word + 2u] = 0u;
        indirect[draw_word + 3u] = 0u;
    }
}

[shader("compute")]
[numthreads(64, 1, 1)]
void subvoxel_hash_clear(uint3 dispatch_id : SV_DispatchThreadID) {
    if (rt_globals.subvoxel_globals_address == 0ull) return;
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    uint capacity = sg.hash_mask + 1u;
    if (dispatch_id.x >= capacity) return;
    SubvoxelHashEntry* table = (SubvoxelHashEntry*)sg.hash_table_address;
    table[dispatch_id.x].slot_and_rot = SUBVOXEL_HASH_EMPTY_SLOT;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void subvoxel_hash_build(uint3 dispatch_id : SV_DispatchThreadID) {
    if (rt_globals.subvoxel_globals_address == 0ull) return;
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    uint instance_index = dispatch_id.x;
    if (instance_index >= sg.instance_count) return;

    SubvoxelRenderInstance* instances = (SubvoxelRenderInstance*)sg.instances_address;
    SubvoxelRenderInstance inst = instances[instance_index];
    uint value = (inst.shape_slot & 0xFFFFFFu) | ((inst.rotation_and_meta & 3u) << 24u);
    SubvoxelHashEntry* table = (SubvoxelHashEntry*)sg.hash_table_address;
    uint base_idx = subvoxel_hash_key(inst.world_voxel, sg.hash_mask);
    for (uint probe = 0u; probe < 16u; probe++) {
        uint slot_idx = (base_idx + probe) & sg.hash_mask;
        uint original;
        InterlockedCompareExchange(table[slot_idx].slot_and_rot, SUBVOXEL_HASH_EMPTY_SLOT, value, original);
        if (original == SUBVOXEL_HASH_EMPTY_SLOT) {
            table[slot_idx].world_voxel = inst.world_voxel;
            return;
        }
    }
}

uint* subvoxel_mode_items() {
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    if (SUBVOXEL_MESH_MODE == 0u) return (uint*)sg.opaque_outside_items_address;
    if (SUBVOXEL_MESH_MODE == 1u) return (uint*)sg.opaque_inside_items_address;
    return (uint*)sg.translucent_items_address;
}

SubvoxelVertex subvoxel_box_vertex(uint instance_index, uint corner) {
    SubvoxelRenderInstance inst =
        ((SubvoxelRenderInstance*)subvoxel_globals_ptr().instances_address)[instance_index];
    float3 wmin;
    float3 wmax;
    subvoxel_world_tight_aabb(inst.world_voxel, inst.packed_bounds_and_flags, inst.rotation_and_meta & 3u, wmin, wmax);
    SubvoxelVertex vertex;
    vertex.world_position = float3(
        (corner & 1u) != 0u ? wmax.x : wmin.x,
        (corner & 2u) != 0u ? wmax.y : wmin.y,
        (corner & 4u) != 0u ? wmax.z : wmin.z
    );
    vertex.clip_position = mul(push_constants.view_projection_matrix, float4(vertex.world_position, 1.0));
    vertex.instance_index = instance_index;
    return vertex;
}

[shader("mesh")]
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void build_subvoxel_proxy_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    out indices uint3 tris[SUBVOXEL_MAX_TRIS],
    out vertices SubvoxelVertex verts[SUBVOXEL_MAX_VERTS]
) {
    if (rt_globals.subvoxel_globals_address == 0ull) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    uint* indirect = (uint*)sg.indirect_cmds_address;
    uint item_count = min(indirect[9u + SUBVOXEL_MESH_MODE], sg.max_instances);
    uint* items = subvoxel_mode_items();

    uint base_item = group_id.x * SUBVOXEL_PROXIES_PER_GROUP;
    if (base_item >= item_count) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    uint box_count = min(SUBVOXEL_PROXIES_PER_GROUP, item_count - base_item);
    SetMeshOutputCounts(box_count * 8u, box_count * 12u);

    for (uint box_idx = local_id.x; box_idx < box_count; box_idx += 32u) {
        uint instance_index = items[base_item + box_idx];
        [unroll]
        for (uint corner = 0u; corner < 8u; corner++) {
            verts[box_idx * 8u + corner] = subvoxel_box_vertex(instance_index, corner);
        }
        [unroll]
        for (uint triangle_index = 0u; triangle_index < 12u; triangle_index++) {
            tris[box_idx * 12u + triangle_index] = SUBVOXEL_BOX_TRIS[triangle_index] + box_idx * 8u;
        }
    }
}

[shader("vertex")]
SubvoxelVertex subvoxel_shape_vertex(uint vertex_index : SV_VulkanVertexID) {
    uint box_vertex = vertex_index % SUBVOXEL_BOX_VERTICES;
    return subvoxel_box_vertex(
        subvoxel_mode_items()[vertex_index / SUBVOXEL_BOX_VERTICES],
        SUBVOXEL_BOX_TRIS[box_vertex / 3u][box_vertex % 3u]);
}

[shader("fragment")]
SubvoxelGBufferOutput shade_subvoxel_opaque_outside(
    SubvoxelVertex input,
    out float out_depth : SV_DepthLessEqual
) {
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    SubvoxelRenderInstance inst = ((SubvoxelRenderInstance*)sg.instances_address)[input.instance_index];
    SubvoxelSlotGpu* slot = ((SubvoxelSlotGpu*)sg.shape_slots_address) + inst.shape_slot;

    float3 ray_origin = push_constants.camera_position;
    float3 ray_dir = normalize(input.world_position - ray_origin);
    float t_best = 1e6;
    float3 hit_normal;
    float3 hit_color;
    if (!subvoxel_dda_opaque(
        slot,
        inst.world_voxel,
        inst.rotation_and_meta & 3u,
        ray_origin,
        ray_dir,
        0.0,
        t_best,
        hit_normal,
        hit_color,
        false
    )) {
        discard;
    }

    float3 hit_world = ray_origin + ray_dir * t_best;
    float4 clip = mul(push_constants.view_projection_matrix, float4(hit_world, 1.0));
    float hit_depth = saturate(clip.z / clip.w);
    out_depth = min(hit_depth, input.clip_position.z);

    BlockDefinition def = global_block_registry[inst.block_id];
    float roughness = clamp(def.base_roughness > 0.0 ? def.base_roughness : 0.85, PBR_MIN_ROUGHNESS, 1.0);

    SubvoxelGBufferOutput output;
    output.guide_normal_block = pack_guide_normal_block(hit_normal, inst.block_id);
    output.albedo_roughness = float4(hit_color, roughness);
    return output;
}

[shader("fragment")]
SubvoxelGBufferOutput shade_subvoxel_opaque_inside(
    SubvoxelVertex input,
    out float out_depth : SV_Depth
) {
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    SubvoxelRenderInstance inst = ((SubvoxelRenderInstance*)sg.instances_address)[input.instance_index];
    SubvoxelSlotGpu* slot = ((SubvoxelSlotGpu*)sg.shape_slots_address) + inst.shape_slot;

    float3 ray_origin = push_constants.camera_position;
    float3 ray_dir = normalize(input.world_position - ray_origin);
    float t_best = 1e6;
    float3 hit_normal;
    float3 hit_color;
    if (!subvoxel_dda_opaque(
        slot,
        inst.world_voxel,
        inst.rotation_and_meta & 3u,
        ray_origin,
        ray_dir,
        0.0,
        t_best,
        hit_normal,
        hit_color,
        false
    )) {
        discard;
    }

    float3 hit_world = ray_origin + ray_dir * t_best;
    float4 clip = mul(push_constants.view_projection_matrix, float4(hit_world, 1.0));
    out_depth = saturate(clip.z / clip.w);

    BlockDefinition def = global_block_registry[inst.block_id];
    float roughness = clamp(def.base_roughness > 0.0 ? def.base_roughness : 0.85, PBR_MIN_ROUGHNESS, 1.0);

    SubvoxelGBufferOutput output;
    output.guide_normal_block = pack_guide_normal_block(hit_normal, inst.block_id);
    output.albedo_roughness = float4(hit_color, roughness);
    return output;
}

[shader("fragment")]
SubvoxelWboitOutput shade_subvoxel_translucent(SubvoxelVertex input) {
    SubvoxelGlobals* sg = subvoxel_globals_ptr();
    SubvoxelRenderInstance inst = ((SubvoxelRenderInstance*)sg.instances_address)[input.instance_index];
    SubvoxelSlotGpu* slot = ((SubvoxelSlotGpu*)sg.shape_slots_address) + inst.shape_slot;

    float3 ray_origin = push_constants.camera_position;
    float3 ray_dir = normalize(input.world_position - ray_origin);

    int2 pixel = int2(input.clip_position.xy);
    float scene_depth = depth_image.Load(int3(pixel, 0));
    float t_limit = 1e6;
    if (scene_depth > 0.0) {
        float3 scene_world = reconstruct_world_position(
            pixel,
            scene_depth,
            rt_globals.viewport_and_flags.xy,
            rt_globals.inv_view_projection_matrix
        );
        t_limit = length(scene_world - ray_origin);
    }

    float3 accum_color;
    float accum_alpha;
    float3 first_hit_normal;
    float first_hit_t;
    if (!subvoxel_dda_translucent_accumulate(
        slot,
        inst.world_voxel,
        inst.rotation_and_meta & 3u,
        ray_origin,
        ray_dir,
        0.0,
        t_limit,
        accum_color,
        accum_alpha,
        first_hit_normal,
        first_hit_t
    )) {
        discard;
    }
    if (accum_alpha < 0.01) discard;

    float3 avg_color = accum_color / max(accum_alpha, 1e-4);
    float3 hit_world = ray_origin + ray_dir * first_hit_t;
    BlockDefinition def = global_block_registry[inst.block_id];
    float roughness = clamp(def.base_roughness > 0.0 ? def.base_roughness : 0.65, PBR_MIN_ROUGHNESS, 1.0);
    float metallic = saturate(def.base_metallic);
    float3 shaded_color;
    float effective_alpha;
    shade_translucent_surface(
        hit_world,
        first_hit_normal,
        avg_color,
        accum_alpha,
        1.0,
        roughness,
        metallic,
        inst.block_id,
        shaded_color,
        effective_alpha
    );

    if (light_globals.counts.y == 0u) {
        shaded_color = apply_atmospheric_fog(
            shaded_color,
            atmospheric_fog(hit_world, sky_exposure_at_surface(hit_world, first_hit_normal)));
    }

    float weight = wboit_weight(first_hit_t, effective_alpha);
    SubvoxelWboitOutput output;
    output.accum = float4(shaded_color * effective_alpha * weight, effective_alpha * weight);
    output.reveal = effective_alpha;
    return output;
}
