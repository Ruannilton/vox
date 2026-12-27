import common;

static const float SKY_GRADIENT_EXPONENT  = 2.6;
static const float SKY_GLOW_EXPONENT      = 6.0;
static const float SKY_HALO_EXPONENT      = 220.0;
static const float SKY_SUN_RADIUS         = 0.034;
static const float SKY_MOON_RADIUS        = 0.03;
static const float SKY_DISC_SOFTNESS      = 0.0025;
static const float SKY_STAR_CELLS         = 40.0;
static const float SKY_STAR_RADIUS        = 0.075;
static const float SKY_STAR_DENSITY       = 0.55;
static const float3 SKY_GLOW_COLOR        = float3(1.0, 0.42, 0.14);
static const float3 SKY_SUN_DISC_COLOR    = float3(1.0, 0.9, 0.72);
static const float3 SKY_MOON_DISC_COLOR   = float3(0.78, 0.84, 0.95);

float3 sky_gradient(float3 direction) {
    float height = saturate(direction.y);
    float3 base_color = lerp(
        light_globals.visible_horizon.rgb,
        light_globals.visible_zenith.rgb,
        1.0 - pow(1.0 - height, SKY_GRADIENT_EXPONENT));
    float sun_alignment = saturate(dot(direction, light_globals.sun_disc_direction.xyz));
    float glow = pow(sun_alignment, SKY_GLOW_EXPONENT) * light_globals.sky_effects.w * (1.0 - height);
    float halo = pow(sun_alignment, SKY_HALO_EXPONENT) * light_globals.sky_effects.y * 0.25;
    return base_color + SKY_GLOW_COLOR * (glow * 0.6) + SKY_SUN_DISC_COLOR * halo;
}

float sky_hash(float3 value) {
    float3 mixed = frac(value * 0.1031);
    mixed += dot(mixed, mixed.zyx + 31.32);
    return frac((mixed.x + mixed.y) * mixed.z);
}

float sky_stars(float3 direction) {
    float3 axis = light_globals.sky_axis_and_day_fraction.xyz;
    float3 sun = light_globals.sun_disc_direction.xyz;
    float3 rotated = float3(dot(direction, sun), dot(direction, cross(axis, sun)), dot(direction, axis));
    float3 magnitude = abs(rotated);
    float2 face_position;
    float face_index;
    if (magnitude.x >= magnitude.y && magnitude.x >= magnitude.z) {
        face_position = rotated.yz / magnitude.x;
        face_index = rotated.x > 0.0 ? 1.0 : 2.0;
    } else if (magnitude.y >= magnitude.z) {
        face_position = rotated.xz / magnitude.y;
        face_index = rotated.y > 0.0 ? 3.0 : 4.0;
    } else {
        face_position = rotated.xy / magnitude.z;
        face_index = rotated.z > 0.0 ? 5.0 : 6.0;
    }
    float2 scaled = (face_position * 0.5 + 0.5) * SKY_STAR_CELLS;
    float2 cell = floor(scaled);
    float presence = sky_hash(float3(cell, face_index));
    if (presence > SKY_STAR_DENSITY) return 0.0;
    float2 center = 0.2 + 0.6 * float2(
        sky_hash(float3(cell.yx + 17.0, face_index)),
        sky_hash(float3(cell + 53.0, face_index + 9.0)));
    float brightness = 0.25 + 0.75 * presence / SKY_STAR_DENSITY;
    float distance_to_star = length(scaled - cell - center);
    return brightness * (1.0 - smoothstep(SKY_STAR_RADIUS * 0.4, SKY_STAR_RADIUS, distance_to_star));
}

float sky_moon_light(float3 direction, float3 moon) {
    float3 axis = light_globals.sky_axis_and_day_fraction.xyz;
    float2 disc = float2(dot(direction, cross(axis, moon)), dot(direction, axis)) / SKY_MOON_RADIUS;
    float radius_squared = dot(disc, disc);
    if (radius_squared >= 1.0 || dot(direction, moon) <= 0.0) return 0.0;
    float phase_angle = light_globals.moon_direction_and_phase.w * 6.2831853;
    float surface_depth = sqrt(1.0 - radius_squared);
    float lit = disc.x * sin(phase_angle) + surface_depth * cos(phase_angle);
    float edge = 1.0 - smoothstep(0.88, 1.0, radius_squared);
    return (0.06 + 0.94 * smoothstep(-0.05, 0.15, lit)) * edge;
}

float3 sky_color(float3 direction) {
    float3 color = sky_gradient(direction);
    float above_horizon = smoothstep(-0.03, 0.05, direction.y);
    if (above_horizon <= 0.0) return color;
    float3 sun = light_globals.sun_disc_direction.xyz;
    float sun_distance = length(direction - sun);
    float sun_disc = 1.0 - smoothstep(SKY_SUN_RADIUS, SKY_SUN_RADIUS + SKY_DISC_SOFTNESS, sun_distance);
    color += SKY_SUN_DISC_COLOR * (sun_disc * light_globals.sky_effects.y * 6.0 * above_horizon);
    float3 moon = light_globals.moon_direction_and_phase.xyz;
    float moon_light = sky_moon_light(direction, moon);
    float star_visibility = light_globals.sky_effects.x * above_horizon;
    if (star_visibility > 0.0) {
        float hidden_by_moon = length(direction - moon) < SKY_MOON_RADIUS ? 0.0 : 1.0;
        color += float3(0.85, 0.92, 1.0) * (sky_stars(direction) * star_visibility * hidden_by_moon * 0.9);
    }
    return color + SKY_MOON_DISC_COLOR * (moon_light * light_globals.sky_effects.z * above_horizon);
}

float3 view_ray_direction(int2 pixel) {
    float3 ray_point = reconstruct_world_position(
        pixel,
        SUBMERGED_RAY_DEPTH,
        rt_globals.viewport_and_flags.xy,
        rt_globals.inv_view_projection_matrix);
    return normalize(ray_point - push_constants.camera_position);
}
