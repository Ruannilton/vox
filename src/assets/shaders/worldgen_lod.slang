import common;
import worldgen_api;

groupshared uint shared_occupied_count;

[shader("compute")]
[numthreads(128, 1, 1)]
void lod_generate(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    CoarseGenerationJob job = coarse_generation_jobs[push_constants.batch_job_offset + group_id.x];
    uint slot = job.storage_slot_index;
    uint occupancy_base = slot * COARSE_OCCUPANCY_WORDS_PER_SLOT;
    uint material_base = slot * COARSE_CELL_COUNT;

    if (local_id.x < COARSE_OCCUPANCY_WORDS_PER_SLOT) {
        coarse_occupancy_pool[occupancy_base + local_id.x] = 0u;
    }
    if (local_id.x == 0u) {
        shared_occupied_count = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    for (uint step = 0; step < COARSE_CELL_COUNT / 128u; step++) {
        uint cell = local_id.x + step * 128u;
        int3 cell_coord = int3(int(cell & 7u), int(cell >> 6u), int((cell >> 3u) & 7u));

        uint sample_ids[64];
        uint occupied_samples = 0u;
        if (job.source_full_slot != 0xFFFFFFFFu) {
            for (uint sx = 0; sx < uint(COARSE_VOXEL_SCALE); sx++) {
                for (uint sy = 0; sy < uint(COARSE_VOXEL_SCALE); sy++) {
                    for (uint sz = 0; sz < uint(COARSE_VOXEL_SCALE); sz++) {
                        int3 local = cell_coord * COARSE_VOXEL_SCALE + int3(int(sx), int(sy), int(sz));
                        uint block_id = read_block_identifier_fast(job.source_full_slot, local);
                        if (block_id == 0u || !block_is_opaque(block_id)) continue;
                        uint template_index = global_block_registry[block_id].mesh_template_index;
                        if ((mesh_templates[template_index].flags & TEMPLATE_FLAG_FULL_CUBE) == 0u) continue;
                        sample_ids[occupied_samples] = block_id;
                        occupied_samples++;
                    }
                }
            }
        } else {
            int3 base_world = job.chunk_world_origin + cell_coord * COARSE_VOXEL_SCALE;
            for (uint sx = 0; sx < uint(COARSE_VOXEL_SCALE); sx++) {
                for (uint sz = 0; sz < uint(COARSE_VOXEL_SCALE); sz++) {
                    int world_x = base_world.x + int(sx);
                    int world_z = base_world.z + int(sz);
                    uint column_height;
                    uint column_biome;
                    worldgen_column(world_x, world_z, column_height, column_biome);
                    BiomeDefinition biome = biome_definitions[column_biome];
                    for (uint sy = 0; sy < uint(COARSE_VOXEL_SCALE); sy++) {
                        int3 world = int3(world_x, base_world.y + int(sy), world_z);
                        uint block_id = worldgen_block_at(biome, column_height, world);
                        if (block_id == 0u || !block_is_opaque(block_id)) continue;
                        uint template_index = global_block_registry[block_id].mesh_template_index;
                        if ((mesh_templates[template_index].flags & TEMPLATE_FLAG_FULL_CUBE) == 0u) continue;
                        sample_ids[occupied_samples] = block_id;
                        occupied_samples++;
                    }
                }
            }
        }

        if (occupied_samples == 0u) {
            coarse_material_pool[material_base + cell] = uint16_t(0);
            continue;
        }

        uint best_id = 0u;
        uint best_count = 0u;
        for (uint a = 0; a < occupied_samples; a++) {
            uint candidate = sample_ids[a];
            bool seen = false;
            for (uint b = 0; b < a; b++) {
                if (sample_ids[b] == candidate) { seen = true; break; }
            }
            if (seen) continue;
            uint count = 0u;
            for (uint b = a; b < occupied_samples; b++) {
                if (sample_ids[b] == candidate) count++;
            }
            if (count > best_count || (count == best_count && candidate < best_id)) {
                best_id = candidate;
                best_count = count;
            }
        }

        coarse_material_pool[material_base + cell] = uint16_t(best_id);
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
    }
}
