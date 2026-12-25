import common;
import lib.pbr;

struct FluidVertex {
    float4 clip_position  : SV_Position;
    float3 world_position : WORLD_POSITION;
    float3 normal         : NORMAL0;
    float2 flow_xz        : TEXCOORD0;
    uint   fluid_id       : BLENDINDICES;
    nointerpolation uint  transition_flags : TEXCOORD1;
    nointerpolation float transition_param : TEXCOORD2;
};

struct WboitOutput {
    float4 accum  : SV_Target0;
    float  reveal : SV_Target1;
};

static const float FLUID_MAX_SURFACE_ALPHA = 0.95;
static const float FLUID_SHALLOW_TINT_SCALE = 1.3;
static const float FLUID_SKY_REFLECTION_SCALE = 0.35;
static const float FLUID_DEEP_TINT_SCALE = 0.6;
static const float3 FLUID_FOAM_COLOR = float3(0.45, 0.88, 0.96);

static const float BAYER_4X4[16] = {
    0.0 / 16.0,  8.0 / 16.0,  2.0 / 16.0, 10.0 / 16.0,
   12.0 / 16.0,  4.0 / 16.0, 14.0 / 16.0,  6.0 / 16.0,
    3.0 / 16.0, 11.0 / 16.0,  1.0 / 16.0,  9.0 / 16.0,
   15.0 / 16.0,  7.0 / 16.0, 13.0 / 16.0,  5.0 / 16.0
};

bool fluid_sample_hydrology_tile(int world_x, int world_z, out HydroTileSample out_sample) {
    out_sample.packed_heights = 0u;
    out_sample.packed_flow_meta = 0u;
    uint64_t header_addr = biome_globals[0].hydrology_table_address;
    if (header_addr == 0ull) return false;
    HydrologyTableHeader* header = (HydrologyTableHeader*)header_addr;
    if (header.region_size == 0u || header.tile_res == 0u) return false;
    int rsize = int(header.region_size);
    int rx = (world_x >= 0) ? (world_x / rsize) : ((world_x - rsize + 1) / rsize);
    int rz = (world_z >= 0) ? (world_z / rsize) : ((world_z - rsize + 1) / rsize);
    uint slot_idx = ((uint(rx) * 0x9E3779B9u) ^ (uint(rz) * 0x85EBCA6Bu)) & header.slot_mask;
    HydrologyTableSlot* slots = (HydrologyTableSlot*)header.slots_address;
    for (uint probe = 0u; probe < 32u; probe++) {
        HydrologyTableSlot s = slots[(slot_idx + probe) & header.slot_mask];
        if (s.tile_index == 0xFFFFFFFFu) return false;
        if (s.region_x == rx && s.region_z == rz) {
            int lx = clamp(world_x - rx * rsize, 0, rsize - 1);
            int lz = clamp(world_z - rz * rsize, 0, rsize - 1);
            uint tx = uint(lx * int(header.tile_res) / rsize);
            uint tz = uint(lz * int(header.tile_res) / rsize);
            HydroTileSample* tiles = (HydroTileSample*)header.tiles_address;
            uint tile_offset = s.tile_index * header.tile_res * header.tile_res;
            out_sample = tiles[tile_offset + tx + tz * header.tile_res];
            return true;
        }
    }
    return false;
}

bool eval_macro_water_column(int world_x, int world_z, out float surface_y, out float2 flow_xz, out uint fluid_id) {
    HydroTileSample s;
    if (fluid_sample_hydrology_tile(world_x, world_z, s)) {
        uint kind = (s.packed_flow_meta >> 16u) & 3u;
        if (kind == 0u) {
            surface_y = 0.0;
            flow_xz = float2(0.0);
            fluid_id = 0u;
            return false;
        }
        int surf_i = int(s.packed_heights) >> 16;
        surface_y = float(surf_i) - 0.12;
        int fx = (int(s.packed_flow_meta << 24u)) >> 24;
        int fz = (int(s.packed_flow_meta << 16u)) >> 24;
        flow_xz = float2(float(fx) / 100.0, float(fz) / 100.0);
        fluid_id = max((s.packed_flow_meta >> 24u) & 0xFFu, 1u);
        return true;
    }
    surface_y = 0.0;
    flow_xz = float2(0.0);
    fluid_id = 0u;
    return false;
}

float fluid_wboit_weight(float view_distance, float alpha) {
    float z_norm = max(view_distance, 0.1) * 0.05;
    float w = pow(alpha + 0.01, 2.0) * (10.0 / (1e-5 + z_norm * z_norm + pow(z_norm * 0.1, 6.0)));
    return clamp(w, 1e-2, 1e4);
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

    uint* occupancy_pool = (uint*)fg.fluid_occupancy_pool_address;
    uint* queue = (uint*)fg.fluid_work_queue_address;
    uint max_items = fg.counts.y;
    uint occ_base = fluid_slot * 1024u;

    for (uint brick = local_id.x; brick < 1024u; brick += 128u) {
        uint occ = occupancy_pool[occ_base + brick];
        if (occ == 0u) continue;
        for (uint q = 0u; q < 4u; q++) {
            if (((occ >> (q * 8u)) & 0xFFu) == 0u) continue;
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
    float macro_surf_y = 0.0;
    float2 macro_flow = float2(0.0);
    uint macro_fid = 0u;
    if (eval_macro_water_column(world_nb.x, world_nb.z, macro_surf_y, macro_flow, macro_fid)
        && float(world_nb.y) < macro_surf_y) {
        return macro_fid | (255u << 8u);
    }
    return 0u;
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
    return (count > 0.0 ? (sum / count) : meso_cell_level(cell_pool, desc, p)) * 0.88;
}

void emit_meso_face(
    uint face_index,
    float3 voxel_origin,
    float4 corner_heights,
    float2 flow_xz,
    uint fluid_id,
    uint v_base,
    uint t_base,
    OutputVertices<FluidVertex, 256> verts,
    OutputIndices<uint3, 192> tris
) {
    float x0 = voxel_origin.x;
    float x1 = x0 + 1.0;
    float y0 = voxel_origin.y;
    float z0 = voxel_origin.z;
    float z1 = z0 + 1.0;

    float h00 = corner_heights.x;
    float h10 = corner_heights.y;
    float h11 = corner_heights.z;
    float h01 = corner_heights.w;

    float3 n = float3(0.0, 1.0, 0.0);
    float3 c0 = float3(x0, y0 + h00, z0);
    float3 c1 = float3(x1, y0 + h10, z0);
    float3 c2 = float3(x1, y0 + h11, z1);
    float3 c3 = float3(x0, y0 + h01, z1);

    if (face_index == 0u) {
        float3 tn = cross(c2 - c0, c1 - c3);
        float len = length(tn);
        n = len > 1e-4 ? (tn / len) : float3(0.0, 1.0, 0.0);
        if (n.y < 0.0) n = -n;
    } else if (face_index == 1u) {
        n = float3(0.0, -1.0, 0.0);
        c0 = float3(x0, y0, z1);
        c1 = float3(x1, y0, z1);
        c2 = float3(x1, y0, z0);
        c3 = float3(x0, y0, z0);
    } else if (face_index == 2u) {
        n = float3(1.0, 0.0, 0.0);
        c0 = float3(x1, y0, z0);
        c1 = float3(x1, y0, z1);
        c2 = float3(x1, y0 + h11, z1);
        c3 = float3(x1, y0 + h10, z0);
    } else if (face_index == 3u) {
        n = float3(-1.0, 0.0, 0.0);
        c0 = float3(x0, y0, z1);
        c1 = float3(x0, y0, z0);
        c2 = float3(x0, y0 + h00, z0);
        c3 = float3(x0, y0 + h01, z1);
    } else if (face_index == 4u) {
        n = float3(0.0, 0.0, 1.0);
        c0 = float3(x0, y0, z1);
        c1 = float3(x1, y0, z1);
        c2 = float3(x1, y0 + h11, z1);
        c3 = float3(x0, y0 + h01, z1);
    } else if (face_index == 5u) {
        n = float3(0.0, 0.0, -1.0);
        c0 = float3(x1, y0, z0);
        c1 = float3(x0, y0, z0);
        c2 = float3(x0, y0 + h00, z0);
        c3 = float3(x1, y0 + h10, z0);
    }

    float3 corners[4] = { c0, c1, c2, c3 };
    [unroll]
    for (uint c = 0u; c < 4u; c++) {
        FluidVertex v;
        v.world_position = corners[c];
        v.clip_position = mul(push_constants.view_projection_matrix, float4(v.world_position, 1.0));
        v.normal = n;
        v.flow_xz = flow_xz;
        v.fluid_id = fluid_id;
        v.transition_flags = 0u;
        v.transition_param = 1.0;
        verts[v_base + c] = v;
    }
    tris[t_base + 0u] = uint3(v_base + 0u, v_base + 2u, v_base + 1u);
    tris[t_base + 1u] = uint3(v_base + 0u, v_base + 3u, v_base + 2u);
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
    FluidGlobals* fg = fluid_globals_ptr();
    uint* queue = (uint*)fg.fluid_work_queue_address;
    uint item = queue[8u + group_id.x];
    uint meso_index = item & 0xFFFFu;
    uint brick_index = (item >> 16u) & 0x3FFu;
    uint quarter = (item >> 26u) & 3u;

    if (meso_index >= fg.counts.x) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    MacroWaterChunkDesc* active_meso = (MacroWaterChunkDesc*)fg.macro_water_chunks_address;
    MacroWaterChunkDesc desc = active_meso[meso_index];
    uint fluid_slot = desc.fluid_id;

    uint* cell_pool = (uint*)fg.fluid_cell_pool_address;
    uint* occupancy_pool = (uint*)fg.fluid_occupancy_pool_address;
    uint occ_word = occupancy_pool[fluid_slot * 1024u + brick_index];
    uint bit_idx = quarter * 8u + local_id.x;
    bool active = (local_id.x < 8u) && (((occ_word >> bit_idx) & 1u) != 0u);

    int3 brick_coord = int3(int(brick_index & 7u), int(brick_index >> 6u), int((brick_index >> 3u) & 7u));
    int3 brick_origin = desc.chunk_world_origin + brick_coord * int3(4, 2, 4);
    uint slot_base = fluid_slot * 32768u;

    uint face_mask = 0u;
    float level = 1.0;
    float4 corner_heights = float4(1.0);
    float2 flow_xz = float2(0.0);
    uint fluid_id = 1u;
    int3 local_in_brick = int3(0);
    if (active) {
        local_in_brick = int3(int(bit_idx & 3u), int((bit_idx >> 4u) & 1u), int((bit_idx >> 2u) & 3u));
        int3 p = brick_coord * int3(4, 2, 4) + local_in_brick;
        float3 world_voxel_origin = float3(brick_origin + local_in_brick);
        uint gpu_idx = uint(p.x) | (uint(p.z) << 5u) | (uint(p.y) << 10u);
        uint packed = cell_pool[slot_base + gpu_idx];
        fluid_id = max(packed & 0xFFu, 1u);
        level = clamp(float((packed >> 8u) & 0xFFu) / 255.0, 0.02, 1.0);
        flow_xz = float2(
            float(int((packed << 8u)) >> 24u) / 127.0,
            float(int(packed) >> 24u) / 127.0
        );
        corner_heights = float4(
            meso_corner_top_height(cell_pool, desc, p, 0, 0),
            meso_corner_top_height(cell_pool, desc, p, 1, 0),
            meso_corner_top_height(cell_pool, desc, p, 1, 1),
            meso_corner_top_height(cell_pool, desc, p, 0, 1)
        );
        if (!meso_has_fluid_neighbor(cell_pool, desc, p + int3(0, 1, 0))) face_mask |= 1u << 0u;
        if (!meso_has_fluid_neighbor(cell_pool, desc, p + int3(0, -1, 0)) && push_constants.camera_position.y < world_voxel_origin.y) face_mask |= 1u << 1u;
        if (!meso_has_fluid_neighbor(cell_pool, desc, p + int3(1, 0, 0)) && push_constants.camera_position.x > world_voxel_origin.x + 1.0) face_mask |= 1u << 2u;
        if (!meso_has_fluid_neighbor(cell_pool, desc, p + int3(-1, 0, 0)) && push_constants.camera_position.x < world_voxel_origin.x) face_mask |= 1u << 3u;
        if (!meso_has_fluid_neighbor(cell_pool, desc, p + int3(0, 0, 1)) && push_constants.camera_position.z > world_voxel_origin.z + 1.0) face_mask |= 1u << 4u;
        if (!meso_has_fluid_neighbor(cell_pool, desc, p + int3(0, 0, -1)) && push_constants.camera_position.z < world_voxel_origin.z) face_mask |= 1u << 5u;
    }

    uint face_count = countbits(face_mask);
    uint local_v = face_count * 4u;
    uint local_t = face_count * 2u;

    uint base_v = WavePrefixSum(local_v);
    uint base_t = WavePrefixSum(local_t);
    uint total_v = WaveActiveSum(local_v);
    uint total_t = WaveActiveSum(local_t);

    SetMeshOutputCounts(total_v, total_t);
    if (face_count == 0u) return;

    float3 voxel_origin = float3(brick_origin + local_in_brick);
    uint emitted = 0u;
    [unroll]
    for (uint f = 0u; f < 6u; f++) {
        if (((face_mask >> f) & 1u) != 0u) {
            emit_meso_face(
                f,
                voxel_origin,
                corner_heights,
                flow_xz,
                fluid_id,
                base_v + emitted * 4u,
                base_t + emitted * 2u,
                verts,
                tris
            );
            emitted++;
        }
    }
}

groupshared uint  shared_region_tile[4];
groupshared int   shared_rx0;
groupshared int   shared_rz0;
groupshared int   shared_rx1;
groupshared int   shared_rz1;
groupshared bool  shared_macro_has_water[81];
groupshared bool  shared_macro_is_ocean[81];
groupshared float shared_macro_surface_y[81];
groupshared float shared_macro_flow_x[81];
groupshared float shared_macro_flow_z[81];
groupshared uint  shared_macro_fluid_id[81];
groupshared uint  shared_any_water;
groupshared uint  shared_all_ocean;
groupshared float shared_min_y;
groupshared float shared_max_y;
groupshared uint  shared_quad_list[64];
groupshared uint  shared_quad_count;

uint fluid_lookup_region_tile(HydrologyTableHeader* header, int rx, int rz) {
    uint slot_idx = ((uint(rx) * 0x9E3779B9u) ^ (uint(rz) * 0x85EBCA6Bu)) & header.slot_mask;
    HydrologyTableSlot* slots = (HydrologyTableSlot*)header.slots_address;
    for (uint probe = 0u; probe < 32u; probe++) {
        HydrologyTableSlot s = slots[(slot_idx + probe) & header.slot_mask];
        if (s.tile_index == 0xFFFFFFFFu) return 0xFFFFFFFFu;
        if (s.region_x == rx && s.region_z == rz) return s.tile_index;
    }
    return 0xFFFFFFFFu;
}

void fluid_sample_macro_vertex(
    HydrologyTableHeader* header,
    int wx,
    int wz,
    out bool has_water,
    out bool is_ocean,
    out float surface_y,
    out float2 flow_xz,
    out uint fluid_id
) {
    int rsize = int(header.region_size);
    int rx = (wx >= 0) ? (wx / rsize) : ((wx - rsize + 1) / rsize);
    int rz = (wz >= 0) ? (wz / rsize) : ((wz - rsize + 1) / rsize);
    uint corner = ((rx != shared_rx0) ? 1u : 0u) + ((rz != shared_rz0) ? 2u : 0u);
    uint tile_idx = shared_region_tile[corner];
    if (tile_idx == 0xFFFFFFFFu) {
        has_water = false;
        is_ocean = false;
        surface_y = 0.0;
        flow_xz = float2(0.0);
        fluid_id = 0u;
        return;
    }
    int lx = clamp(wx - rx * rsize, 0, rsize - 1);
    int lz = clamp(wz - rz * rsize, 0, rsize - 1);
    uint tx = uint(lx * int(header.tile_res) / rsize);
    uint tz = uint(lz * int(header.tile_res) / rsize);
    HydroTileSample* tiles = (HydroTileSample*)header.tiles_address;
    HydroTileSample s = tiles[tile_idx * header.tile_res * header.tile_res + tx + tz * header.tile_res];
    uint kind = (s.packed_flow_meta >> 16u) & 3u;
    if (kind == 0u) {
        has_water = false;
        is_ocean = false;
        surface_y = 0.0;
        flow_xz = float2(0.0);
        fluid_id = 1u;
        return;
    }
    has_water = true;
    is_ocean = (kind == 1u);
    int surf_i = int(s.packed_heights) >> 16;
    surface_y = float(surf_i) - 0.12;
    int fx = (int(s.packed_flow_meta << 24u)) >> 24;
    int fz = (int(s.packed_flow_meta << 16u)) >> 24;
    flow_xz = float2(float(fx) / 100.0, float(fz) / 100.0);
    fluid_id = max((s.packed_flow_meta >> 24u) & 0xFFu, 1u);
}

[shader("mesh")]
[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void build_macro_fluid_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    OutputVertices<FluidVertex, 81> verts,
    OutputIndices<uint3, 128> tris
) {
    if (rt_globals.fluid_globals_address == 0ull) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    FluidGlobals* fg = fluid_globals_ptr();
    uint grid_side = fg.reserved.z;
    if (grid_side == 0u) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    int grid_origin_cx = int(fg.reserved.x);
    int grid_origin_cz = int(fg.reserved.y);
    int tile_cx = grid_origin_cx + int(group_id.x % grid_side);
    int tile_cz = grid_origin_cz + int(group_id.x / grid_side);
    int tile_origin_x = tile_cx * CHUNK_SIZE;
    int tile_origin_z = tile_cz * CHUNK_SIZE;

    uint active_meso_count = fg.counts.x;
    if (active_meso_count > 0u) {
        MacroWaterChunkDesc* active_meso = (MacroWaterChunkDesc*)fg.macro_water_chunks_address;
        for (uint m = 0u; m < active_meso_count; m++) {
            MacroWaterChunkDesc mdesc = active_meso[m];
            int mcx = (mdesc.chunk_world_origin.x >= 0)
                ? (mdesc.chunk_world_origin.x / CHUNK_SIZE)
                : ((mdesc.chunk_world_origin.x - CHUNK_SIZE + 1) / CHUNK_SIZE);
            int mcz = (mdesc.chunk_world_origin.z >= 0)
                ? (mdesc.chunk_world_origin.z / CHUNK_SIZE)
                : ((mdesc.chunk_world_origin.z - CHUNK_SIZE + 1) / CHUNK_SIZE);
            if (mcx == tile_cx && mcz == tile_cz) {
                SetMeshOutputCounts(0u, 0u);
                return;
            }
        }
    }

    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    uint64_t header_addr = biome_globals[0].hydrology_table_address;
    float sea_y = biome_globals[0].sea_level - 0.12;

    if (local_id.x == 0u) {
        shared_region_tile[0] = 0xFFFFFFFFu;
        shared_region_tile[1] = 0xFFFFFFFFu;
        shared_region_tile[2] = 0xFFFFFFFFu;
        shared_region_tile[3] = 0xFFFFFFFFu;
        shared_rx0 = 0;
        shared_rz0 = 0;
        shared_rx1 = 0;
        shared_rz1 = 0;
        if (header_addr != 0ull) {
            HydrologyTableHeader* header = (HydrologyTableHeader*)header_addr;
            if (header.region_size > 0u && header.tile_res > 0u) {
                int rsize = int(header.region_size);
                int rx0 = (tile_origin_x >= 0) ? (tile_origin_x / rsize) : ((tile_origin_x - rsize + 1) / rsize);
                int rz0 = (tile_origin_z >= 0) ? (tile_origin_z / rsize) : ((tile_origin_z - rsize + 1) / rsize);
                int max_x = tile_origin_x + CHUNK_SIZE;
                int max_z = tile_origin_z + CHUNK_SIZE;
                int rx1 = (max_x >= 0) ? (max_x / rsize) : ((max_x - rsize + 1) / rsize);
                int rz1 = (max_z >= 0) ? (max_z / rsize) : ((max_z - rsize + 1) / rsize);
                shared_rx0 = rx0;
                shared_rz0 = rz0;
                shared_rx1 = rx1;
                shared_rz1 = rz1;
                uint t00 = fluid_lookup_region_tile(header, rx0, rz0);
                shared_region_tile[0] = t00;
                shared_region_tile[1] = (rx1 != rx0) ? fluid_lookup_region_tile(header, rx1, rz0) : t00;
                shared_region_tile[2] = (rz1 != rz0) ? fluid_lookup_region_tile(header, rx0, rz1) : t00;
                shared_region_tile[3] = (rx1 != rx0 && rz1 != rz0)
                    ? fluid_lookup_region_tile(header, rx1, rz1)
                    : ((rx1 != rx0) ? shared_region_tile[1] : shared_region_tile[2]);
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();

    if (header_addr == 0ull
        || (shared_region_tile[0] == 0xFFFFFFFFu
            && shared_region_tile[1] == 0xFFFFFFFFu
            && shared_region_tile[2] == 0xFFFFFFFFu
            && shared_region_tile[3] == 0xFFFFFFFFu)) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }

    HydrologyTableHeader* header = (HydrologyTableHeader*)header_addr;
    for (uint vi = local_id.x; vi < 81u; vi += 32u) {
        uint gx = vi % 9u;
        uint gz = vi / 9u;
        int wx_i = tile_origin_x + int(gx * 4u);
        int wz_i = tile_origin_z + int(gz * 4u);
        bool has_water = false;
        bool is_ocean = false;
        float surface_y = 0.0;
        float2 flow_xz = float2(0.0);
        uint fluid_id = 1u;
        fluid_sample_macro_vertex(header, wx_i, wz_i, has_water, is_ocean, surface_y, flow_xz, fluid_id);
        shared_macro_has_water[vi] = has_water;
        shared_macro_is_ocean[vi] = is_ocean;
        shared_macro_surface_y[vi] = surface_y;
        shared_macro_flow_x[vi] = flow_xz.x;
        shared_macro_flow_z[vi] = flow_xz.y;
        shared_macro_fluid_id[vi] = fluid_id;
    }
    GroupMemoryBarrierWithGroupSync();

    if (local_id.x == 0u) {
        uint any_w = 0u;
        uint all_o = 1u;
        float min_y = 1e9;
        float max_y = -1e9;
        for (uint i = 0u; i < 81u; i++) {
            if (shared_macro_has_water[i]) {
                any_w = 1u;
                min_y = min(min_y, shared_macro_surface_y[i]);
                max_y = max(max_y, shared_macro_surface_y[i]);
                if (!shared_macro_is_ocean[i]) all_o = 0u;
            } else {
                all_o = 0u;
            }
        }
        shared_any_water = any_w;
        shared_all_ocean = all_o;
        shared_min_y = min_y;
        shared_max_y = max_y;
    }
    GroupMemoryBarrierWithGroupSync();

    if (shared_any_water == 0u) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }

    float3 bmin = float3(float(tile_origin_x), shared_min_y - 0.5, float(tile_origin_z));
    float3 bmax = float3(float(tile_origin_x + CHUNK_SIZE), shared_max_y + 0.5, float(tile_origin_z + CHUNK_SIZE));
    if (aabb_outside_frustum(bmin, bmax, frustum_planes)) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }

    float time_sec = fg.camera_fluid_state.z;
    if (shared_all_ocean != 0u) {
        float2 tile_center = float2(float(tile_origin_x + 16), float(tile_origin_z + 16));
        float dist = length(tile_center - push_constants.camera_position.xz);
        if (dist > 192.0) {
            SetMeshOutputCounts(4u, 2u);
            if (local_id.x < 4u) {
                float wx = float(tile_origin_x + int(local_id.x & 1u) * CHUNK_SIZE);
                float wz = float(tile_origin_z + int(local_id.x >> 1u) * CHUNK_SIZE);
                float3 wp = float3(wx, sea_y, wz);
                FluidVertex v;
                v.world_position = wp;
                v.clip_position = mul(push_constants.view_projection_matrix, float4(wp, 1.0));
                v.normal = float3(0.0, 1.0, 0.0);
                v.flow_xz = float2(0.0);
                v.fluid_id = 1u;
                v.transition_flags = 0u;
                v.transition_param = 0.0;
                verts[local_id.x] = v;
            }
            if (local_id.x == 0u) {
                tris[0] = uint3(0u, 3u, 1u);
                tris[1] = uint3(0u, 2u, 3u);
            }
            return;
        }
        SetMeshOutputCounts(25u, 32u);
        if (local_id.x < 25u) {
            uint gx = local_id.x % 5u;
            uint gz = local_id.x / 5u;
            float wx = float(tile_origin_x + int(gx * 8u));
            float wz = float(tile_origin_z + int(gz * 8u));
            float wave = 0.06 * sin(wx * 0.17 + time_sec * 1.4) * cos(wz * 0.13 - time_sec * 1.1);
            float3 wp = float3(wx, sea_y + wave, wz);
            FluidVertex v;
            v.world_position = wp;
            v.clip_position = mul(push_constants.view_projection_matrix, float4(wp, 1.0));
            v.normal = normalize(float3(
                -0.06 * 0.17 * cos(wx * 0.17 + time_sec * 1.4),
                1.0,
                0.06 * 0.13 * sin(wz * 0.13 - time_sec * 1.1)
            ));
            v.flow_xz = float2(0.0);
            v.fluid_id = 1u;
            v.transition_flags = 0u;
            v.transition_param = 0.0;
            verts[local_id.x] = v;
        }
        if (local_id.x < 16u) {
            uint qx = local_id.x % 4u;
            uint qz = local_id.x / 4u;
            uint i0 = qz * 5u + qx;
            uint i1 = i0 + 1u;
            uint i2 = i0 + 5u;
            uint i3 = i2 + 1u;
            tris[local_id.x * 2u + 0u] = uint3(i0, i3, i1);
            tris[local_id.x * 2u + 1u] = uint3(i0, i2, i3);
        }
        return;
    }

    if (local_id.x == 0u) {
        for (uint vi = 0u; vi < 81u; vi++) {
            if (shared_macro_has_water[vi]) continue;
            int gx = int(vi % 9u);
            int gz = int(vi / 9u);
            for (int dz = -1; dz <= 1; dz++) {
                int nz = gz + dz;
                if (nz < 0 || nz > 8) continue;
                bool found = false;
                for (int dx = -1; dx <= 1; dx++) {
                    int nx = gx + dx;
                    if (nx < 0 || nx > 8) continue;
                    uint ni = uint(nz * 9 + nx);
                    if (shared_macro_has_water[ni]) {
                        shared_macro_surface_y[vi] = shared_macro_surface_y[ni];
                        shared_macro_flow_x[vi] = shared_macro_flow_x[ni];
                        shared_macro_flow_z[vi] = shared_macro_flow_z[ni];
                        shared_macro_fluid_id[vi] = shared_macro_fluid_id[ni];
                        found = true;
                        break;
                    }
                }
                if (found) break;
            }
        }
        uint qcount = 0u;
        for (uint qi = 0u; qi < 64u; qi++) {
            uint qx = qi % 8u;
            uint qz = qi / 8u;
            uint i0 = qz * 9u + qx;
            if (shared_macro_has_water[i0]
                || shared_macro_has_water[i0 + 1u]
                || shared_macro_has_water[i0 + 9u]
                || shared_macro_has_water[i0 + 10u]) {
                shared_quad_list[qcount++] = qi;
            }
        }
        shared_quad_count = qcount;
    }
    GroupMemoryBarrierWithGroupSync();

    SetMeshOutputCounts(81u, shared_quad_count * 2u);
    for (uint vi = local_id.x; vi < 81u; vi += 32u) {
        uint gx = vi % 9u;
        uint gz = vi / 9u;
        float wx = float(tile_origin_x + int(gx * 4u));
        float wz = float(tile_origin_z + int(gz * 4u));
        float surface_y = shared_macro_surface_y[vi];
        float wave = 0.05 * sin(wx * 0.17 + time_sec * 1.4) * cos(wz * 0.13 - time_sec * 1.1);
        float3 wp = float3(wx, surface_y + wave, wz);
        FluidVertex v;
        v.world_position = wp;
        v.clip_position = mul(push_constants.view_projection_matrix, float4(wp, 1.0));
        v.normal = normalize(float3(
            -0.05 * 0.17 * cos(wx * 0.17 + time_sec * 1.4),
            1.0,
            0.05 * 0.13 * sin(wz * 0.13 - time_sec * 1.1)
        ));
        v.flow_xz = float2(shared_macro_flow_x[vi], shared_macro_flow_z[vi]);
        v.fluid_id = shared_macro_fluid_id[vi];
        v.transition_flags = 0u;
        v.transition_param = 1.0;
        verts[vi] = v;
    }
    for (uint idx = local_id.x; idx < shared_quad_count; idx += 32u) {
        uint qi = shared_quad_list[idx];
        uint qx = qi % 8u;
        uint qz = qi / 8u;
        uint i0 = qz * 9u + qx;
        uint i1 = i0 + 1u;
        uint i2 = i0 + 9u;
        uint i3 = i2 + 1u;
        tris[idx * 2u + 0u] = uint3(i0, i3, i1);
        tris[idx * 2u + 1u] = uint3(i0, i2, i3);
    }
}

float fluid_wave_height(float2 world_xz, float time_s, float amplitude) {
    float w0 = sin(world_xz.x * 0.45 + time_s * 1.40) * cos(world_xz.y * 0.35 - time_s * 1.10);
    float w1 = sin((world_xz.x - world_xz.y) * 0.70 + time_s * 2.10) * 0.4;
    return (w0 + w1) * amplitude;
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

    FluidGlobals* fg = fluid_globals_ptr();
    float time_s = fg.camera_fluid_state.z;
    float3 view_vec = push_constants.camera_position - input.world_position;
    float view_dist = length(view_vec);
    float3 view_dir = view_dist > 1e-4 ? (view_vec / view_dist) : float3(0.0, 1.0, 0.0);
    float3 normal = normalize(input.normal);
    if (normal.y > 0.5) {
        float h_x = fluid_wave_height(input.world_position.xz + float2(0.25, 0.0), time_s, 0.04)
            - fluid_wave_height(input.world_position.xz - float2(0.25, 0.0), time_s, 0.04);
        float h_z = fluid_wave_height(input.world_position.xz + float2(0.0, 0.25), time_s, 0.04)
            - fluid_wave_height(input.world_position.xz - float2(0.0, 0.25), time_s, 0.04);
        normal = normalize(normal + float3(-h_x, 0.0, -h_z));
    }

    float flow_mag = saturate(length(input.flow_xz) * 1.2);
    FluidDefinition* definitions = (FluidDefinition*)fg.fluid_definitions_address;
    FluidDefinition definition = definitions[min(input.fluid_id, max(fg.counts.w, 1u) - 1u)];
    float3 body_tint = definition.scattering_tint_and_alpha.rgb;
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
    float3 sky_reflect = float3(0.42, 0.68, 0.92);
    float3 color = lerp(base_color * (0.40 + 0.60 * ndotl), sky_reflect, fresnel * FLUID_SKY_REFLECTION_SCALE)
        + light_globals.sun_color.rgb * (ggx * fresnel * ndotl * 0.25)
        + definition.emission_rgb;

    float base_alpha = saturate(definition.scattering_tint_and_alpha.a);
    float alpha = lerp(base_alpha, max(base_alpha, FLUID_MAX_SURFACE_ALPHA), saturate(fresnel + (1.0 - transmittance.b) * 0.35));
    float weight = fluid_wboit_weight(view_dist, alpha);
    output.accum = float4(color * alpha * weight, alpha * weight);
    output.reveal = alpha;
    return output;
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
