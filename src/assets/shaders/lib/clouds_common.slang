import common;

static const float CLOUD_SHADOW_MINIMUM_SUN_HEIGHT = 0.08;
static const float CLOUD_SHADOW_FULL_SUN_HEIGHT    = 0.25;
static const float CLOUD_SHADOW_SOFTNESS           = 0.18;

bool clouds_are_drawn() {
    return light_globals.cloud_motion.w > CLOUD_MODE_DRAWN && light_globals.cloud_map_address != 0ull;
}

float cloud_coverage_at_cell(int2 cell) {
    uint2 wrapped = uint2(cell & (CLOUD_MAP_SIZE - 1));
    uint texel_index = wrapped.y * uint(CLOUD_MAP_SIZE) + wrapped.x;
    uint word = ((uint*)light_globals.cloud_map_address)[texel_index >> 2u];
    return float((word >> ((texel_index & 3u) * 8u)) & 0xFFu) / 255.0;
}

float cloud_height_in_cell(int2 cell) {
    float threshold = light_globals.cloud_layer.z;
    float coverage = cloud_coverage_at_cell(cell);
    if (coverage <= threshold) return 0.0;
    float maximum_levels = light_globals.cloud_layer.y / CLOUD_CELL_HEIGHT;
    float body = (coverage - threshold) / max(1.0 - threshold, 1e-3);
    return CLOUD_CELL_HEIGHT * min(1.0 + floor(sqrt(body) * maximum_levels), maximum_levels);
}

float cloud_shadow(float3 world_position) {
    if (light_globals.cloud_motion.w < CLOUD_MODE_SHADOWS || light_globals.cloud_map_address == 0ull) return 1.0;
    float3 light_direction = light_globals.sun_direction.xyz;
    float layer_height = light_globals.cloud_layer.x + CLOUD_CELL_HEIGHT * 0.5;
    float vertical_distance = layer_height - world_position.y;
    if (vertical_distance <= 0.0 || light_direction.y <= CLOUD_SHADOW_MINIMUM_SUN_HEIGHT) return 1.0;
    float2 crossing = world_position.xz + light_direction.xz * (vertical_distance / light_direction.y);
    float2 cell_position = (crossing + light_globals.cloud_motion.xy) / CLOUD_CELL_WIDTH - 0.5;
    float2 lower = floor(cell_position);
    float2 fraction = cell_position - lower;
    int2 base_cell = int2(lower);
    float coverage = lerp(
        lerp(cloud_coverage_at_cell(base_cell), cloud_coverage_at_cell(base_cell + int2(1, 0)), fraction.x),
        lerp(cloud_coverage_at_cell(base_cell + int2(0, 1)), cloud_coverage_at_cell(base_cell + int2(1, 1)), fraction.x),
        fraction.y);
    float threshold = light_globals.cloud_layer.z;
    float density = smoothstep(
        threshold - CLOUD_SHADOW_SOFTNESS * 0.5,
        threshold + CLOUD_SHADOW_SOFTNESS,
        coverage);
    float sun_fade = smoothstep(CLOUD_SHADOW_MINIMUM_SUN_HEIGHT, CLOUD_SHADOW_FULL_SUN_HEIGHT, light_direction.y);
    return lerp(1.0, light_globals.cloud_layer.w, density * sun_fade);
}

float3 view_ray_direction(int2 pixel) {
    float3 ray_point = reconstruct_world_position(
        pixel,
        SUBMERGED_RAY_DEPTH,
        rt_globals.viewport_and_flags.xy,
        rt_globals.inv_view_projection_matrix);
    return normalize(ray_point - push_constants.camera_position);
}
