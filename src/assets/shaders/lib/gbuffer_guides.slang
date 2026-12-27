static const float GI_WEIGHT_CLAMP = 32.0;
static const uint GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u;

bool is_dynamic_entity_guide(uint block_id) {
    return (block_id & 0xFFFu) == GUIDE_BLOCK_ID_DYNAMIC_ENTITY;
}

float2 guide_sign_not_zero(float2 value) {
    return float2(value.x >= 0.0 ? 1.0 : -1.0, value.y >= 0.0 ? 1.0 : -1.0);
}

// bits 0..10 = oct_x (0..1022) | bits 10..20 = oct_y (0..1022) | bits 20..32 = block_id (0..4095)
uint pack_guide_normal_block(float3 normal, uint block_id) {
    float3 n = normalize(normal);
    float inv_l1 = 1.0 / max(abs(n.x) + abs(n.y) + abs(n.z), 1e-6);
    float3 p = n * inv_l1;
    float2 oct = p.z >= 0.0 ? p.xy : ((1.0 - abs(p.yx)) * guide_sign_not_zero(p.xy));
    uint qx = uint(round(saturate(oct.x * 0.5 + 0.5) * 1022.0)) & 0x3FFu;
    uint qy = uint(round(saturate(oct.y * 0.5 + 0.5) * 1022.0)) & 0x3FFu;
    return qx | (qy << 10u) | ((block_id & 0xFFFu) << 20u);
}

uint unpack_guide_block_id(uint packed) {
    return packed >> 20u;
}

void unpack_guide_normal_block(uint packed, out float3 normal, out uint block_id) {
    uint qx = packed & 0x3FFu;
    uint qy = (packed >> 10u) & 0x3FFu;
    block_id = packed >> 20u;
    float2 oct = float2(float(qx), float(qy)) * (2.0 / 1022.0) - 1.0;
    float3 n = float3(oct.x, oct.y, 1.0 - abs(oct.x) - abs(oct.y));
    if (n.z < 0.0) {
        n.xy = (1.0 - abs(n.yx)) * guide_sign_not_zero(n.xy);
    }
    normal = normalize(n);
}

float3 reconstruct_world_position(int2 pixel, float depth, float2 viewport_size, float4x4 inv_view_projection) {
    float2 uv = (float2(pixel) + 0.5) / viewport_size;
    float4 clip = float4(uv * 2.0 - 1.0, depth, 1.0);
    float4 world = mul(inv_view_projection, clip);
    return world.xyz / world.w;
}

struct ScreenReconstruction {
    float4 center;
    float4 per_pixel[2];
    float4 per_depth;
    float  center_depth;
}

ScreenReconstruction begin_screen_reconstruction(int2 pixel, float depth, float2 viewport_size, float4x4 inv_view_projection) {
    float2 uv = (float2(pixel) + 0.5) / viewport_size;
    float4x4 columns = transpose(inv_view_projection);
    ScreenReconstruction reconstruction;
    reconstruction.center = mul(inv_view_projection, float4(uv * 2.0 - 1.0, depth, 1.0));
    reconstruction.per_pixel[0] = columns[0] * (2.0 / viewport_size.x);
    reconstruction.per_pixel[1] = columns[1] * (2.0 / viewport_size.y);
    reconstruction.per_depth = columns[2];
    reconstruction.center_depth = depth;
    return reconstruction;
}

float3 reconstruct_axis_neighbor(ScreenReconstruction reconstruction, int axis, int pixel_offset, float depth) {
    float4 world = reconstruction.center
        + reconstruction.per_pixel[axis] * float(pixel_offset)
        + reconstruction.per_depth * (depth - reconstruction.center_depth);
    return world.xyz / world.w;
}

float normal_similarity(float cosine) {
    float power_2 = cosine * cosine;
    float power_4 = power_2 * power_2;
    float power_8 = power_4 * power_4;
    float power_16 = power_8 * power_8;
    return power_16 * power_16;
}

// bits 0..16 = oct_x (0..32766) | bits 16..32 = oct_y (0..32766)
uint pack_oct_dir16(float3 dir) {
    float3 n = normalize(dir);
    float inv_l1 = 1.0 / max(abs(n.x) + abs(n.y) + abs(n.z), 1e-6);
    float3 p = n * inv_l1;
    float2 oct = p.z >= 0.0 ? p.xy : ((1.0 - abs(p.yx)) * guide_sign_not_zero(p.xy));
    uint qx = uint(round(saturate(oct.x * 0.5 + 0.5) * 32766.0)) & 0xFFFFu;
    uint qy = uint(round(saturate(oct.y * 0.5 + 0.5) * 32766.0)) & 0xFFFFu;
    return qx | (qy << 16u);
}

float3 unpack_oct_dir16(uint packed) {
    uint qx = packed & 0xFFFFu;
    uint qy = packed >> 16u;
    float2 oct = float2(float(qx), float(qy)) * (2.0 / 32766.0) - 1.0;
    float3 n = float3(oct.x, oct.y, 1.0 - abs(oct.x) - abs(oct.y));
    if (n.z < 0.0) {
        n.xy = (1.0 - abs(n.yx)) * guide_sign_not_zero(n.xy);
    }
    return normalize(n);
}

// bits 0..9 = r_mant | bits 9..18 = g_mant | bits 18..27 = b_mant | bits 27..32 = shared_exp (bias 15)
uint pack_rgb9e5(float3 rgb_in) {
    float3 rgb = clamp(rgb_in, float3(0.0), float3(65408.0));
    float max_c = max(rgb.x, max(rgb.y, rgb.z));
    if (max_c < 1e-7) return 0u;
    int exp_shared = clamp(int(floor(log2(max_c))) + 16, 0, 31);
    float denom = exp2(float(exp_shared - 24));
    int max_m = int(floor(max_c / denom + 0.5));
    if (max_m == 512) {
        exp_shared = min(exp_shared + 1, 31);
        denom *= 2.0;
    }
    uint rm = min(uint(floor(rgb.x / denom + 0.5)), 511u);
    uint gm = min(uint(floor(rgb.y / denom + 0.5)), 511u);
    uint bm = min(uint(floor(rgb.z / denom + 0.5)), 511u);
    return rm | (gm << 9u) | (bm << 18u) | (uint(exp_shared) << 27u);
}

float3 unpack_rgb9e5(uint packed) {
    int exp_shared = int(packed >> 27u);
    float scale = exp2(float(exp_shared - 24));
    return float3(
        float(packed & 0x1FFu),
        float((packed >> 9u) & 0x1FFu),
        float((packed >> 18u) & 0x1FFu)) * scale;
}

// bits 0..14 = half_x | bits 14..28 = pixel_y | bits 28..32 = flags
uint pack_wf_pixel(uint half_x, uint pixel_y, uint flags) {
    return (half_x & 0x3FFFu) | ((pixel_y & 0x3FFFu) << 14u) | (flags & 0xF0000000u);
}

int2 unpack_wf_half_pixel(uint packed) {
    return int2(int(packed & 0x3FFFu), int((packed >> 14u) & 0x3FFFu));
}
