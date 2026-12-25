import common;

uint entity_light_pcg_hash(uint value) {
    return pcg_hash(value);
}

float2 entity_light_rand_pair(uint seed) {
    float u1 = float(pcg_hash(seed)) * (1.0 / 4294967296.0);
    float u2 = float(pcg_hash(seed ^ 0x85EBCA6Bu)) * (1.0 / 4294967296.0);
    return float2(u1, u2);
}

float entity_light_range_window(float distance_value, float max_range) {
    if (distance_value >= max_range || max_range <= 1e-5) return 0.0;
    float ratio = distance_value / max_range;
    float ratio_squared = ratio * ratio;
    float window = saturate(1.0 - ratio_squared * ratio_squared);
    return window * window;
}

float entity_light_luminance(float3 radiance) {
    return dot(radiance, float3(0.2126, 0.7152, 0.0722));
}

float3 sample_aura_point(LightInstance instance, float3 surface_position, uint seed) {
    float3 extents = max(instance.param_vec, float3(0.05));
    uint flags = instance.packed_meta & 0xFF0u;
    float3 center = instance.position;
    float2 random_values = entity_light_rand_pair(seed);

    if ((flags & LIGHT_FLAG_AURA_BOX) != 0u) {
        float3 delta = surface_position - center;
        float weight_x = extents.y * extents.z * max(abs(delta.x) - extents.x + 0.15, 0.05);
        float weight_y = extents.x * extents.z * max(abs(delta.y) - extents.y + 0.15, 0.05);
        float weight_z = extents.x * extents.y * max(abs(delta.z) - extents.z + 0.15, 0.05);
        float total_weight = weight_x + weight_y + weight_z;
        float pick = random_values.x * total_weight;
        float sample_u = random_values.y * 2.0 - 1.0;
        float sample_v = (float(pcg_hash(seed ^ 0xC2B2AE35u)) * (1.0 / 4294967296.0)) * 2.0 - 1.0;
        float3 local_offset;
        if (pick < weight_x) {
            float sign_x = delta.x >= 0.0 ? 1.0 : -1.0;
            local_offset = float3(sign_x * extents.x, sample_u * extents.y, sample_v * extents.z);
        } else if (pick < weight_x + weight_y) {
            float sign_y = delta.y >= 0.0 ? 1.0 : -1.0;
            local_offset = float3(sample_u * extents.x, sign_y * extents.y, sample_v * extents.z);
        } else {
            float sign_z = delta.z >= 0.0 ? 1.0 : -1.0;
            local_offset = float3(sample_u * extents.x, sample_v * extents.y, sign_z * extents.z);
        }
        return center + local_offset;
    }

    float3 to_surface = normalize(surface_position - center + float3(1e-6, 0.0, 0.0));
    float z = random_values.x;
    float phi = 6.28318530718 * random_values.y;
    float radial = sqrt(max(0.0, 1.0 - z * z));
    float3 reference = abs(to_surface.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
    float3 tangent = normalize(cross(reference, to_surface));
    float3 bitangent = cross(to_surface, tangent);
    float3 hemisphere = tangent * (radial * cos(phi)) + bitangent * (radial * sin(phi)) + to_surface * z;
    return center + hemisphere * extents;
}

uint pack_aura_local_point(LightInstance instance, float3 sample_point) {
    float3 extents = max(instance.param_vec, float3(0.05));
    float3 normalized = clamp((sample_point - instance.position) / extents, float3(-1.0), float3(1.0)) * 0.5 + 0.5;
    uint quantized_x = min(uint(round(normalized.x * 1023.0)), 1023u);
    uint quantized_y = min(uint(round(normalized.y * 1023.0)), 1023u);
    uint quantized_z = min(uint(round(normalized.z * 1023.0)), 1023u);
    // bits 0..9 = x | bits 10..19 = y | bits 20..29 = z
    return quantized_x | (quantized_y << 10u) | (quantized_z << 20u);
}

float3 unpack_aura_local_point(LightInstance instance, uint packed_point) {
    float3 normalized = float3(
        float(packed_point & 1023u) / 1023.0,
        float((packed_point >> 10u) & 1023u) / 1023.0,
        float((packed_point >> 20u) & 1023u) / 1023.0
    ) * 2.0 - 1.0;
    return instance.position + normalized * max(instance.param_vec, float3(0.05));
}

float3 resolve_light_sample_point(
    LightInstance instance,
    float3 surface_position,
    uint packed_sample,
    bool is_new_sample,
    uint seed,
    out uint out_packed_sample
) {
    uint light_type = instance.packed_meta & 0xFu;
    if (light_type == LIGHT_TYPE_AURA) {
        if (is_new_sample) {
            float3 point_world = sample_aura_point(instance, surface_position, seed);
            out_packed_sample = pack_aura_local_point(instance, point_world);
            return point_world;
        }
        out_packed_sample = packed_sample;
        return unpack_aura_local_point(instance, packed_sample);
    }
    out_packed_sample = 0u;
    return instance.position;
}

void evaluate_light_sample(
    LightInstance instance,
    float3 surface_position,
    float3 surface_normal,
    float3 sample_point,
    out float3 out_radiance,
    out float3 out_ray_direction,
    out float out_ray_distance
) {
    uint light_type = instance.packed_meta & 0xFu;
    float3 color_intensity = instance.color_intensity;
    float max_range = instance.range;
    out_radiance = float3(0.0);
    out_ray_direction = float3(0.0, 1.0, 0.0);
    out_ray_distance = 0.0;

    if (light_type == LIGHT_TYPE_DIRECTIONAL) {
        float3 direction = normalize(instance.param_vec);
        float3 delta = surface_position - instance.position;
        float axial = dot(delta, direction);
        if (axial <= 0.0 || axial >= max_range) return;
        float half_width = max(float(instance.packed_extra & 0xFFFFu) / 256.0, 0.25);
        float half_height = max(float((instance.packed_extra >> 16u) & 0xFFFFu) / 256.0, 0.25);
        float3 reference = abs(direction.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
        float3 tangent = normalize(cross(reference, direction));
        float3 bitangent = cross(direction, tangent);
        float u_distance = abs(dot(delta, tangent));
        float v_distance = abs(dot(delta, bitangent));
        float beam_mask = (1.0 - smoothstep(half_width * 0.65, half_width, u_distance)) *
                          (1.0 - smoothstep(half_height * 0.65, half_height, v_distance));
        if (beam_mask <= 0.0) return;
        float3 to_source = -direction;
        float normal_dot_light = max(dot(surface_normal, to_source), 0.0);
        if (normal_dot_light <= 0.0) return;
        out_ray_direction = to_source;
        out_ray_distance = axial;
        out_radiance = color_intensity * (beam_mask * entity_light_range_window(axial, max_range) * normal_dot_light);
        return;
    }

    float3 to_light = sample_point - surface_position;
    float distance_to_light = length(to_light);
    if (distance_to_light >= max_range) {
        out_ray_distance = distance_to_light;
        return;
    }
    float3 ray_direction = distance_to_light <= 1e-5 ? surface_normal : (to_light / distance_to_light);
    float window = entity_light_range_window(distance_to_light, max_range);
    out_ray_direction = ray_direction;
    out_ray_distance = distance_to_light;
    if (window <= 0.0) return;

    if (light_type == LIGHT_TYPE_AURA) {
        float softness = max(instance.param_scalar, 0.25);
        float3 extents = max(instance.param_vec, float3(0.05));
        float effective_radius = max(extents.x, max(extents.y, extents.z));
        float wrap = 0.25 * saturate(1.0 - distance_to_light / (2.0 * effective_radius + softness));
        float diffuse = saturate((dot(surface_normal, ray_direction) + wrap) / (1.0 + wrap));
        if (diffuse <= 0.0) return;
        float attenuation = diffuse * window / (distance_to_light * distance_to_light + softness * softness);
        out_radiance = color_intensity * attenuation;
        return;
    }

    float softness = max(instance.param_scalar, 0.25);
    float normal_dot_light = max(dot(surface_normal, ray_direction), 0.0);
    if (normal_dot_light <= 0.0) return;
    float attenuation = normal_dot_light * window / (distance_to_light * distance_to_light + softness * softness);
    if (light_type == LIGHT_TYPE_SPOT) {
        float cos_inner = (float(instance.packed_extra & 0xFFFFu) / 65535.0) * 2.0 - 1.0;
        float cos_outer = (float((instance.packed_extra >> 16u) & 0xFFFFu) / 65535.0) * 2.0 - 1.0;
        float spot_cos = dot(-ray_direction, normalize(instance.param_vec));
        float cone = smoothstep(cos_outer, cos_inner, spot_cos);
        if (cone <= 0.0) return;
        attenuation *= cone;
    }
    out_radiance = color_intensity * attenuation;
}

int entity_light_grid_cell_from_world(float3 world_position) {
    float cell_size = float(max(light_globals.entity_grid_origin_cell.w, 1));
    int3 cell = int3(floor(world_position / cell_size)) - light_globals.entity_grid_origin_cell.xyz;
    int3 dimensions = int3(light_globals.entity_grid_dims.xyz);
    if (any(cell < 0) || any(cell >= dimensions)) return -1;
    return cell.x + dimensions.x * (cell.z + dimensions.z * cell.y);
}

int lookup_light_instance_by_stable_id(uint stable_id) {
    if (stable_id == 0u) return -1;
    uint2* light_id_table = entity_light_id_table_ptr();
    uint slot = pcg_hash(stable_id) & (LIGHT_ID_TABLE_CAPACITY - 1u);
    for (uint probe = 0u; probe < 8u; probe++) {
        uint2 entry = light_id_table[(slot + probe) & (LIGHT_ID_TABLE_CAPACITY - 1u)];
        if (entry.x == 0u) return -1;
        if (entry.x == stable_id) return int(entry.y) - 1;
    }
    return -1;
}

// bits 0..16 = animation_factor Q2.14 (0..4.0) para POINT/AURA com flicker; 0 = 1.0
uint pack_light_animation_factor(float animation_factor) {
    return clamp(uint(round(saturate(animation_factor * 0.25) * 65535.0)), 1u, 65535u);
}

float entity_light_mean_radiance_scale(LightInstance instance) {
    uint light_type = instance.packed_meta & 0xFu;
    if (light_type != LIGHT_TYPE_POINT && light_type != LIGHT_TYPE_AURA) {
        return 1.0;
    }
    uint encoded = instance.packed_extra & 0xFFFFu;
    if (encoded == 0u) {
        return 1.0;
    }
    float animation_factor = max(float(encoded) * (4.0 / 65535.0), 0.05);
    return clamp(1.0 / animation_factor, 0.25, 4.0);
}
