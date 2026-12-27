import common;

static const float SKY_EXPOSURE_FADE_WIDTH      = 16.0;
static const float SKY_EXPOSURE_AMBIENT_MINIMUM = 0.05;
static const float SKY_EXPOSURE_SUN_CLOSED      = 0.35;
static const float SKY_EXPOSURE_SUN_OPEN        = 0.75;
static const int   SKY_EXPOSURE_NEIGHBOR_TOLERANCE = 3;

int3 sky_exposure_window_origin() {
    int3 camera_group = int3(floor(push_constants.camera_position)) >> SKY_EXPOSURE_GROUP_SHIFT;
    return (camera_group << SKY_EXPOSURE_GROUP_SHIFT) - SKY_EXPOSURE_DIMENSIONS / 2;
}

bool sky_exposure_available() {
    return (light_globals.counts.z & RENDER_FLAG_SKY_EXPOSURE) != 0u && rt_globals.sky_exposure_address != 0ull;
}

// bits 4n..4n+4 = nível do voxel com x & 7 == n
uint sky_exposure_word_index(int3 world_voxel) {
    uint3 wrapped = uint3(world_voxel & (SKY_EXPOSURE_DIMENSIONS - 1));
    return (wrapped.x >> 3u) + uint(SKY_EXPOSURE_DIMENSIONS.x / 8)
        * (wrapped.z + uint(SKY_EXPOSURE_DIMENSIONS.z) * wrapped.y);
}

uint sky_exposure_level(int3 world_voxel) {
    uint word = ((uint*)rt_globals.sky_exposure_address)[sky_exposure_word_index(world_voxel)];
    return (word >> (uint(world_voxel.x & 7) * 4u)) & 15u;
}

float sky_exposure_window_weight(float3 world_position) {
    float3 half_extent = float3(SKY_EXPOSURE_DIMENSIONS / 2 - (1 << SKY_EXPOSURE_GROUP_SHIFT));
    float3 margin = half_extent - abs(world_position - push_constants.camera_position);
    return saturate(min(margin.x, min(margin.y, margin.z)) / SKY_EXPOSURE_FADE_WIDTH);
}

float sky_exposure_at_surface(float3 world_position, float3 normal) {
    if (!sky_exposure_available()) return 1.0;
    float window_weight = sky_exposure_window_weight(world_position);
    if (window_weight <= 0.0) return 1.0;

    float3 sample_position = world_position + normal * 0.5;
    int base_level = int(sky_exposure_level(int3(floor(sample_position))));
    if (base_level == 0) {
        sample_position = world_position + normal * 0.95;
        base_level = int(sky_exposure_level(int3(floor(sample_position))));
    }

    float3 lower_position = floor(sample_position - 0.5);
    float3 fraction = sample_position - 0.5 - lower_position;
    float weighted_level = 0.0;
    float weight_sum = 0.0;
    [unroll]
    for (uint corner = 0u; corner < 8u; corner++) {
        int3 step_offset = int3(int(corner & 1u), int((corner >> 1u) & 1u), int(corner >> 2u));
        float3 axis_weight = lerp(1.0 - fraction, fraction, float3(step_offset));
        float weight = axis_weight.x * axis_weight.y * axis_weight.z;
        if (weight < 0.01) continue;
        int level = int(sky_exposure_level(int3(lower_position) + step_offset));
        weighted_level += weight * float(abs(level - base_level) <= SKY_EXPOSURE_NEIGHBOR_TOLERANCE ? level : base_level);
        weight_sum += weight;
    }
    return lerp(1.0, weighted_level / (15.0 * max(weight_sum, 1e-3)), window_weight);
}

float sky_exposure_at_ray_end(float3 ray_end) {
    if (!sky_exposure_available()) return 1.0;
    float window_weight = sky_exposure_window_weight(ray_end);
    if (window_weight <= 0.0) return 1.0;
    return lerp(1.0, float(sky_exposure_level(int3(floor(ray_end)))) / 15.0, window_weight);
}

float sky_exposure_ambient_factor(float exposure) {
    return lerp(SKY_EXPOSURE_AMBIENT_MINIMUM, 1.0, exposure * sqrt(exposure));
}

float sky_exposure_untraced_sun(float exposure) {
    return smoothstep(SKY_EXPOSURE_SUN_CLOSED, SKY_EXPOSURE_SUN_OPEN, exposure);
}
