import lib.bindings;

float sky_exposure_multiplier() {
    return light_globals.sun_direction.w > 0.0 ? light_globals.sun_direction.w : 1.0;
}

float3 evaluate_sky_atmosphere(float3 view_dir) {
    float3 dir = normalize(view_dir);
    float3 base_sky;
    if (dir.y >= 0.0) {
        float zenith_t = pow(saturate(dir.y), 0.55);
        base_sky = lerp(light_globals.sky_horizon.rgb, light_globals.sky_zenith.rgb, zenith_t);
    } else {
        float ground_t = saturate(-dir.y * 2.5);
        base_sky = lerp(light_globals.sky_horizon.rgb, light_globals.ambient_ground.rgb, ground_t);
    }
    base_sky *= light_globals.sky_tint.rgb;
    float3 sun_dir = normalize(light_globals.celestial_sun_direction.xyz);
    float glow_strength = light_globals.sky_glow_color.w;
    if (glow_strength > 0.001) {
        float sun_align = pow(saturate(dot(dir, sun_dir)), 3.0);
        float horizon_band = exp(-abs(dir.y) * 5.0);
        base_sky += light_globals.sky_glow_color.rgb * (glow_strength * sun_align * horizon_band);
    }
    return base_sky;
}

uint sky_star_hash(int3 cell) {
    uint h = uint(cell.x) * 374761393u + uint(cell.y) * 668265263u + uint(cell.z) * 2147483647u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    return h ^ (h >> 16u);
}

float3 evaluate_sky_stars(float3 dir, float star_intensity, float moon_mask) {
    if (star_intensity <= 0.001 || dir.y <= 0.02) {
        return float3(0.0);
    }
    float3 scaled = dir * 240.0;
    int3 cell = int3(floor(scaled));
    uint hash = sky_star_hash(cell);
    if ((hash & 0x3Fu) > 1u) {
        return float3(0.0);
    }
    float3 jitter = float3(
        float((hash >> 6u) & 0xFFu),
        float((hash >> 14u) & 0xFFu),
        float((hash >> 22u) & 0xFFu)
    ) * (1.0 / 255.0);
    float3 star_pos = float3(cell) + 0.15 + jitter * 0.7;
    float3 delta = scaled - star_pos;
    float dist_sq = dot(delta, delta);
    float star_shape = smoothstep(0.18, 0.01, dist_sq);
    if (star_shape <= 0.0) {
        return float3(0.0);
    }
    float brightness = 0.35 + 0.65 * float((hash >> 10u) & 0x1Fu) * (1.0 / 31.0);
    float twinkle = 0.85 + 0.15 * sin(light_globals.params.w * 2.2 + float(hash & 0xFFu));
    float horizon_fade = smoothstep(0.02, 0.25, dir.y);
    float3 tint = lerp(float3(0.75, 0.85, 1.0), float3(1.0, 0.90, 0.75), float((hash >> 18u) & 0xFu) * (1.0 / 15.0));
    return tint * (star_shape * brightness * twinkle * horizon_fade * star_intensity * moon_mask * 1.4);
}

float3 evaluate_sky_full(float3 view_dir) {
    float3 dir = normalize(view_dir);
    float3 color = evaluate_sky_atmosphere(dir);
    float horizon_mask = smoothstep(-0.03, 0.04, dir.y);

    float3 sun_dir = normalize(light_globals.celestial_sun_direction.xyz);
    float sun_vis = smoothstep(-0.08, 0.06, sun_dir.y) * horizon_mask;
    if (sun_vis > 0.001) {
        float cos_sun = dot(dir, sun_dir);
        float sun_disc = smoothstep(0.9991, 0.99945, cos_sun);
        float sun_halo = pow(saturate(cos_sun), 64.0) * 0.35 + pow(saturate(cos_sun), 8.0) * 0.08;
        float3 sun_tint = lerp(float3(1.0, 0.55, 0.25), float3(1.0, 0.97, 0.90), smoothstep(0.0, 0.35, sun_dir.y));
        color += sun_tint * ((sun_disc * 4.0 + sun_halo) * sun_vis);
    }

    float moon_mask = 1.0;
    float3 moon_dir = normalize(light_globals.celestial_moon_direction.xyz);
    float moon_vis = smoothstep(-0.08, 0.06, moon_dir.y) * horizon_mask;
    if (moon_vis > 0.001) {
        float cos_moon = dot(dir, moon_dir);
        float moon_halo = pow(saturate(cos_moon), 48.0) * 0.12 * light_globals.celestial_moon_direction.w;
        color += float3(0.55, 0.68, 0.92) * (moon_halo * moon_vis);

        if (cos_moon > 0.9985) {
            float3 ref_up = abs(moon_dir.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
            float3 moon_right = normalize(cross(ref_up, moon_dir));
            float3 moon_up = cross(moon_dir, moon_right);
            float moon_radius = 0.031;
            float u = dot(dir - moon_dir, moon_right) / moon_radius;
            float v = dot(dir - moon_dir, moon_up) / moon_radius;
            float r2 = u * u + v * v;
            if (r2 < 1.0) {
                float3 local_normal = float3(u, v, sqrt(max(0.0, 1.0 - r2)));
                float phase_angle = light_globals.sky_horizon.w * 6.2831853;
                float3 lit_dir = normalize(float3(sin(phase_angle), 0.15, cos(phase_angle)));
                float phase_lit = smoothstep(-0.08, 0.14, dot(local_normal, lit_dir));
                float maria = 0.85 + 0.15 * sin(u * 6.5 + v * 4.2) * cos(u * 3.1 - v * 5.7);
                float edge = smoothstep(1.0, 0.88, r2);
                float3 moon_color = float3(0.86, 0.90, 0.98) * maria * (0.06 + 0.94 * phase_lit);
                color = lerp(color, moon_color, edge * moon_vis);
                moon_mask = 1.0 - edge * moon_vis;
            }
        }
    }

    color += evaluate_sky_stars(dir, light_globals.sky_zenith.w, moon_mask);
    return color;
}
