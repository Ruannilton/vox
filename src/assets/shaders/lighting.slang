import common;
__exported import lib.ray_intersection;
__exported import lib.entity_light_eval;
__exported import lib.pbr;
import lib.surface_cache_common;
__exported import lib.sky_exposure_common;
import lib.clouds_common;

static const float AO_CURVE_OPEN     = 1.0;
static const float AO_CURVE_ONE_SIDE = 0.82;
static const float AO_CURVE_CORNER   = 0.58;
static const float AO_CURVE_PINCH    = 0.30;
static const float AO_FRACTION_SOFTEN = 0.5;

float corner_ao(bool side1, bool side2, bool corner) {
    if (side1 && side2) return AO_CURVE_PINCH;
    uint occlusion_level = uint(side1) + uint(side2) + uint(corner);
    if (occlusion_level == 0u) return AO_CURVE_OPEN;
    if (occlusion_level == 1u) return AO_CURVE_ONE_SIDE;
    return AO_CURVE_CORNER;
}

bool opaque_at_world_cached(int3 world_voxel, int3 cached_chunk, uint cached_slot) {
    int3 chunk_coord = world_voxel >> 5;
    uint slot = all(chunk_coord == cached_chunk) ? cached_slot : chunk_slot_at(chunk_coord);
    if (slot == NEIGHBOR_SLOT_INVALID) return false;
    return opaque_in_slot(slot, world_voxel & 31);
}

float voxel_ao(float3 world_position, float3 normal) {
    float3 abs_normal = abs(normal);
    if (max(abs_normal.x, max(abs_normal.y, abs_normal.z)) < 0.99) return 1.0;

    int3 normal_step = int3(round(normal));
    int3 tangent_u = (abs_normal.x > 0.5) ? int3(0, 1, 0) : int3(1, 0, 0);
    int3 tangent_v = (abs_normal.z > 0.5) ? int3(1, 0, 0) : int3(0, 0, 1);

    float3 snapped_position = lerp(world_position, round(world_position), step(0.99, abs_normal));
    int3   own_voxel = int3(floor(snapped_position - normal * 0.01));
    int3   neighbor_voxel = own_voxel + normal_step;
    float3 fraction = snapped_position - float3(own_voxel);
    float  weight_u = saturate(dot(fraction, float3(tangent_u)) * AO_FRACTION_SOFTEN);
    float  weight_v = saturate(dot(fraction, float3(tangent_v)) * AO_FRACTION_SOFTEN);

    int3 base_chunk = neighbor_voxel >> 5;
    uint base_slot = chunk_slot_at(base_chunk);
    int3 local_neighbor = neighbor_voxel & 31;

    bool edge_u_pos;
    bool edge_u_neg;
    bool edge_v_pos;
    bool edge_v_neg;
    bool corner_00;
    bool corner_10;
    bool corner_01;
    bool corner_11;

    if (all(local_neighbor >= 1) && all(local_neighbor <= 30)) {
        if (base_slot == NEIGHBOR_SLOT_INVALID) return AO_CURVE_OPEN;
        edge_u_pos = opaque_in_slot(base_slot, local_neighbor + tangent_u);
        edge_u_neg = opaque_in_slot(base_slot, local_neighbor - tangent_u);
        edge_v_pos = opaque_in_slot(base_slot, local_neighbor + tangent_v);
        edge_v_neg = opaque_in_slot(base_slot, local_neighbor - tangent_v);
        corner_00  = opaque_in_slot(base_slot, local_neighbor - tangent_u - tangent_v);
        corner_10  = opaque_in_slot(base_slot, local_neighbor + tangent_u - tangent_v);
        corner_01  = opaque_in_slot(base_slot, local_neighbor - tangent_u + tangent_v);
        corner_11  = opaque_in_slot(base_slot, local_neighbor + tangent_u + tangent_v);
    } else {
        edge_u_pos = opaque_at_world_cached(neighbor_voxel + tangent_u, base_chunk, base_slot);
        edge_u_neg = opaque_at_world_cached(neighbor_voxel - tangent_u, base_chunk, base_slot);
        edge_v_pos = opaque_at_world_cached(neighbor_voxel + tangent_v, base_chunk, base_slot);
        edge_v_neg = opaque_at_world_cached(neighbor_voxel - tangent_v, base_chunk, base_slot);
        corner_00  = opaque_at_world_cached(neighbor_voxel - tangent_u - tangent_v, base_chunk, base_slot);
        corner_10  = opaque_at_world_cached(neighbor_voxel + tangent_u - tangent_v, base_chunk, base_slot);
        corner_01  = opaque_at_world_cached(neighbor_voxel - tangent_u + tangent_v, base_chunk, base_slot);
        corner_11  = opaque_at_world_cached(neighbor_voxel + tangent_u + tangent_v, base_chunk, base_slot);
    }

    float ao_00 = corner_ao(edge_u_neg, edge_v_neg, corner_00);
    float ao_10 = corner_ao(edge_u_pos, edge_v_neg, corner_10);
    float ao_01 = corner_ao(edge_u_neg, edge_v_pos, corner_01);
    float ao_11 = corner_ao(edge_u_pos, edge_v_pos, corner_11);
    return lerp(lerp(ao_00, ao_10, weight_u), lerp(ao_01, ao_11, weight_u), weight_v);
}

float3 sample_block_light(float3 world_position, float3 normal) {
    float3 sample_pos = world_position + normal * 0.5;
    int3   base_voxel = int3(floor(sample_pos));
    float3 frac = saturate(sample_pos - float3(base_voxel));

    float3 c000 = float3(block_light_at_world(base_voxel));
    float3 c100 = float3(block_light_at_world(base_voxel + int3(1, 0, 0)));
    float3 c010 = float3(block_light_at_world(base_voxel + int3(0, 1, 0)));
    float3 c110 = float3(block_light_at_world(base_voxel + int3(1, 1, 0)));
    float3 c001 = float3(block_light_at_world(base_voxel + int3(0, 0, 1)));
    float3 c101 = float3(block_light_at_world(base_voxel + int3(1, 0, 1)));
    float3 c011 = float3(block_light_at_world(base_voxel + int3(0, 1, 1)));
    float3 c111 = float3(block_light_at_world(base_voxel + int3(1, 1, 1)));

    float3 cx00 = lerp(c000, c100, frac.x);
    float3 cx10 = lerp(c010, c110, frac.x);
    float3 cx01 = lerp(c001, c101, frac.x);
    float3 cx11 = lerp(c011, c111, frac.x);
    float3 cxy0 = lerp(cx00, cx10, frac.y);
    float3 cxy1 = lerp(cx01, cx11, frac.y);
    return lerp(cxy0, cxy1, frac.z) / 15.0;
}

float3 evaluate_direct_grid_lights(
    float3 world_position,
    float3 normal,
    float3 ray_origin,
    int3 own_voxel,
    bool shadows_enabled
) {
    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_ENABLED) == 0u) {
        return float3(0.0);
    }
    int cell_index = entity_light_grid_cell_from_world(world_position);
    if (cell_index < 0) {
        return float3(0.0);
    }
    uint2 header = entity_light_grid_headers_ptr()[uint(cell_index)];
    uint light_count = min(header.y, GRID_DIRECT_MAX_LIGHTS_PER_CELL);
    if (light_count == 0u) {
        return float3(0.0);
    }
    uint base_offset = header.x & 0xFFFFFu;
    float shadow_fade = shadows_enabled ? shadow_distance_fade(world_position) : 0.0;
    float3 total_radiance = float3(0.0);
    for (uint index = 0u; index < light_count; index++) {
        uint instance_index = entity_light_grid_indices_ptr()[base_offset + index];
        LightInstance instance = entity_light_instances_ptr()[instance_index];
        float3 local_radiance;
        float3 local_direction;
        float local_distance;
        evaluate_light_sample(
            instance,
            world_position,
            normal,
            instance.position,
            local_radiance,
            local_direction,
            local_distance);
        if (entity_light_luminance(local_radiance) <= 1e-6) {
            continue;
        }
        float visibility = 1.0;
        if (shadows_enabled && shadow_fade > 0.0 && (instance.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u) {
            float ray_limit = min(max(local_distance - 0.02, 0.0), light_globals.params.x);
            if (ray_limit > 0.02 &&
                trace_occluded_emitter(ray_origin, local_direction, ray_limit, own_voxel, instance.emitter_voxel)) {
                visibility = 1.0 - shadow_fade;
            }
        }
        total_radiance += local_radiance * visibility;
    }
    return min(total_radiance, float3(16.0));
}

float3 evaluate_direct_grid_lights_pbr(
    float3 world_position,
    float3 normal,
    float3 view_dir,
    float3 albedo,
    float roughness,
    float metallic,
    float3 f0,
    float3 ray_origin,
    int3 own_voxel,
    bool shadows_enabled
) {
    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_ENABLED) == 0u) {
        return float3(0.0);
    }
    int cell_index = entity_light_grid_cell_from_world(world_position);
    if (cell_index < 0) {
        return float3(0.0);
    }
    uint2 header = entity_light_grid_headers_ptr()[uint(cell_index)];
    uint light_count = min(header.y, GRID_DIRECT_MAX_LIGHTS_PER_CELL);
    if (light_count == 0u) {
        return float3(0.0);
    }
    uint base_offset = header.x & 0xFFFFFu;
    float shadow_fade = shadows_enabled ? shadow_distance_fade(world_position) : 0.0;
    float3 total_radiance = float3(0.0);
    for (uint index = 0u; index < light_count; index++) {
        uint instance_index = entity_light_grid_indices_ptr()[base_offset + index];
        LightInstance instance = entity_light_instances_ptr()[instance_index];
        float3 local_radiance;
        float3 local_direction;
        float local_distance;
        evaluate_light_sample(
            instance,
            world_position,
            normal,
            instance.position,
            local_radiance,
            local_direction,
            local_distance);
        if (entity_light_luminance(local_radiance) <= 1e-6) {
            continue;
        }
        float visibility = 1.0;
        if (shadows_enabled && shadow_fade > 0.0 && (instance.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u) {
            float ray_limit = min(max(local_distance - 0.02, 0.0), light_globals.params.x);
            if (ray_limit > 0.02 &&
                trace_occluded_emitter(ray_origin, local_direction, ray_limit, own_voxel, instance.emitter_voxel)) {
                visibility = 1.0 - shadow_fade;
            }
        }
        float ndotl = saturate(dot(normal, local_direction));
        float3 incoming_radiance = ndotl > 1e-4 ? (local_radiance / ndotl) : float3(0.0);
        total_radiance += pbr_direct_brdf(
            normal,
            view_dir,
            local_direction,
            incoming_radiance * visibility,
            albedo,
            roughness,
            metallic,
            f0);
    }
    return min(total_radiance, float3(24.0));
}

float3 shade_surface_precomputed(
    float3 world_position,
    float3 normal,
    float3 albedo,
    float roughness,
    float metallic,
    uint block_id,
    int2 pixel,
    float ambient_weight,
    bool allow_ray_shadows,
    float sky_exposure,
    float camera_distance,
    float3 view_dir,
    out int3 out_own_voxel,
    float precomputed_sun_visibility,
    bool use_precomputed_sun_shadow
) {
    uint render_flags = light_globals.counts.z;
    bool is_dynamic_entity = is_dynamic_entity_guide(block_id);
    float3 emission = is_dynamic_entity ? float3(0.0) : global_block_registry[block_id & 0x7FFFFFFFu].emission_color;
    if ((render_flags & RENDER_FLAG_LIT) == 0u) {
        out_own_voxel = int3(0);
        if (light_globals.counts.y == 0u) {
            return albedo + emission;
        }
        return float3(0.0);
    }

    int3   own_voxel;
    float3 ray_origin = compute_voxel_ray_origin(world_position, normal, block_id, own_voxel);
    out_own_voxel = own_voxel;
    float safe_roughness = clamp(roughness, PBR_MIN_ROUGHNESS, 1.0);
    float safe_metallic = saturate(metallic);
    float3 f0 = lerp(float3(0.04), albedo, safe_metallic);

    float3 sun_direction = light_globals.sun_direction.xyz;
    float  normal_dot_sun = max(dot(normal, sun_direction), 0.0);
    float  untraced_sun = sky_exposure_untraced_sun(sky_exposure);
    float  sun_visibility = 0.0;
    if (normal_dot_sun > 0.0) {
        if (use_precomputed_sun_shadow) {
            sun_visibility = precomputed_sun_visibility;
        } else if (!allow_ray_shadows || (render_flags & RENDER_FLAG_SUN_SHADOWS) == 0u) {
            sun_visibility = untraced_sun;
        } else {
            float shadow_fade = shadow_distance_fade(world_position);
            if (shadow_fade <= 0.0) {
                sun_visibility = untraced_sun;
            } else {
                float traced_sun = trace_occluded(ray_origin, sun_direction, light_globals.params.x, own_voxel) ? 0.0 : 1.0;
                sun_visibility = lerp(untraced_sun, traced_sun, shadow_fade);
            }
        }
    }
    if (light_globals.counts.y == 1u) return float3(sun_visibility);
    float3 sun_radiance = light_globals.sun_color.rgb * (sun_visibility * cloud_shadow(world_position) * 1.4);
    float3 sun = pbr_direct_brdf(
        normal,
        view_dir,
        sun_direction,
        sun_radiance,
        albedo,
        safe_roughness,
        safe_metallic,
        f0);

    float ao = 1.0;
    if (!is_dynamic_entity && (render_flags & RENDER_FLAG_VOXEL_AO) != 0u) {
        if (camera_distance < 96.0) {
            float ao_fade = saturate((96.0 - camera_distance) / 16.0);
            ao = lerp(1.0, voxel_ao(world_position, normal), light_globals.params.y * ao_fade);
        }
    }
    float sky_factor = sky_exposure_ambient_factor(sky_exposure);
    if (light_globals.counts.y == 2u) return float3(ao * sky_factor);
    float3 sky_ambient = lerp(
        light_globals.sky_horizon.rgb,
        light_globals.sky_zenith.rgb,
        normal.y * 0.5 + 0.5) * sky_factor;

    float3 block_light = float3(0.0);
    if ((render_flags & ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT) != 0u) {
        block_light = sample_block_light(world_position, normal) * light_globals.params.z;
    }
    if (light_globals.counts.y == 3u) return block_light;

    float ndotv = max(dot(normal, view_dir), 1e-4);
    float3 fresnel_ibl = pbr_fresnel_schlick_roughness(ndotv, f0, safe_roughness);
    float3 kd_ibl = (1.0 - fresnel_ibl) * (1.0 - safe_metallic);
    float3 ambient_diffuse = kd_ibl * albedo * (sky_ambient * 0.45 * ambient_weight + block_light) * ao;
    float3 reflect_dir = reflect(-view_dir, normal);
    float3 sky_environment = pbr_sky_environment_reflection(
        reflect_dir,
        sun_direction,
        light_globals.sun_color.rgb,
        light_globals.sky_horizon.rgb,
        light_globals.sky_zenith.rgb,
        safe_roughness);
    float3 ambient_specular = fresnel_ibl * sky_environment * lerp(0.55, 0.12, safe_roughness) * ao * sky_factor;

    float3 entity_direct = float3(0.0);
    if ((render_flags & ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR) != 0u) {
        uint* light_state = entity_light_state_ptr();
        uint frame_slot = light_globals.viewport_and_frame.w;
        uint active_lights = min(light_state[frame_slot * LIGHT_STATE_WORDS_PER_FRAME], light_globals.counts.w);
        if (active_lights > 0u) {
            entity_direct = direct_filtered_image[pixel].rgb * kd_ibl * albedo;
        }
    } else if ((render_flags & RENDER_FLAG_DIRECT_GRID) != 0u) {
        bool entity_shadows = allow_ray_shadows && (render_flags & RENDER_FLAG_ENTITY_SHADOWS) != 0u;
        entity_direct = evaluate_direct_grid_lights_pbr(
            world_position,
            normal,
            view_dir,
            albedo,
            safe_roughness,
            safe_metallic,
            f0,
            ray_origin,
            own_voxel,
            entity_shadows);
    }
    if (light_globals.counts.y == 4u) return entity_direct;

    return sun + ambient_diffuse + ambient_specular + entity_direct + emission;
}

float3 shade_surface(
    float3 world_position,
    float3 normal,
    float3 albedo,
    float roughness,
    float metallic,
    uint block_id,
    int2 pixel,
    float ambient_weight,
    bool allow_ray_shadows
) {
    float3 camera_delta = world_position - push_constants.camera_position;
    float camera_distance = length(camera_delta);
    float3 view_dir = -camera_delta / max(camera_distance, 1e-4);
    float sky_exposure = sky_exposure_at_surface(world_position, normal);
    int3 own_voxel;
    return shade_surface_precomputed(
        world_position,
        normal,
        albedo,
        roughness,
        metallic,
        block_id,
        pixel,
        ambient_weight,
        allow_ray_shadows,
        sky_exposure,
        camera_distance,
        view_dir,
        own_voxel,
        0.0,
        false);
}

void shade_translucent_surface(
    float3 world_position,
    float3 normal,
    float3 albedo,
    float base_alpha,
    float thickness,
    float roughness,
    float metallic,
    uint block_id,
    out float3 out_color,
    out float out_effective_alpha
) {
    uint render_flags = light_globals.counts.z;
    float3 emission = global_block_registry[block_id & 0x7FFFFFFFu].emission_color;
    float3 view_dir = normalize(push_constants.camera_position - world_position);
    float ndotv = max(dot(normal, view_dir), 1e-4);
    float fresnel_grazing = pbr_fresnel_schlick(ndotv, float3(0.04)).r;
    out_effective_alpha = saturate(base_alpha + fresnel_grazing * (1.0 - base_alpha));

    float depth_body_factor = translucent_depth_body_factor(thickness);
    float3 body_albedo = albedo * depth_body_factor;

    if ((render_flags & RENDER_FLAG_LIT) == 0u) {
        out_color = min(body_albedo + emission, float3(32.0));
        return;
    }

    int3 own_voxel;
    float3 ray_origin = compute_voxel_ray_origin(world_position, normal, block_id, own_voxel);
    float safe_roughness = clamp(roughness, PBR_MIN_ROUGHNESS, 1.0);
    float safe_metallic = saturate(metallic);
    float3 f0 = lerp(float3(0.04), albedo, safe_metallic);

    float3 sun_direction = light_globals.sun_direction.xyz;
    float normal_dot_sun = max(dot(normal, sun_direction), 0.0);
    float sky_exposure = sky_exposure_at_surface(world_position, normal);
    float sky_factor = sky_exposure_ambient_factor(sky_exposure);
    float untraced_sun = sky_exposure_untraced_sun(sky_exposure);
    float sun_visibility = untraced_sun;
    if (normal_dot_sun > 0.0 && (render_flags & RENDER_FLAG_SUN_SHADOWS) != 0u) {
        float shadow_fade = shadow_distance_fade(world_position);
        if (shadow_fade > 0.0) {
            float traced_sun = trace_occluded(ray_origin, sun_direction, light_globals.params.x, own_voxel) ? 0.0 : 1.0;
            sun_visibility = lerp(untraced_sun, traced_sun, shadow_fade);
        }
    }
    float3 sun = pbr_direct_brdf(
        normal,
        view_dir,
        sun_direction,
        light_globals.sun_color.rgb * (sun_visibility * cloud_shadow(world_position) * 1.4),
        body_albedo,
        safe_roughness,
        safe_metallic,
        f0);

    float3 sky_ambient = lerp(
        light_globals.sky_horizon.rgb,
        light_globals.sky_zenith.rgb,
        normal.y * 0.5 + 0.5);
    float3 indirect_ambient = sky_ambient * (0.5 * sky_factor);
    if ((render_flags & RENDER_FLAG_GI_SURFACE_CACHE) != 0u
        && rt_globals.surface_cache_globals_address != 0ull) {
        float maximum_distance = rt_globals.gi_parameters.w;
        float camera_distance = length(world_position - push_constants.camera_position);
        if (maximum_distance > 0.0 && camera_distance < maximum_distance) {
            float fade_width = min(16.0, maximum_distance * 0.25);
            float rt_weight = saturate((maximum_distance - camera_distance) / max(fade_width, 1e-3));
            float4 sc_sample = sc_sample_world_surface(
                surface_cache_globals_ptr(), world_position, normal, block_id, false);
            if (sc_sample.a > 0.0) {
                indirect_ambient = lerp(indirect_ambient, sc_sample.rgb, rt_weight);
            }
        }
    }
    float3 block_light = float3(0.0);
    if ((render_flags & ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT) != 0u) {
        block_light = sample_block_light(world_position, normal) * light_globals.params.z;
    }
    float3 fresnel_ibl = pbr_fresnel_schlick_roughness(ndotv, f0, safe_roughness);
    float3 kd_ibl = (1.0 - fresnel_ibl) * (1.0 - safe_metallic);
    float3 ambient_diffuse = kd_ibl * body_albedo * (indirect_ambient + block_light);
    float3 reflect_dir = reflect(-view_dir, normal);
    float3 sky_environment = pbr_sky_environment_reflection(
        reflect_dir,
        sun_direction,
        light_globals.sun_color.rgb,
        light_globals.sky_horizon.rgb,
        light_globals.sky_zenith.rgb,
        safe_roughness);
    float3 ambient_specular = fresnel_ibl * sky_environment * lerp(0.75, 0.18, safe_roughness) * sky_factor;

    float3 entity_direct = float3(0.0);
    if ((render_flags & RENDER_FLAG_DIRECT_GRID) != 0u) {
        bool entity_shadows = (render_flags & RENDER_FLAG_ENTITY_SHADOWS) != 0u;
        entity_direct = evaluate_direct_grid_lights_pbr(
            world_position,
            normal,
            view_dir,
            body_albedo,
            safe_roughness,
            safe_metallic,
            f0,
            ray_origin,
            own_voxel,
            entity_shadows);
    }

    out_color = min(sun + ambient_diffuse + ambient_specular + entity_direct + emission, float3(32.0));
}
