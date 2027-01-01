import lib.constants;
import lib.gpu_types;
import lib.bindings;

uint work_item_capacity() {
    return min(push_constants.visible_chunk_capacity * BRICKS_PER_CHUNK, WORK_ITEM_CAPACITY_LIMIT);
}

uint coarse_work_item_capacity() {
    return min(push_constants.visible_chunk_capacity * COARSE_REGIONS_PER_CHUNK, COARSE_WORK_ITEM_CAPACITY_LIMIT);
}

uint work_queue_base_words() {
    return (push_constants.visible_chunk_offset / push_constants.visible_chunk_capacity) *
           (WORK_QUEUE_STATE_WORDS + work_item_capacity());
}

uint pack_work_item(uint visible_index, uint brick_index, uint part, uint subdivision) {
    // visible_index 16 bits — layout 16|10|2|2
    return (visible_index & 0xFFFFu) | ((brick_index & 1023u) << 16u) | ((part & 3u) << 26u) | ((subdivision & 3u) << 28u);
}

bool hiz_is_active() {
    return (hiz_globals.hiz_dims.w & HIZ_FLAG_VALID) != 0u;
}

float4[6] frustum_planes_from_vp(column_major float4x4 view_projection) {
    float4 row0 = view_projection[0];
    float4 row1 = view_projection[1];
    float4 row2 = view_projection[2];
    float4 row3 = view_projection[3];
    float4[6] planes;
    planes[0] = row3 + row0;
    planes[1] = row3 - row0;
    planes[2] = row3 + row1;
    planes[3] = row3 - row1;
    planes[4] = row2;
    planes[5] = row3 - row2;
    [unroll]
    for (uint i = 0; i < 6; i++) {
        planes[i] /= length(planes[i].xyz);
    }
    return planes;
}

bool aabb_outside_frustum(float3 box_min, float3 box_max, float4 planes[6]) {
    [unroll]
    for (uint i = 0; i < 6; i++) {
        float3 plane_normal = planes[i].xyz;
        float3 positive_vertex = float3(
            plane_normal.x >= 0.0 ? box_max.x : box_min.x,
            plane_normal.y >= 0.0 ? box_max.y : box_min.y,
            plane_normal.z >= 0.0 ? box_max.z : box_min.z);
        if (dot(float4(positive_vertex, 1.0), planes[i]) < 0.0) return true;
    }
    return false;
}

bool aabb_occluded_by_hiz(float3 box_min, float3 box_max, column_major float4x4 view_projection) {
    uint2 hiz_size = hiz_globals.hiz_dims.xy;
    uint mip_count = hiz_globals.hiz_dims.z;
    if (hiz_size.x == 0u || hiz_size.y == 0u || mip_count == 0u) {
        return false;
    }

    float2 minimum_uv = float2(1.0, 1.0);
    float2 maximum_uv = float2(0.0, 0.0);
    float maximum_depth = 0.0;

    [unroll]
    for (uint corner_index = 0u; corner_index < 8u; corner_index++) {
        float3 corner_position = float3(
            (corner_index & 1u) != 0u ? box_max.x : box_min.x,
            (corner_index & 2u) != 0u ? box_max.y : box_min.y,
            (corner_index & 4u) != 0u ? box_max.z : box_min.z
        );
        float4 clip_position = mul(view_projection, float4(corner_position, 1.0));
        if (clip_position.w <= 0.0 || clip_position.z >= clip_position.w) {
            return false;
        }
        float3 ndc_position = clip_position.xyz / clip_position.w;
        float2 uv_coordinate = clamp(ndc_position.xy * 0.5 + 0.5, float2(0.0, 0.0), float2(1.0, 1.0));
        minimum_uv = min(minimum_uv, uv_coordinate);
        maximum_uv = max(maximum_uv, uv_coordinate);
        maximum_depth = max(maximum_depth, clamp(ndc_position.z, 0.0, 1.0));
    }

    float2 rect_size = (maximum_uv - minimum_uv) * float2(hiz_size);
    float max_dimension = max(rect_size.x, rect_size.y);

    uint mip_level = 0u;
    if (max_dimension > 1.0) {
        mip_level = min(uint(ceil(log2(max_dimension))), mip_count - 1u);
    }

    uint2 mip_size = max(uint2(1u, 1u), hiz_size >> mip_level);
    int2 coord_min = min(int2(floor(minimum_uv * float2(mip_size))), int2(mip_size) - 1);
    int2 coord_max = min(int2(floor(maximum_uv * float2(mip_size))), int2(mip_size) - 1);

    if ((coord_max.x - coord_min.x > 1 || coord_max.y - coord_min.y > 1) && mip_level + 1u < mip_count) {
        mip_level += 1u;
        mip_size = max(uint2(1u, 1u), hiz_size >> mip_level);
        coord_min = min(int2(floor(minimum_uv * float2(mip_size))), int2(mip_size) - 1);
        coord_max = min(int2(floor(maximum_uv * float2(mip_size))), int2(mip_size) - 1);
    }

    float hiz_minimum_depth;
    if ((hiz_globals.hiz_dims.w & HIZ_FLAG_USE_MINMAX_SAMPLER) != 0u) {
        float2 sample_uv = (float2(coord_min + coord_max) * 0.5 + 0.5) / float2(mip_size);
        hiz_minimum_depth = hiz_pyramid_sampled.SampleLevel(sample_uv, float(mip_level)).r;
    } else {
        float depth_00 = hiz_pyramid_sampled.Load(int3(coord_min, int(mip_level))).r;
        float depth_10 = hiz_pyramid_sampled.Load(int3(coord_max.x, coord_min.y, int(mip_level))).r;
        float depth_01 = hiz_pyramid_sampled.Load(int3(coord_min.x, coord_max.y, int(mip_level))).r;
        float depth_11 = hiz_pyramid_sampled.Load(int3(coord_max, int(mip_level))).r;
        hiz_minimum_depth = min(min(depth_00, depth_10), min(depth_01, depth_11));
    }

    return maximum_depth < hiz_minimum_depth;
}
