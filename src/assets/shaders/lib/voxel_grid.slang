import lib.constants;
import lib.gpu_types;
import lib.bindings;

static const uint  TRANSLUCENT_DDA_MAX_STEPS = 24u;
static const float TRANSLUCENT_DDA_EPSILON   = 1e-6;
static const float TRANSLUCENT_ENTRY_BIAS    = 1e-3;

uint pcg_hash(uint value) {
    uint state = value * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

uint brick_index_from_coordinate(int3 coordinate) {
    return uint(coordinate.x) + 8u * (uint(coordinate.z) + 8u * uint(coordinate.y));
}

int3 brick_coordinate_from_index(uint index) {
    return int3(int(index & 7u), int(index >> 6u), int((index >> 3u) & 7u));
}

int3 brick_coordinate_from_local(int3 local_coordinate) {
    return local_coordinate >> BRICK_SIZE_LOG2;
}

int3 coordinate_inside_brick(int3 local_coordinate) {
    return local_coordinate & (BRICK_SIZE - 1);
}

uint bit_index_from_local_coordinate(int3 coordinate) {
    return uint(coordinate.x) + 4u * (uint(coordinate.z) + 4u * uint(coordinate.y));
}

int3 local_coordinate_from_bit_index(uint index) {
    return int3(int(index & 3u), int(index >> 4u), int((index >> 2u) & 3u));
}

uint dense_index_from_coordinate(int3 coordinate) {
    return uint(coordinate.x) | (uint(coordinate.z) << 5u) | (uint(coordinate.y) << 10u);
}

int3 coordinate_from_dense_index(uint index) {
    return int3(int(index & 31u), int(index >> 10u), int((index >> 5u) & 31u));
}

uint mirror_index_from_coordinate(int3 coordinate) {
    return uint(coordinate.y) | (uint(coordinate.z) << 5u) | (uint(coordinate.x) << 10u);
}

int3 coordinate_from_mirror_index(uint mirror_index) {
    return int3(int(mirror_index >> 10u), int(mirror_index & 31u), int((mirror_index >> 5u) & 31u));
}

uint coarse_cell_index_from_brick_coordinate(int3 coordinate) {
    int3 cell = coordinate / BRICKS_PER_COARSE_CELL;
    return uint(cell.x) + 4u * (uint(cell.z) + 4u * uint(cell.y));
}

uint read_brick_occupancy(uint slot, int3 coordinate) {
    if (any(coordinate < 0) || any(coordinate >= BRICKS_PER_CHUNK_AXIS)) return 0;
    return occupancy_pool[slot * OCCUPANCY_WORDS_PER_CHUNK + brick_index_from_coordinate(coordinate)];
}

uint read_brick_solidity(uint slot, int3 coordinate) {
    if (any(coordinate < 0) || any(coordinate >= BRICKS_PER_CHUNK_AXIS)) return 0;
    return occupancy_pool[slot * OCCUPANCY_WORDS_PER_CHUNK + SOLID_WORD_BASE + brick_index_from_coordinate(coordinate)];
}

bool is_voxel_solid_local(uint slot, int3 coordinate) {
    uint solidity = read_brick_solidity(slot, coordinate / BRICK_SIZE);
    return ((solidity >> bit_index_from_local_coordinate(coordinate % BRICK_SIZE)) & 1u) != 0;
}

bool resolve_brick_slot(uint slot, int3 brick_coordinate, uint neighbor_slots[6], out uint out_slot, out int3 out_local) {
    out_slot = slot;
    out_local = brick_coordinate;
    if (all(brick_coordinate >= 0) && all(brick_coordinate < BRICKS_PER_CHUNK_AXIS)) {
        return true;
    }

    uint neighbor_slot = NEIGHBOR_SLOT_INVALID;
    int3 local_coordinate = brick_coordinate;
    if (brick_coordinate.x < 0)                              { neighbor_slot = neighbor_slots[1]; local_coordinate.x += BRICKS_PER_CHUNK_AXIS.x; }
    else if (brick_coordinate.x >= BRICKS_PER_CHUNK_AXIS.x)  { neighbor_slot = neighbor_slots[0]; local_coordinate.x -= BRICKS_PER_CHUNK_AXIS.x; }
    else if (brick_coordinate.y < 0)                         { neighbor_slot = neighbor_slots[3]; local_coordinate.y += BRICKS_PER_CHUNK_AXIS.y; }
    else if (brick_coordinate.y >= BRICKS_PER_CHUNK_AXIS.y)  { neighbor_slot = neighbor_slots[2]; local_coordinate.y -= BRICKS_PER_CHUNK_AXIS.y; }
    else if (brick_coordinate.z < 0)                         { neighbor_slot = neighbor_slots[5]; local_coordinate.z += BRICKS_PER_CHUNK_AXIS.z; }
    else                                                     { neighbor_slot = neighbor_slots[4]; local_coordinate.z -= BRICKS_PER_CHUNK_AXIS.z; }

    if (neighbor_slot == NEIGHBOR_SLOT_INVALID) return false;
    out_slot = neighbor_slot;
    out_local = local_coordinate;
    return true;
}

uint read_brick_solidity_b2(uint slot, int3 brick_coordinate, uint neighbor_slots[6]) {
    uint resolved_slot;
    int3 resolved_local;
    if (!resolve_brick_slot(slot, brick_coordinate, neighbor_slots, resolved_slot, resolved_local)) return 0;
    return read_brick_solidity(resolved_slot, resolved_local);
}

bool brick_voxels_all_solid(uint slot, int3 brick_coordinate) {
    return read_brick_solidity(slot, brick_coordinate) == 0xFFFFFFFFu;
}

bool is_brick_occluded(uint slot, uint occupancy_word, int3 brick_coordinate, uint neighbor_slots[6]) {
    if (occupancy_word != 0xFFFFFFFFu) return false;
    if (!brick_voxels_all_solid(slot, brick_coordinate)) return false;
    [unroll]
    for (uint face = 0; face < 6; face++) {
        int3 neighbor_coordinate = brick_coordinate + FACE_NORMALS[face];
        uint neighbor_slot;
        int3 neighbor_local;
        if (!resolve_brick_slot(slot, neighbor_coordinate, neighbor_slots, neighbor_slot, neighbor_local)) return false;
        if (read_brick_solidity(neighbor_slot, neighbor_local) != 0xFFFFFFFFu) return false;
    }
    return true;
}

bool block_occludes_neighbor_faces(BlockDefinition block_definition) {
    return (block_definition.flags & (BLOCK_DEFINITION_FLAG_NON_SOLID | BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL)) == 0u;
}

bool block_is_solid(uint block_id) {
    return block_id != 0u && block_occludes_neighbor_faces(global_block_registry[block_id]);
}

bool is_voxel_solid(uint slot, int3 coordinate, uint neighbor_slots[6]) {
    uint resolved_slot = slot;
    int3 local_coordinate = coordinate;
    if (!(all(coordinate >= 0) && all(coordinate < CHUNK_SIZE))) {
        uint neighbor_slot = NEIGHBOR_SLOT_INVALID;
        if (coordinate.x < 0)                  { neighbor_slot = neighbor_slots[1]; local_coordinate.x += CHUNK_SIZE; }
        else if (coordinate.x >= CHUNK_SIZE)   { neighbor_slot = neighbor_slots[0]; local_coordinate.x -= CHUNK_SIZE; }
        else if (coordinate.y < 0)             { neighbor_slot = neighbor_slots[3]; local_coordinate.y += CHUNK_SIZE; }
        else if (coordinate.y >= CHUNK_SIZE)   { neighbor_slot = neighbor_slots[2]; local_coordinate.y -= CHUNK_SIZE; }
        else if (coordinate.z < 0)             { neighbor_slot = neighbor_slots[5]; local_coordinate.z += CHUNK_SIZE; }
        else                                   { neighbor_slot = neighbor_slots[4]; local_coordinate.z -= CHUNK_SIZE; }
        if (neighbor_slot == NEIGHBOR_SLOT_INVALID) return false;
        if (any(local_coordinate < 0) || any(local_coordinate >= CHUNK_SIZE)) return false;
        resolved_slot = neighbor_slot;
    }
    return is_voxel_solid_local(resolved_slot, local_coordinate);
}

bool resolve_voxel_slot(uint slot, int3 coordinate, uint neighbor_slots[6], out uint out_slot, out int3 out_local) {
    out_slot = slot;
    out_local = coordinate;
    if (all(coordinate >= 0) && all(coordinate < CHUNK_SIZE)) return true;
    uint neighbor_slot = NEIGHBOR_SLOT_INVALID;
    int3 local_coordinate = coordinate;
    if (coordinate.x < 0)                  { neighbor_slot = neighbor_slots[1]; local_coordinate.x += CHUNK_SIZE; }
    else if (coordinate.x >= CHUNK_SIZE)   { neighbor_slot = neighbor_slots[0]; local_coordinate.x -= CHUNK_SIZE; }
    else if (coordinate.y < 0)             { neighbor_slot = neighbor_slots[3]; local_coordinate.y += CHUNK_SIZE; }
    else if (coordinate.y >= CHUNK_SIZE)   { neighbor_slot = neighbor_slots[2]; local_coordinate.y -= CHUNK_SIZE; }
    else if (coordinate.z < 0)             { neighbor_slot = neighbor_slots[5]; local_coordinate.z += CHUNK_SIZE; }
    else                                   { neighbor_slot = neighbor_slots[4]; local_coordinate.z -= CHUNK_SIZE; }
    if (neighbor_slot == NEIGHBOR_SLOT_INVALID) return false;
    if (any(local_coordinate < 0) || any(local_coordinate >= CHUNK_SIZE)) return false;
    out_slot = neighbor_slot;
    out_local = local_coordinate;
    return true;
}

uint read_neighbor_block_id(uint slot, int3 coordinate, uint neighbor_slots[6]) {
    uint resolved_slot;
    int3 local_coordinate;
    if (!resolve_voxel_slot(slot, coordinate, neighbor_slots, resolved_slot, local_coordinate)) return 0u;
    uint occupancy_word = read_brick_occupancy(resolved_slot, local_coordinate / BRICK_SIZE);
    if (((occupancy_word >> bit_index_from_local_coordinate(local_coordinate % BRICK_SIZE)) & 1u) == 0u) return 0u;
    return read_block_identifier_fast(resolved_slot, local_coordinate);
}

uint compute_visible_face_mask(uint slot, int3 coordinate, int3 chunk_world_origin, float3 camera_position, uint neighbor_slots[6], uint block_id, uint block_flags) {
    float3 voxel_min_world = float3(chunk_world_origin + coordinate);
    uint face_mask = 0;
    bool selective = (block_flags & (BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES | BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK)) != 0u;

    [unroll]
    for (uint face_index = 0; face_index < 6; face_index++) {
        int3 neighbor_coordinate = coordinate + FACE_NORMALS[face_index];
        if (is_voxel_solid(slot, neighbor_coordinate, neighbor_slots)) continue;

        uint axis_index = face_index >> 1;
        bool is_positive_face = (face_index & 1) == 0;
        float plane_position = voxel_min_world[axis_index] + (is_positive_face ? 1.0 : 0.0);
        bool camera_sees_face = is_positive_face
            ? (camera_position[axis_index] > plane_position)
            : (camera_position[axis_index] < plane_position);
        bool emit_inner_face = (block_flags & BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES) != 0u && !camera_sees_face;

        if (!camera_sees_face && !emit_inner_face) continue;

        if (selective) {
            uint neighbor_block = read_neighbor_block_id(slot, neighbor_coordinate, neighbor_slots);
            if ((block_flags & BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK) != 0u && neighbor_block == block_id) continue;
            if (emit_inner_face && neighbor_block != 0u) {
                BlockDefinition neighbor_definition = global_block_registry[neighbor_block];
                if ((mesh_templates[neighbor_definition.mesh_template_index].flags & TEMPLATE_FLAG_FULL_CUBE) != 0u) continue;
            }
        }
        face_mask |= 1u << face_index;
    }
    return face_mask;
}

float3 rotate_vertex_yaw(float3 local_position, uint rotation) {
    switch (rotation & 3u) {
    case 1:  return float3(local_position.z, local_position.y, 1.0 - local_position.x);
    case 2:  return float3(1.0 - local_position.x, local_position.y, 1.0 - local_position.z);
    case 3:  return float3(1.0 - local_position.z, local_position.y, local_position.x);
    default: return local_position;
    }
}

uint block_worst_case_triangles(BlockDefinition block_definition, MeshTemplate mesh_template) {
    if ((block_definition.flags & BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES) != 0u) return mesh_template.triangle_count;
    bool has_tufts = (block_definition.flags & BLOCK_DEFINITION_FLAG_FOLIAGE_TUFTS) != 0u;
    return has_tufts ? mesh_template.worst_case_tris * 2u : mesh_template.worst_case_tris;
}

bool triangle_survives_culling(uint packed_triangle, uint rotation, uint face_mask) {
    uint cull_face = (packed_triangle >> 24u) & 7u;
    if (cull_face == CULL_FACE_NEVER) return true;
    uint rotated_face = ROTATED_FACE[(rotation & 3u) * 6u + cull_face];
    return (face_mask & (1u << rotated_face)) != 0u;
}

uint read_block_identifier(uint slot, ChunkHeader header, int3 coordinate) {
    uint brick_index = brick_index_from_coordinate(brick_coordinate_from_local(coordinate));
    uint bit_index = bit_index_from_local_coordinate(coordinate_inside_brick(coordinate));

    uint palette_index = 0;
    for (uint plane = 0; plane < header.plane_count; plane++) {
        uint plane_word = material_plane_pool[slot * MATERIAL_WORDS_PER_CHUNK + plane * BRICKS_PER_CHUNK + brick_index];
        palette_index |= ((plane_word >> bit_index) & 1u) << plane;
    }
    return header.palette[min(palette_index, max(header.palette_size, 1u) - 1u)];
}

uint read_palette_index_at(uint slot, uint plane_count, int3 coordinate) {
    uint brick_index = brick_index_from_coordinate(brick_coordinate_from_local(coordinate));
    uint bit_index = bit_index_from_local_coordinate(coordinate_inside_brick(coordinate));
    uint palette_index = 0;
    for (uint plane = 0; plane < plane_count; plane++) {
        uint plane_word = material_plane_pool[slot * MATERIAL_WORDS_PER_CHUNK + plane * BRICKS_PER_CHUNK + brick_index];
        palette_index |= ((plane_word >> bit_index) & 1u) << plane;
    }
    return palette_index;
}

uint read_block_identifier_fast(uint slot, int3 coordinate) {
    uint plane_count  = chunk_headers[slot].plane_count;
    uint palette_size = chunk_headers[slot].palette_size;
    uint palette_index = read_palette_index_at(slot, plane_count, coordinate);
    return chunk_headers[slot].palette[min(palette_index, max(palette_size, 1u) - 1u)];
}

bool brick_has_ray_candidates(uint occupancy_base, uint brick_index) {
    uint candidate_bits = occupancy_pool[occupancy_base + HEAVY_BRICK_WORD_BASE + (brick_index >> 5u)];
    return ((candidate_bits >> (brick_index & 31u)) & 1u) != 0u;
}

bool block_occludes_light(BlockDefinition block_definition) {
    return (block_definition.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) == 0u ||
        (block_definition.flags & BLOCK_DEFINITION_FLAG_CAST_SHADOWS) != 0u;
}

bool block_is_opaque(uint block_id) {
    if (block_id == 0u) return false;
    BlockDefinition block_definition = global_block_registry[block_id];
    return (block_definition.flags & BLOCK_DEFINITION_FLAG_NON_SOLID) == 0u && block_occludes_light(block_definition);
}

uint chunk_grid_packed_at(int3 chunk_coordinate) {
    int3 relative = chunk_coordinate - light_globals.grid_min_chunk.xyz;
    int3 dimensions = light_globals.grid_dim_chunks.xyz;
    if (any(relative < 0) || any(relative >= dimensions)) return NEIGHBOR_SLOT_INVALID;
    return chunk_grid[uint(relative.x) + uint(dimensions.x) * (uint(relative.z) + uint(dimensions.z) * uint(relative.y))];
}

uint chunk_slot_at(int3 chunk_coordinate) {
    uint slot = chunk_grid_packed_at(chunk_coordinate) & GRID_SLOT_INVALID;
    return slot == GRID_SLOT_INVALID ? NEIGHBOR_SLOT_INVALID : slot;
}

uint light_slot_at(int3 chunk_coordinate) {
    uint slot = (chunk_grid_packed_at(chunk_coordinate) >> 16u) & GRID_SLOT_INVALID;
    return slot == GRID_SLOT_INVALID ? NEIGHBOR_SLOT_INVALID : slot;
}

bool opaque_in_slot(uint slot, int3 local_voxel) {
    uint word = occupancy_pool[slot * OCCUPANCY_WORDS_PER_CHUNK + OPAQUE_WORD_BASE
                               + brick_index_from_coordinate(local_voxel / BRICK_SIZE)];
    return ((word >> bit_index_from_local_coordinate(local_voxel % BRICK_SIZE)) & 1u) != 0u;
}

bool opaque_at_world(int3 world_voxel) {
    uint slot = chunk_slot_at(world_voxel >> 5);
    if (slot == NEIGHBOR_SLOT_INVALID) return false;
    return opaque_in_slot(slot, world_voxel & 31);
}

uint light_index(uint slot, int3 local_voxel) {
    return slot * CHUNK_VOXEL_COUNT + dense_index_from_coordinate(local_voxel);
}

// bits 0..3 = R | bits 4..7 = G | bits 8..11 = B | bits 12..15 = reservados
uint3 unpack_block_light(uint packed_light) {
    return uint3(packed_light & 15u, (packed_light >> 4u) & 15u, (packed_light >> 8u) & 15u);
}

uint pack_block_light(uint3 rgb_light) {
    return rgb_light.x | (rgb_light.y << 4u) | (rgb_light.z << 8u);
}

uint3 block_light_at_world(int3 world_voxel) {
    uint slot = light_slot_at(world_voxel >> 5);
    if (slot == NEIGHBOR_SLOT_INVALID) return uint3(0);
    return unpack_block_light(uint(light_pool[light_index(slot, world_voxel & 31)]));
}

uint read_world_block_id(int3 world_voxel) {
    uint slot = chunk_slot_at(world_voxel >> 5);
    if (slot == NEIGHBOR_SLOT_INVALID || (chunk_headers[slot].flags & CHUNK_FLAG_EMPTY) != 0u) {
        return 0u;
    }
    int3 local_voxel = world_voxel & 31;
    uint occupancy_word = read_brick_occupancy(slot, local_voxel / BRICK_SIZE);
    if (((occupancy_word >> bit_index_from_local_coordinate(local_voxel % BRICK_SIZE)) & 1u) == 0u) {
        return 0u;
    }
    return read_block_identifier_fast(slot, local_voxel);
}

float trace_same_block_thickness(
    float3 entry_world_position,
    float3 outward_normal,
    float3 ray_direction,
    uint target_block_id,
    float maximum_distance
) {
    float3 safe_direction = float3(
        abs(ray_direction.x) < TRANSLUCENT_DDA_EPSILON ? TRANSLUCENT_DDA_EPSILON : ray_direction.x,
        abs(ray_direction.y) < TRANSLUCENT_DDA_EPSILON ? TRANSLUCENT_DDA_EPSILON : ray_direction.y,
        abs(ray_direction.z) < TRANSLUCENT_DDA_EPSILON ? TRANSLUCENT_DDA_EPSILON : ray_direction.z);
    float3 inverse_direction = 1.0 / safe_direction;
    int3 step_direction = int3(
        safe_direction.x > 0.0 ? 1 : -1,
        safe_direction.y > 0.0 ? 1 : -1,
        safe_direction.z > 0.0 ? 1 : -1);
    float3 t_delta = abs(inverse_direction);

    float3 start_position = entry_world_position - outward_normal * TRANSLUCENT_ENTRY_BIAS;
    int3 current_voxel = int3(floor(start_position));
    float3 next_boundary = float3(current_voxel) + float3(
        step_direction.x > 0 ? 1.0 : 0.0,
        step_direction.y > 0 ? 1.0 : 0.0,
        step_direction.z > 0 ? 1.0 : 0.0);
    float3 t_max = (next_boundary - entry_world_position) * inverse_direction;

    int3 cached_chunk = int3(2147483647, 2147483647, 2147483647);
    uint cached_slot = NEIGHBOR_SLOT_INVALID;
    bool cached_empty = true;
    uint cached_plane_count = 0u;
    uint cached_palette_size = 0u;

    float accumulated_distance = 0.0;
    [loop]
    for (uint step_index = 0u; step_index < TRANSLUCENT_DDA_MAX_STEPS; step_index++) {
        int3 chunk_coordinate = current_voxel >> 5;
        if (any(chunk_coordinate != cached_chunk)) {
            cached_chunk = chunk_coordinate;
            cached_slot = chunk_slot_at(chunk_coordinate);
            cached_empty = cached_slot == NEIGHBOR_SLOT_INVALID
                || (chunk_headers[cached_slot].flags & CHUNK_FLAG_EMPTY) != 0u;
            if (!cached_empty) {
                cached_plane_count = chunk_headers[cached_slot].plane_count;
                cached_palette_size = max(chunk_headers[cached_slot].palette_size, 1u);
            }
        }
        if (cached_empty) {
            break;
        }

        int3 local_voxel = current_voxel & 31;
        uint occupancy_word = read_brick_occupancy(cached_slot, local_voxel / BRICK_SIZE);
        if (((occupancy_word >> bit_index_from_local_coordinate(local_voxel % BRICK_SIZE)) & 1u) == 0u) {
            break;
        }
        uint palette_index = read_palette_index_at(cached_slot, cached_plane_count, local_voxel);
        uint voxel_block_id = chunk_headers[cached_slot].palette[min(palette_index, cached_palette_size - 1u)];
        if (voxel_block_id != target_block_id) {
            break;
        }

        uint advance_axis = (t_max.x < t_max.y && t_max.x < t_max.z)
            ? 0u
            : (t_max.y < t_max.z ? 1u : 2u);
        float next_distance = t_max[advance_axis];
        if (next_distance >= maximum_distance) {
            accumulated_distance = maximum_distance;
            break;
        }
        accumulated_distance = max(next_distance, accumulated_distance);
        t_max[advance_axis] += t_delta[advance_axis];
        current_voxel[advance_axis] += step_direction[advance_axis];
    }
    return accumulated_distance;
}
