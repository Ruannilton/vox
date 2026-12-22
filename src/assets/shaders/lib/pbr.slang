static const float PBR_PI = 3.14159265359;
static const float PBR_MIN_ROUGHNESS = 0.04;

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
