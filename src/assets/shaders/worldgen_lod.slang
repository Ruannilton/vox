import common;
import worldgen_api;

static const uint LOD_THREADS = 128u;
static const uint LOD_CANDIDATE_CAPACITY = 8u;
static const uint LOD_COLUMN_COUNT = 1024u;
static const uint LOD_COVERAGE_NONE = 0u;
static const uint LOD_COVERAGE_OPAQUE = 1u;
static const uint LOD_COVERAGE_CUTOUT = 2u;

groupshared uint shared_occupied_count;
groupshared uint16_t shared_lod_heights[LOD_COLUMN_COUNT];
groupshared uint16_t shared_lod_biomes[LOD_COLUMN_COUNT];
groupshared int shared_lod_rx0;
groupshared int shared_lod_rz0;
groupshared uint shared_lod_tiles[4];

struct CoarseCandidates {
    uint ids[LOD_CANDIDATE_CAPACITY];
    uint counts[LOD_CANDIDATE_CAPACITY];
    uint used;
    uint opaque_voxels;
    uint cutout_voxels;

    [mutating]
    void add(uint block_id, uint coverage) {
        if (coverage == LOD_COVERAGE_OPAQUE) {
            opaque_voxels += 1u;
        } else {
            cutout_voxels += 1u;
        }
        for (uint index = 0u; index < used; index++) {
            if (ids[index] == block_id) {
                counts[index] += 1u;
                return;
            }
        }
        if (used < LOD_CANDIDATE_CAPACITY) {
            ids[used] = block_id;
            counts[used] = 1u;
            used += 1u;
        }
    }

    bool fills_cell() {
        return opaque_voxels > 0u || cutout_voxels >= COARSE_CUTOUT_MIN_VOXELS;
    }

    uint best() {
        uint best_id = 0u;
        uint best_count = 0u;
        for (uint index = 0u; index < used; index++) {
            if (counts[index] > best_count || (counts[index] == best_count && ids[index] < best_id)) {
                best_id = ids[index];
                best_count = counts[index];
            }
        }
        return best_id;
    }
};

uint lod_block_coverage(uint block_id) {
    if (block_id == 0u) return LOD_COVERAGE_NONE;
    BlockDefinition definition = global_block_registry[block_id];
    if ((definition.flags & BLOCK_DEFINITION_FLAG_NON_SOLID) != 0u) return LOD_COVERAGE_NONE;
    if ((mesh_templates[definition.mesh_template_index].flags & TEMPLATE_FLAG_FULL_CUBE) == 0u) return LOD_COVERAGE_NONE;
    if (block_occludes_light(definition)) return LOD_COVERAGE_OPAQUE;
    return (definition.flags & BLOCK_DEFINITION_FLAG_TRANSLUCENT) != 0u ? LOD_COVERAGE_NONE : LOD_COVERAGE_CUTOUT;
}

bool lod_voxel_was_edited(uint job_index, int3 local_voxel) {
    // palavra: z | (y << 5); bit: x
    uint word = uint(local_voxel.z) | (uint(local_voxel.y) << 5u);
    uint mask = coarse_stamp_cells[COARSE_EDIT_MASK_WORD_BASE + job_index * COARSE_EDIT_MASK_WORDS_PER_JOB + word];
    return ((mask >> uint(local_voxel.x)) & 1u) != 0u;
}

[shader("compute")]
[numthreads(128, 1, 1)]
void lod_generate(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint job_index = push_constants.batch_job_offset + group_id.x;
    CoarseGenerationJob job = coarse_generation_jobs[job_index];
    uint slot = job.storage_slot_index;
    uint occupancy_base = slot * COARSE_OCCUPANCY_WORDS_PER_SLOT;
    uint material_base = slot * COARSE_CELL_COUNT;
    bool clear_empty = job.source_full_slot == COARSE_SOURCE_EMPTY_SLOT;
    bool skips_edited_voxels = job.source_full_slot == COARSE_SOURCE_EDITED_WORLDGEN;
    bool from_full_slot = job.source_full_slot != 0xFFFFFFFFu && !clear_empty && !skips_edited_voxels;

    if (local_id.x < COARSE_OCCUPANCY_WORDS_PER_SLOT) {
        coarse_occupancy_pool[occupancy_base + local_id.x] = 0u;
    }
    if (local_id.x == 0u) {
        shared_occupied_count = 0u;
        int rsize = 512;
        uint64_t header_addr = biome_globals[0].hydrology_table_address;
        if (header_addr != 0ull) {
            HydrologyTableHeader* header = (HydrologyTableHeader*)header_addr;
            if (header.region_size > 0u) rsize = int(header.region_size);
        }
        int min_x = job.chunk_world_origin.x - 4;
        int min_z = job.chunk_world_origin.z - 4;
        int max_x = job.chunk_world_origin.x + CHUNK_SIZE + 4;
        int max_z = job.chunk_world_origin.z + CHUNK_SIZE + 4;
        int rx0 = (min_x >= 0) ? (min_x / rsize) : ((min_x - rsize + 1) / rsize);
        int rz0 = (min_z >= 0) ? (min_z / rsize) : ((min_z - rsize + 1) / rsize);
        int rx1 = (max_x >= 0) ? (max_x / rsize) : ((max_x - rsize + 1) / rsize);
        int rz1 = (max_z >= 0) ? (max_z / rsize) : ((max_z - rsize + 1) / rsize);
        shared_lod_rx0 = rx0;
        shared_lod_rz0 = rz0;
        uint t00 = lookup_hydrology_region_tile(rx0, rz0);
        shared_lod_tiles[0] = t00;
        shared_lod_tiles[1] = (rx1 != rx0) ? lookup_hydrology_region_tile(rx1, rz0) : t00;
        shared_lod_tiles[2] = (rz1 != rz0) ? lookup_hydrology_region_tile(rx0, rz1) : t00;
        shared_lod_tiles[3] = (rx1 != rx0 && rz1 != rz0)
            ? lookup_hydrology_region_tile(rx1, rz1)
            : ((rx1 != rx0) ? shared_lod_tiles[1] : shared_lod_tiles[2]);
    }
    GroupMemoryBarrierWithGroupSync();

    if (!from_full_slot && !clear_empty) {
        for (uint step = 0u; step < LOD_COLUMN_COUNT / LOD_THREADS; step++) {
            uint column = local_id.x + step * LOD_THREADS;
            int world_x = job.chunk_world_origin.x + int(column & 31u);
            int world_z = job.chunk_world_origin.z + int(column >> 5u);
            uint column_height;
            uint column_biome;
            worldgen_column(world_x, world_z, column_height, column_biome);
            column_height = apply_hydrology_carve_cached(
                world_x,
                world_z,
                column_height,
                shared_lod_rx0,
                shared_lod_rz0,
                shared_lod_tiles[0],
                shared_lod_tiles[1],
                shared_lod_tiles[2],
                shared_lod_tiles[3]
            );
            shared_lod_heights[column] = uint16_t(column_height);
            shared_lod_biomes[column] = uint16_t(column_biome);
        }
    }
    GroupMemoryBarrierWithGroupSync();

    for (uint step = 0u; step < COARSE_CELL_COUNT / LOD_THREADS; step++) {
        uint cell = local_id.x + step * LOD_THREADS;
        int3 cell_coord = int3(int(cell & 7u), int(cell >> 6u), int((cell >> 3u) & 7u));

        CoarseCandidates candidates;
        candidates.used = 0u;
        candidates.opaque_voxels = 0u;
        candidates.cutout_voxels = 0u;

        if (!clear_empty) {
            if (from_full_slot) {
                for (uint sx = 0u; sx < uint(COARSE_VOXEL_SCALE); sx++) {
                    for (uint sy = 0u; sy < uint(COARSE_VOXEL_SCALE); sy++) {
                        for (uint sz = 0u; sz < uint(COARSE_VOXEL_SCALE); sz++) {
                            int3 local = cell_coord * COARSE_VOXEL_SCALE + int3(int(sx), int(sy), int(sz));
                            uint block_id = read_block_identifier_fast(job.source_full_slot, local);
                            uint coverage = lod_block_coverage(block_id);
                            if (coverage == LOD_COVERAGE_NONE) continue;
                            candidates.add(block_id, coverage);
                        }
                    }
                }
            } else {
                int3 base_local = cell_coord * COARSE_VOXEL_SCALE;
                for (uint sx = 0u; sx < uint(COARSE_VOXEL_SCALE); sx++) {
                    for (uint sz = 0u; sz < uint(COARSE_VOXEL_SCALE); sz++) {
                        uint column = uint(base_local.x + int(sx)) | (uint(base_local.z + int(sz)) << 5u);
                        uint column_height = uint(shared_lod_heights[column]);
                        uint column_biome = uint(shared_lod_biomes[column]);
                        BiomeDefinition biome = biome_definitions[column_biome];
                        ColumnSample column_sample;
                        column_sample.height = column_height;
                        column_sample.biome_index = column_biome;
                        column_sample.raw_height = float(column_height);
                        column_sample.slope = 0.0;
                        column_sample.allows_carving = 0u;
                        column_sample.underground_biome_entry = UNDERGROUND_BIOME_NONE;
                        column_sample.cave_width_scale = 1.0;
                        int3 column_world = job.chunk_world_origin + int3(base_local.x + int(sx), base_local.y, base_local.z + int(sz));
                        for (uint sy = 0u; sy < uint(COARSE_VOXEL_SCALE); sy++) {
                            int3 local_voxel = base_local + int3(int(sx), int(sy), int(sz));
                            if (skips_edited_voxels && lod_voxel_was_edited(job_index, local_voxel)) continue;
                            int3 world = column_world + int3(0, int(sy), 0);
                            uint block_id = worldgen_block_at(biome, column_sample, world);
                            uint coverage = lod_block_coverage(block_id);
                            if (coverage == LOD_COVERAGE_NONE) continue;
                            candidates.add(block_id, coverage);
                        }
                    }
                }
            }
        }

        if (!candidates.fills_cell()) {
            coarse_material_pool[material_base + cell] = uint16_t(0);
            continue;
        }

        coarse_material_pool[material_base + cell] = uint16_t(candidates.best());
        InterlockedOr(coarse_occupancy_pool[occupancy_base + (cell >> 5u)], 1u << (cell & 31u));
        InterlockedAdd(shared_occupied_count, 1u);
    }
    GroupMemoryBarrierWithGroupSync();

    if (local_id.x == 0u) {
        CoarseChunkHeader header;
        header.flags = shared_occupied_count == 0u ? CHUNK_FLAG_EMPTY : 0u;
        header.occupied_count = shared_occupied_count;
        header.revision = job.revision;
        header.reserved = 0u;
        coarse_chunk_headers[slot] = header;
        coarse_generation_jobs[job_index].result_flags = header.flags;
    }
}
