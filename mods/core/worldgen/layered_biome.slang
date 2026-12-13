import worldgen_api;

public struct CoreLayeredBiomeGen : IBiomeGenerator {
    public float sample_height(BiomeDefinition definition, uint biome_index, uint seed, float2 sample_position) {
       
        float height = definition.altura_base;
        for (uint layer_offset = 0; layer_offset < definition.layer_count; layer_offset++) {
            uint global_layer_index = definition.layer_start + layer_offset;
            BiomeNoiseLayer layer = biome_noise_layers[global_layer_index];
            float noise_value = worldgen_noise_2d(
                int(biome_seed_layer(seed, biome_index, global_layer_index)),
                biome_noise_type(layer.tipo),
                layer.frequencia,
                int(layer.oitavas),
                sample_position
            ) * layer.amplitude;
            height += (layer.operacao == 1u) ? -noise_value : noise_value;
        }
        return height;
    }

    public uint sample_block(BiomeDefinition definition, ColumnSample column, int3 voxel_world_position, uint seed) {
        uint block_id = 0u;
        uint column_height = column.height;
        int subsurface_depth = int(min(definition.profundidade_subsuperficie, 65536u));
        int y = voxel_world_position.y;
        if (y > int(column_height)) {
            if (y == int(column_height) + 1
                && (definition.flags & BIOME_FLAG_ALLOW_PLANTS) != 0u
                && definition.plant_block_id != 0u
                && plant_spawns(voxel_world_position.x, voxel_world_position.z)) {
                block_id = definition.plant_block_id;
            }
        } else if (y <= int(column_height) - subsurface_depth) {
            block_id = definition.bloco_profundo;
        } else if (column.slope > biome_globals[0].cliff_slope_threshold) {
            block_id = definition.bloco_profundo;
        } else if (y < int(column_height)) {
            block_id = definition.bloco_subsuperficie;
        } else {
            block_id = definition.bloco_superficie;
        }
        return block_id;
    }
};
