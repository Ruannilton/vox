import common;
import worldgen_api;

static const uint COLUMN_TILE_SIDE = 34u;
static const uint COLUMN_TILE_SIZE = 1156u;
// bits 16..30 = biome_index | bit 31 = coluna aceita cavernas
static const uint COLUMN_BIOME_MASK = 0x7FFFu;
static const uint COLUMN_CARVING_BIT = 0x80000000u;

static const int ORE_CELL_SIZE = 16;
static const int ORE_CELLS_PER_CHUNK_AXIS = 2;
static const uint ORE_SHAPE_CLUSTER = 0u;
static const uint ORE_SHAPE_ELLIPSOID = 1u;
static const uint ORE_SHAPE_SHEET = 2u;
static const uint ORE_SHAPE_SCATTERED = 3u;
static const uint ORE_AIR_AVOID = 1u;
static const uint ORE_AIR_REQUIRE = 2u;
// bit 0 = triangular distribution | bit 1 = uses climate bounds
static const uint ORE_FLAG_TRIANGULAR = 1u;
static const uint ORE_FLAG_CLIMATE = 2u;
// bit 0 = matches hydrological water
static const uint ORE_PROXIMITY_FLAG_HYDROLOGY_WATER = 1u;
static const uint ORE_MAX_VEIN_OFFSETS = 64u;
static const int ORE_MAX_VEIN_REACH = 7;
static const uint ORE_MAX_VEINS_PER_CELL = 16u;

groupshared uint shared_solid[512];
groupshared float3 shared_ug_climate[27];
groupshared uint shared_max_veins;
groupshared uint shared_has_decoratable_voxel;

uint ore_hash_combine_2(uint a, uint b) {
    uint state = 0x9E3779B9u;
    state = wang_hash(state ^ a);
    state = wang_hash(state ^ b);
    return state;
}

uint ore_hash_combine_3(uint a, uint b, uint c) {
    uint state = 0x9E3779B9u;
    state = wang_hash(state ^ a);
    state = wang_hash(state ^ b);
    state = wang_hash(state ^ c);
    return state;
}

uint ore_hash_combine_4(uint a, uint b, uint c, uint d) {
    uint state = 0x9E3779B9u;
    state = wang_hash(state ^ a);
    state = wang_hash(state ^ b);
    state = wang_hash(state ^ c);
    state = wang_hash(state ^ d);
    return state;
}

uint ore_hash_combine_5(uint a, uint b, uint c, uint d, uint e) {
    uint state = 0x9E3779B9u;
    state = wang_hash(state ^ a);
    state = wang_hash(state ^ b);
    state = wang_hash(state ^ c);
    state = wang_hash(state ^ d);
    state = wang_hash(state ^ e);
    return state;
}

float ore_hash_unit(uint value) {
    return float(value & 0x00FFFFFFu) / 16777216.0;
}

float3 interpolate_shared_ug_climate(uint3 local_id) {
    uint bx = local_id.x >> 2u;
    uint by = local_id.y >> 2u;
    uint bz = local_id.z >> 2u;
    float fx = float(local_id.x & 3u) * 0.25;
    float fy = float(local_id.y & 3u) * 0.25;
    float fz = float(local_id.z & 3u) * 0.25;
    uint base_idx = bx + by * 3u + bz * 9u;
    float3 x00 = lerp(shared_ug_climate[base_idx], shared_ug_climate[base_idx + 1u], fx);
    float3 x10 = lerp(shared_ug_climate[base_idx + 3u], shared_ug_climate[base_idx + 4u], fx);
    float3 x01 = lerp(shared_ug_climate[base_idx + 9u], shared_ug_climate[base_idx + 10u], fx);
    float3 x11 = lerp(shared_ug_climate[base_idx + 12u], shared_ug_climate[base_idx + 13u], fx);
    return lerp(lerp(x00, x10, fy), lerp(x01, x11, fy), fz);
}

bool is_neighbor_air_decorate(
    uint job_index,
    uint dense_base,
    ChunkGenerationJob job,
    ColumnTileSample* column_tiles,
    int3 local_in_group,
    int3 local_in_chunk,
    int3 offset,
    uint fallback_ug_entry,
    float fallback_width_scale
) {
    int3 ng = local_in_group + offset;
    if (ng.x >= 0 && ng.x < 8 && ng.y >= 0 && ng.y < 8 && ng.z >= 0 && ng.z < 8) {
        uint idx = uint(ng.x) + uint(ng.y) * 8u + uint(ng.z) * 64u;
        return shared_solid[idx] == 0u;
    }
    int3 nc = local_in_chunk + offset;
    if (nc.x >= 0 && nc.x < CHUNK_SIZE && nc.y >= 0 && nc.y < CHUNK_SIZE && nc.z >= 0 && nc.z < CHUNK_SIZE) {
        return temporary_dense_chunks[dense_base + dense_index_from_coordinate(nc)] == 0u;
    }
    int3 nworld = job.chunk_world_origin + nc;
    uint tx = uint(clamp(nc.x + 1, 0, int(COLUMN_TILE_SIDE) - 1));
    uint tz = uint(clamp(nc.z + 1, 0, int(COLUMN_TILE_SIDE) - 1));
    ColumnTileSample tile = column_tiles[job_index * COLUMN_TILE_SIZE + tx + tz * COLUMN_TILE_SIDE];
    uint height = tile.packed_height_biome & 0xFFFFu;
    if (nworld.y > int(height)) {
        return true;
    }
    ColumnSample col;
    col.height = height;
    col.biome_index = (tile.packed_height_biome >> 16u) & COLUMN_BIOME_MASK;
    col.raw_height = tile.raw_height;
    col.slope = 0.0;
    col.allows_carving = (tile.packed_height_biome & COLUMN_CARVING_BIT) != 0u ? 1u : 0u;
    col.underground_biome_entry = fallback_ug_entry;
    col.cave_width_scale = fallback_width_scale;
    return cave_carves(col, nworld);
}

[shader("compute")]
[numthreads(8, 8, 8)]
void decorate_underground(
    uint3 thread_id : SV_DispatchThreadID,
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID
) {
    uint chunk_in_batch = thread_id.z >> 5u;
    uint local_z = thread_id.z & 31u;
    uint job_index = push_constants.batch_job_offset + chunk_in_batch;
    ChunkGenerationJob job = generation_jobs[job_index];
    UndergroundGlobals ug = underground_globals[0];
    if ((job.generation_flags & CHUNK_GEN_FLAG_CLEAR_EMPTY) != 0u
        || (ug.flags & UNDERGROUND_FLAG_BIOMES) == 0u
        || ug.underground_biome_count == 0u
        || ug.underground_biomes_address == 0ull) {
        return;
    }

    uint dense_base = job_index * CHUNK_VOXEL_COUNT;
    int3 coord = int3(int(thread_id.x), int(thread_id.y), int(local_z));
    uint dense_idx = dense_index_from_coordinate(coord);
    uint block_id = temporary_dense_chunks[dense_base + dense_idx];

    uint flat_local = local_id.x + local_id.y * 8u + local_id.z * 64u;
    shared_solid[flat_local] = (block_id != 0u) ? 1u : 0u;

    ColumnTileSample* column_tiles = (ColumnTileSample*)biome_globals[0].column_tiles_address;
    uint tile_base = job_index * COLUMN_TILE_SIZE;

    if (flat_local == 0u) {
        shared_has_decoratable_voxel = 0u;
    }
    GroupMemoryBarrierWithGroupSync();
    if (block_id != 0u) {
        uint own_column_height = column_tiles[tile_base + thread_id.x + 1u + (local_z + 1u) * COLUMN_TILE_SIDE].packed_height_biome & 0xFFFFu;
        if (job.chunk_world_origin.y + coord.y <= int(own_column_height)) {
            InterlockedOr(shared_has_decoratable_voxel, 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (shared_has_decoratable_voxel == 0u) {
        return;
    }

    if (flat_local < 27u) {
        uint cx = flat_local % 3u;
        uint cy = (flat_local / 3u) % 3u;
        uint cz = flat_local / 9u;
        int3 wg_local_base = int3(int(group_id.x * 8u), int(group_id.y * 8u), int((group_id.z & 3u) * 8u));
        int3 corner_local = wg_local_base + int3(int(cx * 4u), int(cy * 4u), int(cz * 4u));
        int3 corner_world = job.chunk_world_origin + corner_local;
        uint clamped_tx = uint(clamp(corner_local.x + 1, 0, int(COLUMN_TILE_SIDE) - 1));
        uint clamped_tz = uint(clamp(corner_local.z + 1, 0, int(COLUMN_TILE_SIDE) - 1));
        int corner_col_height = int(column_tiles[tile_base + clamped_tx + clamped_tz * COLUMN_TILE_SIDE].packed_height_biome & 0xFFFFu);
        shared_ug_climate[flat_local] = sample_underground_climate_3d(corner_world, corner_col_height);
    }
    GroupMemoryBarrierWithGroupSync();

    if (block_id == 0u || thread_id.x >= uint(CHUNK_SIZE) || thread_id.y >= uint(CHUNK_SIZE)) {
        return;
    }

    uint tile_x = thread_id.x + 1u;
    uint tile_z = local_z + 1u;
    ColumnTileSample center = column_tiles[tile_base + tile_x + tile_z * COLUMN_TILE_SIDE];
    uint column_height = center.packed_height_biome & 0xFFFFu;
    uint surface_biome = (center.packed_height_biome >> 16u) & COLUMN_BIOME_MASK;
    int3 world_pos = job.chunk_world_origin + coord;
    if (world_pos.y > int(column_height)) {
        return;
    }

    float3 ug_climate = interpolate_shared_ug_climate(local_id);
    int depth = int(column_height) - world_pos.y;
    uint ug_entry = select_underground_biome(surface_biome, world_pos.y, depth, ug_climate);
    if (ug_entry == UNDERGROUND_BIOME_NONE) {
        return;
    }

    UndergroundBiomeGpu ug_biome = ((UndergroundBiomeGpu*)ug.underground_biomes_address)[ug_entry];
    int3 local_in_group = int3(local_id);
    uint replacement = 0u;

    int3 check_offsets[10];
    uint check_blocks[10];
    uint check_count = 0u;
    if (world_pos.y < int(column_height)) {
        check_offsets[check_count] = int3(0, 1, 0);
        check_blocks[check_count] = ug_biome.floor_block;
        check_count += 1u;
        if (ug_biome.subsurface_block != 0u && ug_biome.floor_depth > 0u) {
            uint max_sub = min(ug_biome.floor_depth, 4u);
            for (uint dy = 1u; dy <= max_sub; dy++) {
                if (world_pos.y + int(dy) >= int(column_height)) {
                    break;
                }
                check_offsets[check_count] = int3(0, int(dy) + 1, 0);
                check_blocks[check_count] = ug_biome.subsurface_block;
                check_count += 1u;
            }
        }
    }
    if (ug_biome.ceiling_block != 0u) {
        check_offsets[check_count] = int3(0, -1, 0);
        check_blocks[check_count] = ug_biome.ceiling_block;
        check_count += 1u;
    }
    if (ug_biome.wall_block != 0u) {
        check_offsets[check_count] = int3(1, 0, 0);
        check_blocks[check_count] = ug_biome.wall_block;
        check_count += 1u;
        check_offsets[check_count] = int3(-1, 0, 0);
        check_blocks[check_count] = ug_biome.wall_block;
        check_count += 1u;
        check_offsets[check_count] = int3(0, 0, 1);
        check_blocks[check_count] = ug_biome.wall_block;
        check_count += 1u;
        check_offsets[check_count] = int3(0, 0, -1);
        check_blocks[check_count] = ug_biome.wall_block;
        check_count += 1u;
    }

    [loop]
    for (uint ci = 0u; ci < check_count; ci++) {
        if (check_blocks[ci] == 0u) {
            continue;
        }
        if (is_neighbor_air_decorate(job_index, dense_base, job, column_tiles, local_in_group, coord, check_offsets[ci], ug_entry, ug_biome.cave_width_scale)) {
            replacement = check_blocks[ci];
            break;
        }
    }

    if (replacement != 0u && replacement != block_id) {
        temporary_dense_chunks[dense_base + dense_idx] = replacement;
    }
}

float ore_biome_multiplier(UndergroundGlobals ug, OreRuleGpu rule, uint biome_index) {
    if (rule.biome_chance_count == 0u || ug.ore_biome_chances_address == 0ull) {
        return 1.0;
    }
    OreBiomeChance* entries = (OreBiomeChance*)ug.ore_biome_chances_address;
    for (uint i = 0u; i < rule.biome_chance_count; i++) {
        OreBiomeChance entry = entries[rule.biome_chance_first + i];
        if (entry.biome_index == biome_index) {
            return entry.multiplier;
        }
    }
    return 1.0;
}

bool ore_accepts_host(UndergroundGlobals ug, OreRuleGpu rule, uint host_block) {
    if (rule.host_count == 0u || ug.ore_host_blocks_address == 0ull) {
        return host_block != 0u;
    }
    uint* hosts = (uint*)ug.ore_host_blocks_address;
    for (uint i = 0u; i < rule.host_count; i++) {
        if (hosts[rule.host_first + i] == host_block) {
            return true;
        }
    }
    return false;
}

uint ore_resolve_replacement(UndergroundGlobals ug, OreRuleGpu rule, uint host_block) {
    if (rule.replace_count == 0u || ug.ore_replace_pairs_address == 0ull) {
        return rule.default_block_id;
    }
    OreReplacePair* pairs = (OreReplacePair*)ug.ore_replace_pairs_address;
    for (uint i = 0u; i < rule.replace_count; i++) {
        OreReplacePair pair = pairs[rule.replace_first + i];
        if (pair.host_block_id == host_block) {
            return pair.ore_block_id;
        }
    }
    return rule.default_block_id;
}

uint read_chunk_block_or_zero(uint dense_base, int3 origin, int3 world_pos) {
    int3 local = world_pos - origin;
    if (local.x >= 0 && local.x < CHUNK_SIZE && local.y >= 0 && local.y < CHUNK_SIZE && local.z >= 0 && local.z < CHUNK_SIZE) {
        return temporary_dense_chunks[dense_base + dense_index_from_coordinate(local)];
    }
    return 1u;
}

bool ore_violates_proximity(
    UndergroundGlobals ug,
    uint first,
    uint count,
    uint dense_base,
    int3 origin,
    int3 world_pos,
    bool reject_when_found
) {
    if (count == 0u || ug.ore_proximity_rules_address == 0ull) {
        return false;
    }
    OreProximityRule* rules = (OreProximityRule*)ug.ore_proximity_rules_address;
    uint* targets = (uint*)ug.ore_proximity_blocks_address;
    for (uint r = 0u; r < count; r++) {
        OreProximityRule prox = rules[first + r];
        int radius = int(prox.radius);
        int radius_sq = radius * radius;
        bool found = false;
        for (int dz = -radius; dz <= radius && !found; dz++) {
            for (int dy = -radius; dy <= radius && !found; dy++) {
                for (int dx = -radius; dx <= radius && !found; dx++) {
                    if ((dx == 0 && dy == 0 && dz == 0) || dx * dx + dy * dy + dz * dz > radius_sq) {
                        continue;
                    }
                    int3 np = world_pos + int3(dx, dy, dz);
                    if ((prox.flags & ORE_PROXIMITY_FLAG_HYDROLOGY_WATER) != 0u) {
                        HydroTileSample hydro;
                        if (sample_hydrology_tile(np.x, np.z, hydro) && ((hydro.packed_flow_meta >> 16u) & 3u) != 0u) {
                            int water_y = int(hydro.packed_heights >> 16u);
                            if (np.y <= water_y) {
                                found = true;
                                break;
                            }
                        }
                    }
                    if (prox.block_count > 0u && ug.ore_proximity_blocks_address != 0ull) {
                        uint neighbor = read_chunk_block_or_zero(dense_base, origin, np);
                        for (uint t = 0u; t < prox.block_count; t++) {
                            if (targets[prox.block_first + t] == neighbor) {
                                found = true;
                                break;
                            }
                        }
                    }
                }
            }
        }
        if (reject_when_found == found) {
            return true;
        }
    }
    return false;
}

uint generate_ore_vein_offsets(uint anchor_hash, uint size, uint shape, out int3 out_offsets[ORE_MAX_VEIN_OFFSETS]) {
    uint count = 1u;
    out_offsets[0] = int3(0, 0, 0);
    uint target = min(size, ORE_MAX_VEIN_OFFSETS);
    if (target <= 1u) {
        return count;
    }
    if (shape == ORE_SHAPE_ELLIPSOID) {
        int rxz = max(1, int(round(pow(float(target) * 0.35, 1.0 / 3.0) * 1.4)));
        int ry = max(1, int(round(float(rxz) * 0.8)));
        for (int dz = -rxz; dz <= rxz && count < target; dz++) {
            for (int dy = -ry; dy <= ry && count < target; dy++) {
                for (int dx = -rxz; dx <= rxz && count < target; dx++) {
                    if (dx == 0 && dy == 0 && dz == 0) continue;
                    float dist = (float(dx * dx) / float(rxz * rxz))
                        + (float(dy * dy) / float(ry * ry))
                        + (float(dz * dz) / float(rxz * rxz));
                    if (dist <= 1.0) {
                        out_offsets[count] = int3(dx, dy, dz);
                        count += 1u;
                    }
                }
            }
        }
        return count;
    }
    if (shape == ORE_SHAPE_SHEET) {
        int radius = clamp(int(sqrt(float(target))), 1, ORE_MAX_VEIN_REACH);
        for (int dz = -radius; dz <= radius && count < target; dz++) {
            for (int dx = -radius; dx <= radius && count < target; dx++) {
                int dy = int(round((ore_hash_unit(ore_hash_combine_3(anchor_hash, uint(dx), uint(dz))) - 0.5) * 1.2));
                if (dx == 0 && dy == 0 && dz == 0) continue;
                if (dx * dx + dz * dz <= radius * radius + 1) {
                    out_offsets[count] = int3(dx, dy, dz);
                    count += 1u;
                }
            }
        }
        return count;
    }
    if (shape == ORE_SHAPE_SCATTERED) {
        for (uint attempt = 0u; attempt < target * 10u && count < target; attempt++) {
            int dx = int(ore_hash_combine_3(anchor_hash, attempt, 1u) % 9u) - 4;
            int dy = int(ore_hash_combine_3(anchor_hash, attempt, 2u) % 7u) - 3;
            int dz = int(ore_hash_combine_3(anchor_hash, attempt, 3u) % 9u) - 4;
            int3 cand = int3(dx, dy, dz);
            bool dup = false;
            for (uint k = 0u; k < count; k++) {
                if (all(out_offsets[k] == cand)) {
                    dup = true;
                    break;
                }
            }
            if (!dup) {
                out_offsets[count] = cand;
                count += 1u;
            }
        }
        return count;
    }
    int3 cursor = int3(0, 0, 0);
    int3 dirs[6] = {
        int3(1, 0, 0), int3(-1, 0, 0),
        int3(0, 1, 0), int3(0, -1, 0),
        int3(0, 0, 1), int3(0, 0, -1)
    };
    for (uint step = 0u; step < target * 8u && count < target; step++) {
        uint dir_idx = ore_hash_combine_3(anchor_hash, step, 0xC105u) % 6u;
        int3 next = cursor + dirs[dir_idx];
        if (all(abs(next) <= ORE_MAX_VEIN_REACH)) {
            cursor = next;
            bool dup = false;
            for (uint k = 0u; k < count; k++) {
                if (all(out_offsets[k] == cursor)) {
                    dup = true;
                    break;
                }
            }
            if (!dup) {
                out_offsets[count] = cursor;
                count += 1u;
            }
        }
    }
    return count;
}

uint ore_column_height_at(uint job_index, ChunkGenerationJob job, ColumnTileSample* column_tiles, int world_x, int world_z) {
    int lx = world_x - job.chunk_world_origin.x;
    int lz = world_z - job.chunk_world_origin.z;
    if (lx >= -1 && lx <= CHUNK_SIZE && lz >= -1 && lz <= CHUNK_SIZE) {
        uint tx = uint(lx + 1);
        uint tz = uint(lz + 1);
        return column_tiles[job_index * COLUMN_TILE_SIZE + tx + tz * COLUMN_TILE_SIDE].packed_height_biome & 0xFFFFu;
    }
    uint h;
    uint b;
    worldgen_column(world_x, world_z, h, b);
    return h;
}

bool ore_rule_reaches_chunk(OreRuleGpu rule, int3 origin) {
    return rule.altitude_max >= origin.y && rule.altitude_min < origin.y + CHUNK_SIZE;
}

bool ore_anchor_reaches_chunk(int3 anchor, int3 origin) {
    int3 local = anchor - origin;
    return all(local >= -ORE_MAX_VEIN_REACH) && all(local < CHUNK_SIZE + ORE_MAX_VEIN_REACH);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void generate_ores(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID
) {
    uint job_index = push_constants.batch_job_offset + group_id.x;
    ChunkGenerationJob job = generation_jobs[job_index];
    UndergroundGlobals ug = underground_globals[0];
    if ((job.generation_flags & CHUNK_GEN_FLAG_CLEAR_EMPTY) != 0u
        || (ug.flags & UNDERGROUND_FLAG_ORES) == 0u
        || ug.ore_rule_count == 0u
        || ug.ore_rules_address == 0ull) {
        return;
    }

    uint dense_base = job_index * CHUNK_VOXEL_COUNT;
    int3 origin = job.chunk_world_origin;
    OreRuleGpu* rules = (OreRuleGpu*)ug.ore_rules_address;
    bool any_rule_reaches_chunk = false;
    for (uint rule_index = 0u; rule_index < ug.ore_rule_count && !any_rule_reaches_chunk; rule_index++) {
        any_rule_reaches_chunk = ore_rule_reaches_chunk(rules[rule_index], origin);
    }
    if (!any_rule_reaches_chunk) {
        return;
    }

    int3 chunk_coord = origin / CHUNK_SIZE;
    int3 base_cell = chunk_coord * ORE_CELLS_PER_CHUNK_AXIS;
    int cell_dx = int(local_id.x & 3u) - 1;
    int cell_dy = int((local_id.x >> 2u) & 3u) - 1;
    int cell_dz = int((local_id.x >> 4u) & 3u) - 1;
    int3 cell = base_cell + int3(cell_dx, cell_dy, cell_dz);
    int3 cell_center = cell * ORE_CELL_SIZE + int3(ORE_CELL_SIZE / 2, ORE_CELL_SIZE / 2, ORE_CELL_SIZE / 2);

    ColumnTileSample* column_tiles = (ColumnTileSample*)biome_globals[0].column_tiles_address;
    uint seed = biome_globals[0].semente;
    uint center_col_height;
    uint center_surface_biome;
    int clx = cell_center.x - origin.x;
    int clz = cell_center.z - origin.z;
    if (clx >= -1 && clx <= CHUNK_SIZE && clz >= -1 && clz <= CHUNK_SIZE) {
        ColumnTileSample ts = column_tiles[job_index * COLUMN_TILE_SIZE + uint(clx + 1) + uint(clz + 1) * COLUMN_TILE_SIDE];
        center_col_height = ts.packed_height_biome & 0xFFFFu;
        center_surface_biome = (ts.packed_height_biome >> 16u) & COLUMN_BIOME_MASK;
    } else {
        worldgen_column(cell_center.x, cell_center.z, center_col_height, center_surface_biome);
    }

    uint cell_biome = center_surface_biome;
    float3 cell_climate = float3(0.0, 0.0, 0.0);
    if ((ug.flags & UNDERGROUND_FLAG_BIOMES) != 0u && ug.underground_biome_count > 0u && ug.underground_biomes_address != 0ull) {
        cell_climate = sample_underground_climate_3d(cell_center, int(center_col_height));
        uint ug_entry = select_underground_biome(center_surface_biome, cell_center.y, int(center_col_height) - cell_center.y, cell_climate);
        if (ug_entry != UNDERGROUND_BIOME_NONE) {
            cell_biome = ((UndergroundBiomeGpu*)ug.underground_biomes_address)[ug_entry].biome_index;
        }
    }

    for (uint rule_index = 0u; rule_index < ug.ore_rule_count; rule_index++) {
        OreRuleGpu rule = rules[rule_index];
        if (!ore_rule_reaches_chunk(rule, origin)) {
            continue;
        }
        if (local_id.x == 0u) {
            shared_max_veins = 0u;
        }
        GroupMemoryBarrierWithGroupSync();

        uint cell_seed = ore_hash_combine_5(seed, rule.identity_hash, uint(cell.x), uint(cell.y), uint(cell.z));
        float biome_mult = ore_biome_multiplier(ug, rule, cell_biome);
        uint vein_count = 0u;
        if (biome_mult > 0.0) {
            float expected = (rule.veins_per_chunk / 8.0) * biome_mult;
            vein_count = uint(floor(expected));
            if (ore_hash_unit(ore_hash_combine_2(cell_seed, 0xBEEFu)) < (expected - float(vein_count))) {
                vein_count += 1u;
            }
            vein_count = min(vein_count, ORE_MAX_VEINS_PER_CELL);
        }
        InterlockedMax(shared_max_veins, vein_count);
        GroupMemoryBarrierWithGroupSync();

        uint max_veins = shared_max_veins;
        for (uint vein_index = 0u; vein_index < max_veins; vein_index++) {
            uint pending_idx[ORE_MAX_VEIN_OFFSETS];
            uint pending_blk[ORE_MAX_VEIN_OFFSETS];
            uint pending_count = 0u;

            if (vein_index < vein_count) {
                uint vein_seed = ore_hash_combine_3(cell_seed, vein_index, 0x7A11u);
                bool accepted = (rule.chance >= 1.0) || (ore_hash_unit(ore_hash_combine_2(vein_seed, 1u)) < rule.chance);
                int3 anchor = cell * ORE_CELL_SIZE + int3(
                    int(ore_hash_combine_2(vein_seed, 2u) % uint(ORE_CELL_SIZE)),
                    int(ore_hash_combine_2(vein_seed, 3u) % uint(ORE_CELL_SIZE)),
                    int(ore_hash_combine_2(vein_seed, 4u) % uint(ORE_CELL_SIZE))
                );
                if (accepted && ore_anchor_reaches_chunk(anchor, origin) && anchor.y >= rule.altitude_min && anchor.y <= rule.altitude_max) {
                    int anchor_depth = int(ore_column_height_at(job_index, job, column_tiles, anchor.x, anchor.z)) - anchor.y;
                    if (anchor_depth >= rule.depth_min && anchor_depth <= rule.depth_max) {
                        if ((rule.flags & ORE_FLAG_TRIANGULAR) != 0u) {
                            float span = float(max(max(abs(rule.distribution_peak - rule.altitude_min), abs(rule.altitude_max - rule.distribution_peak)), 1));
                            float tri_accept = max(0.0, 1.0 - float(abs(anchor.y - rule.distribution_peak)) / span);
                            if (ore_hash_unit(ore_hash_combine_2(vein_seed, 5u)) >= tri_accept) {
                                accepted = false;
                            }
                        }
                        if (accepted && (rule.flags & ORE_FLAG_CLIMATE) != 0u) {
                            if (cell_climate.x < rule.temperature_min || cell_climate.x > rule.temperature_max
                                || cell_climate.y < rule.humidity_min || cell_climate.y > rule.humidity_max) {
                                accepted = false;
                            }
                        }
                        if (accepted) {
                            uint size_span = max(rule.vein_size_max - rule.vein_size_min + 1u, 1u);
                            uint vein_size = rule.vein_size_min + (ore_hash_combine_2(vein_seed, 6u) % size_span);
                            int3 offsets[ORE_MAX_VEIN_OFFSETS];
                            uint offset_count = generate_ore_vein_offsets(vein_seed, vein_size, rule.vein_shape, offsets);
                            for (uint oi = 0u; oi < offset_count; oi++) {
                                int3 wp = anchor + offsets[oi];
                                int3 lp = wp - origin;
                                if (lp.x < 0 || lp.x >= CHUNK_SIZE || lp.y < 0 || lp.y >= CHUNK_SIZE || lp.z < 0 || lp.z >= CHUNK_SIZE) {
                                    continue;
                                }
                                if (wp.y < rule.altitude_min || wp.y > rule.altitude_max) {
                                    continue;
                                }
                                int d = int(column_tiles[job_index * COLUMN_TILE_SIZE + uint(lp.x + 1) + uint(lp.z + 1) * COLUMN_TILE_SIDE].packed_height_biome & 0xFFFFu) - wp.y;
                                if (d < rule.depth_min || d > rule.depth_max) {
                                    continue;
                                }
                                uint idx = dense_index_from_coordinate(lp);
                                uint host = temporary_dense_chunks[dense_base + idx];
                                if (!ore_accepts_host(ug, rule, host)) {
                                    continue;
                                }
                                bool exposed =
                                    read_chunk_block_or_zero(dense_base, origin, wp + int3(1, 0, 0)) == 0u
                                    || read_chunk_block_or_zero(dense_base, origin, wp + int3(-1, 0, 0)) == 0u
                                    || read_chunk_block_or_zero(dense_base, origin, wp + int3(0, 1, 0)) == 0u
                                    || read_chunk_block_or_zero(dense_base, origin, wp + int3(0, -1, 0)) == 0u
                                    || read_chunk_block_or_zero(dense_base, origin, wp + int3(0, 0, 1)) == 0u
                                    || read_chunk_block_or_zero(dense_base, origin, wp + int3(0, 0, -1)) == 0u;
                                if ((rule.air_exposure_mode == ORE_AIR_AVOID && exposed)
                                    || (rule.air_exposure_mode == ORE_AIR_REQUIRE && !exposed)) {
                                    continue;
                                }
                                if (exposed && rule.air_exposure_discard_chance > 0.0
                                    && ore_hash_unit(ore_hash_combine_3(vein_seed, oi, 0xA1B2u)) < rule.air_exposure_discard_chance) {
                                    continue;
                                }
                                if (ore_violates_proximity(ug, rule.avoid_first, rule.avoid_count, dense_base, origin, wp, true)
                                    || ore_violates_proximity(ug, rule.near_first, rule.near_count, dense_base, origin, wp, false)) {
                                    continue;
                                }
                                pending_idx[pending_count] = idx;
                                pending_blk[pending_count] = ore_resolve_replacement(ug, rule, host);
                                pending_count += 1u;
                            }
                        }
                    }
                }
            }

            GroupMemoryBarrierWithGroupSync();
            for (uint k = 0u; k < pending_count; k++) {
                uint ignored_old;
                InterlockedExchange(temporary_dense_chunks[dense_base + pending_idx[k]], pending_blk[k], ignored_old);
            }
            GroupMemoryBarrierWithGroupSync();
        }
    }
}
