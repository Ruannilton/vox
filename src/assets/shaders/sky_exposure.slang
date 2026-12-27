import common;
import lib.sky_exposure_common;

static const int  SKY_GROUP_SIZE            = 8;
static const int  SKY_CELL_AXIS             = 10;
static const uint SKY_ITERATION_LIMIT       = 24u;
static const uint SKY_LEVEL_OPEN            = 15u;
static const int  SKY_COLUMN_CHUNK_LIMIT    = 32;

groupshared uint shared_levels[SKY_CELL_AXIS * SKY_CELL_AXIS * SKY_CELL_AXIS];
groupshared uint shared_changed;

int sky_cell_index(int3 local_voxel) {
    int3 cell = local_voxel + 1;
    return cell.x + SKY_CELL_AXIS * (cell.z + SKY_CELL_AXIS * cell.y);
}

uint sky_occupied_slot(int3 chunk_coordinate) {
    uint slot = chunk_slot_at(chunk_coordinate);
    if (slot == NEIGHBOR_SLOT_INVALID) return NEIGHBOR_SLOT_INVALID;
    return (chunk_headers[slot].flags & CHUNK_FLAG_EMPTY) != 0u ? NEIGHBOR_SLOT_INVALID : slot;
}

uint sky_level_above_window(int3 world_voxel) {
    int3 chunk_coordinate = world_voxel >> 5;
    int local_y = world_voxel.y & 31;
    int grid_top = light_globals.grid_min_chunk.y + light_globals.grid_dim_chunks.y;
    for (int step_index = 0; step_index < SKY_COLUMN_CHUNK_LIMIT && chunk_coordinate.y < grid_top; step_index++) {
        uint slot = sky_occupied_slot(chunk_coordinate);
        if (slot != NEIGHBOR_SLOT_INVALID) {
            for (; local_y < CHUNK_SIZE; local_y++) {
                if (opaque_in_slot(slot, int3(world_voxel.x & 31, local_y, world_voxel.z & 31))) return 0u;
            }
        }
        local_y = 0;
        chunk_coordinate.y++;
    }
    return SKY_LEVEL_OPEN;
}

uint sky_border_level(int3 world_voxel, int3 window_origin, bool discard_sides) {
    if (discard_sides
        || any(world_voxel < window_origin)
        || any(world_voxel >= window_origin + SKY_EXPOSURE_DIMENSIONS)) {
        return 0u;
    }
    return sky_exposure_level(world_voxel);
}

[shader("compute")]
[numthreads(8, 8, 8)]
void sky_exposure_update(
    uint3 group_id : SV_GroupID,
    uint3 group_thread_id : SV_GroupThreadID,
    uint group_index : SV_GroupIndex
) {
    if (rt_globals.sky_exposure_address == 0ull) return;
    // bits 0..8 = camada a partir do topo | bit 8 = ignora vizinhos laterais
    uint layer = push_constants.batch_job_offset & 0xFFu;
    bool discard_sides = (push_constants.batch_job_offset & 0x100u) != 0u;
    int3 window_origin = sky_exposure_window_origin();
    int group_y = SKY_EXPOSURE_DIMENSIONS.y / SKY_GROUP_SIZE - 1 - int(layer);
    int3 group_origin = window_origin + int3(int(group_id.x), group_y, int(group_id.y)) * SKY_GROUP_SIZE;
    int3 local_voxel = int3(group_thread_id);
    int3 world_voxel = group_origin + local_voxel;

    uint slot = sky_occupied_slot(world_voxel >> 5);
    bool opaque = slot != NEIGHBOR_SLOT_INVALID && opaque_in_slot(slot, world_voxel & 31);
    int cell_index = sky_cell_index(local_voxel);
    shared_levels[cell_index] = 0u;

    if (local_voxel.y == SKY_GROUP_SIZE - 1) {
        int3 above = world_voxel + int3(0, 1, 0);
        shared_levels[sky_cell_index(local_voxel + int3(0, 1, 0))] = layer == 0u
            ? sky_level_above_window(above)
            : sky_exposure_level(above);
    }
    [unroll]
    for (uint face = 0u; face < 6u; face++) {
        if (face == 2u) continue;
        int3 neighbor = local_voxel + FACE_NORMALS[face];
        if (any(neighbor < 0) || any(neighbor >= SKY_GROUP_SIZE)) {
            shared_levels[sky_cell_index(neighbor)] =
                sky_border_level(group_origin + neighbor, window_origin, discard_sides);
        }
    }

    for (uint iteration = 0u; iteration < SKY_ITERATION_LIMIT; iteration++) {
        GroupMemoryBarrierWithGroupSync();
        if (group_index == 0u) shared_changed = 0u;
        GroupMemoryBarrierWithGroupSync();
        if (!opaque) {
            uint above = shared_levels[sky_cell_index(local_voxel + int3(0, 1, 0))];
            uint best = above;
            [unroll]
            for (uint face = 0u; face < 6u; face++) {
                if (face == 2u) continue;
                best = max(best, shared_levels[sky_cell_index(local_voxel + FACE_NORMALS[face])]);
            }
            uint level = above == SKY_LEVEL_OPEN ? SKY_LEVEL_OPEN : max(best, 1u) - 1u;
            if (level > shared_levels[cell_index]) {
                shared_levels[cell_index] = level;
                uint previous;
                InterlockedOr(shared_changed, 1u, previous);
            }
        }
        GroupMemoryBarrierWithGroupSync();
        if (shared_changed == 0u) break;
    }

    if (local_voxel.x == 0) {
        uint word = 0u;
        [unroll]
        for (int offset = 0; offset < 8; offset++) {
            word |= shared_levels[sky_cell_index(local_voxel + int3(offset, 0, 0))] << (uint(offset) * 4u);
        }
        ((uint*)rt_globals.sky_exposure_address)[sky_exposure_word_index(world_voxel)] = word;
    }
}
