import common;
import lighting;
import lib.wind;
import lib.pbr;
import lib.distance_fog;
import lib.sky_exposure_common;
import lib.atmospheric_fog;
import lib.clouds_common;
import lib.geometry_list;

struct FluidVertex {
    float4 clip_position  : SV_Position;
    float3 world_position : WORLD_POSITION;
    float3 normal         : NORMAL0;
    float2 flow_xz        : TEXCOORD0;
    uint   fluid_id       : BLENDINDICES;
    nointerpolation uint  transition_flags : TEXCOORD1;
    nointerpolation float transition_param : TEXCOORD2;
};

struct RiverFallVertex {
    float4 clip_position  : SV_Position;
    float3 world_position : WORLD_POSITION;
    nointerpolation float3 normal      : NORMAL0;
    nointerpolation float2 flow_xz     : TEXCOORD0;
    nointerpolation float2 fall_span_y : TEXCOORD1;
};

struct WboitOutput {
    float4 accum  : SV_Target0;
    float  reveal : SV_Target1;
};

static const float FLUID_MAX_SURFACE_ALPHA = 0.95;
static const float FLUID_SHALLOW_TINT_SCALE = 1.3;
static const float FLUID_SKY_REFLECTION_SCALE = 0.35;
static const float FLUID_DEEP_TINT_SCALE = 0.6;
static const float FLUID_LIGHT_RAY_BIAS = 0.02;
static const float FLUID_MINIMUM_ENCLOSURE = 0.01;
static const float3 FLUID_FOAM_COLOR = float3(0.45, 0.88, 0.96);

static const float FLUID_FULL_CELL_HEIGHT = 0.88;
static const float MACRO_FINE_DISTANCE = 192.0;
static const uint  MACRO_CELLS_PER_SIDE = 8u;
static const uint  MACRO_CELL_COUNT = 64u;
static const uint  MACRO_GROUPS_PER_SIDE = 4u;
static const int   MACRO_FINE_CHUNK_RADIUS = 6;
static const uint  MACRO_FINE_EDGE_SPACING = 1u;
static const uint  MACRO_COARSE_EDGE_SPACING = 4u;
static const int2  MACRO_SIDE_DIRECTIONS[4] = { int2(0, -1), int2(1, 0), int2(0, 1), int2(-1, 0) };
static const uint  GENERATED_WATER_FLUID_ID = 1u;
static const uint  SETTLED_LEVELS_PER_VOXEL = 64u;
static const uint  SETTLED_LEVEL_MASK = 0x7FFFu; // bits 0..14 = nivel em 1/64 de voxel | bit 15 = oceano
static const uint  FLUID_BRICK_MASK_X0 = 0x11111111u; // bits de face local x = 0 em brick 4x2x4
static const uint  FLUID_BRICK_MASK_X3 = 0x88888888u; // bits de face local x = 3 em brick 4x2x4
static const uint  FLUID_BRICK_MASK_Z0 = 0x000F000Fu; // bits de face local z = 0 em brick 4x2x4
static const uint  FLUID_BRICK_MASK_Z3 = 0xF000F000u; // bits de face local z = 3 em brick 4x2x4
static const uint  FLUID_BRICK_MASK_Y0 = 0x0000FFFFu; // bits de face local y = 0 em brick 4x2x4
static const uint  FLUID_BRICK_MASK_Y1 = 0xFFFF0000u; // bits de face local y = 1 em brick 4x2x4

static const uint  RIVER_FALL_BLOCK_SIDE = 4u;
static const uint  RIVER_FALL_COLUMN_COUNT = 16u;
static const int2  RIVER_FALL_DIRECTIONS[4] = { int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1) };
static const float RIVER_FALL_LIP = 0.06;
static const float RIVER_FALL_MINIMUM_DROP = 0.02;
static const float RIVER_FALL_FADE_START = 0.85;
static const float RIVER_FALL_FALLING_SPEED = 5.0;
static const float RIVER_FALL_RUNNING_SPEED = 1.6;
static const float RIVER_FALL_SPLASH_HEIGHT = 1.5;
static const float3 RIVER_FALL_FOAM_COLOR = float3(0.86, 0.95, 1.0);

groupshared uint shared_wq_terrain_slots[7];
groupshared uint shared_mesh_terrain_slots[7];

// palavra 0: bits 0..15 = chunk | bits 16..25 = brick | bits 26..30 = voxel
// palavra 1: bits 0..7 = fluido | bits 8..15 = face | bits 16..31 = correnteza
// palavras 2 e 3: altura dos quatro cantos, 16 bits cada
static const uint FLUID_FACE_CELL_MASK = 0xFFFF00FFu;
static const float FLUID_FACE_HEIGHT_SCALE = 65535.0;
// bits 0..11 = bloco | bits 12..15 = coluna | bits 16..19 = lados com queda | bits 20..22 = quad
static const uint RIVER_FALL_COLUMN_SHIFT = 12u;
static const uint RIVER_FALL_DROP_SHIFT = 16u;
static const uint RIVER_FALL_QUAD_SHIFT = 20u;
static const uint MACRO_CORNER_BITS = 6u;
static const uint MACRO_CORNERS_PER_WORD_BITS = 24u;

static const float BAYER_4X4[16] = {
    0.0 / 16.0,  8.0 / 16.0,  2.0 / 16.0, 10.0 / 16.0,
   12.0 / 16.0,  4.0 / 16.0, 14.0 / 16.0,  6.0 / 16.0,
    3.0 / 16.0, 11.0 / 16.0,  1.0 / 16.0,  9.0 / 16.0,
   15.0 / 16.0,  7.0 / 16.0, 13.0 / 16.0,  5.0 / 16.0
};

uint settled_surface_tile(HydrologyTableHeader* header, int region_x, int region_z) {
    HydrologyTableSlot* slots = (HydrologyTableSlot*)fluid_globals_ptr().settled_surfaces_address;
    return find_hydrology_region(slots, header.window_side, region_x, region_z);
}

uint settled_surface_in_tile(HydrologyTableHeader* header, uint tile_index, int world_x, int world_z) {
    uint slot_count = header.window_side * header.window_side;
    HydrologyTableSlot* slots = (HydrologyTableSlot*)fluid_globals_ptr().settled_surfaces_address;
    uint16_t* surfaces = (uint16_t*)(slots + slot_count);
    int region_size = int(header.region_size);
    uint side = header.region_size;
    uint local_x = uint(world_x - hydrology_region_of(world_x, region_size) * region_size);
    uint local_z = uint(world_z - hydrology_region_of(world_z, region_size) * region_size);
    return uint(surfaces[tile_index * side * side + local_x + local_z * side]);
}

uint settled_surface_level(int world_x, int world_z) {
    uint64_t header_addr = biome_globals[0].hydrology_table_address;
    if (header_addr == 0ull || fluid_globals_ptr().settled_surfaces_address == 0ull) return 0u;
    HydrologyTableHeader* header = (HydrologyTableHeader*)header_addr;
    int region_size = int(header.region_size);
    if (region_size == 0) return 0u;
    uint tile_index = settled_surface_tile(
        header,
        hydrology_region_of(world_x, region_size),
        hydrology_region_of(world_z, region_size)
    );
    if (tile_index == HYDROLOGY_TILE_INVALID) return 0u;
    return settled_surface_in_tile(header, tile_index, world_x, world_z) & SETTLED_LEVEL_MASK;
}

float settled_surface_height(uint level) {
    uint cell_y = (level - 1u) / SETTLED_LEVELS_PER_VOXEL;
    float fill = float(level - cell_y * SETTLED_LEVELS_PER_VOXEL) / float(SETTLED_LEVELS_PER_VOXEL);
    return float(cell_y) + fill * FLUID_FULL_CELL_HEIGHT;
}

bool eval_macro_water_column(int world_x, int world_z, out float surface_y, out float2 flow_xz, out uint fluid_id) {
    uint level = settled_surface_level(world_x, world_z);
    bool has_water = level != 0u;
    surface_y = has_water ? settled_surface_height(level) : 0.0;
    flow_xz = float2(0.0);
    fluid_id = has_water ? GENERATED_WATER_FLUID_ID : 0u;
    return has_water;
}

float4 fluid_clip_position(float3 world_position) {
    return mul(push_constants.view_projection_matrix, float4(world_position, 1.0));
}

float fluid_wboit_weight(float view_distance, float alpha) {
    float z_norm = max(view_distance, 0.1) * 0.05;
    float w = pow(alpha + 0.01, 2.0) * (10.0 / (1e-5 + z_norm * z_norm + pow(z_norm * 0.1, 6.0)));
    return clamp(w, 1e-2, 1e4);
}

uint fluid_terrain_chunk_slot(int3 chunk_coordinate) {
    uint slot = chunk_slot_at(chunk_coordinate);
    if (slot == NEIGHBOR_SLOT_INVALID || (chunk_headers[slot].flags & CHUNK_FLAG_EMPTY) != 0u) {
        return NEIGHBOR_SLOT_INVALID;
    }
    return slot;
}

uint fluid_brick_occupancy_neighbor(uint* fluid_occupancy_pool, MacroWaterChunkDesc desc, int3 brick_coordinate) {
    if (all(brick_coordinate >= 0) && all(brick_coordinate < BRICKS_PER_CHUNK_AXIS)) {
        return fluid_occupancy_pool[desc.fluid_id * 1024u + brick_index_from_coordinate(brick_coordinate)];
    }
    uint out_axes = ((brick_coordinate.x < 0 || brick_coordinate.x >= BRICKS_PER_CHUNK_AXIS.x) ? 1u : 0u)
        + ((brick_coordinate.y < 0 || brick_coordinate.y >= BRICKS_PER_CHUNK_AXIS.y) ? 1u : 0u)
        + ((brick_coordinate.z < 0 || brick_coordinate.z >= BRICKS_PER_CHUNK_AXIS.z) ? 1u : 0u);
    if (out_axes != 1u) {
        return 0u;
    }
    uint slot = 0xFFFFFFFFu;
    int3 local_brick = brick_coordinate;
    if (brick_coordinate.x >= BRICKS_PER_CHUNK_AXIS.x) {
        slot = desc.neighbor_slots[0];
        local_brick.x -= BRICKS_PER_CHUNK_AXIS.x;
    } else if (brick_coordinate.x < 0) {
        slot = desc.neighbor_slots[1];
        local_brick.x += BRICKS_PER_CHUNK_AXIS.x;
    } else if (brick_coordinate.y >= BRICKS_PER_CHUNK_AXIS.y) {
        slot = desc.neighbor_slots[2];
        local_brick.y -= BRICKS_PER_CHUNK_AXIS.y;
    } else if (brick_coordinate.y < 0) {
        slot = desc.neighbor_slots[3];
        local_brick.y += BRICKS_PER_CHUNK_AXIS.y;
    } else if (brick_coordinate.z >= BRICKS_PER_CHUNK_AXIS.z) {
        slot = desc.neighbor_slots[4];
        local_brick.z -= BRICKS_PER_CHUNK_AXIS.z;
    } else {
        slot = desc.neighbor_slots[5];
        local_brick.z += BRICKS_PER_CHUNK_AXIS.z;
    }
    if (slot == 0xFFFFFFFFu) {
        return 0u;
    }
    return fluid_occupancy_pool[slot * 1024u + brick_index_from_coordinate(local_brick)];
}

uint fluid_terrain_brick_solidity(uint self_slot, uint neighbor_slots[6], int3 brick_coordinate) {
    if (self_slot == NEIGHBOR_SLOT_INVALID) {
        return 0u;
    }
    uint resolved_slot;
    int3 resolved_local;
    if (!resolve_brick_slot(self_slot, brick_coordinate, neighbor_slots, resolved_slot, resolved_local)) {
        return 0u;
    }
    return read_brick_solidity(resolved_slot, resolved_local);
}

bool fluid_terrain_voxel_solid(uint self_slot, uint neighbor_slots[6], int3 local_voxel) {
    if (self_slot == NEIGHBOR_SLOT_INVALID) {
        return false;
    }
    uint resolved_slot;
    int3 resolved_local;
    if (!resolve_voxel_slot(self_slot, local_voxel, neighbor_slots, resolved_slot, resolved_local)) {
        return false;
    }
    return is_voxel_solid_local(resolved_slot, resolved_local);
}

[shader("compute")]
[numthreads(128, 1, 1)]
void build_fluid_work_queue(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    if (rt_globals.fluid_globals_address == 0ull) return;
    FluidGlobals* fg = fluid_globals_ptr();
    uint meso_index = group_id.x;
    if (meso_index >= fg.counts.x) return;

    MacroWaterChunkDesc* active_meso = (MacroWaterChunkDesc*)fg.macro_water_chunks_address;
    MacroWaterChunkDesc desc = active_meso[meso_index];
    uint fluid_slot = desc.fluid_id;

    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    float3 chunk_min = float3(desc.chunk_world_origin);
    if (aabb_outside_frustum(chunk_min, chunk_min + float3(CHUNK_SIZE), frustum_planes)) return;

    int3 chunk_coordinate = desc.chunk_world_origin >> 5;
    if (local_id.x < 7u) {
        int3 target_chunk = local_id.x == 0u
            ? chunk_coordinate
            : chunk_coordinate + FACE_NORMALS[local_id.x - 1u];
        shared_wq_terrain_slots[local_id.x] = fluid_terrain_chunk_slot(target_chunk);
    }
    GroupMemoryBarrierWithGroupSync();

    uint self_terrain_slot = shared_wq_terrain_slots[0];
    uint terrain_neighbor_slots[6];
    [unroll]
    for (uint face = 0u; face < 6u; face++) {
        terrain_neighbor_slots[face] = shared_wq_terrain_slots[face + 1u];
    }

    uint* occupancy_pool = (uint*)fg.fluid_occupancy_pool_address;
    uint* queue = (uint*)fg.fluid_work_queue_address;
    uint max_items = fg.counts.y;
    uint occ_base = fluid_slot * 1024u;

    for (uint brick = local_id.x; brick < 1024u; brick += 128u) {
        uint occ = occupancy_pool[occ_base + brick];
        if (occ == 0u) continue;
        int3 brick_coord = brick_coordinate_from_index(brick);
        uint solid_self = self_terrain_slot != NEIGHBOR_SLOT_INVALID
            ? read_brick_solidity(self_terrain_slot, brick_coord)
            : 0u;
        uint occ_py = fluid_brick_occupancy_neighbor(occupancy_pool, desc, brick_coord + int3(0, 1, 0));
        uint s_self = occ | solid_self;
        uint s_ny = fluid_brick_occupancy_neighbor(occupancy_pool, desc, brick_coord + int3(0, -1, 0))
            | fluid_terrain_brick_solidity(self_terrain_slot, terrain_neighbor_slots, brick_coord + int3(0, -1, 0));
        uint s_px = fluid_brick_occupancy_neighbor(occupancy_pool, desc, brick_coord + int3(1, 0, 0))
            | fluid_terrain_brick_solidity(self_terrain_slot, terrain_neighbor_slots, brick_coord + int3(1, 0, 0));
        uint s_nx = fluid_brick_occupancy_neighbor(occupancy_pool, desc, brick_coord + int3(-1, 0, 0))
            | fluid_terrain_brick_solidity(self_terrain_slot, terrain_neighbor_slots, brick_coord + int3(-1, 0, 0));
        uint s_pz = fluid_brick_occupancy_neighbor(occupancy_pool, desc, brick_coord + int3(0, 0, 1))
            | fluid_terrain_brick_solidity(self_terrain_slot, terrain_neighbor_slots, brick_coord + int3(0, 0, 1));
        uint s_nz = fluid_brick_occupancy_neighbor(occupancy_pool, desc, brick_coord + int3(0, 0, -1))
            | fluid_terrain_brick_solidity(self_terrain_slot, terrain_neighbor_slots, brick_coord + int3(0, 0, -1));

        uint has_py = ((occ >> 16u) & FLUID_BRICK_MASK_Y0) | ((occ_py & FLUID_BRICK_MASK_Y0) << 16u);
        uint has_ny = ((s_self << 16u) & FLUID_BRICK_MASK_Y1) | ((s_ny >> 16u) & FLUID_BRICK_MASK_Y0);
        uint has_px = ((s_self & ~FLUID_BRICK_MASK_X0) >> 1u) | ((s_px & FLUID_BRICK_MASK_X0) << 3u);
        uint has_nx = ((s_self & ~FLUID_BRICK_MASK_X3) << 1u) | ((s_nx & FLUID_BRICK_MASK_X3) >> 3u);
        uint has_pz = ((s_self & ~FLUID_BRICK_MASK_Z0) >> 4u) | ((s_pz & FLUID_BRICK_MASK_Z0) << 12u);
        uint has_nz = ((s_self & ~FLUID_BRICK_MASK_Z3) << 4u) | ((s_nz & FLUID_BRICK_MASK_Z3) >> 12u);
        uint exposed = occ & ~(has_py & has_ny & has_px & has_nx & has_pz & has_nz);
        if (exposed == 0u) continue;

        for (uint q = 0u; q < 4u; q++) {
            if (((exposed >> (q * 8u)) & 0xFFu) == 0u) continue;
            uint pos = 0u;
            InterlockedAdd(queue[0u], 1u, pos);
            if (pos < max_items) {
                queue[8u + pos] = (meso_index & 0xFFFFu) | (brick << 16u) | (q << 26u);
            }
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_fluid_work_queue() {
    if (rt_globals.fluid_globals_address == 0ull) return;
    FluidGlobals* fg = fluid_globals_ptr();
    uint* queue = (uint*)fg.fluid_work_queue_address;
    uint count = min(queue[0u], fg.counts.y);
    queue[2u] = count;
    queue[3u] = 1u;
    queue[4u] = 1u;
}

uint meso_sample_packed(uint* cell_pool, MacroWaterChunkDesc desc, int3 p) {
    if (p.x >= 0 && p.y >= 0 && p.z >= 0 && p.x < CHUNK_SIZE && p.y < CHUNK_SIZE && p.z < CHUNK_SIZE) {
        uint gpu_idx = uint(p.x) | (uint(p.z) << 5u) | (uint(p.y) << 10u);
        return cell_pool[desc.fluid_id * 32768u + gpu_idx];
    }
    uint out_axes = ((p.x < 0 || p.x >= CHUNK_SIZE) ? 1u : 0u)
        + ((p.y < 0 || p.y >= CHUNK_SIZE) ? 1u : 0u)
        + ((p.z < 0 || p.z >= CHUNK_SIZE) ? 1u : 0u);
    if (out_axes != 1u) {
        return 0u;
    }
    uint slot = 0xFFFFFFFFu;
    int3 np = p;
    if (p.x >= CHUNK_SIZE) {
        slot = desc.neighbor_slots[0];
        np.x -= CHUNK_SIZE;
    } else if (p.x < 0) {
        slot = desc.neighbor_slots[1];
        np.x += CHUNK_SIZE;
    } else if (p.y >= CHUNK_SIZE) {
        slot = desc.neighbor_slots[2];
        np.y -= CHUNK_SIZE;
    } else if (p.y < 0) {
        slot = desc.neighbor_slots[3];
        np.y += CHUNK_SIZE;
    } else if (p.z >= CHUNK_SIZE) {
        slot = desc.neighbor_slots[4];
        np.z -= CHUNK_SIZE;
    } else if (p.z < 0) {
        slot = desc.neighbor_slots[5];
        np.z += CHUNK_SIZE;
    }
    if (slot != 0xFFFFFFFFu) {
        uint gpu_idx = uint(np.x) | (uint(np.z) << 5u) | (uint(np.y) << 10u);
        return cell_pool[slot * 32768u + gpu_idx];
    }
    int3 world_nb = desc.chunk_world_origin + p;
    int level_above_floor = int(settled_surface_level(world_nb.x, world_nb.z))
        - world_nb.y * int(SETTLED_LEVELS_PER_VOXEL);
    if (level_above_floor <= 0) return 0u;
    uint visual_level = min(uint(level_above_floor), SETTLED_LEVELS_PER_VOXEL) * 255u / SETTLED_LEVELS_PER_VOXEL;
    return GENERATED_WATER_FLUID_ID | (visual_level << 8u);
}

bool meso_has_fluid_neighbor(uint* cell_pool, MacroWaterChunkDesc desc, int3 p) {
    return (meso_sample_packed(cell_pool, desc, p) & 0xFFu) != 0u;
}

float meso_cell_level(uint* cell_pool, MacroWaterChunkDesc desc, int3 p) {
    uint packed = meso_sample_packed(cell_pool, desc, p);
    if ((packed & 0xFFu) == 0u) return 0.0;
    return clamp(float((packed >> 8u) & 0xFFu) / 255.0, 0.04, 1.0);
}

float meso_corner_top_height(uint* cell_pool, MacroWaterChunkDesc desc, int3 p, int corner_dx, int corner_dz) {
    float sum = 0.0;
    float count = 0.0;
    for (int oz = -1; oz <= 0; oz++) {
        for (int ox = -1; ox <= 0; ox++) {
            int3 np = int3(p.x + corner_dx + ox, p.y, p.z + corner_dz + oz);
            if (meso_has_fluid_neighbor(cell_pool, desc, np + int3(0, 1, 0))) {
                return 1.0;
            }
            float lvl = meso_cell_level(cell_pool, desc, np);
            if (lvl > 0.0) {
                sum += lvl;
                count += 1.0;
            }
        }
    }
    return (count > 0.0 ? (sum / count) : meso_cell_level(cell_pool, desc, p)) * FLUID_FULL_CELL_HEIGHT;
}

struct MesoVoxel {
    float3 origin;
    uint face_mask;
    uint packed_cell;
    float4 corner_heights;
};

groupshared uint shared_lane_quads[16];

void load_meso_terrain_slots(MacroWaterChunkDesc desc, uint thread) {
    if (thread >= 7u) return;
    int3 chunk_coordinate = desc.chunk_world_origin >> 5;
    shared_mesh_terrain_slots[thread] = fluid_terrain_chunk_slot(
        thread == 0u ? chunk_coordinate : chunk_coordinate + FACE_NORMALS[thread - 1u]);
}

int3 meso_voxel_coordinate(uint brick_index, uint voxel) {
    int3 brick_coord = int3(int(brick_index & 7u), int(brick_index >> 6u), int((brick_index >> 3u) & 7u));
    return brick_coord * int3(4, 2, 4)
        + int3(int(voxel & 3u), int((voxel >> 4u) & 1u), int((voxel >> 2u) & 3u));
}

MesoVoxel resolve_meso_voxel(FluidGlobals* fg, MacroWaterChunkDesc desc, uint brick_index, uint voxel) {
    MesoVoxel result = {};
    uint* cell_pool = (uint*)fg.fluid_cell_pool_address;
    uint fluid_slot = desc.fluid_id;
    uint occupancy = ((uint*)fg.fluid_occupancy_pool_address)[fluid_slot * 1024u + brick_index];
    if (((occupancy >> voxel) & 1u) == 0u) return result;

    uint self_terrain_slot = shared_mesh_terrain_slots[0];
    uint terrain_neighbor_slots[6];
    [unroll]
    for (uint face = 0u; face < 6u; face++) {
        terrain_neighbor_slots[face] = shared_mesh_terrain_slots[face + 1u];
    }
    int3 p = meso_voxel_coordinate(brick_index, voxel);
    result.origin = float3(desc.chunk_world_origin + p);
    float3 camera = push_constants.camera_position;
    bool side_faces_camera[6] = {
        true,
        camera.y < result.origin.y,
        camera.x > result.origin.x + 1.0,
        camera.x < result.origin.x,
        camera.z > result.origin.z + 1.0,
        camera.z < result.origin.z
    };
    static const int3 MESO_FACE_OFFSETS[6] = {
        int3(0, 1, 0), int3(0, -1, 0), int3(1, 0, 0), int3(-1, 0, 0), int3(0, 0, 1), int3(0, 0, -1)
    };
    for (uint face = 0u; face < 6u; face++) {
        int3 neighbor = p + MESO_FACE_OFFSETS[face];
        if (side_faces_camera[face]
            && (face == 0u || !fluid_terrain_voxel_solid(self_terrain_slot, terrain_neighbor_slots, neighbor))
            && !meso_has_fluid_neighbor(cell_pool, desc, neighbor)) {
            result.face_mask |= 1u << face;
        }
    }
    if (result.face_mask == 0u) return result;

    uint cell_index = uint(p.x) | (uint(p.z) << 5u) | (uint(p.y) << 10u);
    result.packed_cell = cell_pool[fluid_slot * 32768u + cell_index];
    result.corner_heights = (result.face_mask & 0x3Du) == 0u ? float4(1.0) : float4(
        meso_corner_top_height(cell_pool, desc, p, 0, 0),
        meso_corner_top_height(cell_pool, desc, p, 1, 0),
        meso_corner_top_height(cell_pool, desc, p, 1, 1),
        meso_corner_top_height(cell_pool, desc, p, 0, 1));
    return result;
}

FluidVertex meso_face_vertex(
    uint face_index, float3 voxel_origin, float4 corner_heights, uint packed_cell, uint corner
) {
    float x0 = voxel_origin.x;
    float x1 = x0 + 1.0;
    float y0 = voxel_origin.y;
    float z0 = voxel_origin.z;
    float z1 = z0 + 1.0;
    float3 t00 = float3(x0, y0 + corner_heights.x, z0);
    float3 t10 = float3(x1, y0 + corner_heights.y, z0);
    float3 t11 = float3(x1, y0 + corner_heights.z, z1);
    float3 t01 = float3(x0, y0 + corner_heights.w, z1);

    float3 corners[4] = { t00, t10, t11, t01 };
    float3 normal = float3(0.0, 1.0, 0.0);
    if (face_index == 0u) {
        float3 tilted = cross(t11 - t00, t10 - t01);
        float tilted_length = length(tilted);
        normal = tilted_length > 1e-4 ? (tilted / tilted_length) : float3(0.0, 1.0, 0.0);
        if (normal.y < 0.0) normal = -normal;
    } else if (face_index == 1u) {
        normal = float3(0.0, -1.0, 0.0);
        corners = { float3(x0, y0, z1), float3(x1, y0, z1), float3(x1, y0, z0), float3(x0, y0, z0) };
    } else if (face_index == 2u) {
        normal = float3(1.0, 0.0, 0.0);
        corners = { float3(x1, y0, z0), float3(x1, y0, z1), t11, t10 };
    } else if (face_index == 3u) {
        normal = float3(-1.0, 0.0, 0.0);
        corners = { float3(x0, y0, z1), float3(x0, y0, z0), t00, t01 };
    } else if (face_index == 4u) {
        normal = float3(0.0, 0.0, 1.0);
        corners = { float3(x0, y0, z1), float3(x1, y0, z1), t11, t01 };
    } else {
        normal = float3(0.0, 0.0, -1.0);
        corners = { float3(x1, y0, z0), float3(x0, y0, z0), t00, t10 };
    }

    FluidVertex v;
    v.world_position = corners[corner];
    v.clip_position = fluid_clip_position(v.world_position);
    v.normal = normal;
    v.flow_xz = float2(
        float(int(packed_cell << 8u) >> 24) / 127.0,
        float(int(packed_cell) >> 24) / 127.0
    );
    v.fluid_id = max(packed_cell & 0xFFu, 1u);
    v.transition_flags = 0u;
    v.transition_param = 1.0;
    return v;
}

bool load_meso_item(uint item_index, out uint item, out MacroWaterChunkDesc desc) {
    FluidGlobals* fg = fluid_globals_ptr();
    item = ((uint*)fg.fluid_work_queue_address)[8u + item_index];
    uint chunk_index = item & 0xFFFFu;
    desc = ((MacroWaterChunkDesc*)fg.macro_water_chunks_address)[min(chunk_index, max(fg.counts.x, 1u) - 1u)];
    return chunk_index < fg.counts.x;
}

uint meso_item_voxel(uint item, uint thread) {
    return ((item >> 26u) & 3u) * 8u + thread;
}

[shader("mesh")]
[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void build_fluid_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    OutputVertices<FluidVertex, 256> verts,
    OutputIndices<uint3, 192> tris
) {
    if (rt_globals.fluid_globals_address == 0ull) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    uint item;
    MacroWaterChunkDesc desc;
    if (!load_meso_item(group_id.x, item, desc)) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    load_meso_terrain_slots(desc, local_id.x);
    GroupMemoryBarrierWithGroupSync();

    MesoVoxel voxel = {};
    if (local_id.x < 8u) {
        voxel = resolve_meso_voxel(
            fluid_globals_ptr(), desc, (item >> 16u) & 0x3FFu, meso_item_voxel(item, local_id.x));
        shared_lane_quads[local_id.x] = countbits(voxel.face_mask);
    }
    GroupMemoryBarrierWithGroupSync();
    uint quad = 0u;
    uint total_quads = 0u;
    for (uint lane = 0u; lane < 8u; lane++) {
        if (lane == local_id.x) quad = total_quads;
        total_quads += shared_lane_quads[lane];
    }
    SetMeshOutputCounts(total_quads * 4u, total_quads * 2u);

    uint remaining_faces = voxel.face_mask;
    while (remaining_faces != 0u) {
        uint face_index = firstbitlow(remaining_faces);
        remaining_faces &= remaining_faces - 1u;
        uint first_vertex = quad * 4u;
        [unroll]
        for (uint corner = 0u; corner < 4u; corner++) {
            verts[first_vertex + corner] = meso_face_vertex(
                face_index, voxel.origin, voxel.corner_heights, voxel.packed_cell, corner);
        }
        tris[quad * 2u + 0u] = first_vertex + uint3(0u, 2u, 1u);
        tris[quad * 2u + 1u] = first_vertex + uint3(0u, 3u, 2u);
        quad++;
    }
}

GeometryList fluid_faces() {
    return geometry_list_at(push_constants.geometry_address, FLUID_FACE_CAPACITY, 0u);
}

uint queued_fluid_item_count() {
    if (rt_globals.fluid_globals_address == 0ull) return 0u;
    return ((uint*)fluid_globals_ptr().fluid_work_queue_address)[2u];
}

[shader("compute")]
[numthreads(1, 1, 1)]
void prepare_fluid_faces() {
    fluid_faces().prepare(queued_fluid_item_count());
}

[shader("compute")]
[numthreads(8, 1, 1)]
void expand_fluid_faces(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint item_index = geometry_list_item(group_id);
    if (item_index >= queued_fluid_item_count()) return;
    uint item;
    MacroWaterChunkDesc desc;
    if (!load_meso_item(item_index, item, desc)) return;
    load_meso_terrain_slots(desc, local_id.x);
    GroupMemoryBarrierWithGroupSync();

    uint brick_index = (item >> 16u) & 0x3FFu;
    uint voxel_index = meso_item_voxel(item, local_id.x);
    MesoVoxel voxel = resolve_meso_voxel(fluid_globals_ptr(), desc, brick_index, voxel_index);
    uint face_count = uint(countbits(voxel.face_mask));
    uint record = fluid_faces().allocate(face_count);
    uint4 heights = uint4(round(voxel.corner_heights * FLUID_FACE_HEIGHT_SCALE));
    uint4* records = (uint4*)fluid_faces().records();
    uint remaining_faces = voxel.face_mask;
    while (remaining_faces != 0u && record < FLUID_FACE_CAPACITY) {
        records[record++] = uint4(
            (item & 0x3FFFFFFu) | (voxel_index << 26u),
            (voxel.packed_cell & FLUID_FACE_CELL_MASK) | (firstbitlow(remaining_faces) << 8u),
            heights.x | (heights.y << 16u),
            heights.z | (heights.w << 16u));
        remaining_faces &= remaining_faces - 1u;
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_fluid_faces() {
    fluid_faces().finalize_quads();
}

[shader("vertex")]
FluidVertex fluid_face_vertex(uint vertex_index : SV_VulkanVertexID) {
    uint4 record = ((uint4*)fluid_faces().records())[vertex_index >> 2u];
    MacroWaterChunkDesc* chunks = (MacroWaterChunkDesc*)fluid_globals_ptr().macro_water_chunks_address;
    int3 voxel = meso_voxel_coordinate((record.x >> 16u) & 0x3FFu, record.x >> 26u);
    float4 heights = float4(record.z & 0xFFFFu, record.z >> 16u, record.w & 0xFFFFu, record.w >> 16u)
        / FLUID_FACE_HEIGHT_SCALE;
    return meso_face_vertex(
        (record.y >> 8u) & 0xFFu,
        float3(chunks[record.x & 0xFFFFu].chunk_world_origin + voxel),
        heights,
        record.y,
        vertex_index & 3u);
}

groupshared uint shared_tile_index;
groupshared uint shared_settled_tile_index;
groupshared uint shared_simulated_layers;
groupshared uint shared_ocean_cells;
groupshared uint shared_cell_levels[MACRO_CELL_COUNT];
groupshared uint shared_quad_cells[MACRO_CELL_COUNT];
groupshared uint shared_quad_count;
groupshared bool shared_is_uniform;

uint chunk_layer_bit(int chunk_y) {
    return 1u << uint(clamp(chunk_y, 0, 31)); // bit n = camada vertical de chunk n
}

bool macro_chunk_is_fine(int2 chunk_xz, int2 grid_min, int grid_side) {
    float2 chunk_center = float2(chunk_xz * CHUNK_SIZE) + float(CHUNK_SIZE) * 0.5;
    return all(chunk_xz >= grid_min)
        && all(chunk_xz < grid_min + grid_side)
        && length(chunk_center - push_constants.camera_position.xz) < MACRO_FINE_DISTANCE;
}

uint4 macro_chunk_edge_spacing(int2 chunk_xz, int2 grid_min, int grid_side) {
    bool is_fine = macro_chunk_is_fine(chunk_xz, grid_min, grid_side);
    uint4 spacing;
    [unroll]
    for (uint side = 0u; side < 4u; side++) {
        bool shares_fine_edge = is_fine
            && macro_chunk_is_fine(chunk_xz + MACRO_SIDE_DIRECTIONS[side], grid_min, grid_side);
        spacing[side] = shares_fine_edge ? MACRO_FINE_EDGE_SPACING : MACRO_COARSE_EDGE_SPACING;
    }
    return spacing;
}

uint4 macro_block_edge_spacing(int2 block_min, int block_size, int2 chunk_origin, uint4 chunk_spacing) {
    bool4 is_inside_chunk = bool4(
        block_min.y != chunk_origin.y,
        block_min.x + block_size != chunk_origin.x + CHUNK_SIZE,
        block_min.y + block_size != chunk_origin.y + CHUNK_SIZE,
        block_min.x != chunk_origin.x
    );
    return select(is_inside_chunk, uint4(MACRO_FINE_EDGE_SPACING), chunk_spacing);
}

int macro_coarse_edge_coordinate(int coordinate) {
    int spacing = int(MACRO_COARSE_EDGE_SPACING);
    return ((coordinate + spacing / 2) >> 2) << 2;
}

int2 macro_stitched_corner(int2 corner, int2 chunk_origin, uint4 chunk_spacing) {
    bool4 is_on_coarse_side = bool4(
        corner.y == chunk_origin.y,
        corner.x == chunk_origin.x + CHUNK_SIZE,
        corner.y == chunk_origin.y + CHUNK_SIZE,
        corner.x == chunk_origin.x
    ) && (chunk_spacing == uint4(MACRO_COARSE_EDGE_SPACING));
    return int2(
        is_on_coarse_side.x || is_on_coarse_side.z ? macro_coarse_edge_coordinate(corner.x) : corner.x,
        is_on_coarse_side.y || is_on_coarse_side.w ? macro_coarse_edge_coordinate(corner.y) : corner.y
    );
}

FluidVertex macro_fluid_vertex(int2 column, float surface_y) {
    FluidVertex v;
    v.world_position = float3(float(column.x), surface_y, float(column.y));
    v.clip_position = fluid_clip_position(v.world_position);
    v.normal = float3(0.0, 1.0, 0.0);
    v.flow_xz = float2(0.0);
    v.fluid_id = GENERATED_WATER_FLUID_ID;
    v.transition_flags = 0u;
    v.transition_param = 1.0;
    return v;
}

uint macro_fan_rim_count(int block_size, uint4 edge_spacing) {
    uint4 steps = uint4(uint(block_size)) / edge_spacing;
    return steps.x + steps.y + steps.z + steps.w;
}

int2 macro_fan_rim_offset(uint rim_index, int block_size, uint4 edge_spacing) {
    uint side = 0u;
    while (side < 3u && rim_index >= uint(block_size) / edge_spacing[side]) {
        rim_index -= uint(block_size) / edge_spacing[side];
        side++;
    }
    int distance = int(rim_index * edge_spacing[side]);
    if (side == 0u) return int2(distance, 0);
    if (side == 1u) return int2(block_size, distance);
    if (side == 2u) return int2(block_size - distance, block_size);
    return int2(0, block_size - distance);
}

struct MacroWaterGroup {
    int2 origin;
    int2 chunk_origin;
    uint4 edge_spacing;
    int size;
    uint level;
    uint quad_count;
    bool is_fan;
};

struct MacroQuad {
    int2 corners[4];
    uint level;
};

bool resolve_macro_water(uint group_index, uint thread, out MacroWaterGroup water) {
    water = {};
    uint64_t header_addr = biome_globals[0].hydrology_table_address;
    if (rt_globals.fluid_globals_address == 0ull || header_addr == 0ull) {
        return false;
    }
    FluidGlobals* fg = fluid_globals_ptr();
    HydrologyTableHeader* header = (HydrologyTableHeader*)header_addr;
    uint grid_side = fg.reserved.z;
    int region_size = int(header.region_size);
    if (grid_side == 0u || region_size == 0 || fg.settled_surfaces_address == 0ull) {
        return false;
    }
    uint coarse_group_count = grid_side * grid_side;
    bool is_fine_group = group_index >= coarse_group_count;
    uint fine_index = group_index - coarse_group_count;
    uint fine_part = fine_index % (MACRO_GROUPS_PER_SIDE * MACRO_GROUPS_PER_SIDE);
    int fine_chunk = int(fine_index / (MACRO_GROUPS_PER_SIDE * MACRO_GROUPS_PER_SIDE));
    int fine_grid_side = MACRO_FINE_CHUNK_RADIUS * 2 + 1;
    int2 grid_min = int2(int(fg.reserved.x), int(fg.reserved.y));
    int2 camera_chunk = int2(floor(push_constants.camera_position.xz / float(CHUNK_SIZE)));
    int2 chunk_xz = is_fine_group
        ? camera_chunk - MACRO_FINE_CHUNK_RADIUS + int2(fine_chunk % fine_grid_side, fine_chunk / fine_grid_side)
        : grid_min + int2(int(group_index % grid_side), int(group_index / grid_side));
    int2 chunk_origin = chunk_xz * CHUNK_SIZE;
    water.chunk_origin = chunk_origin;
    bool is_fine_chunk = macro_chunk_is_fine(chunk_xz, grid_min, int(grid_side));
    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    float3 column_min = float3(float(chunk_origin.x), 0.0, float(chunk_origin.y));
    float3 column_max = column_min + float3(float(CHUNK_SIZE), 512.0, float(CHUNK_SIZE));
    if ((is_fine_group && !is_fine_chunk) || aabb_outside_frustum(column_min, column_max, frustum_planes)) {
        return false;
    }

    if (thread == 0u) {
        int region_x = hydrology_region_of(chunk_origin.x, region_size);
        int region_z = hydrology_region_of(chunk_origin.y, region_size);
        shared_tile_index = find_hydrology_region(
            (HydrologyTableSlot*)header.slots_address,
            header.window_side,
            region_x,
            region_z
        );
        shared_settled_tile_index = settled_surface_tile(header, region_x, region_z);
        uint simulated_layers = 0u;
        if (fg.fluid_chunk_slots_address != 0ull
            && all(chunk_xz >= grid_min)
            && all(chunk_xz < grid_min + int(grid_side))) {
            uint* simulated_layer_masks = (uint*)fg.fluid_chunk_slots_address;
            uint column_index = uint(chunk_xz.x - grid_min.x)
                + uint(chunk_xz.y - grid_min.y) * grid_side;
            simulated_layers = simulated_layer_masks[column_index];
        }
        shared_simulated_layers = simulated_layers;
        shared_ocean_cells = 0u;
    }
    GroupMemoryBarrierWithGroupSync();
    if (shared_tile_index == HYDROLOGY_TILE_INVALID) {
        return false;
    }

    HydroTileSample* tiles = (HydroTileSample*)header.tiles_address;
    int texel_size = region_size / int(header.tile_res);
    for (uint cell = thread; cell < MACRO_CELL_COUNT; cell += 32u) {
        int2 texel = int2(int(cell % MACRO_CELLS_PER_SIDE), int(cell / MACRO_CELLS_PER_SIDE));
        int2 region = int2(
            hydrology_region_of(chunk_origin.x, region_size),
            hydrology_region_of(chunk_origin.y, region_size)
        );
        uint2 tile_texel = uint2((chunk_origin - region * region_size) / texel_size + texel);
        uint sample_index = tile_texel.x + tile_texel.y * header.tile_res;
        HydroTileSample generated = tiles[shared_tile_index * header.tile_res * header.tile_res + sample_index];
        if (((generated.packed_flow_meta >> 16u) & 3u) == 1u) {
            InterlockedAdd(shared_ocean_cells, 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();

    int sea_level = int(round(biome_globals[0].sea_level));
    bool is_open_ocean = shared_ocean_cells == MACRO_CELL_COUNT
        && (shared_simulated_layers & chunk_layer_bit((sea_level - 1) / CHUNK_SIZE)) == 0u;
    uint4 chunk_spacing = macro_chunk_edge_spacing(chunk_xz, grid_min, int(grid_side));
    if (is_open_ocean) {
        if (is_fine_group) {
            return false;
        }
        water.is_fan = true;
        water.origin = chunk_origin;
        water.size = CHUNK_SIZE;
        water.edge_spacing = chunk_spacing;
        water.level = uint(sea_level) * SETTLED_LEVELS_PER_VOXEL;
        water.quad_count = macro_fan_rim_count(CHUNK_SIZE, chunk_spacing) / 2u;
        return true;
    }

    if (is_fine_chunk != is_fine_group || shared_settled_tile_index == HYDROLOGY_TILE_INVALID) {
        return false;
    }

    int cell_size = is_fine_group ? 1 : CHUNK_SIZE / int(MACRO_CELLS_PER_SIDE);
    int2 group_origin = chunk_origin + (is_fine_group
        ? int2(int(fine_part % MACRO_GROUPS_PER_SIDE), int(fine_part / MACRO_GROUPS_PER_SIDE))
            * int(MACRO_CELLS_PER_SIDE)
        : int2(0));
    for (uint cell = thread; cell < MACRO_CELL_COUNT; cell += 32u) {
        int2 cell_origin = group_origin
            + int2(int(cell % MACRO_CELLS_PER_SIDE), int(cell / MACRO_CELLS_PER_SIDE)) * cell_size;
        uint level = 0u;
        for (uint corner = 0u; corner < (is_fine_group ? 1u : 4u); corner++) {
            int2 column = cell_origin + int2(int(corner & 1u), int(corner >> 1u)) * (cell_size - 1);
            uint surface = settled_surface_in_tile(header, shared_settled_tile_index, column.x, column.y);
            level = max(level, surface & SETTLED_LEVEL_MASK);
        }
        if (level != 0u) {
            int chunk_y = int((level - 1u) / SETTLED_LEVELS_PER_VOXEL) / CHUNK_SIZE;
            if ((shared_simulated_layers & chunk_layer_bit(chunk_y)) != 0u) level = 0u;
        }
        shared_cell_levels[cell] = level;
    }
    GroupMemoryBarrierWithGroupSync();

    if (thread == 0u) {
        uint quad_count = 0u;
        bool is_uniform = shared_cell_levels[0] != 0u;
        for (uint cell = 0u; cell < MACRO_CELL_COUNT; cell++) {
            is_uniform = is_uniform && shared_cell_levels[cell] == shared_cell_levels[0];
            if (shared_cell_levels[cell] != 0u) shared_quad_cells[quad_count++] = cell;
        }
        shared_quad_count = quad_count;
        shared_is_uniform = is_uniform;
    }
    GroupMemoryBarrierWithGroupSync();

    water.origin = group_origin;
    water.is_fan = shared_is_uniform;
    if (shared_is_uniform) {
        water.size = cell_size * int(MACRO_CELLS_PER_SIDE);
        water.edge_spacing = is_fine_group
            ? macro_block_edge_spacing(group_origin, water.size, chunk_origin, chunk_spacing)
            : chunk_spacing;
        water.level = shared_cell_levels[0];
        water.quad_count = macro_fan_rim_count(water.size, water.edge_spacing) / 2u;
        return true;
    }
    water.size = cell_size;
    water.edge_spacing = chunk_spacing;
    water.quad_count = shared_quad_count;
    return water.quad_count != 0u;
}

MacroQuad macro_water_quad(MacroWaterGroup water, uint quad) {
    MacroQuad result;
    if (water.is_fan) {
        uint rim_count = water.quad_count * 2u;
        result.level = water.level;
        result.corners[0] = water.origin + water.size / 2;
        [unroll]
        for (uint corner = 1u; corner < 4u; corner++) {
            uint rim = quad * 2u + corner - 1u;
            result.corners[corner] = water.origin
                + macro_fan_rim_offset(rim == rim_count ? 0u : rim, water.size, water.edge_spacing);
        }
        return result;
    }
    uint cell = shared_quad_cells[quad];
    int2 cell_offset = int2(int(cell % MACRO_CELLS_PER_SIDE), int(cell / MACRO_CELLS_PER_SIDE));
    result.level = shared_cell_levels[cell];
    [unroll]
    for (uint corner = 0u; corner < 4u; corner++) {
        uint grid_corner = corner ^ (corner >> 1u);
        int2 column = water.origin
            + (cell_offset + int2(int(grid_corner & 1u), int(grid_corner >> 1u))) * water.size;
        result.corners[corner] = macro_stitched_corner(column, water.chunk_origin, water.edge_spacing);
    }
    return result;
}

[shader("mesh")]
[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void build_macro_fluid_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    OutputVertices<FluidVertex, 256> verts,
    OutputIndices<uint3, 128> tris
) {
    MacroWaterGroup water;
    if (!resolve_macro_water(group_id.x, local_id.x, water)) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    SetMeshOutputCounts(water.quad_count * 4u, water.quad_count * 2u);
    for (uint quad = local_id.x; quad < water.quad_count; quad += 32u) {
        MacroQuad macro_quad = macro_water_quad(water, quad);
        uint first_vertex = quad * 4u;
        [unroll]
        for (uint corner = 0u; corner < 4u; corner++) {
            verts[first_vertex + corner] = macro_fluid_vertex(
                macro_quad.corners[corner], settled_surface_height(macro_quad.level));
        }
        tris[quad * 2u + 0u] = first_vertex + uint3(0u, 1u, 2u);
        tris[quad * 2u + 1u] = first_vertex + uint3(0u, 2u, 3u);
    }
}

GeometryList macro_water_quads() {
    return geometry_list_at(push_constants.geometry_address, MACRO_WATER_QUAD_CAPACITY, 0u);
}

uint macro_water_group_count() {
    if (rt_globals.fluid_globals_address == 0ull) return 0u;
    uint grid_side = fluid_globals_ptr().reserved.z;
    uint fine_grid_side = uint(MACRO_FINE_CHUNK_RADIUS) * 2u + 1u;
    return grid_side * grid_side + fine_grid_side * fine_grid_side * MACRO_GROUPS_PER_SIDE * MACRO_GROUPS_PER_SIDE;
}

// palavras 0 e 1: chunk | palavras 2 e 3: bits 0..23 = dois cantos (x e z em 6 bits), bits 24..31 = metade do nível
uint4 pack_macro_quad(int2 chunk_origin, MacroQuad quad) {
    uint words[2] = { (quad.level & 0xFFu) << MACRO_CORNERS_PER_WORD_BITS, (quad.level >> 8u) << MACRO_CORNERS_PER_WORD_BITS };
    [unroll]
    for (uint corner = 0u; corner < 4u; corner++) {
        uint2 offset = uint2(quad.corners[corner] - chunk_origin);
        words[corner >> 1u] |= (offset.x | (offset.y << MACRO_CORNER_BITS)) << ((corner & 1u) * MACRO_CORNER_BITS * 2u);
    }
    return uint4(uint2(chunk_origin), words[0], words[1]);
}

[shader("compute")]
[numthreads(1, 1, 1)]
void prepare_macro_water_quads() {
    macro_water_quads().prepare(macro_water_group_count());
}

[shader("compute")]
[numthreads(32, 1, 1)]
void expand_macro_water_quads(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint group_index = geometry_list_item(group_id);
    if (group_index >= macro_water_group_count()) return;
    MacroWaterGroup water;
    if (!resolve_macro_water(group_index, local_id.x, water)) return;
    uint lane_quads = (water.quad_count + 31u - local_id.x) / 32u;
    uint record = macro_water_quads().allocate(lane_quads);
    uint4* records = (uint4*)macro_water_quads().records();
    for (uint quad = local_id.x; quad < water.quad_count && record < MACRO_WATER_QUAD_CAPACITY; quad += 32u) {
        records[record++] = pack_macro_quad(water.chunk_origin, macro_water_quad(water, quad));
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_macro_water_quads() {
    macro_water_quads().finalize_quads();
}

[shader("vertex")]
FluidVertex macro_water_quad_vertex(uint vertex_index : SV_VulkanVertexID) {
    uint4 record = ((uint4*)macro_water_quads().records())[vertex_index >> 2u];
    uint corner = vertex_index & 3u;
    uint packed_corner = (corner < 2u ? record.z : record.w) >> ((corner & 1u) * MACRO_CORNER_BITS * 2u);
    uint corner_mask = (1u << MACRO_CORNER_BITS) - 1u;
    int2 offset = int2(int(packed_corner & corner_mask), int((packed_corner >> MACRO_CORNER_BITS) & corner_mask));
    uint level = (record.z >> MACRO_CORNERS_PER_WORD_BITS) | ((record.w >> MACRO_CORNERS_PER_WORD_BITS) << 8u);
    return macro_fluid_vertex(int2(record.xy) + offset, settled_surface_height(level));
}

int river_fall_level(RiverFallBlock* block, int2 local) {
    uint index = uint(local.x + 1 + (local.y + 1) * 6);
    return int((block.packed_levels[index >> 1u] >> ((index & 1u) * 16u)) & 0xFFFFu); // dois niveis de 16 bits por palavra
}

bool river_fall_column_is_open(int3 film_voxel) {
    uint film_slot = chunk_slot_at(film_voxel >> 5);
    if (film_slot != NEIGHBOR_SLOT_INVALID
        && (chunk_headers[film_slot].flags & CHUNK_FLAG_EMPTY) == 0u
        && is_voxel_solid_local(film_slot, film_voxel & 31)) {
        return false;
    }
    int3 ground_voxel = film_voxel - int3(0, 1, 0);
    uint ground_slot = chunk_slot_at(ground_voxel >> 5);
    if (ground_slot == NEIGHBOR_SLOT_INVALID) return true;
    return (chunk_headers[ground_slot].flags & CHUNK_FLAG_EMPTY) == 0u
        && is_voxel_solid_local(ground_slot, ground_voxel & 31);
}

RiverFallVertex river_fall_vertex(float3 world_position, float3 normal, float2 flow_xz, float2 fall_span_y) {
    RiverFallVertex v;
    v.world_position = world_position;
    v.clip_position = fluid_clip_position(world_position);
    v.normal = normal;
    v.flow_xz = flow_xz;
    v.fall_span_y = fall_span_y;
    return v;
}

uint river_fall_drop_mask(RiverFallBlock* block, uint column, out uint quad_count) {
    quad_count = 0u;
    int2 local = river_fall_local_column(column);
    int level = river_fall_level(block, local);
    int2 world = int2(block.world_x, block.world_z) + local;
    bool is_visible = ((block.film_mask >> column) & 1u) != 0u
        && river_fall_column_is_open(int3(world.x, (level - 1) / int(SETTLED_LEVELS_PER_VOXEL), world.y));
    if (!is_visible) return 0u;
    float surface_y = settled_surface_height(uint(level));
    uint drop_mask = 0u;
    [unroll]
    for (uint side = 0u; side < 4u; side++) {
        int neighbor_level = river_fall_level(block, local + RIVER_FALL_DIRECTIONS[side]);
        if (neighbor_level > 0
            && surface_y - settled_surface_height(uint(neighbor_level)) > RIVER_FALL_MINIMUM_DROP) {
            drop_mask |= 1u << side;
        }
    }
    quad_count = 1u + uint(countbits(drop_mask));
    return drop_mask;
}

bool river_fall_block_is_outside(RiverFallBlock* block) {
    int highest = 0;
    for (uint column = 0u; column < RIVER_FALL_COLUMN_COUNT; column++) {
        highest = max(highest, river_fall_level(block, river_fall_local_column(column)));
    }
    float3 block_min = float3(float(block.world_x), 0.0, float(block.world_z)) - 1.0;
    float3 block_max = float3(
        float(block.world_x),
        float(highest) / float(SETTLED_LEVELS_PER_VOXEL),
        float(block.world_z)) + float(RIVER_FALL_BLOCK_SIDE) + 1.0;
    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    return aabb_outside_frustum(block_min, block_max, frustum_planes);
}

int2 river_fall_local_column(uint column) {
    return int2(int(column % RIVER_FALL_BLOCK_SIDE), int(column / RIVER_FALL_BLOCK_SIDE));
}

RiverFallVertex river_fall_quad_vertex(RiverFallBlock* block, uint column, uint drop_mask, uint quad_side, uint corner) {
    int2 local = river_fall_local_column(column);
    int2 world = int2(block.world_x, block.world_z) + local;
    bool4 has_drop = bool4((drop_mask & 1u) != 0u, (drop_mask & 2u) != 0u, (drop_mask & 4u) != 0u, (drop_mask & 8u) != 0u);
    float surface_y = settled_surface_height(uint(river_fall_level(block, local)));
    float2 lip_min = float2(world) - float2(has_drop.y ? RIVER_FALL_LIP : 0.0, has_drop.w ? RIVER_FALL_LIP : 0.0);
    float2 lip_max = float2(world + 1) + float2(has_drop.x ? RIVER_FALL_LIP : 0.0, has_drop.z ? RIVER_FALL_LIP : 0.0);
    if (quad_side == 0u) {
        uint flow_side = (block.flow_directions >> (column * 2u)) & 3u; // bits 2n..2n+2 = direcao da coluna n
        return river_fall_vertex(
            float3((corner & 1u) != 0u ? lip_max.x : lip_min.x, surface_y, corner >= 2u ? lip_max.y : lip_min.y),
            float3(0.0, 1.0, 0.0),
            float2(RIVER_FALL_DIRECTIONS[flow_side]),
            float2(surface_y, surface_y));
    }
    static const uint2 SIDE_CORNERS[4] = { uint2(1u, 3u), uint2(0u, 2u), uint2(2u, 3u), uint2(0u, 1u) };
    uint side = quad_side - 1u;
    uint edge_corner = (corner & 1u) != 0u ? SIDE_CORNERS[side].y : SIDE_CORNERS[side].x;
    float2 edge = float2((edge_corner & 1u) != 0u ? lip_max.x : lip_min.x, edge_corner >= 2u ? lip_max.y : lip_min.y);
    float neighbor_y = settled_surface_height(uint(river_fall_level(block, local + RIVER_FALL_DIRECTIONS[side])));
    float2 direction = float2(RIVER_FALL_DIRECTIONS[side]);
    return river_fall_vertex(
        float3(edge.x, corner >= 2u ? surface_y : neighbor_y, edge.y),
        float3(direction.x, 0.0, direction.y),
        direction,
        float2(neighbor_y, surface_y));
}

RiverFallBlock* river_fall_block(uint block_index) {
    return (RiverFallBlock*)fluid_globals_ptr().river_falls_address + block_index;
}

uint river_fall_block_total() {
    return rt_globals.fluid_globals_address == 0ull ? 0u : fluid_globals_ptr().river_fall_block_count;
}

[shader("mesh")]
[numthreads(16, 1, 1)]
[outputtopology("triangle")]
void build_river_fall_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    OutputVertices<RiverFallVertex, 256> verts,
    OutputIndices<uint3, 128> tris
) {
    if (group_id.x >= river_fall_block_total()) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    RiverFallBlock* block = river_fall_block(group_id.x);
    if (river_fall_block_is_outside(block)) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    uint quad_count;
    uint drop_mask = river_fall_drop_mask(block, local_id.x, quad_count);
    shared_lane_quads[local_id.x] = quad_count;
    GroupMemoryBarrierWithGroupSync();
    uint quad = 0u;
    uint total_quads = 0u;
    for (uint lane = 0u; lane < RIVER_FALL_COLUMN_COUNT; lane++) {
        if (lane == local_id.x) quad = total_quads;
        total_quads += shared_lane_quads[lane];
    }
    total_quads = min(total_quads, 64u);
    SetMeshOutputCounts(total_quads * 4u, total_quads * 2u);

    uint remaining_quads = quad_count == 0u ? 0u : (1u | (drop_mask << 1u));
    while (remaining_quads != 0u && quad < total_quads) {
        uint quad_side = firstbitlow(remaining_quads);
        remaining_quads &= remaining_quads - 1u;
        uint first_vertex = quad * 4u;
        [unroll]
        for (uint corner = 0u; corner < 4u; corner++) {
            verts[first_vertex + corner] = river_fall_quad_vertex(block, local_id.x, drop_mask, quad_side, corner);
        }
        tris[quad * 2u + 0u] = first_vertex + uint3(0u, 3u, 1u);
        tris[quad * 2u + 1u] = first_vertex + uint3(0u, 2u, 3u);
        quad++;
    }
}

GeometryList river_fall_quads() {
    return geometry_list_at(push_constants.geometry_address, RIVER_FALL_QUAD_CAPACITY, 0u);
}

[shader("compute")]
[numthreads(1, 1, 1)]
void prepare_river_fall_quads() {
    river_fall_quads().prepare(river_fall_block_total());
}

[shader("compute")]
[numthreads(16, 1, 1)]
void expand_river_fall_quads(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint block_index = geometry_list_item(group_id);
    if (block_index >= river_fall_block_total()) return;
    RiverFallBlock* block = river_fall_block(block_index);
    if (river_fall_block_is_outside(block)) return;
    uint quad_count;
    uint drop_mask = river_fall_drop_mask(block, local_id.x, quad_count);
    uint record = river_fall_quads().allocate(quad_count);
    uint* records = river_fall_quads().records();
    uint remaining_quads = quad_count == 0u ? 0u : (1u | (drop_mask << 1u));
    while (remaining_quads != 0u && record < RIVER_FALL_QUAD_CAPACITY) {
        records[record++] = block_index
            | (local_id.x << RIVER_FALL_COLUMN_SHIFT)
            | (drop_mask << RIVER_FALL_DROP_SHIFT)
            | (firstbitlow(remaining_quads) << RIVER_FALL_QUAD_SHIFT);
        remaining_quads &= remaining_quads - 1u;
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_river_fall_quads() {
    river_fall_quads().finalize_quads();
}

[shader("vertex")]
RiverFallVertex river_fall_face_vertex(uint vertex_index : SV_VulkanVertexID) {
    uint record = river_fall_quads().records()[vertex_index >> 2u];
    uint quad_corner = vertex_index & 3u;
    return river_fall_quad_vertex(
        river_fall_block(record & 0xFFFu),
        (record >> RIVER_FALL_COLUMN_SHIFT) & 15u,
        (record >> RIVER_FALL_DROP_SHIFT) & 15u,
        record >> RIVER_FALL_QUAD_SHIFT,
        quad_corner ^ (quad_corner >> 1u));
}

float river_fall_hash(int2 cell) {
    uint hash = uint(cell.x) * 0x9E3779B9u ^ uint(cell.y) * 0x85EBCA6Bu;
    hash = (hash ^ (hash >> 15u)) * 0x2C1B3C6Du;
    return float((hash ^ (hash >> 12u)) & 0xFFFFu) / 65535.0;
}

float river_fall_noise(float2 position) {
    int2 cell = int2(floor(position));
    float2 blend = smoothstep(0.0, 1.0, position - float2(cell));
    float near_row = lerp(river_fall_hash(cell), river_fall_hash(cell + int2(1, 0)), blend.x);
    float far_row = lerp(river_fall_hash(cell + int2(0, 1)), river_fall_hash(cell + int2(1, 1)), blend.x);
    return lerp(near_row, far_row, blend.y);
}

float3 fluid_enclosed_light(float3 world_position, float3 normal, float enclosure) {
    if (enclosure <= FLUID_MINIMUM_ENCLOSURE) return float3(0.0);
    bool entity_shadows = (light_globals.counts.z & RENDER_FLAG_ENTITY_SHADOWS) != 0u;
    return enclosure * evaluate_direct_grid_lights(
        world_position,
        normal,
        world_position + normal * FLUID_LIGHT_RAY_BIAS,
        int3(2147483647, 2147483647, 2147483647),
        entity_shadows);
}

WboitOutput shade_fluid_surface(
    float3 world_position,
    float3 surface_normal,
    float2 flow_xz,
    uint fluid_id,
    float foam,
    float coverage
) {
    FluidGlobals* fg = fluid_globals_ptr();
    float time_s = fg.camera_fluid_state.z;
    float3 view_vec = push_constants.camera_position - world_position;
    float view_dist = length(view_vec);
    float3 view_dir = view_dist > 1e-4 ? (view_vec / view_dist) : float3(0.0, 1.0, 0.0);
    float3 normal = normalize(surface_normal);
    if (normal.y > 0.5) {
        float2 slope = wind_wave_slope(world_position, time_s);
        normal = normalize(normal + float3(-slope.x, 0.0, -slope.y));
    }

    float flow_mag = saturate(length(flow_xz) * 1.2);
    FluidDefinition* definitions = (FluidDefinition*)fg.fluid_definitions_address;
    FluidDefinition definition = definitions[min(fluid_id, max(fg.counts.w, 1u) - 1u)];
    float3 body_tint = definition.scattering_tint_and_alpha.rgb * light_globals.water_tint.rgb;
    float3 shallow_tint = lerp(body_tint * FLUID_SHALLOW_TINT_SCALE, FLUID_FOAM_COLOR, flow_mag * 0.35);
    float optical_depth = clamp(view_dist * 0.08 + 0.6, 0.4, 8.0);
    float3 transmittance = exp(-definition.absorption_rgb * optical_depth);
    float3 base_color = lerp(body_tint * FLUID_DEEP_TINT_SCALE, shallow_tint, transmittance);

    float ndotv = saturate(dot(normal, view_dir));
    float fresnel = 0.02 + 0.98 * pow(1.0 - ndotv, 5.0);
    float3 sun_dir = normalize(light_globals.sun_direction.xyz);
    float ndotl = saturate(dot(normal, sun_dir));
    float3 half_vec = normalize(view_dir + sun_dir);
    float ndoth = saturate(dot(normal, half_vec));
    float roughness = 0.12;
    float a2 = roughness * roughness * roughness * roughness;
    float denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    float ggx = a2 / max(3.14159265 * denom * denom, 1e-5);
    bool is_lit = (light_globals.counts.z & RENDER_FLAG_LIT) != 0u;
    float sky_exposure = sky_exposure_at_surface(world_position, normal);
    float sky_factor = sky_exposure_ambient_factor(sky_exposure);
    float3 sun_light = light_globals.sun_color.rgb
        * (cloud_shadow(world_position) * sky_exposure_untraced_sun(sky_exposure));
    float3 sky_reflect = (light_globals.sky_tint.rgb * sky_factor) * pbr_sky_environment_reflection(
        reflect(-view_dir, normal),
        sun_dir,
        light_globals.sun_color.rgb,
        light_globals.sky_horizon.rgb,
        light_globals.sky_zenith.rgb,
        roughness);
    float3 sky_ambient = lerp(
        light_globals.sky_horizon.rgb,
        light_globals.sky_zenith.rgb,
        normal.y * 0.5 + 0.5);
    float3 water_lit = is_lit
        ? base_color * (sky_ambient * (0.85 * sky_factor)
            + sun_light * (0.60 * ndotl)
            + fluid_enclosed_light(world_position, normal, 1.0 - sky_factor))
        : base_color;
    if (foam > 0.0) {
        float3 foam_lit = is_lit
            ? RIVER_FALL_FOAM_COLOR * (sky_ambient * (0.85 * sky_factor)
                + sun_light * (0.35 + 0.35 * ndotl)
                + fluid_enclosed_light(world_position, normal, 1.0 - sky_factor))
            : RIVER_FALL_FOAM_COLOR;
        water_lit = lerp(water_lit, foam_lit, foam);
    }
    float3 color = lerp(water_lit, sky_reflect, fresnel * FLUID_SKY_REFLECTION_SCALE)
        + sun_light * (ggx * fresnel * ndotl * 0.25)
        + definition.emission_rgb;

    float base_alpha = saturate(definition.scattering_tint_and_alpha.a);
    float alpha = lerp(base_alpha, max(base_alpha, FLUID_MAX_SURFACE_ALPHA), saturate(fresnel + (1.0 - transmittance.b) * 0.35));
    alpha = lerp(alpha, FLUID_MAX_SURFACE_ALPHA, foam);
    alpha *= coverage * (1.0 - distance_fog_amount(view_dist));
    if (light_globals.counts.y == 0u) {
        color = apply_atmospheric_fog(color, atmospheric_fog(world_position, sky_exposure));
    }
    WboitOutput output;
    float weight = fluid_wboit_weight(view_dist, alpha);
    output.accum = float4(color * alpha * weight, alpha * weight);
    output.reveal = alpha;
    return output;
}

[shader("fragment")]
WboitOutput shade_fluid(FluidVertex input) {
    WboitOutput output;
    if (rt_globals.fluid_globals_address == 0ull) {
        output.accum = float4(0.0);
        output.reveal = 0.0;
        return output;
    }
    int2 pixel = int2(input.clip_position.xy);
    if (input.transition_flags != 0u) {
        float threshold = BAYER_4X4[(pixel.x & 3) + ((pixel.y & 3) << 2)];
        if (input.transition_param <= threshold) {
            discard;
        }
    }

    return shade_fluid_surface(input.world_position, input.normal, input.flow_xz, input.fluid_id, 0.0, 1.0);
}

float river_fall_curtain_foam(float3 world_position, float3 normal, float2 fall_span_y, float time_s) {
    float drop = fall_span_y.y - fall_span_y.x;
    float across = dot(world_position.xz, abs(normal.zx));
    float fallen = world_position.y + time_s * RIVER_FALL_FALLING_SPEED;
    float streaks = river_fall_noise(float2(across * 5.0, fallen * 0.7)) * 0.6
        + river_fall_noise(float2(across * 11.0 + 37.0, fallen * 1.6)) * 0.4;
    float splash = saturate(1.0 - (world_position.y - fall_span_y.x) / RIVER_FALL_SPLASH_HEIGHT);
    float strength = saturate(drop * 0.6);
    return strength * saturate(0.15 + smoothstep(0.42, 0.75, streaks) * 0.7 + splash * splash * 0.35);
}

float river_fall_stream_foam(float3 world_position, float2 flow_xz, float time_s) {
    float along = dot(world_position.xz, flow_xz) - time_s * RIVER_FALL_RUNNING_SPEED;
    float across = dot(world_position.xz, abs(flow_xz.yx));
    float ripples = river_fall_noise(float2(along * 1.3, across * 3.5)) * 0.6
        + river_fall_noise(float2(along * 2.9 + 19.0, across * 6.0)) * 0.4;
    return 0.05 + smoothstep(0.5, 0.8, ripples) * 0.45;
}

[shader("fragment")]
WboitOutput shade_river_fall(RiverFallVertex input) {
    FluidGlobals* fg = fluid_globals_ptr();
    float time_s = fg.camera_fluid_state.z;
    float foam = input.normal.y > 0.5
        ? river_fall_stream_foam(input.world_position, input.flow_xz, time_s)
        : river_fall_curtain_foam(input.world_position, input.normal, input.fall_span_y, time_s);
    float distance_share = length(input.world_position.xz - push_constants.camera_position.xz)
        / max(fg.river_fall_reach, 1.0);
    float coverage = 1.0 - smoothstep(RIVER_FALL_FADE_START, 1.0, distance_share);
    return shade_fluid_surface(
        input.world_position,
        input.normal,
        float2(0.0),
        GENERATED_WATER_FLUID_ID,
        foam,
        coverage
    );
}

[shader("compute")]
[numthreads(64, 1, 1)]
void build_coarse_fluid_work_queue(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    if (rt_globals.fluid_globals_address == 0ull) return;
    FluidGlobals* fg = fluid_globals_ptr();
    uint visible_index = group_id.x;
    uint region = local_id.x;
    VisibleCoarseChunk chunk = coarse_visible_chunks[push_constants.visible_chunk_offset + visible_index];
    uint* coarse_occ = (uint*)fg.coarse_fluid_occupancy_pool_address;
    uint slot_base = chunk.storage_slot_index * 16u;
    uint region_x = region & 3u;
    uint region_z = (region >> 2u) & 3u;
    uint region_y = region >> 4u;
    uint base_cell_x = region_x * 2u;
    uint base_cell_z = region_z * 2u;
    uint base_cell_y = region_y * 2u;
    bool has_fluid = false;
    for (uint i = 0u; i < 8u; i++) {
        uint cx = base_cell_x + (i & 1u);
        uint cz = base_cell_z + ((i >> 1u) & 1u);
        uint cy = base_cell_y + (i >> 2u);
        uint linear = cx | (cz << 3u) | (cy << 6u);
        if (((coarse_occ[slot_base + (linear >> 5u)] >> (linear & 31u)) & 1u) != 0u) {
            has_fluid = true;
            break;
        }
    }
    if (!has_fluid) return;
    uint* queue = (uint*)fg.coarse_fluid_work_queue_address;
    uint max_items = push_constants.visible_chunk_capacity * 64u;
    uint pos = 0u;
    InterlockedAdd(queue[0u], 1u, pos);
    if (pos < max_items) {
        queue[8u + pos] = (visible_index & 0xFFFFu) | (region << 16u);
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_coarse_fluid_work_queue() {
    if (rt_globals.fluid_globals_address == 0ull) return;
    FluidGlobals* fg = fluid_globals_ptr();
    uint* queue = (uint*)fg.coarse_fluid_work_queue_address;
    uint count = min(queue[0u], push_constants.visible_chunk_capacity * 64u);
    queue[2u] = count;
    queue[3u] = 1u;
    queue[4u] = 1u;
}

groupshared bool shared_coarse_has_water[25];
groupshared float shared_coarse_surface_y[25];

[shader("mesh")]
[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void build_coarse_fluid_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    OutputVertices<FluidVertex, 25> verts,
    OutputIndices<uint3, 32> tris
) {
    if (rt_globals.fluid_globals_address == 0ull) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    FluidGlobals* fg = fluid_globals_ptr();
    uint visible_index = push_constants.visible_chunk_offset + group_id.x;
    VisibleCoarseChunk chunk = coarse_visible_chunks[visible_index];
    float chunk_min_y = float(chunk.chunk_world_origin.y) - 1.0;
    float chunk_max_y = float(chunk.chunk_world_origin.y) + float(CHUNK_SIZE) + 1.0;

    if (local_id.x < 25u) {
        uint gx = local_id.x % 5u;
        uint gz = local_id.x / 5u;
        int wx_i = chunk.chunk_world_origin.x + int(gx * 8u);
        int wz_i = chunk.chunk_world_origin.z + int(gz * 8u);
        float surface_y = 0.0;
        float2 flow_xz = float2(0.0);
        uint fluid_id = 1u;
        bool has_water = eval_macro_water_column(wx_i, wz_i, surface_y, flow_xz, fluid_id);
        shared_coarse_has_water[local_id.x] = has_water && surface_y >= chunk_min_y && surface_y < chunk_max_y;
        shared_coarse_surface_y[local_id.x] = surface_y;
    }
    GroupMemoryBarrierWithGroupSync();

    uint any_quad = 0u;
    if (local_id.x < 16u) {
        uint qx = local_id.x % 4u;
        uint qz = local_id.x / 4u;
        uint i0 = qz * 5u + qx;
        if (shared_coarse_has_water[i0]
            || shared_coarse_has_water[i0 + 1u]
            || shared_coarse_has_water[i0 + 5u]
            || shared_coarse_has_water[i0 + 6u]) {
            any_quad = 1u;
        }
    }
    if (WaveActiveMax(any_quad) == 0u) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }

    SetMeshOutputCounts(25u, 32u);
    if (local_id.x < 25u) {
        uint gx = local_id.x % 5u;
        uint gz = local_id.x / 5u;
        int wx_i = chunk.chunk_world_origin.x + int(gx * 8u);
        int wz_i = chunk.chunk_world_origin.z + int(gz * 8u);
        float surface_y = shared_coarse_surface_y[local_id.x];
        float2 flow_xz = float2(0.0);
        uint fluid_id = 1u;
        eval_macro_water_column(wx_i, wz_i, surface_y, flow_xz, fluid_id);
        float3 wp = float3(float(wx_i), surface_y, float(wz_i));
        FluidVertex v;
        v.world_position = wp;
        v.clip_position = mul(push_constants.view_projection_matrix, float4(wp, 1.0));
        v.normal = float3(0.0, 1.0, 0.0);
        v.flow_xz = flow_xz;
        v.fluid_id = fluid_id;
        v.transition_flags = chunk.transition_flags;
        v.transition_param = chunk.transition_param;
        verts[local_id.x] = v;
    }

    if (local_id.x < 16u) {
        uint qx = local_id.x % 4u;
        uint qz = local_id.x / 4u;
        uint i0 = qz * 5u + qx;
        uint i1 = i0 + 1u;
        uint i2 = i0 + 5u;
        uint i3 = i2 + 1u;
        if (shared_coarse_has_water[i0]
            || shared_coarse_has_water[i1]
            || shared_coarse_has_water[i2]
            || shared_coarse_has_water[i3]) {
            tris[local_id.x * 2u + 0u] = uint3(i0, i3, i1);
            tris[local_id.x * 2u + 1u] = uint3(i0, i2, i3);
        } else {
            tris[local_id.x * 2u + 0u] = uint3(i0, i0, i0);
            tris[local_id.x * 2u + 1u] = uint3(i0, i0, i0);
        }
    }
}
