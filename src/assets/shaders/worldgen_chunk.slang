import common;
import worldgen_api;

static const uint GENERATE_THREADS_X = 32u;
static const uint GENERATE_THREADS_Y = 8u;

[shader("compute")]
[numthreads(32, 8, 1)]
void generate_voxels(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    uint job_index = push_constants.batch_job_offset + group_id.x;
    ChunkGenerationJob job = generation_jobs[job_index];
    uint dense_base = job_index * CHUNK_VOXEL_COUNT;
    uint seed = biome_globals[0].semente;

    for (uint local_z = local_id.y; local_z < uint(CHUNK_SIZE); local_z += GENERATE_THREADS_Y) {
        uint local_x = local_id.x;
        int world_x = job.chunk_world_origin.x + int(local_x);
        int world_z = job.chunk_world_origin.z + int(local_z);

        uint column_height;
        uint column_biome;
        worldgen_column(world_x, world_z, column_height, column_biome);

        if (job.mirror_ring_slot >= 0) {
            int top_local = min(int(column_height) - job.chunk_world_origin.y, CHUNK_SIZE - 1);
            uint16_t top = top_local < 0 ? uint16_t(0xFFFF) : uint16_t(top_local);
            mirror_heightmap_ring[(uint(job.mirror_ring_slot) * 1024u + local_x) | (local_z << 5u)] = top;
        }

        BiomeDefinition biome = biome_definitions[column_biome];

        for (uint local_y = 0u; local_y < uint(CHUNK_SIZE); local_y++) {
            int3 coord = int3(int(local_x), int(local_y), int(local_z));
            int3 voxel_world_position = job.chunk_world_origin + coord;
            uint block_id = worldgen_block_at(biome, column_height, voxel_world_position);

            temporary_dense_chunks[dense_base + dense_index_from_coordinate(coord)] = block_id;

            if (job.mirror_ring_slot >= 0) {
                mirror_export_ring[uint(job.mirror_ring_slot) * CHUNK_VOXEL_COUNT + mirror_index_from_coordinate(coord)] = uint16_t(block_id);
            }
        }
    }
}
