import common;

[shader("compute")]
[numthreads(8, 8, 1)]
void hiz_build_mip0(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint2 destination_size = hiz_globals.hiz_dims.xy;
    if (dispatch_thread_id.x >= destination_size.x || dispatch_thread_id.y >= destination_size.y) {
        return;
    }

    uint2 source_size = hiz_globals.full_dims.xy;
    if (source_size.x == 0u || source_size.y == 0u) {
        hiz_mips[0][int2(dispatch_thread_id.xy)] = 1.0;
        return;
    }

    int base_x = int(dispatch_thread_id.x) * 2;
    int base_y = int(dispatch_thread_id.y) * 2;
    int source_max_x = int(source_size.x) - 1;
    int source_max_y = int(source_size.y) - 1;

    int start_x = (source_size.x & 1u) != 0u ? max(0, base_x - 1) : base_x;
    int end_x = min(source_max_x, base_x + 1);
    int start_y = (source_size.y & 1u) != 0u ? max(0, base_y - 1) : base_y;
    int end_y = min(source_max_y, base_y + 1);

    float max_depth = 0.0;
    for (int source_y = start_y; source_y <= end_y; source_y++) {
        for (int source_x = start_x; source_x <= end_x; source_x++) {
            float sample_depth = depth_buffer_sampled.Load(int3(source_x, source_y, 0)).r;
            max_depth = max(max_depth, sample_depth);
        }
    }

    hiz_mips[0][int2(dispatch_thread_id.xy)] = max_depth;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void hiz_downsample(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    uint source_mip = push_constants.visible_chunk_offset;
    uint destination_mip = push_constants.batch_job_offset;
    uint source_width = push_constants.edit_job_offset;
    uint source_height = push_constants.visible_chunk_capacity;

    uint destination_width = max(1u, (source_width + 1u) >> 1u);
    uint destination_height = max(1u, (source_height + 1u) >> 1u);
    if (dispatch_thread_id.x >= destination_width || dispatch_thread_id.y >= destination_height) {
        return;
    }

    int base_x = int(dispatch_thread_id.x) * 2;
    int base_y = int(dispatch_thread_id.y) * 2;
    int source_max_x = int(source_width) - 1;
    int source_max_y = int(source_height) - 1;

    int start_x = (source_width & 1u) != 0u ? max(0, base_x - 1) : base_x;
    int end_x = min(source_max_x, base_x + 1);
    int start_y = (source_height & 1u) != 0u ? max(0, base_y - 1) : base_y;
    int end_y = min(source_max_y, base_y + 1);

    float max_depth = 0.0;
    for (int source_y = start_y; source_y <= end_y; source_y++) {
        for (int source_x = start_x; source_x <= end_x; source_x++) {
            float sample_depth = hiz_read_mip(source_mip, int2(source_x, source_y));
            max_depth = max(max_depth, sample_depth);
        }
    }

    hiz_write_mip(destination_mip, int2(dispatch_thread_id.xy), max_depth);
}
