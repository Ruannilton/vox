import common;
import subvoxel_dda;

static const float INTERSECT_TRIANGLE_EPSILON = 1e-8;
static const float SHADOW_RAY_MESH_EPSILON    = 1e-3;
static const float SPARSE_AXIS_EPSILON        = 1e-6;
static const float SPARSE_STEP_EPSILON        = 1e-4;
static const int   SPARSE_DDA_MAX_STEPS       = 96;

float voxel_ray_bias(float3 position, uint block_id) {
    BlockDefinition def = global_block_registry[block_id & 0x7FFFFFFFu];
    bool is_full_cube = (mesh_templates[def.mesh_template_index].flags & TEMPLATE_FLAG_FULL_CUBE) != 0u;
    if (is_full_cube) return 0.01;
    float cam_dist = length(position - push_constants.camera_position);
    return max(0.01, cam_dist * 5e-4);
}

float3 compute_voxel_ray_origin(float3 world_position, float3 normal, uint block_id, out int3 own_voxel) {
    if (is_dynamic_entity_guide(block_id)) {
        own_voxel = int3(2147483647, 2147483647, 2147483647);
        return world_position + normal * 0.01;
    }
    BlockDefinition def = global_block_registry[block_id & 0x7FFFFFFFu];
    bool is_full_cube = (mesh_templates[def.mesh_template_index].flags & TEMPLATE_FLAG_FULL_CUBE) != 0u;
    float3 abs_normal = abs(normal);
    float3 snapped = world_position;
    if (is_full_cube && max(abs_normal.x, max(abs_normal.y, abs_normal.z)) > 0.99) {
        snapped = lerp(world_position, round(world_position), step(0.99, abs_normal));
    }
    float bias = voxel_ray_bias(snapped, block_id);
    own_voxel = int3(floor(snapped - normal * bias));
    return snapped + normal * bias;
}

float exit_t(float3 ray_origin, float3 inverse_direction, float3 ray_direction, int3 cell_min, int3 cell_size) {
    float3 bound = float3(cell_min) + float3(
        ray_direction.x > 0 ? float(cell_size.x) : 0.0,
        ray_direction.y > 0 ? float(cell_size.y) : 0.0,
        ray_direction.z > 0 ? float(cell_size.z) : 0.0);
    float3 distances = (bound - ray_origin) * inverse_direction;
    return min(distances.x, min(distances.y, distances.z));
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
    BlockDefinition block_definition,
    MeshTemplate mesh_template,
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

    if ((mesh_template.flags & TEMPLATE_FLAG_HEAVY) != 0u) {
        HeavyTemplate heavy = heavy_templates[mesh_template.heavy_index];
        for (uint meshlet_index = heavy.meshlet_base;
             meshlet_index < heavy.meshlet_base + heavy.meshlet_count;
             meshlet_index++) {
            TemplateMeshlet meshlet = template_meshlets[meshlet_index];
            float3 meshlet_center = voxel_min_world + rotate_vertex_yaw(
                float3(meshlet.center_x, meshlet.center_y, meshlet.center_z), block_definition.rotation);
            float3 to_center = meshlet_center - ray_origin;
            float3 closest_point = ray_origin + ray_direction *
                clamp(dot(to_center, ray_direction), t_min, t_best);
            if (distance(closest_point, meshlet_center) > meshlet.radius) continue;

            for (uint triangle_index = 0; triangle_index < meshlet.triangle_count; triangle_index++) {
                uint packed_triangle = template_triangles[meshlet.triangle_offset + triangle_index];
                uint3 indices = uint3(packed_triangle & 0xFFu, (packed_triangle >> 8u) & 0xFFu, (packed_triangle >> 16u) & 0xFFu);
                float3 vertex0 = voxel_min_world + rotate_vertex_yaw(template_vertices[meshlet.vertex_offset + indices.x].xyz, block_definition.rotation);
                float3 vertex1 = voxel_min_world + rotate_vertex_yaw(template_vertices[meshlet.vertex_offset + indices.y].xyz, block_definition.rotation);
                float3 vertex2 = voxel_min_world + rotate_vertex_yaw(template_vertices[meshlet.vertex_offset + indices.z].xyz, block_definition.rotation);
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
        for (uint triangle_index = 0; triangle_index < mesh_template.triangle_count; triangle_index++) {
            uint packed_triangle = template_triangles[mesh_template.triangle_offset + triangle_index];
            uint3 indices = uint3(packed_triangle & 0xFFu, (packed_triangle >> 8u) & 0xFFu, (packed_triangle >> 16u) & 0xFFu);
            float3 vertex0 = voxel_min_world + rotate_vertex_yaw(template_vertices[mesh_template.vertex_offset + indices.x].xyz, block_definition.rotation);
            float3 vertex1 = voxel_min_world + rotate_vertex_yaw(template_vertices[mesh_template.vertex_offset + indices.y].xyz, block_definition.rotation);
            float3 vertex2 = voxel_min_world + rotate_vertex_yaw(template_vertices[mesh_template.vertex_offset + indices.z].xyz, block_definition.rotation);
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

float3 rotate_vector_yaw(float3 vector_value, uint rotation) {
    return rotate_vertex_yaw(vector_value, rotation) - rotate_vertex_yaw(float3(0.0), rotation);
}

bool sparse_intersect_voxel(
    int3 world_voxel,
    BlockDefinition block_definition,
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

    SparseTemplateDescriptor descriptor = sparse_template_descriptors[block_definition.mesh_template_index];
    uint inverse_rotation = (4u - (block_definition.rotation & 3u)) & 3u;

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
            hit_normal = rotate_vector_yaw(local_normal, block_definition.rotation & 3u);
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

bool trace_occluded_emitter(
    float3 ray_origin,
    float3 ray_direction_in,
    float maximum_distance,
    int3 ignore_voxel,
    int3 ignore_emitter_voxel
) {
    float3 ray_direction = float3(
        abs(ray_direction_in.x) < 1e-6 ? 1e-6 : ray_direction_in.x,
        abs(ray_direction_in.y) < 1e-6 ? 1e-6 : ray_direction_in.y,
        abs(ray_direction_in.z) < 1e-6 ? 1e-6 : ray_direction_in.z);
    float3 inverse_direction = 1.0 / ray_direction;
    float t = 0.0;
    int3 cached_chunk_coordinate = int3(2147483647, 2147483647, 2147483647);
    uint cached_slot = NEIGHBOR_SLOT_INVALID;
    bool cached_empty = true;

    [loop] for (uint iteration = 0; iteration < 192 && t < maximum_distance; iteration++) {
        float3 position = ray_origin + ray_direction * (t + 1e-3);
        int3 world_voxel = int3(floor(position));
        int3 chunk_coordinate = world_voxel >> 5;
        if (any(chunk_coordinate != cached_chunk_coordinate)) {
            cached_chunk_coordinate = chunk_coordinate;
            cached_slot = chunk_slot_at(chunk_coordinate);
            cached_empty = cached_slot == NEIGHBOR_SLOT_INVALID ||
                (chunk_headers[cached_slot].flags & CHUNK_FLAG_EMPTY) != 0u;
        }
        uint slot = cached_slot;

        int3 cell_min, cell_size;
        if (cached_empty) {
            cell_min = chunk_coordinate << 5;
            cell_size = int3(32);
        } else {
            int3 local_voxel = world_voxel - (chunk_coordinate << 5);
            uint occupancy_base = slot * OCCUPANCY_WORDS_PER_CHUNK;
            uint coarse_cell = uint(local_voxel.x >> 3) + 4u * (uint(local_voxel.z >> 3) + 4u * uint(local_voxel.y >> 3));
            if (((occupancy_pool[occupancy_base + BRICKS_PER_CHUNK + (coarse_cell >> 5)] >> (coarse_cell & 31u)) & 1u) == 0u) {
                cell_min = (world_voxel >> 3) << 3;
                cell_size = int3(8);
            } else {
                uint brick_index = brick_index_from_coordinate(local_voxel / BRICK_SIZE);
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
                    uint bit = bit_index_from_local_coordinate(local_voxel % BRICK_SIZE);
                    if (all(world_voxel == ignore_voxel) || all(world_voxel == ignore_emitter_voxel)) {
                        cell_min = world_voxel;
                        cell_size = int3(1);
                    } else if (((opaque_word >> bit) & 1u) != 0u) {
                        return true;
                    } else {
                        if (((occupancy_word >> bit) & 1u) != 0u) {
                            uint block_id = read_block_identifier_fast(slot, local_voxel);
                            if (block_id != 0u) {
                                BlockDefinition block_definition = global_block_registry[block_id];
                                if ((block_definition.flags & BLOCK_DEFINITION_FLAG_SUBVOXEL) != 0u) {
                                    uint s_slot;
                                    uint s_rot;
                                    if (subvoxel_hash_lookup(world_voxel, s_slot, s_rot)) {
                                        SubvoxelSlotGpu* s_ptr = ((SubvoxelSlotGpu*)subvoxel_globals_ptr().shape_slots_address) + s_slot;
                                        float s_t = maximum_distance;
                                        float3 s_normal;
                                        float3 s_color;
                                        if (subvoxel_dda_opaque(s_ptr, world_voxel, s_rot, ray_origin, ray_direction,
                                                                t + SHADOW_RAY_MESH_EPSILON, s_t, s_normal, s_color, true)) {
                                            return true;
                                        }
                                    }
                                } else if (block_occludes_light(block_definition)) {
                                    MeshTemplate mesh_template = mesh_templates[block_definition.mesh_template_index];
                                    bool shadow_candidate = (mesh_template.flags & TEMPLATE_FLAG_HEAVY) != 0u ||
                                        ((mesh_template.flags & TEMPLATE_FLAG_VMESH) != 0u &&
                                         (mesh_template.flags & TEMPLATE_FLAG_FULL_CUBE) == 0u &&
                                         mesh_template.triangle_count > 0u);
                                    if (shadow_candidate) {
                                        if ((mesh_template.flags & TEMPLATE_FLAG_SPARSE_PRESENT) != 0u) {
                                            float sparse_t = maximum_distance;
                                            float3 sparse_normal;
                                            float3 sparse_color;
                                            if (sparse_intersect_voxel(world_voxel, block_definition, ray_origin, ray_direction,
                                                                       t + SHADOW_RAY_MESH_EPSILON, sparse_t,
                                                                       sparse_normal, sparse_color, true)) {
                                                return true;
                                            }
                                        } else {
                                            float mesh_t = maximum_distance;
                                            float3 mesh_normal;
                                            if (intersect_voxel_mesh(world_voxel, block_definition, mesh_template, ray_origin, ray_direction,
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

bool trace_occluded(float3 ray_origin, float3 ray_direction_in, float maximum_distance, int3 ignore_voxel) {
    return trace_occluded_emitter(ray_origin, ray_direction_in, maximum_distance, ignore_voxel, int3(-2147483648, -2147483648, -2147483648));
}

float shadow_distance_fade(float3 world_position) {
    float max_shadow_distance = light_globals.params.x;
    if (max_shadow_distance <= 0.0) return 0.0;
    float camera_distance = length(world_position - push_constants.camera_position);
    if (camera_distance >= max_shadow_distance) return 0.0;
    float fade_width = max(max_shadow_distance * 0.15, 1.0);
    return saturate((max_shadow_distance - camera_distance) / fade_width);
}
