import common;
#include "./lib/FastNoiseLite.slang"

static const uint BIOME_FLAG_ALLOW_PLANTS = 1u;

uint wang_hash(uint value) {
    value = (value ^ 61u) ^ (value >> 16);
    value = value + (value << 3);
    value = value ^ (value >> 4);
    value = value * 0x27d4eb2du;
    value = value ^ (value >> 15);
    return value;
}

bool plant_spawns(int world_x, int world_z) {
    uint hash_value = wang_hash(wang_hash(uint(world_x)) ^ uint(world_z));
    return hash_value % 1000u < 100u;
}

uint biome_seed_warp_x(uint seed)       { return seed ^ 0x9E3779B9u; }
uint biome_seed_warp_z(uint seed)       { return seed ^ 0x85EBCA6Bu; }
uint biome_seed_temperature(uint seed)  { return seed + 101u; }
uint biome_seed_humidity(uint seed)     { return seed + 202u; }
uint biome_seed_layer(uint seed, uint biome_index, uint layer_index) {
    return seed ^ ((biome_index + 1u) * 0x27D4EB2Du) ^ ((layer_index + 1u) * 0x165667B1u);
}

float smoothstep_transition(float threshold, float distance_delta) {
    float t = clamp((distance_delta - threshold) / (0.0 - threshold), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

int biome_noise_type(uint noise_type) {
    switch (noise_type) {
    case 1u:  return FNL_NOISE_PERLIN;
    case 2u:  return FNL_NOISE_CELLULAR;
    default:  return FNL_NOISE_OPENSIMPLEX2;
    }
}

float biome_height(BiomeDefinition definition, uint biome_index, uint seed, float2 sample_position) {
    float height = definition.altura_base;
    for (uint layer_offset = 0; layer_offset < definition.layer_count; layer_offset++) {
        uint global_layer_index = definition.layer_start + layer_offset;
        BiomeNoiseLayer layer = biome_noise_layers[global_layer_index];
        fnl_state noise_state = fnlCreateState(int(biome_seed_layer(seed, biome_index, global_layer_index)));
        noise_state.noise_type = biome_noise_type(layer.tipo);
        noise_state.frequency = layer.frequencia;
        noise_state.octaves = int(layer.oitavas);
        float noise_value = fnlGetNoise2D(noise_state, sample_position.x, sample_position.y) * layer.amplitude;
        height += (layer.operacao == 1u) ? -noise_value : noise_value;
    }
    return height;
}

void worldgen_column(int world_x, int world_z, out uint out_height, out uint out_biome_index) {
    BiomeGlobals globals = biome_globals[0];

    float2 sample_position = float2(float(world_x), float(world_z)) + globals.offset_mundial;

    fnl_state warp_x = fnlCreateState(int(biome_seed_warp_x(globals.semente)));
    warp_x.noise_type = FNL_NOISE_OPENSIMPLEX2;
    fnl_state warp_z = fnlCreateState(int(biome_seed_warp_z(globals.semente)));
    warp_z.noise_type = FNL_NOISE_OPENSIMPLEX2;
    sample_position += float2(fnlGetNoise2D(warp_x, sample_position.x, sample_position.y),
                              fnlGetNoise2D(warp_z, sample_position.x, sample_position.y)) * globals.forca_distorcao;

    fnl_state temperature_noise = fnlCreateState(int(biome_seed_temperature(globals.semente)));
    temperature_noise.noise_type = FNL_NOISE_OPENSIMPLEX2;
    temperature_noise.frequency = globals.frequencia_temperatura;
    fnl_state humidity_noise = fnlCreateState(int(biome_seed_humidity(globals.semente)));
    humidity_noise.noise_type = FNL_NOISE_OPENSIMPLEX2;
    humidity_noise.frequency = globals.frequencia_umidade;
    float2 climate = float2(fnlGetNoise2D(temperature_noise, sample_position.x, sample_position.y),
                            fnlGetNoise2D(humidity_noise, sample_position.x, sample_position.y));

    uint primary_biome = 0u;
    float primary_distance = 1e30;
    for (uint biome_index = 0; biome_index < globals.num_biomas; biome_index++) {
        float distance_to_biome = distance(climate, biome_definitions[biome_index].centro_climatico);
        if (distance_to_biome < primary_distance) {
            primary_distance = distance_to_biome;
            primary_biome = biome_index;
        }
    }

    float height_accumulated = 0.0;
    float weight_accumulated = 0.0;
    for (uint biome_index = 0; biome_index < globals.num_biomas; biome_index++) {
        float blend_weight = smoothstep_transition(
            globals.limiar_transicao,
            distance(climate, biome_definitions[biome_index].centro_climatico) - primary_distance);
        if (blend_weight > 0.0) {
            height_accumulated += blend_weight * biome_height(biome_definitions[biome_index], biome_index, globals.semente, sample_position);
            weight_accumulated += blend_weight;
        }
    }
    float final_height = height_accumulated / weight_accumulated;

    out_height = uint(clamp(floor(final_height + 0.5), 1.0, 32767.0));
    out_biome_index = primary_biome;
}

uint worldgen_block_at(BiomeDefinition biome, uint height, int3 voxel_world_position) {
    uint block_id = 0;
    int subsurface_depth = int(min(biome.profundidade_subsuperficie, 65536u));
    int y = voxel_world_position.y;
    if (y > int(height)) {
        if (y == int(height) + 1
            && (biome.flags & BIOME_FLAG_ALLOW_PLANTS) != 0u
            && biome.plant_block_id != 0u
            && plant_spawns(voxel_world_position.x, voxel_world_position.z)) {
            block_id = biome.plant_block_id;
        }
    } else if (y <= int(height) - subsurface_depth) {
        block_id = biome.bloco_profundo;
    } else if (y < int(height)) {
        block_id = biome.bloco_subsuperficie;
    } else {
        block_id = biome.bloco_superficie;
    }
    return block_id;
}
