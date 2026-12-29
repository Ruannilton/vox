import worldgen_api;

public struct CoreTopographicPipeline : IWorldPipeline {
    public void evaluate_column(int world_x, int world_z, out uint out_height, out uint out_biome_index) {
        BiomeGlobals globals = biome_globals[0];
        if (globals.num_biomas == 0u) {
            out_height = 1u;
            out_biome_index = 0u;
            return;
        }

        float raw_x = float(world_x) + globals.offset_mundial.x;
        float raw_z = float(world_z) + globals.offset_mundial.y;

        float2 raw_position = float2(raw_x, raw_z);
        float warped_x = raw_x + worldgen_noise_2d_default(
            int(biome_seed_warp_x(globals.semente)),
            WORLDGEN_NOISE_OPENSIMPLEX2,
            raw_position
        ) * globals.forca_distorcao;
        float warped_z = raw_z + worldgen_noise_2d_default(
            int(biome_seed_warp_z(globals.semente)),
            WORLDGEN_NOISE_OPENSIMPLEX2,
            raw_position
        ) * globals.forca_distorcao;

        GraphEvalContext ctx;
        ctx.raw_x = raw_x;
        ctx.raw_z = raw_z;
        ctx.warped_x = warped_x;
        ctx.warped_z = warped_z;
        ctx.base_height = 0.0;
        ctx.eroded_height = 0.0;
        ctx.temperature = 0.0;
        ctx.humidity = 0.0;
        ctx.world_y = 0.0;
        ctx.depth = 0.0;
        ctx.column_height = 0.0;

        float base_height = (globals.terrain_graph_id != NOISE_GRAPH_INVALID_ID)
            ? eval_graph_value(globals.terrain_graph_id, globals.semente, ctx)
            : 0.0;
        ctx.base_height = base_height;

        float eroded_height = (globals.erosion_graph_id != NOISE_GRAPH_INVALID_ID)
            ? eval_graph_value(globals.erosion_graph_id, globals.semente, ctx)
            : base_height;
        ctx.eroded_height = eroded_height;

        float raw_height = globals.sea_level + eroded_height * globals.height_scale;
        float signed_altitude = (raw_height - globals.sea_level) / max(globals.height_scale, 1.0);
        float positive_altitude = max(signed_altitude, 0.0);

        float2 warped_position = float2(warped_x, warped_z);
        float temperature = (globals.temperature_graph_id != NOISE_GRAPH_INVALID_ID)
            ? eval_graph_value(globals.temperature_graph_id, globals.semente, ctx)
            : worldgen_noise_2d_freq(
                int(biome_seed_temperature(globals.semente)),
                WORLDGEN_NOISE_OPENSIMPLEX2,
                globals.frequencia_temperatura,
                warped_position
            );
        temperature -= positive_altitude * globals.lapse_rate;
        ctx.temperature = temperature;

        float humidity = (globals.humidity_graph_id != NOISE_GRAPH_INVALID_ID)
            ? eval_graph_value(globals.humidity_graph_id, globals.semente, ctx)
            : worldgen_noise_2d_freq(
                int(biome_seed_humidity(globals.semente)),
                WORLDGEN_NOISE_OPENSIMPLEX2,
                globals.frequencia_umidade,
                warped_position
            );
        ctx.humidity = humidity;

        bool is_submerged = raw_height < globals.sea_level;
        bool has_domain_biome = false;
        for (uint biome_index = 0u; biome_index < globals.num_biomas; biome_index++) {
            BiomeDefinition biome = biome_definitions[biome_index];
            bool matches_domain = is_submerged ? (biome.altura_ideal < 0.0) : (biome.altura_ideal >= 0.0);
            if (matches_domain) {
                has_domain_biome = true;
                break;
            }
        }

        uint primary_biome = 0u;
        float best_distance_sq = 1e30;
        for (uint biome_index = 0u; biome_index < globals.num_biomas; biome_index++) {
            BiomeDefinition biome = biome_definitions[biome_index];
            if (has_domain_biome) {
                bool matches_domain = is_submerged ? (biome.altura_ideal < 0.0) : (biome.altura_ideal >= 0.0);
                if (!matches_domain) {
                    continue;
                }
            }
            float delta_temperature = ctx.temperature - biome.centro_climatico.x;
            float delta_humidity = ctx.humidity - biome.centro_climatico.y;
            float delta_altitude = signed_altitude - biome.altura_ideal;
            float weighted_altitude = delta_altitude * biome.peso_altura;
            float distance_sq = delta_temperature * delta_temperature
                + delta_humidity * delta_humidity
                + weighted_altitude * weighted_altitude;
            if (distance_sq < best_distance_sq) {
                best_distance_sq = distance_sq;
                primary_biome = biome_index;
            }
        }

        float best_distance = sqrt(best_distance_sq);
        float micro_accum = 0.0;
        float micro_weight = 0.0;
        for (uint biome_index = 0u; biome_index < globals.num_biomas; biome_index++) {
            BiomeDefinition biome = biome_definitions[biome_index];
            if (has_domain_biome) {
                bool matches_domain = is_submerged ? (biome.altura_ideal < 0.0) : (biome.altura_ideal >= 0.0);
                if (!matches_domain) {
                    continue;
                }
            }
            float delta_temperature = ctx.temperature - biome.centro_climatico.x;
            float delta_humidity = ctx.humidity - biome.centro_climatico.y;
            float delta_altitude = signed_altitude - biome.altura_ideal;
            float weighted_altitude = delta_altitude * biome.peso_altura;
            float dist = sqrt(
                delta_temperature * delta_temperature
                + delta_humidity * delta_humidity
                + weighted_altitude * weighted_altitude
            );
            float blend_weight = smoothstep_transition(globals.limiar_transicao, dist - best_distance);
            if (blend_weight > 0.0) {
                IBiomeGenerator generator = resolve_biome_generator(biome.generator_type_id);
                float micro_delta = generator.sample_height(
                    biome,
                    biome_index,
                    globals.semente,
                    warped_position
                ) - biome.altura_base;
                micro_accum += blend_weight * micro_delta;
                micro_weight += blend_weight;
            }
        }
        float micro_offset = (micro_weight > 0.0) ? (micro_accum / micro_weight) : 0.0;
        float land_t = clamp((raw_height - (globals.sea_level - 8.0)) / 12.0, 0.0, 1.0);
        float land_mask = land_t * land_t * (3.0 - 2.0 * land_t);
        float max_world_height = max(globals.sea_level + globals.height_scale, 256.0);
        float final_height = clamp(raw_height + micro_offset * land_mask, 0.0, max_world_height);

        out_height = uint(clamp(floor(final_height + 0.5), 0.0, max_world_height));
        out_biome_index = primary_biome;
    }

    public uint evaluate_block(BiomeDefinition biome, ColumnSample column, int3 voxel_world_position) {
        if (cave_carves(column, voxel_world_position)) {
            return 0u;
        }
        BiomeGlobals globals = biome_globals[0];
        UndergroundGlobals ug = underground_globals[0];
        if (column.underground_biome_entry != UNDERGROUND_BIOME_NONE
            && ug.underground_biomes_address != 0ull
            && voxel_world_position.y <= int(column.height) - int(min(biome.profundidade_subsuperficie, 65536u))) {
            UndergroundBiomeGpu ug_biome = ((UndergroundBiomeGpu*)ug.underground_biomes_address)[column.underground_biome_entry];
            if (ug_biome.deep_block != 0u) {
                return ug_biome.deep_block;
            }
        }
        if (voxel_world_position.y <= int(column.height) && column.slope > globals.cliff_slope_threshold) {
            return biome.bloco_profundo;
        }
        IBiomeGenerator generator = resolve_biome_generator(biome.generator_type_id);
        return generator.sample_block(biome, column, voxel_world_position, globals.semente);
    }
};
