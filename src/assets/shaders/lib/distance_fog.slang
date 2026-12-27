import common;

float distance_fog_amount(float camera_distance) {
    float2 range = light_globals.distance_fog.xy;
    if (range.y <= range.x) return 0.0;
    return smoothstep(range.x, range.y, camera_distance);
}
