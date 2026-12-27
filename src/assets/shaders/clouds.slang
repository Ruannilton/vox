import common;
import lib.sky_exposure_common;
import lib.atmospheric_fog;
import lib.clouds_common;
import lib.sky;

static const float CLOUD_EXTINCTION       = 0.16;
static const float CLOUD_OPAQUE_LIMIT     = 0.02;
static const float CLOUD_FADE_START       = 700.0;
static const float CLOUD_FADE_END         = 1300.0;
static const float CLOUD_DEPTH_EPSILON    = 1e-6;
static const float CLOUD_MAXIMUM_DISTANCE = 1300.0;

float3 cloud_light(float height_fraction) {
    float3 ambient = lerp(light_globals.sky_horizon.rgb, light_globals.sky_zenith.rgb, height_fraction);
    float direct = lerp(0.35, 0.85, height_fraction);
    return ambient * lerp(0.42, 0.6, height_fraction) + light_globals.sun_color.rgb * direct;
}

float2 cloud_layer_interval(float3 origin, float3 direction, float limit) {
    float base_height = light_globals.cloud_layer.x;
    float top_height = base_height + light_globals.cloud_layer.y;
    if (abs(direction.y) < 1e-5) {
        bool inside = origin.y > base_height && origin.y < top_height;
        return inside ? float2(0.0, limit) : float2(1.0, 0.0);
    }
    float first = (base_height - origin.y) / direction.y;
    float second = (top_height - origin.y) / direction.y;
    return float2(max(min(first, second), 0.0), min(max(first, second), limit));
}

float4 march_cloud_layer(float3 origin, float3 direction, float limit) {
    float2 interval = cloud_layer_interval(origin, direction, min(limit, CLOUD_MAXIMUM_DISTANCE));
    if (interval.x >= interval.y) return float4(0.0);

    float2 drift = light_globals.cloud_motion.xy;
    float2 position = origin.xz + drift + direction.xz * interval.x;
    int2 cell = int2(floor(position / CLOUD_CELL_WIDTH));
    int2 cell_step = int2(direction.x >= 0.0 ? 1 : -1, direction.z >= 0.0 ? 1 : -1);
    float2 safe_direction = float2(
        abs(direction.x) < 1e-6 ? 1e-6 : abs(direction.x),
        abs(direction.z) < 1e-6 ? 1e-6 : abs(direction.z));
    float2 boundary = (float2(cell) + float2(cell_step.x > 0 ? 1.0 : 0.0, cell_step.y > 0 ? 1.0 : 0.0)) * CLOUD_CELL_WIDTH;
    float2 next_crossing = interval.x + abs(boundary - position) / safe_direction;
    float2 crossing_step = CLOUD_CELL_WIDTH / safe_direction;

    float base_height = light_globals.cloud_layer.x;
    float thickness = light_globals.cloud_layer.y;
    float travelled = interval.x;
    float transmittance = 1.0;
    float weighted_distance = 0.0;
    float3 radiance = float3(0.0);
    for (uint step_index = 0u; step_index < CLOUD_MAX_STEPS && travelled < interval.y; step_index++) {
        float cell_end = min(min(next_crossing.x, next_crossing.y), interval.y);
        float cloud_height = cloud_height_in_cell(cell);
        if (cloud_height > 0.0) {
            float start_height = origin.y + direction.y * travelled - base_height;
            float end_height = origin.y + direction.y * cell_end - base_height;
            float lowest = min(start_height, end_height);
            float highest = max(start_height, end_height);
            float inside_fraction = highest - lowest < 1e-4
                ? (lowest < cloud_height ? 1.0 : 0.0)
                : saturate((min(highest, cloud_height) - lowest) / (highest - lowest));
            float inside_length = (cell_end - travelled) * inside_fraction;
            if (inside_length > 0.0) {
                float middle_height = (lowest + min(highest, cloud_height)) * 0.5;
                float absorbed = transmittance * (1.0 - exp(-CLOUD_EXTINCTION * inside_length));
                radiance += cloud_light(saturate(middle_height / thickness)) * absorbed;
                weighted_distance += travelled * absorbed;
                transmittance -= absorbed;
                if (transmittance < CLOUD_OPAQUE_LIMIT) {
                    radiance /= 1.0 - transmittance;
                    weighted_distance /= 1.0 - transmittance;
                    transmittance = 0.0;
                    break;
                }
            }
        }
        if (next_crossing.x <= next_crossing.y) {
            cell.x += cell_step.x;
            next_crossing.x += crossing_step.x;
        } else {
            cell.y += cell_step.y;
            next_crossing.y += crossing_step.y;
        }
        travelled = cell_end;
    }
    float opacity = 1.0 - transmittance;
    if (opacity <= 0.0) return float4(0.0);

    float cloud_distance = transmittance > 0.0 ? weighted_distance / opacity : weighted_distance;
    AtmosphericFog fog = atmospheric_fog(origin + direction * cloud_distance, 1.0);
    radiance = lerp(radiance, fog.color * opacity, fog.amount);
    float fade = 1.0 - smoothstep(CLOUD_FADE_START, CLOUD_FADE_END, cloud_distance);
    return float4(radiance, opacity) * fade;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    int2 viewport_size = int2(rt_globals.viewport_and_flags.xy);
    int2 half_pixel = int2(dispatch_thread_id.xy);
    int2 pixel = min(half_pixel * 2, viewport_size - 1);
    if (any(half_pixel * 2 >= viewport_size + 1)) return;

    float depth = depth_image.Load(int3(pixel, 0));
    float3 origin = push_constants.camera_position;
    float3 direction = view_ray_direction(pixel);
    float limit = CLOUD_MAXIMUM_DISTANCE;
    if (depth > CLOUD_DEPTH_EPSILON) {
        float3 surface_position = reconstruct_world_position(
            pixel,
            depth,
            rt_globals.viewport_and_flags.xy,
            rt_globals.inv_view_projection_matrix);
        limit = length(surface_position - origin);
    }
    cloud_output_image[half_pixel] = march_cloud_layer(origin, direction, limit);
}
