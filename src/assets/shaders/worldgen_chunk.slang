import common;
import worldgen_api;

static const uint COLUMN_TILE_SIDE = 34u;
static const uint COLUMN_TILE_SIZE = 1156u;

[shader("compute")]
[numthreads(8, 8, 1)]
void worldgen_columns_2d(uint3 thread_id : SV_DispatchThreadID) {
    if (thread_id.x >= COLUMN_TILE_SIDE || thread_id.y >= COLUMN_TILE_SIDE) {
        return;
    }
    uint chunk_in_batch = thread_id.z;
    uint job_index = push_constants.batch_job_offset + chunk_in_batch;
    ChunkGenerationJob job = generation_jobs[job_index];
    if ((job.generation_flags & CHUNK_GEN_FLAG_CLEAR_EMPTY) != 0u) {
        if (job.mirror_ring_slot >= 0
            && thread_id.x >= 1u && thread_id.x <= uint(CHUNK_SIZE)
            && thread_id.y >= 1u && thread_id.y <= uint(CHUNK_SIZE)) {
            uint local_x = thread_id.x - 1u;
            uint local_z = thread_id.y - 1u;
            mirror_heightmap_ring[(uint(job.mirror_ring_slot) * 1024u + local_x) | (local_z << 5u)] = uint16_t(0xFFFF);
        }
        return;
    }

    int world_x = job.chunk_world_origin.x + int(thread_id.x) - 1;
    int world_z = job.chunk_world_origin.z + int(thread_id.y) - 1;

    uint column_height;
    uint column_biome;
    worldgen_column(world_x, world_z, column_height, column_biome);

    ColumnTileSample tile_sample;
    tile_sample.packed_height_biome = (column_height & 0xFFFFu) | (column_biome << 16u);
    tile_sample.raw_height = float(column_height);

    ColumnTileSample* column_tiles = (ColumnTileSample*)biome_globals[0].column_tiles_address;
    column_tiles[job_index * COLUMN_TILE_SIZE + thread_id.x + thread_id.y * COLUMN_TILE_SIDE] = tile_sample;

    if (job.mirror_ring_slot >= 0
        && thread_id.x >= 1u && thread_id.x <= uint(CHUNK_SIZE)
        && thread_id.y >= 1u && thread_id.y <= uint(CHUNK_SIZE)) {
        uint local_x = thread_id.x - 1u;
        uint local_z = thread_id.y - 1u;
        int top_local = min(int(column_height) - job.chunk_world_origin.y, CHUNK_SIZE - 1);
        uint16_t top = top_local < 0 ? uint16_t(0xFFFF) : uint16_t(top_local);
        mirror_heightmap_ring[(uint(job.mirror_ring_slot) * 1024u + local_x) | (local_z << 5u)] = top;
    }
}

[shader("compute")]
[numthreads(8, 8, 8)]
void generate_voxels(uint3 thread_id : SV_DispatchThreadID) {
    uint local_x = thread_id.x;
    uint local_y = thread_id.y;
    if (local_x >= uint(CHUNK_SIZE) || local_y >= uint(CHUNK_SIZE)) {
        return;
    }
    uint chunk_in_batch = thread_id.z >> 5u;
    uint local_z = thread_id.z & 31u;
    uint job_index = push_constants.batch_job_offset + chunk_in_batch;
    ChunkGenerationJob job = generation_jobs[job_index];
    uint dense_base = job_index * CHUNK_VOXEL_COUNT;
    int3 coord = int3(int(local_x), int(local_y), int(local_z));
    if ((job.generation_flags & CHUNK_GEN_FLAG_CLEAR_EMPTY) != 0u) {
        temporary_dense_chunks[dense_base + dense_index_from_coordinate(coord)] = 0u;
        if (job.mirror_ring_slot >= 0) {
            mirror_export_ring[uint(job.mirror_ring_slot) * CHUNK_VOXEL_COUNT + mirror_index_from_coordinate(coord)] = uint16_t(0);
        }
        return;
    }

    ColumnTileSample* column_tiles = (ColumnTileSample*)biome_globals[0].column_tiles_address;
    uint tile_base = job_index * COLUMN_TILE_SIZE;
    uint tile_x = local_x + 1u;
    uint tile_z = local_z + 1u;

    ColumnTileSample center = column_tiles[tile_base + tile_x + tile_z * COLUMN_TILE_SIDE];
    ColumnTileSample left = column_tiles[tile_base + (tile_x - 1u) + tile_z * COLUMN_TILE_SIDE];
    ColumnTileSample right = column_tiles[tile_base + (tile_x + 1u) + tile_z * COLUMN_TILE_SIDE];
    ColumnTileSample back = column_tiles[tile_base + tile_x + (tile_z - 1u) * COLUMN_TILE_SIDE];
    ColumnTileSample front = column_tiles[tile_base + tile_x + (tile_z + 1u) * COLUMN_TILE_SIDE];

    float slope = length(float2(right.raw_height - left.raw_height, front.raw_height - back.raw_height) * 0.5);

    ColumnSample column;
    column.height = center.packed_height_biome & 0xFFFFu;
    column.biome_index = center.packed_height_biome >> 16u;
    column.raw_height = center.raw_height;
    column.slope = slope;

    int3 voxel_world_position = job.chunk_world_origin + coord;
    uint block_id = worldgen_block_at(biome_definitions[column.biome_index], column, voxel_world_position);

    temporary_dense_chunks[dense_base + dense_index_from_coordinate(coord)] = block_id;

    if (job.mirror_ring_slot >= 0) {
        mirror_export_ring[uint(job.mirror_ring_slot) * CHUNK_VOXEL_COUNT + mirror_index_from_coordinate(coord)] = uint16_t(block_id);
    }
}
