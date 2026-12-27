import worldgen_api;

public struct CoreClimatePipeline : IWorldPipeline {
    public void evaluate_column(int world_x, int world_z, out uint out_height, out uint out_biome_index) {
        BiomeGlobals globals = biome_globals[0];

        float2 sample_position = float2(float(world_x), float(world_z)) + globals.offset_mundial;

        sample_position += float2(
            worldgen_noise_2d_default(int(biome_seed_warp_x(globals.semente)), WORLDGEN_NOISE_OPENSIMPLEX2, sample_position),
            worldgen_noise_2d_default(int(biome_seed_warp_z(globals.semente)), WORLDGEN_NOISE_OPENSIMPLEX2, sample_position)
        ) * globals.forca_distorcao;

        float2 climate = float2(
            worldgen_noise_2d_freq(int(biome_seed_temperature(globals.semente)), WORLDGEN_NOISE_OPENSIMPLEX2, globals.frequencia_temperatura, sample_position),
            worldgen_noise_2d_freq(int(biome_seed_humidity(globals.semente)), WORLDGEN_NOISE_OPENSIMPLEX2, globals.frequencia_umidade, sample_position)
        );

        uint primary_biome = 0u;
        float primary_distance = 1e30;
        for (uint biome_index = 0u; biome_index < globals.num_biomas; biome_index++) {
            float distance_to_biome = distance(climate, biome_definitions[biome_index].centro_climatico);
            if (distance_to_biome < primary_distance) {
                primary_distance = distance_to_biome;
                primary_biome = biome_index;
            }
        }

        float height_accumulated = 0.0;
        float weight_accumulated = 0.0;
        for (uint biome_index = 0u; biome_index < globals.num_biomas; biome_index++) {
            float blend_weight = smoothstep_transition(
                globals.limiar_transicao,
                distance(climate, biome_definitions[biome_index].centro_climatico) - primary_distance
            );
            if (blend_weight > 0.0) {
                BiomeDefinition definition = biome_definitions[biome_index];
                IBiomeGenerator generator = resolve_biome_generator(definition.generator_type_id);
                height_accumulated += blend_weight * generator.sample_height(
                    definition,
                    biome_index,
                    globals.semente,
                    sample_position
                );
                weight_accumulated += blend_weight;
            }
        }
        float final_height = height_accumulated / weight_accumulated;

        out_height = uint(clamp(floor(final_height + 0.5), 1.0, 32767.0));
        out_biome_index = primary_biome;
    }

    public uint evaluate_block(BiomeDefinition biome, ColumnSample column, int3 voxel_world_position) {
        if (cave_carves(column, voxel_world_position)) {
            return 0u;
        }
        BiomeGlobals globals = biome_globals[0];
        IBiomeGenerator generator = resolve_biome_generator(biome.generator_type_id);
        return generator.sample_block(biome, column, voxel_world_position, globals.semente);
    }
};
