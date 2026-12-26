static const float PBR_PI = 3.14159265359;
static const float PBR_MIN_ROUGHNESS = 0.04;
static const float TRANSLUCENT_EXTINCTION_LOG = 5.5214609;
static const float TRANSLUCENT_MAX_TRACE_DISTANCE = 16.0;
static const float TRANSLUCENT_EXIT_FACE_ALPHA_SCALE = 0.35;
static const float TRANSLUCENT_DEPTH_DARKEN_RATE = 0.22;
static const float TRANSLUCENT_DEPTH_DARKEN_FLOOR = 0.80;

float pbr_distribution_ggx(float ndoth, float roughness) {
    float clamped_roughness = clamp(roughness, PBR_MIN_ROUGHNESS, 1.0);
    float alpha = clamped_roughness * clamped_roughness;
    float alpha_squared = alpha * alpha;
    float clamped_ndoth = saturate(ndoth);
    float denominator = clamped_ndoth * clamped_ndoth * (alpha_squared - 1.0) + 1.0;
    return alpha_squared / max(PBR_PI * denominator * denominator, 1e-6);
}

float pbr_geometry_schlick_ggx(float ndotx, float roughness) {
    float r = roughness + 1.0;
    float k = (r * r) / 8.0;
    float x = saturate(ndotx);
    return x / max(x * (1.0 - k) + k, 1e-6);
}

float pbr_geometry_smith(float ndotv, float ndotl, float roughness) {
    return pbr_geometry_schlick_ggx(ndotv, roughness) * pbr_geometry_schlick_ggx(ndotl, roughness);
}

float3 pbr_fresnel_schlick(float cos_theta, float3 f0) {
    float factor = pow(1.0 - saturate(cos_theta), 5.0);
    return f0 + (1.0 - f0) * factor;
}

float3 pbr_fresnel_schlick_roughness(float cos_theta, float3 f0, float roughness) {
    float factor = pow(1.0 - saturate(cos_theta), 5.0);
    float3 max_fresnel = max(float3(1.0 - roughness), f0);
    return f0 + (max_fresnel - f0) * factor;
}

float3 pbr_direct_brdf(
    float3 normal,
    float3 view_dir,
    float3 light_dir,
    float3 light_radiance,
    float3 albedo,
    float roughness,
    float metallic,
    float3 f0
) {
    float ndotl = saturate(dot(normal, light_dir));
    if (ndotl <= 0.0) return float3(0.0);
    float ndotv = max(dot(normal, view_dir), 1e-4);
    float3 half_vector = normalize(view_dir + light_dir);
    float ndoth = saturate(dot(normal, half_vector));
    float hdotv = saturate(dot(half_vector, view_dir));

    float distribution = pbr_distribution_ggx(ndoth, roughness);
    float geometry = pbr_geometry_smith(ndotv, ndotl, roughness);
    float3 fresnel = pbr_fresnel_schlick(hdotv, f0);
    float3 specular = (distribution * geometry * fresnel) / max(4.0 * ndotv * ndotl, 1e-4);

    float3 diffuse_weight = (1.0 - fresnel) * (1.0 - metallic);
    float3 diffuse = diffuse_weight * albedo / PBR_PI;
    return (diffuse + specular) * (light_radiance * PBR_PI) * ndotl;
}

float3 pbr_sky_environment_reflection(
    float3 reflect_dir,
    float3 sun_dir,
    float3 sun_color,
    float3 sky_horizon,
    float3 sky_zenith,
    float roughness
) {
    float sky_t = saturate(reflect_dir.y * 0.5 + 0.5);
    float3 sky_color = lerp(sky_horizon, sky_zenith, sky_t);
    float smoothness = 1.0 - clamp(roughness, PBR_MIN_ROUGHNESS, 1.0);
    float sun_exponent = lerp(4.0, 96.0, smoothness * smoothness);
    float sun_lobe = pow(saturate(dot(reflect_dir, sun_dir)), sun_exponent) * smoothness * smoothness;
    return sky_color + sun_color * sun_lobe * 1.5;
}

float wboit_weight(float view_distance, float alpha) {
    float z_norm = max(view_distance, 0.1) * 0.05;
    float alpha_term = (alpha + 0.01) * (alpha + 0.01);
    float z_norm_squared = z_norm * z_norm;
    float z_sixth = z_norm * 0.1;
    float z_sixth_pow = z_sixth * z_sixth * z_sixth * z_sixth * z_sixth * z_sixth;
    float weight = alpha_term * (10.0 / (1e-5 + z_norm_squared + z_sixth_pow));
    return clamp(weight, 1e-2, 128.0);
}

float translucent_absorption_coefficient(float surface_alpha, float volume_absorption) {
    if (volume_absorption > 0.0) {
        return volume_absorption;
    }
    float transmittance = max(1.0 - saturate(surface_alpha), 1e-4);
    return -log(transmittance);
}

float translucent_extinction_distance(float absorption_coefficient) {
    if (absorption_coefficient <= 1e-4) {
        return TRANSLUCENT_MAX_TRACE_DISTANCE;
    }
    return clamp(
        TRANSLUCENT_EXTINCTION_LOG / absorption_coefficient,
        1.0,
        TRANSLUCENT_MAX_TRACE_DISTANCE);
}

float translucent_volumetric_alpha(float surface_alpha, float thickness, float volume_absorption) {
    float clamped_alpha = saturate(surface_alpha);
    float extra_thickness = max(thickness - 1.0, 0.0);
    if (extra_thickness <= 0.0) {
        return clamped_alpha;
    }
    float sigma = translucent_absorption_coefficient(clamped_alpha, volume_absorption);
    float transmittance = (1.0 - clamped_alpha) * exp(-sigma * extra_thickness);
    return saturate(1.0 - transmittance);
}

float translucent_depth_body_factor(float thickness) {
    float extra_thickness = max(thickness - 1.0, 0.0);
    float factor = 1.0 - exp(-TRANSLUCENT_DEPTH_DARKEN_RATE * extra_thickness);
    return lerp(1.0, TRANSLUCENT_DEPTH_DARKEN_FLOOR, factor);
}
