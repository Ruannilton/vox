import common;
import worldgen_api;

groupshared uint16_t heights_gs[8][8];
groupshared uint biome_gs[8][8];

[shader("compute")]
[numthreads(8, 8, 8)]
void generate_voxels(uint3 thread_id : SV_DispatchThreadID, uint3 local_id : SV_GroupThreadID) {
    uint chunk_in_batch = thread_id.z / CHUNK_SIZE;
    uint local_z        = thread_id.z % CHUNK_SIZE;

    ChunkGenerationJob job = generation_jobs[push_constants.batch_job_offset + chunk_in_batch];

    int3 coord = int3(int(thread_id.x), int(thread_id.y), int(local_z));
    int3 voxel_world_position = job.chunk_world_origin + coord;

    uint height = 0;
    if (local_id.y == 0) {
        uint column_height;
        uint column_biome;
        worldgen_column(voxel_world_position.x, voxel_world_position.z, column_height, column_biome);
        height = column_height;

        heights_gs[local_id.x][local_id.z] = uint16_t(height);
        biome_gs[local_id.x][local_id.z] = column_biome;

        if (job.mirror_ring_slot >= 0) {
            int top_local = min(int(height) - job.chunk_world_origin.y, CHUNK_SIZE - 1);
            uint16_t top = top_local < 0 ? uint16_t(0xFFFF) : uint16_t(top_local);
            mirror_heightmap_ring[uint(job.mirror_ring_slot) * 1024 + uint(thread_id.x) | (uint(local_z) << 5)] = top;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    height = uint(heights_gs[local_id.x][local_id.z]);

    BiomeDefinition biome = biome_definitions[biome_gs[local_id.x][local_id.z]];
    uint block_id = worldgen_block_at(biome, height, voxel_world_position);

    temporary_dense_chunks[(push_constants.batch_job_offset + chunk_in_batch) * CHUNK_VOXEL_COUNT + dense_index_from_coordinate(coord)] = block_id;

    if (job.mirror_ring_slot >= 0) {
        mirror_export_ring[uint(job.mirror_ring_slot) * CHUNK_VOXEL_COUNT + mirror_index_from_coordinate(coord)] = uint16_t(block_id);
    }
}
