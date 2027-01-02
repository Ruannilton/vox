import common;
import lighting;
import rt;
import lib.surface_cache_common;
import lib.sky;
import lib.distance_fog;
import lib.atmospheric_fog;
import lib.biome_tint;
import lib.texture_animation;
import lib.wind;
import lib.foliage;
import lib.clouds_common;

[[vk::constant_id(0)]] const uint MESH_PASS_PHASE = 0u;
[[vk::constant_id(1)]] const uint COMPOSITE_SPEC_VARIANT = 2u;
[[vk::constant_id(2)]] const uint MESH_PASS_TRANSLUCENT = 0u;

groupshared uint shared_item_offsets[BRICKS_PER_CHUNK];
groupshared uint shared_surviving_bricks[32];
groupshared uint shared_chunk_item_total;
groupshared uint shared_chunk_item_base;
groupshared uint shared_chunk_rejected;
groupshared uint shared_brick_solidity[7];
groupshared uint shared_material_planes[MATERIAL_PLANE_COUNT_MAXIMUM];
groupshared uint shared_occupancy_word;
groupshared uint shared_plane_count;
groupshared uint shared_palette_size;
groupshared uint shared_wave_vertex_totals[4];
groupshared uint shared_wave_triangle_totals[4];
groupshared uint shared_total_vertices;
groupshared uint shared_total_triangles;
groupshared uint shared_has_translucent;

static const float3 FAST_CUBE_FACE_CORNERS[24] = {
    float3(1.0, 0.0, 0.0), float3(1.0, 0.0, 1.0), float3(1.0, 1.0, 1.0), float3(1.0, 1.0, 0.0),
    float3(0.0, 0.0, 0.0), float3(0.0, 0.0, 1.0), float3(0.0, 1.0, 1.0), float3(0.0, 1.0, 0.0),
    float3(0.0, 1.0, 1.0), float3(1.0, 1.0, 1.0), float3(1.0, 1.0, 0.0), float3(0.0, 1.0, 0.0),
    float3(0.0, 0.0, 0.0), float3(1.0, 0.0, 0.0), float3(1.0, 0.0, 1.0), float3(0.0, 0.0, 1.0),
    float3(0.0, 0.0, 1.0), float3(1.0, 0.0, 1.0), float3(1.0, 1.0, 1.0), float3(0.0, 1.0, 1.0),
    float3(0.0, 0.0, 0.0), float3(0.0, 1.0, 0.0), float3(1.0, 0.0, 0.0), float3(1.0, 1.0, 0.0),
};

static const float2 FAST_CUBE_FACE_UVS[24] = {
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0),
    float2(0.0, 0.0), float2(0.0, 1.0), float2(1.0, 0.0), float2(1.0, 1.0),
};

static const uint3 FAST_CUBE_FACE_TRIS[12] = {
    uint3(0u, 2u, 1u), uint3(0u, 3u, 2u),
    uint3(0u, 1u, 2u), uint3(0u, 2u, 3u),
    uint3(0u, 1u, 2u), uint3(0u, 2u, 3u),
    uint3(0u, 1u, 2u), uint3(0u, 2u, 3u),
    uint3(0u, 1u, 2u), uint3(0u, 2u, 3u),
    uint3(0u, 1u, 3u), uint3(0u, 3u, 2u),
};

static const uint LOD_BAYER4X4[16] = {
    0u, 8u, 2u, 10u,
    12u, 4u, 14u, 6u,
    3u, 11u, 1u, 9u,
    15u, 7u, 13u, 5u,
};

static const float CLOUD_UPSAMPLE_DEPTH_SHARPNESS = 24.0;

struct AlbedoGradients {
    float2 uv_ddx;
    float2 uv_ddy;
    float3 world_pos_ddx;
    float3 world_pos_ddy;
};

struct GBufferOutput {
    uint   guide_normal_block : SV_Target0;
    float4 albedo_roughness   : SV_Target1;
};

struct WboitOutput {
    float4 accum  : SV_Target0;
    float  reveal : SV_Target1;
};

struct CompositeVertexOutput {
    float4 clip_position : SV_Position;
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

float3 face_normal_from_derivatives(float3 world_pos_ddx, float3 world_pos_ddy, float3 world_position) {
    float3 normal = normalize(cross(world_pos_ddx, world_pos_ddy));
    float3 view_dir = normalize(push_constants.camera_position - world_position);
    return dot(normal, view_dir) < 0.0 ? -normal : normal;
}

uint mesh_face_index(MeshVertex input, float3 normal) {
    uint encoded_face = (input.transition >> TRANSITION_FACE_SHIFT) & 7u;
    if (encoded_face != 0u) return encoded_face - 1u;
    float3 abs_normal = abs(normal);
    if (abs_normal.y >= abs_normal.x && abs_normal.y >= abs_normal.z) return normal.y > 0.0 ? 2u : 3u;
    if (abs_normal.x >= abs_normal.z) return normal.x > 0.0 ? 0u : 1u;
    return normal.z > 0.0 ? 4u : 5u;
}

float4 fetch_texture_layer(MeshVertex input, uint texture_layer, float3 normal, AlbedoGradients gradients) {
    return input.uv.x >= 0.0
        ? block_albedo_textures.SampleGrad(float3(input.uv, float(texture_layer)), gradients.uv_ddx, gradients.uv_ddy)
        : sample_triplanar_albedo(input.world_position, normal, texture_layer, gradients);
}

float4 fetch_texture_face(MeshVertex input, uint packed_face, float3 normal, AlbedoGradients gradients) {
    if (!texture_face_is_animated(packed_face)) {
        return fetch_texture_layer(input, packed_face, normal, gradients);
    }
    TextureFaceFrame frame = texture_face_frame(packed_face, light_globals.wind_and_time.w);
    float4 albedo = fetch_texture_layer(input, frame.layer, normal, gradients);
    if (frame.blend <= 0.0) return albedo;
    return lerp(albedo, fetch_texture_layer(input, frame.next_layer, normal, gradients), frame.blend);
}

float4 unpack_rgba8(uint packed_color) {
    return float4(
        float(packed_color & 0xFFu),
        float((packed_color >> 8u) & 0xFFu),
        float((packed_color >> 16u) & 0xFFu),
        float((packed_color >> 24u) & 0xFFu)
    ) / 255.0;
}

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

float resolve_roughness(MeshVertex input, BlockDefinition block_definition, float3 normal, AlbedoGradients gradients) {
    float base_roughness = block_definition.base_roughness > 0.0 ? block_definition.base_roughness : 0.85;
    if (block_definition.pbr_texture_index != 0u) {
        uint pbr_layer = block_definition.pbr_texture_index;
        float4 pbr_sample;
        if (input.uv.x >= 0.0) {
            pbr_sample = block_pbr_textures.SampleGrad(float3(input.uv, float(pbr_layer)), gradients.uv_ddx, gradients.uv_ddy);
        } else {
            float3 blend_weights = abs(normal);
            blend_weights = blend_weights / (blend_weights.x + blend_weights.y + blend_weights.z);
            float4 x_proj = block_pbr_textures.SampleGrad(float3(input.world_position.zy, float(pbr_layer)), gradients.world_pos_ddx.zy, gradients.world_pos_ddy.zy);
            float4 y_proj = block_pbr_textures.SampleGrad(float3(input.world_position.xz, float(pbr_layer)), gradients.world_pos_ddx.xz, gradients.world_pos_ddy.xz);
            float4 z_proj = block_pbr_textures.SampleGrad(float3(input.world_position.xy, float(pbr_layer)), gradients.world_pos_ddx.xy, gradients.world_pos_ddy.xy);
            pbr_sample = x_proj * blend_weights.x + y_proj * blend_weights.y + z_proj * blend_weights.z;
        }
        base_roughness *= pbr_sample.g;
    }
    return clamp(base_roughness, PBR_MIN_ROUGHNESS, 1.0);
}

float4 resolve_albedo(MeshVertex input, BlockDefinition block_definition, float3 normal, AlbedoGradients gradients) {
    uint face_index = mesh_face_index(input, normal);
    float4 albedo = (input.color != 0u)
        ? unpack_rgba8(input.color)
        : fetch_texture_face(input, block_definition.albedo_faces[face_index], normal, gradients);
    uint tint_kind = biome_tint_kind(block_definition, face_index);
    if (tint_kind == 0u) return albedo;
    bool is_side_face = ((BIOME_TINT_SIDE_FACES >> face_index) & 1u) != 0u;
    float mask = block_definition.biome_tint_mask != 0u && is_side_face && input.color == 0u
        ? fetch_texture_layer(input, block_definition.biome_tint_mask - 1u, normal, gradients).r
        : 1.0;
    return float4(biome_tinted_albedo(albedo.rgb, input.world_position.xz, tint_kind, mask), albedo.a);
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
    float3 chunk_sway = wind_sway_margin(chunk_min, float3(CHUNK_SIZE)) + FOLIAGE_OVERHANG;
    if (aabb_outside_frustum(chunk_min - chunk_sway, chunk_min + float3(CHUNK_SIZE) + chunk_sway, frustum_planes)) {
        return;
    }

    if ((chunk_headers[chunk.storage_slot_index].flags & CHUNK_FLAG_EMPTY) != 0u) {
        return;
    }

    uint* rejected_chunks = hiz_rejected_full_chunks_ptr();
    bool hiz_active = hiz_is_active();
    if (hiz_active && aabb_occluded_by_hiz(chunk_min - chunk_sway, chunk_min + float3(CHUNK_SIZE) + chunk_sway, hiz_globals.prev_view_projection)) {
        if (thread == 0u) {
            uint rejected_position = 0u;
            InterlockedAdd(rejected_chunks[0u], 1u, rejected_position);
            if (rejected_position < push_constants.visible_chunk_capacity) {
                rejected_chunks[HIZ_REJECTED_STATE_WORDS + rejected_position] = visible_index;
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
    uint* rejected_bricks = hiz_rejected_full_bricks_ptr();
    uint max_bricks = work_item_capacity();
    uint step_count = BRICKS_PER_CHUNK / 128u;

    for (uint step = 0u; step < step_count; step++) {
        uint brick_index = thread + step * 128u;
        uint occupancy_word = occupancy_pool[occupancy_base + brick_index];

        uint item_count = 0u;
        int3 brick_coord = brick_coordinate_from_index(brick_index);
        float3 brick_min = float3(chunk.chunk_world_origin + brick_coord * BRICK_SIZE);
        float3 brick_sway = wind_sway_margin(brick_min, float3(BRICK_SIZE))
            + foliage_brick_margin(occupancy_word, occupancy_pool[occupancy_base + OPAQUE_WORD_BASE + brick_index]);
        if (occupancy_word != 0u && !aabb_outside_frustum(brick_min - brick_sway, brick_min + float3(BRICK_SIZE) + brick_sway, frustum_planes)) {
            bool rejected_by_hiz = false;
            if (hiz_active && aabb_occluded_by_hiz(brick_min - brick_sway, brick_min + float3(BRICK_SIZE) + brick_sway, hiz_globals.prev_view_projection)) {
                uint rejected_position = 0u;
                InterlockedAdd(rejected_bricks[0u], 1u, rejected_position);
                if (rejected_position < max_bricks) {
                    rejected_bricks[HIZ_REJECTED_STATE_WORDS + rejected_position] =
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
    uint* rejected_chunks_ptr = hiz_rejected_full_chunks_ptr();
    uint* rejected_bricks_ptr = hiz_rejected_full_bricks_ptr();
    uint max_bricks = work_item_capacity();

    uint phase1_count = min(work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], max_bricks);
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD]     = phase1_count;
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 1] = 1u;
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 2] = 1u;

    rejected_bricks_ptr[5u] = phase1_count;

    uint rejected_chunks = min(rejected_chunks_ptr[0u], push_constants.visible_chunk_capacity);
    rejected_chunks_ptr[HIZ_REJECTED_INDIRECT_X_WORD]     = rejected_chunks;
    rejected_chunks_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 1] = 1u;
    rejected_chunks_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 2] = 1u;

    uint rejected_bricks = min(rejected_bricks_ptr[0u], max_bricks);
    rejected_bricks_ptr[HIZ_REJECTED_INDIRECT_X_WORD]     = (rejected_bricks + 63u) >> 6u;
    rejected_bricks_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 1] = 1u;
    rejected_bricks_ptr[HIZ_REJECTED_INDIRECT_X_WORD + 2] = 1u;
}

[shader("compute")]
[numthreads(128, 1, 1)]
void build_work_queue_p2_chunks(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint thread = local_id.x;
    uint* rejected_chunks = hiz_rejected_full_chunks_ptr();
    uint visible_index = rejected_chunks[HIZ_REJECTED_STATE_WORDS + group_id.x];
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];

    float3 chunk_min = float3(chunk.chunk_world_origin);
    float3 chunk_sway = wind_sway_margin(chunk_min, float3(CHUNK_SIZE)) + FOLIAGE_OVERHANG;
    if (aabb_occluded_by_hiz(chunk_min - chunk_sway, chunk_min + float3(CHUNK_SIZE) + chunk_sway, push_constants.view_projection_matrix)) {
        return;
    }

    if (thread < 32u) {
        shared_surviving_bricks[thread] = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    uint occupancy_base = chunk.storage_slot_index * OCCUPANCY_WORDS_PER_CHUNK;
    uint queue_base = work_queue_base_words();
    uint max_bricks = work_item_capacity();
    uint step_count = BRICKS_PER_CHUNK / 128u;

    for (uint step = 0u; step < step_count; step++) {
        uint brick_index = thread + step * 128u;
        uint occupancy_word = occupancy_pool[occupancy_base + brick_index];

        uint item_count = 0u;
        int3 brick_coord = brick_coordinate_from_index(brick_index);
        float3 brick_min = float3(chunk.chunk_world_origin + brick_coord * BRICK_SIZE);
        float3 brick_sway = wind_sway_margin(brick_min, float3(BRICK_SIZE))
            + foliage_brick_margin(occupancy_word, occupancy_pool[occupancy_base + OPAQUE_WORD_BASE + brick_index]);
        if (occupancy_word != 0u
            && !aabb_outside_frustum(brick_min - brick_sway, brick_min + float3(BRICK_SIZE) + brick_sway, frustum_planes)
            && !aabb_occluded_by_hiz(brick_min - brick_sway, brick_min + float3(BRICK_SIZE) + brick_sway, push_constants.view_projection_matrix)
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
    uint max_bricks = work_item_capacity();
    uint* rejected_bricks = hiz_rejected_full_bricks_ptr();
    uint rejected_count = min(rejected_bricks[0u], max_bricks);
    if (rejected_index >= rejected_count) {
        return;
    }

    uint packed_brick = rejected_bricks[HIZ_REJECTED_STATE_WORDS + rejected_index];
    uint visible_index = packed_brick & 0xFFFFu;
    uint brick_index = (packed_brick >> 16u) & 1023u;
    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];

    int3 brick_coord = brick_coordinate_from_index(brick_index);
    float3 brick_min = float3(chunk.chunk_world_origin + brick_coord * BRICK_SIZE);
    uint occupancy_base = chunk.storage_slot_index * OCCUPANCY_WORDS_PER_CHUNK;
    uint occupancy_word = occupancy_pool[occupancy_base + brick_index];
    float3 brick_sway = wind_sway_margin(brick_min, float3(BRICK_SIZE))
        + foliage_brick_margin(occupancy_word, occupancy_pool[occupancy_base + OPAQUE_WORD_BASE + brick_index]);
    if (aabb_occluded_by_hiz(brick_min - brick_sway, brick_min + float3(BRICK_SIZE) + brick_sway, push_constants.view_projection_matrix)) {
        return;
    }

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
    uint* rejected_bricks = hiz_rejected_full_bricks_ptr();
    uint max_bricks = work_item_capacity();

    uint total_count = min(work_queue[queue_base + WORK_QUEUE_APPEND_COUNT_WORD], max_bricks);
    uint phase1_count = rejected_bricks[5u];
    uint phase2_count = total_count > phase1_count ? (total_count - phase1_count) : 0u;

    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD]     = total_count;
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 1] = 1u;
    work_queue[queue_base + WORK_QUEUE_INDIRECT_X_WORD + 2] = 1u;

    work_queue[queue_base + HIZ_P2_INDIRECT_X_WORD]     = phase2_count;
    work_queue[queue_base + HIZ_P2_INDIRECT_X_WORD + 1] = 1u;
    work_queue[queue_base + HIZ_P2_INDIRECT_X_WORD + 2] = 1u;
}

uint compute_visible_face_mask_cached(uint voxel_slot, int3 local_in_brick, float3 voxel_min_world, float3 camera_position) {
    uint face_mask = 0u;
    bool solid_pos_x = (((local_in_brick.x < 3 ? (shared_brick_solidity[0] >> (voxel_slot + 1u)) : (shared_brick_solidity[1] >> (voxel_slot - 3u))) & 1u) != 0u);
    if (!solid_pos_x && camera_position.x > voxel_min_world.x + 1.0) face_mask |= 1u << 0u;

    bool solid_neg_x = (((local_in_brick.x > 0 ? (shared_brick_solidity[0] >> (voxel_slot - 1u)) : (shared_brick_solidity[2] >> (voxel_slot + 3u))) & 1u) != 0u);
    if (!solid_neg_x && camera_position.x < voxel_min_world.x) face_mask |= 1u << 1u;

    bool solid_pos_y = (((local_in_brick.y < 1 ? (shared_brick_solidity[0] >> (voxel_slot + 16u)) : (shared_brick_solidity[3] >> (voxel_slot - 16u))) & 1u) != 0u);
    if (!solid_pos_y && camera_position.y > voxel_min_world.y + 1.0) face_mask |= 1u << 2u;

    bool solid_neg_y = (((local_in_brick.y > 0 ? (shared_brick_solidity[0] >> (voxel_slot - 16u)) : (shared_brick_solidity[4] >> (voxel_slot + 16u))) & 1u) != 0u);
    if (!solid_neg_y && camera_position.y < voxel_min_world.y) face_mask |= 1u << 3u;

    bool solid_pos_z = (((local_in_brick.z < 3 ? (shared_brick_solidity[0] >> (voxel_slot + 4u)) : (shared_brick_solidity[5] >> (voxel_slot - 12u))) & 1u) != 0u);
    if (!solid_pos_z && camera_position.z > voxel_min_world.z + 1.0) face_mask |= 1u << 4u;

    bool solid_neg_z = (((local_in_brick.z > 0 ? (shared_brick_solidity[0] >> (voxel_slot - 4u)) : (shared_brick_solidity[6] >> (voxel_slot + 12u))) & 1u) != 0u);
    if (!solid_neg_z && camera_position.z < voxel_min_world.z) face_mask |= 1u << 5u;

    return face_mask;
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
    uint base_item = (MESH_PASS_PHASE == 0u) ? 0u : hiz_rejected_full_bricks_ptr()[5u];
    uint item             = work_queue[work_queue_base_words() + WORK_QUEUE_STATE_WORDS + base_item + group_id.x];
    uint visible_index    = item & 0xFFFFu;
    uint brick_idx        = (item >> 16u) & 1023u;
    uint part             = (item >> 26u) & 3u;
    uint subdivision_log2 = (item >> 28u) & 3u;

    VisibleChunk chunk = visible_chunks[push_constants.visible_chunk_offset + visible_index];
    uint slot = chunk.storage_slot_index;
    int3 brick_coord = brick_coordinate_from_index(brick_idx);

    if (local_id.x == 0u) {
        shared_occupancy_word = occupancy_pool[slot * OCCUPANCY_WORDS_PER_CHUNK + brick_idx];
        shared_plane_count = chunk_headers[slot].plane_count;
        shared_palette_size = chunk_headers[slot].palette_size;
        shared_brick_solidity[0] = read_brick_solidity(slot, brick_coord);
        shared_has_translucent = 0u;
    } else if (local_id.x < 7u) {
        shared_brick_solidity[local_id.x] = read_brick_solidity_b2(
            slot,
            brick_coord + FACE_NORMALS[local_id.x - 1u],
            chunk.neighbor_slots);
    }
    if (local_id.x < MATERIAL_PLANE_COUNT_MAXIMUM) {
        uint plane_count_local = chunk_headers[slot].plane_count;
        shared_material_planes[local_id.x] = (local_id.x < plane_count_local)
            ? material_plane_pool[slot * MATERIAL_WORDS_PER_CHUNK + local_id.x * BRICKS_PER_CHUNK + brick_idx]
            : 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    if (MESH_PASS_TRANSLUCENT != 0u) {
        for (uint palette_idx = local_id.x; palette_idx < shared_palette_size; palette_idx += 32u) {
            uint candidate_block_id = chunk_headers[slot].palette[palette_idx];
            if ((global_block_registry[candidate_block_id].flags & BLOCK_DEFINITION_FLAG_TRANSLUCENT) != 0u) {
                InterlockedOr(shared_has_translucent, 1u);
            }
        }
        GroupMemoryBarrierWithGroupSync();
        if (shared_has_translucent == 0u) {
            SetMeshOutputCounts(0u, 0u);
            return;
        }
    }

    uint voxels_in_group  = VOXELS_PER_BRICK >> subdivision_log2;
    bool active           = local_id.x < voxels_in_group;
    uint voxel_slot       = part * voxels_in_group + min(local_id.x, voxels_in_group - 1u);
    int3 local_in_brick   = local_coordinate_from_bit_index(voxel_slot);
    int3 voxel_coord      = brick_coord * BRICK_SIZE + local_in_brick;
    float3 voxel_min_world = float3(chunk.chunk_world_origin + voxel_coord);

    uint vertex_count = 0u;
    uint triangle_count = 0u;
    uint face_mask = 0u;
    MeshTemplate mesh_template = {};
    BlockDefinition block_definition = {};
    uint block_id = 0u;
    bool is_fast_cube = false;
    float tuft_scale = 0.0;

    if (active && (((shared_occupancy_word >> voxel_slot) & 1u) != 0u)) {
        uint palette_index = 0u;
        uint plane_count = shared_plane_count;
        for (uint plane = 0u; plane < plane_count; plane++) {
            palette_index |= ((shared_material_planes[plane] >> voxel_slot) & 1u) << plane;
        }
        block_id = chunk_headers[slot].palette[min(palette_index, max(shared_palette_size, 1u) - 1u)];
        block_definition = global_block_registry[block_id];
        bool is_translucent = (block_definition.flags & BLOCK_DEFINITION_FLAG_TRANSLUCENT) != 0u;
        bool matches_pass = (MESH_PASS_TRANSLUCENT != 0u) ? is_translucent : !is_translucent;
        mesh_template = mesh_templates[block_definition.mesh_template_index];

        if (matches_pass && mesh_template.triangle_count > 0u) {
            if ((mesh_template.flags & TEMPLATE_FLAG_HAS_FLUSH_FACES) != 0u) {
                if ((block_definition.flags & (BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES | BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK)) != 0u) {
                    face_mask = compute_visible_face_mask(
                        slot,
                        voxel_coord,
                        chunk.chunk_world_origin,
                        push_constants.camera_position,
                        chunk.neighbor_slots,
                        block_id,
                        block_definition.flags);
                } else {
                    face_mask = compute_visible_face_mask_cached(
                        voxel_slot,
                        local_in_brick,
                        voxel_min_world,
                        push_constants.camera_position);
                }
            }

            is_fast_cube = (mesh_template.flags & TEMPLATE_FLAG_FULL_CUBE) != 0u
                && (mesh_template.flags & TEMPLATE_FLAG_VMESH) == 0u
                && (block_definition.rotation & 3u) == 0u;

            if (is_fast_cube) {
                uint visible_faces = uint(countbits(face_mask));
                if (block_has_tufts(block_definition)) tuft_scale = foliage_tuft_scale(voxel_min_world);
                uint quads_per_face = tuft_scale > 0.0 ? 2u : 1u;
                vertex_count = visible_faces * 4u * quads_per_face;
                triangle_count = visible_faces * 2u * quads_per_face;
            } else {
                for (uint triangle_index = 0u; triangle_index < mesh_template.triangle_count; triangle_index++) {
                    uint packed_triangle = template_triangles[mesh_template.triangle_offset + triangle_index];
                    if (triangle_survives_culling(packed_triangle, block_definition.rotation, face_mask)) {
                        triangle_count++;
                    }
                }
                if (triangle_count > 0u) vertex_count = mesh_template.vertex_count;
            }
        }
    }

    uint wave_lane_count = WaveGetLaneCount();
    uint first_vertex = WavePrefixSum(vertex_count);
    uint first_triangle = WavePrefixSum(triangle_count);
    uint wave_vertex_total = WaveActiveSum(vertex_count);
    uint wave_triangle_total = WaveActiveSum(triangle_count);
    uint total_vertices = wave_vertex_total;
    uint total_triangles = wave_triangle_total;

    if (wave_lane_count < VOXELS_PER_BRICK) {
        uint wave_index = local_id.x / wave_lane_count;
        uint wave_count = (VOXELS_PER_BRICK + wave_lane_count - 1u) / wave_lane_count;
        if (WaveIsFirstLane()) {
            shared_wave_vertex_totals[wave_index] = wave_vertex_total;
            shared_wave_triangle_totals[wave_index] = wave_triangle_total;
        }
        GroupMemoryBarrierWithGroupSync();
        if (local_id.x == 0u) {
            uint v_acc = 0u;
            uint t_acc = 0u;
            for (uint w = 0u; w < wave_count; w++) {
                uint wv = shared_wave_vertex_totals[w];
                uint wt = shared_wave_triangle_totals[w];
                shared_wave_vertex_totals[w] = v_acc;
                shared_wave_triangle_totals[w] = t_acc;
                v_acc += wv;
                t_acc += wt;
            }
            shared_total_vertices = v_acc;
            shared_total_triangles = t_acc;
        }
        GroupMemoryBarrierWithGroupSync();
        first_vertex += shared_wave_vertex_totals[wave_index];
        first_triangle += shared_wave_triangle_totals[wave_index];
        total_vertices = shared_total_vertices;
        total_triangles = shared_total_triangles;
    }

    SetMeshOutputCounts(total_vertices, total_triangles);

    if (!active || vertex_count == 0u) return;

    bool has_uvs = mesh_template.uv_offset != NO_TEMPLATE_UV_OFFSET;
    uint chunk_transition = (chunk.transition_flags & 3u) | ((chunk.transition_param & 0xFFu) << 8u);

    bool encode_geometric_face = (block_definition.flags & BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES) != 0u
        || (MESH_PASS_TRANSLUCENT != 0u);

    int3 world_voxel = chunk.chunk_world_origin + voxel_coord;

    if (is_fast_cube) {
        uint quads_per_face = tuft_scale > 0.0 ? 2u : 1u;
        uint vertex_cursor = first_vertex;
        uint triangle_cursor = first_triangle;
        uint remaining_faces = face_mask;
        while (remaining_faces != 0u) {
            uint face_index = firstbitlow(remaining_faces);
            remaining_faces &= ~(1u << face_index);
            uint corner_base = face_index * 4u;
            uint face_transition_bits = encode_geometric_face || block_has_tufts(block_definition)
                ? ((face_index + 1u) << TRANSITION_FACE_SHIFT)
                : 0u;
            for (uint quad_index = 0u; quad_index < quads_per_face; quad_index++) {
                bool is_tuft = quad_index == 1u;
                [unroll]
                for (uint c = 0u; c < 4u; c++) {
                    float2 corner_uv = FAST_CUBE_FACE_UVS[corner_base + c];
                    float3 local_position = is_tuft
                        ? foliage_tuft_corner(world_voxel, face_index, corner_uv, tuft_scale)
                        : FAST_CUBE_FACE_CORNERS[corner_base + c];
                    float2 foliage_uv = is_tuft
                        ? foliage_tuft_uv(world_voxel, face_index, corner_uv)
                        : foliage_inner_uv(block_definition, corner_uv);
                    MeshVertex vertex;
                    vertex.world_position = voxel_min_world + local_position;
                    float3 sway = wind_sway(block_definition.biome_tint, vertex.world_position, local_position.y);
                    vertex.clip_position = mul(push_constants.view_projection_matrix, float4(vertex.world_position + sway, 1.0));
                    vertex.block_id = block_id;
                    vertex.uv = has_uvs ? foliage_uv : float2(-1.0, -1.0);
                    vertex.color = 0u;
                    vertex.transition = chunk_transition | face_transition_bits
                        | (is_tuft ? 0u : pack_foliage_shade(tuft_scale));
                    verts[vertex_cursor + c] = vertex;
                }
                uint tri_base = face_index * 2u;
                tris[triangle_cursor + 0u] = FAST_CUBE_FACE_TRIS[tri_base + 0u] + vertex_cursor;
                tris[triangle_cursor + 1u] = FAST_CUBE_FACE_TRIS[tri_base + 1u] + vertex_cursor;
                vertex_cursor += 4u;
                triangle_cursor += 2u;
            }
        }
        return;
    }

    bool is_scattered = (block_definition.flags & BLOCK_DEFINITION_FLAG_FOLIAGE_SCATTER) != 0u;
    for (uint vertex_index = 0u; vertex_index < mesh_template.vertex_count; vertex_index++) {
        float3 local_position = template_vertices[mesh_template.vertex_offset + vertex_index].xyz;
        local_position = rotate_vertex_yaw(local_position, block_definition.rotation);
        if (is_scattered) local_position = foliage_scattered_position(local_position, world_voxel);

        MeshVertex vertex;
        vertex.world_position = voxel_min_world + local_position;
        float3 sway = wind_sway(block_definition.biome_tint, vertex.world_position, local_position.y);
        vertex.clip_position = mul(push_constants.view_projection_matrix, float4(vertex.world_position + sway, 1.0));
        vertex.block_id = block_id;
        vertex.uv = has_uvs ? template_uvs[mesh_template.uv_offset + vertex_index] : float2(-1.0, -1.0);
        vertex.color = template_colors[mesh_template.vertex_offset + vertex_index];
        vertex.transition = chunk_transition;
        verts[first_vertex + vertex_index] = vertex;
    }

    uint triangle_cursor = first_triangle;
    for (uint triangle_index = 0u; triangle_index < mesh_template.triangle_count; triangle_index++) {
        uint packed_triangle = template_triangles[mesh_template.triangle_offset + triangle_index];
        if (!triangle_survives_culling(packed_triangle, block_definition.rotation, face_mask)) continue;

        uint3 triangle_indices = uint3(packed_triangle & 0xFFu, (packed_triangle >> 8u) & 0xFFu, (packed_triangle >> 16u) & 0xFFu);
        tris[triangle_cursor++] = triangle_indices + first_vertex;
    }
}

[shader("fragment")]
GBufferOutput shade_voxel(MeshVertex input) {
    AlbedoGradients gradients = compute_albedo_gradients(input);
    float3 normal = face_normal_from_derivatives(gradients.world_pos_ddx, gradients.world_pos_ddy, input.world_position);
    lod_transition_discard(input);
    BlockDefinition block_definition = global_block_registry[input.block_id];
    float4 albedo = resolve_albedo(input, block_definition, normal, gradients);

    bool is_coarse_mesh = (input.transition & TRANSITION_COARSE_MESH_BIT) != 0u;
    if (!is_coarse_mesh && (block_definition.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) != 0u && albedo.a < 0.5) {
        discard;
    }

    GBufferOutput output;
    bool has_soft_light = !is_coarse_mesh && (block_definition.flags & BLOCK_DEFINITION_FLAG_FOLIAGE_SOFT_LIGHT) != 0u;
    float3 shading_normal = has_soft_light
        ? foliage_soft_normal((input.transition >> TRANSITION_FACE_SHIFT) & 7u, normal)
        : normal;
    output.guide_normal_block = pack_guide_normal_block(shading_normal, input.block_id);
    output.albedo_roughness = float4(albedo.rgb * foliage_shade(input.transition), resolve_roughness(input, block_definition, normal, gradients));
    return output;
}

[shader("fragment")]
WboitOutput shade_translucent(MeshVertex input) {
    AlbedoGradients gradients = compute_albedo_gradients(input);
    float3 normal = face_normal_from_derivatives(gradients.world_pos_ddx, gradients.world_pos_ddy, input.world_position);
    lod_transition_discard(input);
    BlockDefinition block_definition = global_block_registry[input.block_id];
    float4 albedo = resolve_albedo(input, block_definition, normal, gradients);
    float base_opacity = block_definition.base_opacity > 0.0 ? block_definition.base_opacity : 1.0;
    float surface_alpha = saturate(albedo.a * base_opacity);
    if (surface_alpha < 0.01) {
        discard;
    }

    float3 ray_vector = input.world_position - push_constants.camera_position;
    float view_distance = length(ray_vector);
    float3 ray_direction = ray_vector / max(view_distance, 1e-5);
    uint encoded_face = (input.transition >> TRANSITION_FACE_SHIFT) & 7u;
    float3 outward_normal = (encoded_face != 0u) ? float3(FACE_NORMALS[encoded_face - 1u]) : normal;
    bool is_entry_face = (encoded_face != 0u) ? (dot(outward_normal, ray_direction) < 0.0) : true;
    bool is_volumetric_cube = ((block_definition.flags & BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK) != 0u)
        && (encoded_face != 0u);

    float thickness = 1.0;
    float volume_alpha = surface_alpha;
    if (is_volumetric_cube) {
        float absorption_coefficient = translucent_absorption_coefficient(
            surface_alpha,
            block_definition.volume_absorption);
        float maximum_trace_distance = translucent_extinction_distance(absorption_coefficient);
        if (is_entry_face) {
            float traced_thickness = trace_same_block_thickness(
                input.world_position,
                outward_normal,
                ray_direction,
                input.block_id,
                maximum_trace_distance);
            thickness = max(traced_thickness, 1.0);
            volume_alpha = translucent_volumetric_alpha(
                surface_alpha,
                thickness,
                block_definition.volume_absorption);
        } else {
            uint camera_block_id = read_world_block_id(int3(floor(push_constants.camera_position)));
            if (camera_block_id == input.block_id) {
                thickness = max(min(view_distance, maximum_trace_distance), 1.0);
                volume_alpha = translucent_volumetric_alpha(
                    surface_alpha,
                    thickness,
                    block_definition.volume_absorption);
            } else {
                volume_alpha = surface_alpha * TRANSLUCENT_EXIT_FACE_ALPHA_SCALE;
            }
        }
    }

    float roughness = resolve_roughness(input, block_definition, normal, gradients);
    float metallic = saturate(block_definition.base_metallic);
    float3 shaded_color;
    float effective_alpha;
    shade_translucent_surface(
        input.world_position,
        normal,
        albedo.rgb,
        volume_alpha,
        thickness,
        roughness,
        metallic,
        input.block_id,
        shaded_color,
        effective_alpha);
    effective_alpha *= 1.0 - distance_fog_amount(view_distance);
    if (light_globals.counts.y == 0u) {
        shaded_color = apply_atmospheric_fog(
            shaded_color,
            atmospheric_fog(input.world_position, sky_exposure_at_surface(input.world_position, normal)));
    }

    float weight = wboit_weight(view_distance, effective_alpha);
    WboitOutput output;
    output.accum = float4(shaded_color * effective_alpha * weight, effective_alpha * weight);
    output.reveal = effective_alpha;
    return output;
}

[shader("vertex")]
CompositeVertexOutput composite_vertex(uint vertex_index : SV_VertexID) {
    float2 corner = float2(float((vertex_index << 1) & 2), float(vertex_index & 2));
    CompositeVertexOutput output;
    output.clip_position = float4(corner * 2.0 - 1.0, 0.0, 1.0);
    return output;
}

float3 aces_tonemap(float3 color) {
    float a = 2.51;
    float b = 0.03;
    float c = 2.43;
    float d = 0.59;
    float e = 0.14;
    return saturate((color * (a * color + b)) / (color * (c * color + d) + e));
}

bool camera_fluid_definition(out FluidDefinition definition) {
    definition = {};
    if (rt_globals.fluid_globals_address == 0ull) return false;
    FluidGlobals* fg = fluid_globals_ptr();
    if (fg.camera_fluid_state.x <= 0.5) return false;
    FluidDefinition* definitions = (FluidDefinition*)fg.fluid_definitions_address;
    definition = definitions[min(uint(fg.camera_fluid_state.x), max(fg.counts.w, 1u) - 1u)];
    return true;
}

float3 absorb_through_fluid(FluidDefinition definition, float3 color, float fluid_distance) {
    float3 transmittance = exp(-definition.absorption_rgb * (fluid_distance * 0.25));
    float3 scattering = definition.scattering_tint_and_alpha.rgb * light_globals.water_tint.rgb * light_globals.water_tint.w;
    return lerp(scattering, color, transmittance);
}

float submerged_sky_distance(int2 pixel) {
    float2 viewport_size = rt_globals.viewport_and_flags.xy;
    float3 ray_point = reconstruct_world_position(pixel, SUBMERGED_RAY_DEPTH, viewport_size, rt_globals.inv_view_projection_matrix);
    float3 ray_direction = normalize(ray_point - push_constants.camera_position);
    float sea_level = fluid_globals_ptr().camera_fluid_state.w;
    float surface_height = max(sea_level - push_constants.camera_position.y, SUBMERGED_MINIMUM_SURFACE_HEIGHT);
    return surface_height / max(ray_direction.y, 1e-3);
}

float3 resolve_translucent_layers(int2 pixel, float3 background_color) {
    float revealage = oit_reveal_image.Load(int3(pixel, 0));
    if (revealage >= 0.9995) return background_color;
    float4 accum = oit_accum_image.Load(int3(pixel, 0));
    float3 average_color = accum.rgb / max(accum.a, 1e-4);
    return lerp(average_color, background_color, saturate(revealage));
}

float cloud_sample_weight(int2 half_pixel, float depth) {
    int2 source_pixel = min(half_pixel * 2, int2(rt_globals.viewport_and_flags.xy) - 1);
    float source_depth = depth_image.Load(int3(source_pixel, 0));
    if (depth <= 0.0 || source_depth <= 0.0) return depth <= 0.0 && source_depth <= 0.0 ? 1.0 : 0.0;
    return exp(-abs(source_depth - depth) / max(source_depth, depth) * CLOUD_UPSAMPLE_DEPTH_SHARPNESS);
}

float4 upsampled_cloud(int2 pixel, float depth) {
    int2 base_pixel = pixel >> 1;
    int2 odd_offset = pixel & 1;
    int2 last_half_pixel = (int2(rt_globals.viewport_and_flags.xy) + 1) / 2 - 1;
    float4 accumulated = float4(0.0);
    float weight_sum = 0.0;
    [unroll]
    for (uint corner = 0u; corner < 4u; corner++) {
        int2 corner_offset = int2(int(corner & 1u), int(corner >> 1u));
        if (any(corner_offset > odd_offset)) continue;
        int2 half_pixel = min(base_pixel + corner_offset, last_half_pixel);
        float weight = cloud_sample_weight(half_pixel, depth);
        accumulated += cloud_image.Load(int3(half_pixel, 0)) * weight;
        weight_sum += weight;
    }
    return weight_sum > 1e-3 ? accumulated / weight_sum : cloud_image.Load(int3(min(base_pixel, last_half_pixel), 0));
}

float3 cover_with_cloud(float3 color, float4 cloud) {
    return color * (1.0 - cloud.a) + cloud.rgb;
}

float4 cloud_over_surface(int2 pixel, float depth, float3 world_position) {
    if (!clouds_are_drawn()) return float4(0.0);
    float base_height = light_globals.cloud_layer.x;
    float top_height = base_height + light_globals.cloud_layer.y;
    float camera_height = push_constants.camera_position.y;
    if (max(camera_height, world_position.y) < base_height || min(camera_height, world_position.y) > top_height) {
        return float4(0.0);
    }
    return upsampled_cloud(pixel, depth);
}

float3 layer_translucents_and_cloud(int2 pixel, float3 background, float4 cloud) {
    if (push_constants.camera_position.y < light_globals.cloud_layer.x) {
        return resolve_translucent_layers(pixel, cover_with_cloud(background, cloud));
    }
    return cover_with_cloud(resolve_translucent_layers(pixel, background), cloud);
}

[shader("fragment")]
float4 composite_image(CompositeVertexOutput input) : SV_Target {
    int2 pixel = int2(input.clip_position.xy);

    uint packed_guide = guide_normal_block_image.Load(int3(pixel, 0));
    uint block_id;
    float3 normal;
    unpack_guide_normal_block(packed_guide, normal, block_id);
    if (block_id == 0u) {
        FluidDefinition sky_fluid;
        bool camera_in_fluid = camera_fluid_definition(sky_fluid);
        float3 view_direction = view_ray_direction(pixel);
        float3 background = evaluate_sky_full(view_direction);
        if (light_globals.counts.y == 0u && !camera_in_fluid) {
            background = apply_atmospheric_fog(background, atmospheric_fog_on_sky(view_direction));
        }
        float4 cloud = clouds_are_drawn() ? upsampled_cloud(pixel, 0.0) : float4(0.0);
        background = layer_translucents_and_cloud(pixel, background, cloud);
        if (camera_in_fluid) {
            background = absorb_through_fluid(sky_fluid, background, submerged_sky_distance(pixel));
        }
        if (light_globals.counts.y == 0u) {
            background = aces_tonemap(background * sky_exposure_multiplier());
        }
        return float4(background, 1.0);
    }

    float depth = depth_image.Load(int3(pixel, 0));
    float2 viewport_size = rt_globals.viewport_and_flags.xy;
    float3 world_position = reconstruct_world_position(pixel, depth, viewport_size, rt_globals.inv_view_projection_matrix);
    float4 albedo_rough = albedo_roughness_image.Load(int3(pixel, 0));
    float3 albedo = albedo_rough.rgb;
    float roughness = clamp(albedo_rough.a, PBR_MIN_ROUGHNESS, 1.0);
    float metallic = is_dynamic_entity_guide(block_id)
        ? 0.0
        : saturate(global_block_registry[block_id & 0x7FFFFFFFu].base_metallic);

    float3 camera_delta = world_position - push_constants.camera_position;
    float camera_distance = length(camera_delta);
    float3 view_dir = -camera_delta / max(camera_distance, 1e-4);
    float sky_exposure = sky_exposure_at_surface(world_position, normal);
    int3 own_voxel = int3(0);
    bool own_voxel_computed = false;

    float3 final_color;
    if (COMPOSITE_SPEC_VARIANT == 0u) {
        float3 emission = is_dynamic_entity_guide(block_id)
            ? float3(0.0)
            : global_block_registry[block_id & 0x7FFFFFFFu].emission_color;
        final_color = light_globals.counts.y == 0u ? (albedo + emission) : float3(0.0);
    } else {
        uint flags = uint(rt_globals.viewport_and_flags.w);
        bool gi_enabled = (flags & 1u) != 0u;
        uint debug_view = (flags >> 1u) & 3u;

        float maximum_distance = rt_globals.gi_parameters.w;
        float rt_weight = 0.0;
        if (gi_enabled && maximum_distance > 0.0) {
            float fade_width = min(16.0, maximum_distance * 0.25);
            rt_weight = saturate((maximum_distance - camera_distance) / max(fade_width, 1e-3));
        }

        float ambient_weight = (gi_enabled && debug_view == 0u) ? (1.0 - rt_weight) : 1.0;
        float precomputed_sun_visibility = 0.0;
        bool use_precomputed_sun_shadow = (COMPOSITE_SPEC_VARIANT == 3u);
        if (use_precomputed_sun_shadow) {
            uint frame_index = uint(rt_globals.viewport_and_flags.z);
            bool pixel_traced = (((uint(pixel.x) ^ uint(pixel.y) ^ frame_index) & 1u) == 0u);
            if (pixel_traced) {
                precomputed_sun_visibility = history_b_image[int2(pixel.x >> 1, pixel.y)].x;
            } else {
                int viewport_w = int(rt_globals.viewport_and_flags.x);
                int viewport_h = int(rt_globals.viewport_and_flags.y);
                int2 offsets[4] = { int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1) };
                float w_sum = 0.0;
                float v_sum = 0.0;
                [unroll]
                for (int ti = 0; ti < 4; ti++) {
                    int2 tap = clamp(pixel + offsets[ti], int2(0, 0), int2(viewport_w - 1, viewport_h - 1));
                    float4 s = history_b_image[int2(tap.x >> 1, tap.y)];
                    if (s.a > 0.0) {
                        float w = exp(-abs(s.y - camera_distance) * 2.0);
                        v_sum += s.x * w;
                        w_sum += w;
                    }
                }
                precomputed_sun_visibility = w_sum > 1e-4 ? (v_sum / w_sum) : history_b_image[int2(pixel.x >> 1, pixel.y)].x;
            }
        }
        final_color = shade_surface_precomputed(
            world_position,
            normal,
            albedo,
            roughness,
            metallic,
            block_id,
            pixel,
            ambient_weight,
            COMPOSITE_SPEC_VARIANT == 2u,
            sky_exposure,
            camera_distance,
            view_dir,
            own_voxel,
            precomputed_sun_visibility,
            use_precomputed_sun_shadow);
        own_voxel_computed = (light_globals.counts.z & RENDER_FLAG_LIT) != 0u;

        float3 indirect_radiance = float3(0.0);
        bool sc_gi = gi_enabled
            && (light_globals.counts.z & RENDER_FLAG_GI_SURFACE_CACHE) != 0u
            && rt_globals.surface_cache_globals_address != 0ull;
        if (gi_enabled && (rt_weight > 0.0 || debug_view == 2u)) {
            if (sc_gi) {
                bool use_nearest = (light_globals.counts.z & RENDER_FLAG_SC_FILTER_NEAREST) != 0u;
                float4 sc_sample = is_dynamic_entity_guide(block_id)
                    ? sc_sample_mob(surface_cache_globals_ptr(), world_position, normal)
                    : sc_sample_world_surface(surface_cache_globals_ptr(), world_position, normal, block_id, use_nearest);
                float3 sky_ambient = lerp(
                    light_globals.sky_horizon.rgb,
                    light_globals.sky_zenith.rgb,
                    normal.y * 0.5 + 0.5)
                    * (0.45 * sky_exposure_ambient_factor(sky_exposure));
                float ao_sc = (!is_dynamic_entity_guide(block_id)
                        && (global_block_registry[block_id & 0x7FFFFFFFu].flags & BLOCK_DEFINITION_FLAG_SUBVOXEL) == 0u
                        && (light_globals.counts.z & RENDER_FLAG_VOXEL_AO) != 0u)
                    ? lerp(1.0, voxel_ao(world_position, normal), light_globals.params.y)
                    : 1.0;
                float3 chosen_gi = (sc_sample.a > 0.0) ? sc_sample.rgb : sky_ambient;
                indirect_radiance = chosen_gi * (ao_sc * rt_weight);
            } else {
                indirect_radiance = filtered_output_image[pixel].rgb * rt_weight;
            }
        }
        if (gi_enabled && debug_view != 1u) {
            float ndotv = max(dot(normal, view_dir), 1e-4);
            float3 f0 = lerp(float3(0.04), albedo, metallic);
            float3 fresnel_ibl = pbr_fresnel_schlick_roughness(ndotv, f0, roughness);
            float3 kd_ibl = (1.0 - fresnel_ibl) * (1.0 - metallic);
            float3 gi_term = indirect_radiance * (kd_ibl * albedo + fresnel_ibl * lerp(0.45, 0.08, roughness));
            final_color += gi_term;
        }
        if (debug_view == 2u) {
            final_color = gi_enabled ? (indirect_radiance * albedo) : float3(0.0);
        }
    }

    if (!is_dynamic_entity_guide(block_id)) {
        if (target_highlight.target_valid != 0u) {
            int3 highlight_voxel = own_voxel;
            if (!own_voxel_computed) {
                float3 unused_origin = compute_voxel_ray_origin(world_position, normal, block_id, highlight_voxel);
            }
            if (all(highlight_voxel == target_highlight.target_voxel)) {
                final_color *= 1.4;
            }
        }
        if (rt_globals.mob_shadow_disc_count > 0u && rt_globals.mob_shadow_discs_address != 0ull && normal.y > 0.35 && camera_distance < 96.0) {
            MobShadowDisc* discs = (MobShadowDisc*)rt_globals.mob_shadow_discs_address;
            uint count = min(rt_globals.mob_shadow_disc_count, 64u);
            float shadow_factor = 1.0;
            for (uint si = 0u; si < count; si++) {
                MobShadowDisc disc = discs[si];
                float dy = disc.center_world.y - world_position.y;
                if (dy >= -0.15 && dy <= 2.5) {
                    float dist_xz = length(world_position.xz - disc.center_world.xz);
                    float radial = 1.0 - smoothstep(0.0, max(disc.radius, 0.1), dist_xz);
                    float height_fade = 1.0 - saturate(max(dy, 0.0) / 2.5);
                    shadow_factor = min(shadow_factor, 1.0 - 0.45 * radial * height_fade);
                }
            }
            final_color *= shadow_factor;
        }
    }

    if (light_globals.counts.y == 0u) {
        FluidDefinition camera_fluid;
        if (camera_fluid_definition(camera_fluid)) {
            final_color = absorb_through_fluid(
                camera_fluid,
                resolve_translucent_layers(pixel, final_color),
                camera_distance);
        } else {
            float3 view_direction = -view_dir;
            final_color = apply_atmospheric_fog(
                final_color,
                atmospheric_fog(world_position, sky_exposure));
            float distance_fog = distance_fog_amount(camera_distance);
            if (distance_fog > 0.0) {
                float3 horizon_color = apply_atmospheric_fog(
                    evaluate_sky_atmosphere(view_direction),
                    atmospheric_fog_on_sky(view_direction));
                final_color = lerp(final_color, horizon_color, distance_fog);
            }
            final_color = layer_translucents_and_cloud(
                pixel,
                final_color,
                cloud_over_surface(pixel, depth, world_position));
        }
        float exposure = (COMPOSITE_SPEC_VARIANT == 0u) ? 1.0 : sky_exposure_multiplier();
        final_color = aces_tonemap(final_color * exposure);
    }

    return float4(final_color, 1.0);
}
