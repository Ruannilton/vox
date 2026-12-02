import common;

static const float INTERSECT_TRIANGLE_EPSILON = 1e-8;
static const float SHADOW_RAY_MESH_EPSILON    = 1e-3;
static const float SPARSE_AXIS_EPSILON        = 1e-6;
static const float SPARSE_STEP_EPSILON        = 1e-4;
static const int   SPARSE_DDA_MAX_STEPS       = 96;

static const float AO_CURVE_OPEN     = 1.0;
static const float AO_CURVE_ONE_SIDE = 0.82;
static const float AO_CURVE_CORNER   = 0.58;
static const float AO_CURVE_PINCH    = 0.30;
static const float AO_FRACTION_SOFTEN = 0.5;

float exit_t(float3 ro, float3 inv_rd, float3 rd, int3 cell_min, int3 cell_size) {
    float3 bound = float3(cell_min) + float3(rd.x > 0 ? float(cell_size.x) : 0.0,
                                             rd.y > 0 ? float(cell_size.y) : 0.0,
                                             rd.z > 0 ? float(cell_size.z) : 0.0);
    float3 t = (bound - ro) * inv_rd;
    return min(t.x, min(t.y, t.z));
}

bool intersect_triangle(
    float3 ray_origin,
    float3 ray_direction,
    float3 vertex0,
    float3 vertex1,
    float3 vertex2,
    float t_min,
    float t_best,
    out float hit_t,
    out float3 hit_normal
) {
    float3 edge1 = vertex1 - vertex0;
    float3 edge2 = vertex2 - vertex0;
    hit_t = 0.0;
    hit_normal = float3(0.0, 1.0, 0.0);
    float3 pvec = cross(ray_direction, edge2);
    float determinant = dot(edge1, pvec);
    if (abs(determinant) < INTERSECT_TRIANGLE_EPSILON) return false;
    float inverse_determinant = 1.0 / determinant;
    float3 tvec = ray_origin - vertex0;
    float u = dot(tvec, pvec) * inverse_determinant;
    if (u < 0.0 || u > 1.0) return false;
    float3 qvec = cross(tvec, edge1);
    float v = dot(ray_direction, qvec) * inverse_determinant;
    if (v < 0.0 || u + v > 1.0) return false;
    float t = dot(edge2, qvec) * inverse_determinant;
    if (t <= t_min || t >= t_best) return false;
    hit_t = t;
    hit_normal = normalize(cross(edge1, edge2));
    return true;
}

bool intersect_voxel_mesh(
    int3 world_voxel,
    BlockDefinition def,
    MeshTemplate tmpl,
    float3 ray_origin,
    float3 ray_direction,
    float t_min,
    inout float t_best,
    out float3 hit_normal,
    bool any_hit
) {
    float3 voxel_min_world = float3(world_voxel);
    bool found = false;
    float3 candidate_normal = float3(0.0, 1.0, 0.0);
    hit_normal = candidate_normal;

    if ((tmpl.flags & TEMPLATE_FLAG_HEAVY) != 0u) {
        HeavyTemplate heavy = heavy_templates[tmpl.heavy_index];
        for (uint meshlet_index = heavy.meshlet_base;
             meshlet_index < heavy.meshlet_base + heavy.meshlet_count;
             meshlet_index++) {
            TemplateMeshlet meshlet = template_meshlets[meshlet_index];
            float3 meshlet_center = voxel_min_world + rotate_vertex_yaw(
                float3(meshlet.center_x, meshlet.center_y, meshlet.center_z), def.rotation);
            float3 to_center = meshlet_center - ray_origin;
            float3 closest_point = ray_origin + ray_direction *
                clamp(dot(to_center, ray_direction), t_min, t_best);
            if (distance(closest_point, meshlet_center) > meshlet.radius) continue;

            for (uint tri = 0; tri < meshlet.triangle_count; tri++) {
                uint packed_tri = template_triangles[meshlet.triangle_offset + tri];
                uint3 indices = uint3(packed_tri & 0xFFu, (packed_tri >> 8u) & 0xFFu, (packed_tri >> 16u) & 0xFFu);
                float3 vertex0 = voxel_min_world + rotate_vertex_yaw(template_vertices[meshlet.vertex_offset + indices.x].xyz, def.rotation);
                float3 vertex1 = voxel_min_world + rotate_vertex_yaw(template_vertices[meshlet.vertex_offset + indices.y].xyz, def.rotation);
                float3 vertex2 = voxel_min_world + rotate_vertex_yaw(template_vertices[meshlet.vertex_offset + indices.z].xyz, def.rotation);
                float triangle_t;
                float3 triangle_normal;
                if (intersect_triangle(ray_origin, ray_direction, vertex0, vertex1, vertex2,
                                       t_min, t_best, triangle_t, triangle_normal)) {
                    if (any_hit) return true;
                    t_best = triangle_t;
                    candidate_normal = triangle_normal;
                    found = true;
                }
            }
        }
    } else {
        for (uint tri = 0; tri < tmpl.triangle_count; tri++) {
            uint packed_tri = template_triangles[tmpl.triangle_offset + tri];
            uint3 indices = uint3(packed_tri & 0xFFu, (packed_tri >> 8u) & 0xFFu, (packed_tri >> 16u) & 0xFFu);
            float3 vertex0 = voxel_min_world + rotate_vertex_yaw(template_vertices[tmpl.vertex_offset + indices.x].xyz, def.rotation);
            float3 vertex1 = voxel_min_world + rotate_vertex_yaw(template_vertices[tmpl.vertex_offset + indices.y].xyz, def.rotation);
            float3 vertex2 = voxel_min_world + rotate_vertex_yaw(template_vertices[tmpl.vertex_offset + indices.z].xyz, def.rotation);
            float triangle_t;
            float3 triangle_normal;
            if (intersect_triangle(ray_origin, ray_direction, vertex0, vertex1, vertex2,
                                   t_min, t_best, triangle_t, triangle_normal)) {
                if (any_hit) return true;
                t_best = triangle_t;
                candidate_normal = triangle_normal;
                found = true;
            }
        }
    }

    if (found && dot(candidate_normal, ray_direction) > 0.0) candidate_normal = -candidate_normal;
    hit_normal = candidate_normal;
    return found;
}

float3 rotate_vector_yaw(float3 v, uint rotation) {
    return rotate_vertex_yaw(v, rotation) - rotate_vertex_yaw(float3(0.0), rotation);
}

bool sparse_intersect_voxel(
    int3 world_voxel,
    BlockDefinition def,
    float3 ray_origin,
    float3 ray_direction,
    float t_min,
    inout float t_best,
    out float3 hit_normal,
    out float3 hit_color,
    bool any_hit
) {
    hit_normal = float3(0.0, 1.0, 0.0);
    hit_color = float3(0.0);

    SparseTemplateDescriptor descriptor = sparse_template_descriptors[def.mesh_template_index];
    uint inverse_rotation = (4u - (def.rotation & 3u)) & 3u;

    float3 voxel_origin = ray_origin - float3(world_voxel);
    float3 local_origin = rotate_vertex_yaw(voxel_origin, inverse_rotation);
    float3 local_direction = rotate_vertex_yaw(voxel_origin + ray_direction, inverse_rotation) - local_origin;

    uint source_x = max(descriptor.source_size_x, 1u);
    uint source_y = max(descriptor.source_size_y, 1u);
    uint source_z = max(descriptor.source_size_z, 1u);
    float max_dimension = float(max(source_x, max(source_y, source_z)));
    float3 grid_scale = float3(
        32.0 * max_dimension / float(source_x),
        32.0 * max_dimension / float(source_y),
        32.0 * max_dimension / float(source_z));
    float3 grid_offset = float3(
        (1.0 - float(source_x) / max_dimension) * 0.5,
        0.0,
        (1.0 - float(source_z) / max_dimension) * 0.5);

    float3 grid_origin = (local_origin - grid_offset) * grid_scale;
    float3 grid_direction_in = local_direction * grid_scale;
    float3 grid_direction = float3(
        abs(grid_direction_in.x) < SPARSE_AXIS_EPSILON ? SPARSE_AXIS_EPSILON : grid_direction_in.x,
        abs(grid_direction_in.y) < SPARSE_AXIS_EPSILON ? SPARSE_AXIS_EPSILON : grid_direction_in.y,
        abs(grid_direction_in.z) < SPARSE_AXIS_EPSILON ? SPARSE_AXIS_EPSILON : grid_direction_in.z);
    float3 inverse_direction = 1.0 / grid_direction;

    float3 box_t0 = (float3(0.0) - grid_origin) * inverse_direction;
    float3 box_t1 = (float3(SPARSE_GRID_SIZE) - grid_origin) * inverse_direction;
    float3 box_tmin = min(box_t0, box_t1);
    float3 box_tmax = max(box_t0, box_t1);
    float t_enter = max(max(box_tmin.x, box_tmin.y), box_tmin.z);
    float t_exit = min(min(box_tmax.x, box_tmax.y), box_tmax.z);
    float t_start = max(t_enter, t_min);
    float t_limit = min(t_exit, t_best);
    if (t_start >= t_limit) return false;

    float3 step_sign = sign(grid_direction);
    float3 step_positive = step_sign * 0.5 + 0.5;
    float3 t_delta = abs(inverse_direction);

    float t = t_start;
    float3 position = grid_origin + grid_direction * (t + SPARSE_STEP_EPSILON);
    int3 cell = clamp(int3(floor(position)), int3(0), int3(SPARSE_GRID_SIZE - 1));
    float3 t_axis = (float3(cell) + step_positive - grid_origin) * inverse_direction;
    int entry_axis = -1;
    if (t_enter > t_min) {
        entry_axis = box_tmin.x > box_tmin.y
            ? (box_tmin.x > box_tmin.z ? 0 : 2)
            : (box_tmin.y > box_tmin.z ? 1 : 2);
    }

    [loop] for (int step = 0; step < SPARSE_DDA_MAX_STEPS && t < t_limit; step++) {
        uint linear = uint(cell.x) + 32u * (uint(cell.z) + 32u * uint(cell.y));
        uint word = sparse_bitmasks[descriptor.bitmask_word_offset + (linear >> 5u)];

        if (word == 0u) {
            float t_row_exit = min(t_axis.y, t_axis.z);
            if (t_row_exit >= t_limit) return false;
            entry_axis = t_axis.y < t_axis.z ? 1 : 2;
            t = t_row_exit;
            position = grid_origin + grid_direction * (t + SPARSE_STEP_EPSILON);
            cell = clamp(int3(floor(position)), int3(0), int3(SPARSE_GRID_SIZE - 1));
            t_axis = (float3(cell) + step_positive - grid_origin) * inverse_direction;
            continue;
        }

        if (((word >> (linear & 31u)) & 1u) != 0u) {
            float t_hit = entry_axis < 0 ? t_start : t;
            if (t_hit >= t_best) return false;
            if (any_hit) return true;

            float3 local_normal;
            if (entry_axis < 0) {
                float3 magnitude = abs(grid_direction);
                uint dominant_axis = magnitude.x > magnitude.y
                    ? (magnitude.x > magnitude.z ? 0u : 2u)
                    : (magnitude.y > magnitude.z ? 1u : 2u);
                local_normal = float3(0.0);
                local_normal[dominant_axis] = -step_sign[dominant_axis];
            } else {
                local_normal = float3(0.0);
                local_normal[entry_axis] = -step_sign[entry_axis];
            }

            uint color_word = sparse_color_indices[(descriptor.color_offset >> 2u) + (linear >> 2u)];
            uint color_index = (color_word >> ((linear & 3u) * 8u)) & 0xFFu;
            uint palette_entry = sparse_palettes[descriptor.palette_offset + min(color_index, descriptor.palette_count - 1u)];

            t_best = t_hit;
            hit_normal = rotate_vector_yaw(local_normal, def.rotation & 3u);
            hit_color = float3(
                float(palette_entry & 0xFFu),
                float((palette_entry >> 8u) & 0xFFu),
                float((palette_entry >> 16u) & 0xFFu)) / 255.0;
            return true;
        }

        uint advance_axis = t_axis.x < t_axis.y
            ? (t_axis.x < t_axis.z ? 0u : 2u)
            : (t_axis.y < t_axis.z ? 1u : 2u);
        t = t_axis[advance_axis];
        t_axis[advance_axis] += t_delta[advance_axis];
        cell[advance_axis] += int(step_sign[advance_axis]);
        entry_axis = int(advance_axis);
        if (cell[advance_axis] < 0 || cell[advance_axis] >= SPARSE_GRID_SIZE) return false;
    }
    return false;
}

bool trace_occluded_emitter(float3 ray_origin, float3 ray_direction_in, float maximum_distance, int3 ignore_voxel, int3 ignore_emitter_voxel) {
    float3 ray_direction = float3(abs(ray_direction_in.x) < 1e-6 ? 1e-6 : ray_direction_in.x,
                                  abs(ray_direction_in.y) < 1e-6 ? 1e-6 : ray_direction_in.y,
                                  abs(ray_direction_in.z) < 1e-6 ? 1e-6 : ray_direction_in.z);
    float3 inverse_direction = 1.0 / ray_direction;
    float t = 0.0;

    [loop] for (uint iteration = 0; iteration < 192 && t < maximum_distance; iteration++) {
        float3 position = ray_origin + ray_direction * (t + 1e-3);
        int3 world_voxel = int3(floor(position));
        int3 chunk_coordinate = world_voxel >> 5;
        uint slot = chunk_slot_at(chunk_coordinate);

        int3 cell_min, cell_size;
        if (slot == NEIGHBOR_SLOT_INVALID ||
            (chunk_headers[slot].flags & CHUNK_FLAG_EMPTY) != 0u) {
            cell_min = chunk_coordinate << 5;
            cell_size = int3(32);
        } else {
            int3 local = world_voxel - (chunk_coordinate << 5);
            uint occupancy_base = slot * OCCUPANCY_WORDS_PER_CHUNK;
            uint coarse_cell = uint(local.x >> 3) + 4u * (uint(local.z >> 3) + 4u * uint(local.y >> 3));
            if (((occupancy_pool[occupancy_base + BRICKS_PER_CHUNK + (coarse_cell >> 5)] >> (coarse_cell & 31u)) & 1u) == 0u) {
                cell_min = (world_voxel >> 3) << 3;
                cell_size = int3(8);
            } else {
                uint brick_index = brick_index_from_coordinate(local / BRICK_SIZE);
                uint opaque_word = occupancy_pool[occupancy_base + OPAQUE_WORD_BASE + brick_index];
                bool descend_to_voxels = opaque_word != 0u;
                if (!descend_to_voxels) {
                    uint ray_candidate_bits = occupancy_pool[occupancy_base + HEAVY_BRICK_WORD_BASE + (brick_index >> 5u)];
                    descend_to_voxels = ((ray_candidate_bits >> (brick_index & 31u)) & 1u) != 0u;
                }
                if (!descend_to_voxels) {
                    cell_min = int3((world_voxel.x >> 2) << 2, (world_voxel.y >> 1) << 1, (world_voxel.z >> 2) << 2);
                    cell_size = BRICK_SIZE;
                } else {
                    uint occupancy_word = occupancy_pool[occupancy_base + brick_index];
                    uint bit = bit_index_from_local_coordinate(local % BRICK_SIZE);
                    if (all(world_voxel == ignore_voxel) || all(world_voxel == ignore_emitter_voxel)) {
                        cell_min = world_voxel;
                        cell_size = int3(1);
                    } else if (((opaque_word >> bit) & 1u) != 0u) {
                        return true;
                    } else {
                        if (((occupancy_word >> bit) & 1u) != 0u) {
                            uint block_id = read_block_identifier_fast(slot, local);
                            if (block_id != 0u) {
                                BlockDefinition def = global_block_registry[block_id];
                                if (block_occludes_light(def)) {
                                    MeshTemplate tmpl = mesh_templates[def.mesh_template_index];
                                    bool shadow_candidate = (tmpl.flags & TEMPLATE_FLAG_HEAVY) != 0u ||
                                        ((tmpl.flags & TEMPLATE_FLAG_VMESH) != 0u &&
                                         (tmpl.flags & TEMPLATE_FLAG_FULL_CUBE) == 0u &&
                                         tmpl.triangle_count > 0u);
                                    if (shadow_candidate) {
                                        if ((tmpl.flags & TEMPLATE_FLAG_SPARSE_PRESENT) != 0u) {
                                            float sparse_t = maximum_distance;
                                            float3 sparse_normal;
                                            float3 sparse_color;
                                            if (sparse_intersect_voxel(world_voxel, def, ray_origin, ray_direction,
                                                                       t + SHADOW_RAY_MESH_EPSILON, sparse_t,
                                                                       sparse_normal, sparse_color, true)) {
                                                return true;
                                            }
                                        } else {
                                            float mesh_t = maximum_distance;
                                            float3 mesh_normal;
                                            if (intersect_voxel_mesh(world_voxel, def, tmpl, ray_origin, ray_direction,
                                                                     t + SHADOW_RAY_MESH_EPSILON, mesh_t, mesh_normal, true)) {
                                                return true;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        cell_min = world_voxel;
                        cell_size = int3(1);
                    }
                }
            }
        }
        t = max(exit_t(ray_origin, inverse_direction, ray_direction, cell_min, cell_size), t + 1e-4);
    }
    return false;
}

bool trace_occluded(float3 ro, float3 rd_in, float t_max, int3 ignore_voxel) {
    return trace_occluded_emitter(ro, rd_in, t_max, ignore_voxel, int3(-2147483648, -2147483648, -2147483648));
}

float shadow_distance_fade(float3 world_position) {
    float max_shadow_distance = light_globals.params.x;
    if (max_shadow_distance <= 0.0) return 0.0;
    float camera_distance = length(world_position - push_constants.camera_position);
    if (camera_distance >= max_shadow_distance) return 0.0;
    float fade_width = max(max_shadow_distance * 0.15, 1.0);
    return saturate((max_shadow_distance - camera_distance) / fade_width);
}

uint entity_light_pcg_hash(uint value) {
    uint state = value * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

float2 entity_light_rand_pair(uint seed) {
    float u1 = float(entity_light_pcg_hash(seed)) * (1.0 / 4294967296.0);
    float u2 = float(entity_light_pcg_hash(seed ^ 0x85EBCA6Bu)) * (1.0 / 4294967296.0);
    return float2(u1, u2);
}

float entity_light_range_window(float distance_value, float max_range) {
    if (distance_value >= max_range || max_range <= 1e-5) return 0.0;
    float ratio = distance_value / max_range;
    float ratio2 = ratio * ratio;
    float window = saturate(1.0 - ratio2 * ratio2);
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
        float wx = extents.y * extents.z * max(abs(delta.x) - extents.x + 0.15, 0.05);
        float wy = extents.x * extents.z * max(abs(delta.y) - extents.y + 0.15, 0.05);
        float wz = extents.x * extents.y * max(abs(delta.z) - extents.z + 0.15, 0.05);
        float total = wx + wy + wz;
        float pick = random_values.x * total;
        float s1 = random_values.y * 2.0 - 1.0;
        float s2 = (float(entity_light_pcg_hash(seed ^ 0xC2B2AE35u)) * (1.0 / 4294967296.0)) * 2.0 - 1.0;
        float3 local;
        if (pick < wx) {
            float sx = delta.x >= 0.0 ? 1.0 : -1.0;
            local = float3(sx * extents.x, s1 * extents.y, s2 * extents.z);
        } else if (pick < wx + wy) {
            float sy = delta.y >= 0.0 ? 1.0 : -1.0;
            local = float3(s1 * extents.x, sy * extents.y, s2 * extents.z);
        } else {
            float sz = delta.z >= 0.0 ? 1.0 : -1.0;
            local = float3(s1 * extents.x, s2 * extents.y, sz * extents.z);
        }
        return center + local;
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
    float3 norm = clamp((sample_point - instance.position) / extents, float3(-1.0), float3(1.0)) * 0.5 + 0.5;
    uint px = min(uint(round(norm.x * 1023.0)), 1023u);
    uint py = min(uint(round(norm.y * 1023.0)), 1023u);
    uint pz = min(uint(round(norm.z * 1023.0)), 1023u);
    // bits 0..9 = x | bits 10..19 = y | bits 20..29 = z
    return px | (py << 10u) | (pz << 20u);
}

float3 unpack_aura_local_point(LightInstance instance, uint packed_point) {
    float3 norm = float3(
        float(packed_point & 1023u) / 1023.0,
        float((packed_point >> 10u) & 1023u) / 1023.0,
        float((packed_point >> 20u) & 1023u) / 1023.0
    ) * 2.0 - 1.0;
    return instance.position + norm * max(instance.param_vec, float3(0.05));
}

float3 resolve_light_sample_point(LightInstance instance, float3 surface_position, uint packed_sample, bool is_new_sample, uint seed, out uint out_packed_sample) {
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
        float half_w = max(float(instance.packed_extra & 0xFFFFu) / 256.0, 0.25);
        float half_h = max(float((instance.packed_extra >> 16u) & 0xFFFFu) / 256.0, 0.25);
        float3 reference = abs(direction.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0);
        float3 tangent = normalize(cross(reference, direction));
        float3 bitangent = cross(direction, tangent);
        float u_dist = abs(dot(delta, tangent));
        float v_dist = abs(dot(delta, bitangent));
        float beam_mask = (1.0 - smoothstep(half_w * 0.65, half_w, u_dist)) *
                          (1.0 - smoothstep(half_h * 0.65, half_h, v_dist));
        if (beam_mask <= 0.0) return;
        float3 to_source = -direction;
        float ndl = max(dot(surface_normal, to_source), 0.0);
        if (ndl <= 0.0) return;
        out_ray_direction = to_source;
        out_ray_distance = axial;
        out_radiance = color_intensity * (beam_mask * entity_light_range_window(axial, max_range) * ndl);
        return;
    }

    float3 to_light = sample_point - surface_position;
    float dist = length(to_light);
    if (dist >= max_range) {
        out_ray_distance = dist;
        return;
    }
    float3 ray_dir = dist <= 1e-5 ? surface_normal : (to_light / dist);
    float window = entity_light_range_window(dist, max_range);
    out_ray_direction = ray_dir;
    out_ray_distance = dist;
    if (window <= 0.0) return;

    if (light_type == LIGHT_TYPE_AURA) {
        float softness = max(instance.param_scalar, 0.25);
        float3 ext = max(instance.param_vec, float3(0.05));
        float r_eff = max(ext.x, max(ext.y, ext.z));
        float wrap = 0.25 * saturate(1.0 - dist / (2.0 * r_eff + softness));
        float diffuse = saturate((dot(surface_normal, ray_dir) + wrap) / (1.0 + wrap));
        if (diffuse <= 0.0) return;
        float attenuation = diffuse * window / (dist * dist + softness * softness);
        out_radiance = color_intensity * attenuation;
        return;
    }

    float softness = max(instance.param_scalar, 0.25);
    float ndl = max(dot(surface_normal, ray_dir), 0.0);
    if (ndl <= 0.0) return;
    float attenuation = ndl * window / (dist * dist + softness * softness);
    if (light_type == LIGHT_TYPE_SPOT) {
        float cos_inner = (float(instance.packed_extra & 0xFFFFu) / 65535.0) * 2.0 - 1.0;
        float cos_outer = (float((instance.packed_extra >> 16u) & 0xFFFFu) / 65535.0) * 2.0 - 1.0;
        float spot_cos = dot(-ray_dir, normalize(instance.param_vec));
        float cone = smoothstep(cos_outer, cos_inner, spot_cos);
        if (cone <= 0.0) return;
        attenuation *= cone;
    }
    out_radiance = color_intensity * attenuation;
}

int entity_light_grid_cell_from_world(float3 world_position) {
    int3 cell = int3(floor(world_position / float(ENTITY_LIGHT_GRID_CELL_SIZE))) - light_globals.entity_grid_origin_cell.xyz;
    int3 dims = int3(light_globals.entity_grid_dims.xyz);
    if (any(cell < 0) || any(cell >= dims)) return -1;
    return cell.x + dims.x * (cell.z + dims.z * cell.y);
}

int lookup_light_instance_by_stable_id(uint stable_id) {
    if (stable_id == 0u) return -1;
    uint2* light_id_table = entity_light_id_table_ptr();
    uint slot = entity_light_pcg_hash(stable_id) & (LIGHT_ID_TABLE_CAPACITY - 1u);
    for (uint probe = 0u; probe < 8u; probe++) {
        uint2 entry = light_id_table[(slot + probe) & (LIGHT_ID_TABLE_CAPACITY - 1u)];
        if (entry.x == 0u) return -1;
        if (entry.x == stable_id) return int(entry.y) - 1;
    }
    return -1;
}

float corner_ao(bool side1, bool side2, bool corner) {
    if (side1 && side2) return AO_CURVE_PINCH;
    uint occlusion_level = uint(side1) + uint(side2) + uint(corner);
    if (occlusion_level == 0u) return AO_CURVE_OPEN;
    if (occlusion_level == 1u) return AO_CURVE_ONE_SIDE;
    return AO_CURVE_CORNER;
}

float voxel_ao(float3 world_pos, float3 normal) {
    float3 an = abs(normal);
    if (max(an.x, max(an.y, an.z)) < 0.99) return 1.0;

    int3 n  = int3(round(normal));
    int3 t1 = (an.x > 0.5) ? int3(0, 1, 0) : int3(1, 0, 0);
    int3 t2 = (an.z > 0.5) ? int3(1, 0, 0) : int3(0, 0, 1);

    int3   own = int3(floor(world_pos - normal * 0.01));
    int3   v   = own + n;
    float3 fr  = world_pos - float3(own);
    float  u   = saturate(dot(fr, float3(t1)) * AO_FRACTION_SOFTEN);
    float  w   = saturate(dot(fr, float3(t2)) * AO_FRACTION_SOFTEN);

    bool e1 = opaque_at_world(v + t1), e2 = opaque_at_world(v - t1);
    bool f1 = opaque_at_world(v + t2), f2 = opaque_at_world(v - t2);
    float a00 = corner_ao(e2, f2, opaque_at_world(v - t1 - t2));
    float a10 = corner_ao(e1, f2, opaque_at_world(v + t1 - t2));
    float a01 = corner_ao(e2, f1, opaque_at_world(v - t1 + t2));
    float a11 = corner_ao(e1, f1, opaque_at_world(v + t1 + t2));
    return lerp(lerp(a00, a10, u), lerp(a01, a11, u), w);
}

float3 sample_block_light(float3 world_pos, float3 normal) {
    float3 p    = world_pos + normal * 0.5;
    int3   base = int3(floor(p));
    float3 f    = saturate(p - float3(base));
    float3 c000 = float3(block_light_at_world(base));
    float3 c100 = float3(block_light_at_world(base + int3(1, 0, 0)));
    float3 c010 = float3(block_light_at_world(base + int3(0, 1, 0)));
    float3 c110 = float3(block_light_at_world(base + int3(1, 1, 0)));
    float3 c001 = float3(block_light_at_world(base + int3(0, 0, 1)));
    float3 c101 = float3(block_light_at_world(base + int3(1, 0, 1)));
    float3 c011 = float3(block_light_at_world(base + int3(0, 1, 1)));
    float3 c111 = float3(block_light_at_world(base + int3(1, 1, 1)));
    float3 cx00 = lerp(c000, c100, f.x);
    float3 cx10 = lerp(c010, c110, f.x);
    float3 cx01 = lerp(c001, c101, f.x);
    float3 cx11 = lerp(c011, c111, f.x);
    float3 cxy0 = lerp(cx00, cx10, f.y);
    float3 cxy1 = lerp(cx01, cx11, f.y);
    return lerp(cxy0, cxy1, f.z) / 15.0;
}

float3 shade_surface(float3 world_pos, float3 normal, float3 albedo, uint block_id, int2 pixel) {
    float3 ray_origin = world_pos + normal * 0.01;
    int3   own_voxel  = int3(floor(world_pos - normal * 0.01));

    float3 L   = light_globals.sun_direction.xyz;
    float  ndl = max(dot(normal, L), 0.0);
    float  sun_visibility = 0.0;
    if (ndl > 0.0) {
        float shadow_fade = shadow_distance_fade(world_pos);
        if (shadow_fade <= 0.0) {
            sun_visibility = 1.0;
        } else {
            float traced_sun = trace_occluded(ray_origin, L, light_globals.params.x, own_voxel) ? 0.0 : 1.0;
            sun_visibility = lerp(1.0, traced_sun, shadow_fade);
        }
    }
    if (light_globals.counts.y == 1u) return float3(sun_visibility);
    float3 sun = light_globals.sun_color.rgb * ndl * sun_visibility;

    float ao = lerp(1.0, voxel_ao(world_pos, normal), light_globals.params.y);
    if (light_globals.counts.y == 2u) return float3(ao);
    float3 ambient = lerp(light_globals.sky_horizon.rgb, light_globals.sky_zenith.rgb,
                          normal.y * 0.5 + 0.5) * ao;

    float3 block_light = float3(0.0);
    if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT) != 0u) {
        block_light = sample_block_light(world_pos, normal) * light_globals.params.z;
    }
    if (light_globals.counts.y == 3u) return block_light;

    float3 entity_direct = direct_filtered_image[pixel].rgb;
    if (light_globals.counts.y == 4u) return entity_direct;

    float3 emission = global_block_registry[block_id & 0x7FFFFFFFu].emission_color;
    return albedo * (sun + ambient + block_light + entity_direct) + emission;
}
