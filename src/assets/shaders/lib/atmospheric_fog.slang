import common;
import lib.sky_exposure_common;

static const float FOG_MINIMUM_HEIGHT_STEP   = 0.05;
static const float FOG_SKY_MINIMUM_DISTANCE  = 512.0;
static const float FOG_INDOOR_EXPOSURE       = 0.2;
static const float FOG_OUTDOOR_EXPOSURE      = 0.8;
static const float FOG_SUN_GLOW_EXPONENT     = 14.0;

struct AtmosphericFog {
    float3 color;
    float  amount;
};

float fog_density_above_base(float height_above_base, float falloff_height) {
    return height_above_base <= 0.0 ? 1.0 : exp(-height_above_base / falloff_height);
}

float fog_column_above_base(float height_above_base, float falloff_height) {
    return height_above_base <= 0.0
        ? height_above_base
        : falloff_height * (1.0 - exp(-height_above_base / falloff_height));
}

float fog_optical_depth(float start_height, float end_height, float ray_length) {
    float base_height = light_globals.fog_height_params.x;
    float falloff_height = max(light_globals.fog_height_params.y, 1.0);
    float start_above_base = start_height - base_height;
    float end_above_base = end_height - base_height;
    float height_step = end_above_base - start_above_base;
    float average_density = abs(height_step) < FOG_MINIMUM_HEIGHT_STEP
        ? fog_density_above_base((start_above_base + end_above_base) * 0.5, falloff_height)
        : (fog_column_above_base(end_above_base, falloff_height)
            - fog_column_above_base(start_above_base, falloff_height)) / height_step;
    return light_globals.fog_color_density.w * average_density * ray_length;
}

AtmosphericFog atmospheric_fog(float3 world_position, float point_exposure) {
    AtmosphericFog fog;
    fog.color = light_globals.fog_color_density.rgb;
    fog.amount = 0.0;
    if (light_globals.fog_color_density.w <= 0.0) return fog;
    float3 ray = world_position - push_constants.camera_position;
    float ray_length = length(ray);
    float optical_depth = fog_optical_depth(push_constants.camera_position.y, world_position.y, ray_length);
    float camera_exposure = sky_exposure_at_ray_end(push_constants.camera_position);
    float outdoor = smoothstep(
        FOG_INDOOR_EXPOSURE,
        FOG_OUTDOOR_EXPOSURE,
        (camera_exposure + point_exposure) * 0.5);
    fog.amount = 1.0 - exp(-optical_depth * outdoor);
    float alignment = saturate(dot(ray / max(ray_length, 1e-4), light_globals.sun_direction.xyz));
    fog.color += light_globals.sun_color.rgb
        * (pow(alignment, FOG_SUN_GLOW_EXPONENT) * light_globals.fog_height_params.z);
    return fog;
}

AtmosphericFog atmospheric_fog_on_sky(float3 direction) {
    float sky_distance = max(light_globals.distance_fog.y, FOG_SKY_MINIMUM_DISTANCE);
    return atmospheric_fog(push_constants.camera_position + direction * sky_distance, 1.0);
}

float3 apply_atmospheric_fog(float3 color, AtmosphericFog fog) {
    return lerp(color, fog.color, fog.amount);
}
