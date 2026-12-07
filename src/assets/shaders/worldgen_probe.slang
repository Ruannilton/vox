import common;
import worldgen_api;

[shader("compute")]
[numthreads(64, 1, 1)]
void probe_worldgen_columns(uint3 thread_id : SV_DispatchThreadID) {
    WorldgenProbeGlobals probe = worldgen_probe_globals[0];
    if (thread_id.x >= probe.count) {
        return;
    }
    int2* requests = (int2*)probe.request_address;
    uint2* results = (uint2*)probe.result_address;
    int2 column_xz = requests[thread_id.x];
    uint height;
    uint biome_index;
    worldgen_column(column_xz.x, column_xz.y, height, biome_index);
    results[thread_id.x] = uint2(height, biome_index);
}
