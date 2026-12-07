__exported import common;
#include "./lib/FastNoiseLite.slang"

public static const uint BIOME_FLAG_ALLOW_PLANTS = 1u;

public uint wang_hash(uint value) {
    value = (value ^ 61u) ^ (value >> 16);
    value = value + (value << 3);
    value = value ^ (value >> 4);
    value = value * 0x27d4eb2du;
    value = value ^ (value >> 15);
    return value;
}

public bool plant_spawns(int world_x, int world_z) {
    uint hash_value = wang_hash(wang_hash(uint(world_x)) ^ uint(world_z));
    return hash_value % 1000u < 100u;
}

public uint biome_seed_warp_x(uint seed)       { return seed ^ 0x9E3779B9u; }
public uint biome_seed_warp_z(uint seed)       { return seed ^ 0x85EBCA6Bu; }
public uint biome_seed_temperature(uint seed)  { return seed + 101u; }
public uint biome_seed_humidity(uint seed)     { return seed + 202u; }
public uint biome_seed_layer(uint seed, uint biome_index, uint layer_index) {
    return seed ^ ((biome_index + 1u) * 0x27D4EB2Du) ^ ((layer_index + 1u) * 0x165667B1u);
}

public float smoothstep_transition(float threshold, float distance_delta) {
    float t = clamp((distance_delta - threshold) / (0.0 - threshold), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

public int biome_noise_type(uint noise_type) {
    switch (noise_type) {
    case 1u:  return FNL_NOISE_PERLIN;
    case 2u:  return FNL_NOISE_CELLULAR;
    default:  return FNL_NOISE_OPENSIMPLEX2;
    }
}

public static const int WORLDGEN_NOISE_OPENSIMPLEX2 = FNL_NOISE_OPENSIMPLEX2;
public static const int WORLDGEN_NOISE_PERLIN = FNL_NOISE_PERLIN;
public static const int WORLDGEN_NOISE_CELLULAR = FNL_NOISE_CELLULAR;

public float worldgen_noise_2d(int seed, int noise_type, float frequency, int octaves, float2 position) {
    fnl_state noise_state = fnlCreateState(seed);
    noise_state.noise_type = noise_type;
    noise_state.frequency = frequency;
    noise_state.octaves = octaves;
    return fnlGetNoise2D(noise_state, position.x, position.y);
}

public float worldgen_noise_2d_default(int seed, int noise_type, float2 position) {
    fnl_state noise_state = fnlCreateState(seed);
    noise_state.noise_type = noise_type;
    return fnlGetNoise2D(noise_state, position.x, position.y);
}

public float worldgen_noise_2d_freq(int seed, int noise_type, float frequency, float2 position) {
    fnl_state noise_state = fnlCreateState(seed);
    noise_state.noise_type = noise_type;
    noise_state.frequency = frequency;
    return fnlGetNoise2D(noise_state, position.x, position.y);
}

[anyValueSize(16)]
public interface IBiomeGenerator {
    float sample_height(BiomeDefinition definition, uint biome_index, uint seed, float2 sample_position);
    uint sample_block(BiomeDefinition definition, uint column_height, int3 voxel_world_position, uint seed);
};

public interface IWorldPipeline {
    void evaluate_column(int world_x, int world_z, out uint out_height, out uint out_biome_index);
    uint evaluate_block(BiomeDefinition biome, uint column_height, int3 voxel_world_position);
};

extern struct ActiveWorldPipeline : IWorldPipeline;
extern static const bool HAS_DYNAMIC_BIOME_DISPATCH;
extern struct SingleBiomeGenerator : IBiomeGenerator;

public IBiomeGenerator resolve_biome_generator(uint generator_type_id) {
    if (!HAS_DYNAMIC_BIOME_DISPATCH) {
        SingleBiomeGenerator single_generator;
        return single_generator;
    }
    uint4 empty_payload = uint4(0u, 0u, 0u, 0u);
    return createDynamicObject<IBiomeGenerator, uint4>(generator_type_id, empty_payload);
}

public void worldgen_column(int world_x, int world_z, out uint out_height, out uint out_biome_index) {
    ActiveWorldPipeline pipeline;
    pipeline.evaluate_column(world_x, world_z, out_height, out_biome_index);
}

public uint worldgen_block_at(BiomeDefinition biome, uint height, int3 voxel_world_position) {
    ActiveWorldPipeline pipeline;
    return pipeline.evaluate_block(biome, height, voxel_world_position);
}
