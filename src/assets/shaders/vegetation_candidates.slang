import common;
import worldgen_api;

static const int VEGETATION_TILE_SIZE = 32;
static const uint VEGETATION_TILE_COLUMNS = 1024u;
static const uint VEGETATION_HEIGHT_SIDE = 34u;
static const uint VEGETATION_HEIGHT_COUNT = 1156u;
static const uint VEGETATION_WET_SIDE = 24u;
static const uint VEGETATION_WET_COUNT = 576u;
static const int VEGETATION_WET_MARGIN = 32;
static const int VEGETATION_WET_REACH = 9;
static const uint VEGETATION_THREAD_COUNT = 64u;
static const float VEGETATION_WATER_DISTANCE_LIMIT = 32.0;

// bit 0 = usa clima | bit 1 = usa distancia da agua | bit 2 = usa grupos
static const uint VEGETATION_FLAG_CLIMATE = 1u;
static const uint VEGETATION_FLAG_WATER = 2u;
static const uint VEGETATION_FLAG_GROUP = 4u;

static const uint VEGETATION_DENSITY_SALT = 0x5EED0001u;
static const uint VEGETATION_GROUP_SALT = 0x5EED0002u;
static const uint VEGETATION_EDGE_SALT = 0x5EED0003u;
static const int VEGETATION_GROUP_EDGE_LATTICE = 4;
static const float VEGETATION_GROUP_EDGE_STRENGTH = 0.35;
static const float VEGETATION_HASH_UNIT = 1.0 / 16777216.0;

groupshared uint shared_columns[VEGETATION_HEIGHT_COUNT];
groupshared uint shared_wet_texels[VEGETATION_WET_COUNT];
groupshared uint shared_wet_count;

int vegetation_floor_div(int value, int divisor) {
    int quotient = value / divisor;
    return (quotient * divisor > value) ? quotient - 1 : quotient;
}

float vegetation_hash_unit(uint hash) {
    return float(hash >> 8u) * VEGETATION_HASH_UNIT;
}

uint vegetation_position_hash(uint seed, uint salt, int2 position) {
    return wang_hash(wang_hash(wang_hash(seed ^ salt) ^ uint(position.x)) ^ uint(position.y));
}

float vegetation_value_noise(uint seed, int2 position) {
    int2 cell = int2(
        vegetation_floor_div(position.x, VEGETATION_GROUP_EDGE_LATTICE),
        vegetation_floor_div(position.y, VEGETATION_GROUP_EDGE_LATTICE)
    );
    float2 fraction = float2(position - cell * VEGETATION_GROUP_EDGE_LATTICE) / float(VEGETATION_GROUP_EDGE_LATTICE);
    float2 blend = fraction * fraction * (3.0 - 2.0 * fraction);
    float corner00 = vegetation_hash_unit(vegetation_position_hash(seed, VEGETATION_EDGE_SALT, cell));
    float corner10 = vegetation_hash_unit(vegetation_position_hash(seed, VEGETATION_EDGE_SALT, cell + int2(1, 0)));
    float corner01 = vegetation_hash_unit(vegetation_position_hash(seed, VEGETATION_EDGE_SALT, cell + int2(0, 1)));
    float corner11 = vegetation_hash_unit(vegetation_position_hash(seed, VEGETATION_EDGE_SALT, cell + int2(1, 1)));
    float near_edge = corner00 + (corner10 - corner00) * blend.x;
    float far_edge = corner01 + (corner11 - corner01) * blend.x;
    return near_edge + (far_edge - near_edge) * blend.y;
}

float vegetation_group_factor(VegetationSiteRule rule, uint seed, int2 position) {
    if ((rule.flags & VEGETATION_FLAG_GROUP) == 0u) {
        return 1.0;
    }
    uint group_seed = seed ^ VEGETATION_GROUP_SALT ^ rule.identity_hash;
    float edge = vegetation_value_noise(group_seed, position) * VEGETATION_GROUP_EDGE_STRENGTH;
    int2 cell = int2(
        vegetation_floor_div(position.x, rule.group_distance),
        vegetation_floor_div(position.y, rule.group_distance)
    );
    float strongest = 0.0;
    for (int offset_z = -1; offset_z <= 1; offset_z++) {
        for (int offset_x = -1; offset_x <= 1; offset_x++) {
            int2 group_cell = cell + int2(offset_x, offset_z);
            uint center_hash = vegetation_position_hash(group_seed, VEGETATION_GROUP_SALT, group_cell);
            uint size_hash = wang_hash(center_hash);
            uint distance = uint(rule.group_distance);
            int2 center = group_cell * rule.group_distance
                + int2(int(center_hash % distance), int((center_hash >> 16u) % distance));
            int2 delta = position - center;
            float center_distance = sqrt(float(delta.x * delta.x + delta.y * delta.y));
            float radius = rule.group_radius * (0.6 + 0.4 * vegetation_hash_unit(size_hash));
            float depth = clamp((1.0 - center_distance / radius - edge) * 2.0, 0.0, 1.0);
            strongest = max(strongest, depth * depth * (3.0 - 2.0 * depth));
        }
    }
    return rule.group_outside + (1.0 - rule.group_outside) * strongest;
}

float2 vegetation_climate(int2 position) {
    BiomeGlobals globals = biome_globals[0];
    float2 raw_position = float2(position) + globals.offset_mundial;
    float2 warp = float2(0.0, 0.0);
    for (uint axis = 0u; axis < 2u; axis++) {
        uint warp_seed = (axis == 0u) ? biome_seed_warp_x(globals.semente) : biome_seed_warp_z(globals.semente);
        warp[axis] = worldgen_noise_2d_default(int(warp_seed), WORLDGEN_NOISE_OPENSIMPLEX2, raw_position);
    }
    float2 warped_position = raw_position + globals.forca_distorcao * warp;
    GraphEvalContext context;
    context.raw_x = raw_position.x;
    context.raw_z = raw_position.y;
    context.warped_x = warped_position.x;
    context.warped_z = warped_position.y;
    context.base_height = 0.0;
    context.eroded_height = 0.0;
    context.temperature = 0.0;
    context.humidity = 0.0;
    uint graph_ids[4] = {
        globals.terrain_graph_id,
        globals.erosion_graph_id,
        globals.temperature_graph_id,
        globals.humidity_graph_id
    };
    for (uint stage = 0u; stage < 4u; stage++) {
        float value = (stage == 1u) ? context.base_height : 0.0;
        if (graph_ids[stage] != NOISE_GRAPH_INVALID_ID) {
            value = eval_graph_value(graph_ids[stage], globals.semente, context);
        } else if (stage >= 2u) {
            value = worldgen_noise_2d_freq(
                int((stage == 2u) ? biome_seed_temperature(globals.semente) : biome_seed_humidity(globals.semente)),
                WORLDGEN_NOISE_OPENSIMPLEX2,
                (stage == 2u) ? globals.frequencia_temperatura : globals.frequencia_umidade,
                warped_position
            );
        }
        switch (stage) {
        case 0u:
            context.base_height = value;
            break;
        case 1u:
            context.eroded_height = value;
            break;
        case 2u:
            float altitude = max(context.eroded_height * globals.height_scale / max(globals.height_scale, 1.0), 0.0);
            context.temperature = value - altitude * globals.lapse_rate;
            break;
        default:
            context.humidity = value;
            break;
        }
    }
    return float2(context.temperature, context.humidity);
}

uint vegetation_water_kind(HydroTileSample sample) {
    return (sample.packed_flow_meta >> 16u) & 3u;
}

int vegetation_water_surface(HydroTileSample sample) {
    return int(sample.packed_heights) >> 16;
}

bool vegetation_is_submerged(int2 position, int height) {
    HydroTileSample exact;
    if (sample_hydrology_tile(position.x, position.y, exact) && vegetation_water_kind(exact) != 0u) {
        return vegetation_water_surface(exact) > height;
    }
    float2 texel = (float2(position) + 0.5) * 0.25 - 0.5;
    int2 base_texel = int2(floor(texel));
    float2 blend = frac(texel);
    float wet_weight = 0.0;
    float best_weight = 0.0;
    int surface = 0;
    for (int offset_z = 0; offset_z <= 1; offset_z++) {
        for (int offset_x = 0; offset_x <= 1; offset_x++) {
            HydroTileSample sample;
            int2 center = (base_texel + int2(offset_x, offset_z)) * 4 + 2;
            if (!sample_hydrology_tile(center.x, center.y, sample) || vegetation_water_kind(sample) == 0u) {
                continue;
            }
            float weight = ((offset_x == 0) ? (1.0 - blend.x) : blend.x)
                * ((offset_z == 0) ? (1.0 - blend.y) : blend.y);
            wet_weight += weight;
            if (weight > best_weight) {
                best_weight = weight;
                surface = vegetation_water_surface(sample);
            }
        }
    }
    return wet_weight >= 0.55 && surface > height;
}

float vegetation_water_distance(int2 local_position) {
    if (shared_wet_count == 0u) {
        return VEGETATION_WATER_DISTANCE_LIMIT;
    }
    float2 center = float2(local_position + VEGETATION_WET_MARGIN) + 0.5;
    int2 center_texel = int2(center * 0.25);
    int2 first = max(center_texel - VEGETATION_WET_REACH, int2(0, 0));
    int2 last = min(center_texel + VEGETATION_WET_REACH, int2(int(VEGETATION_WET_SIDE) - 1, int(VEGETATION_WET_SIDE) - 1));
    float nearest_squared = VEGETATION_WATER_DISTANCE_LIMIT * VEGETATION_WATER_DISTANCE_LIMIT;
    for (int texel_z = first.y; texel_z <= last.y; texel_z++) {
        for (int texel_x = first.x; texel_x <= last.x; texel_x++) {
            if (shared_wet_texels[uint(texel_x) + uint(texel_z) * VEGETATION_WET_SIDE] == 0u) {
                continue;
            }
            float2 texel_center = float2(float(texel_x), float(texel_z)) * 4.0 + 2.0;
            float2 gap = max(abs(center - texel_center) - 2.0, float2(0.0, 0.0));
            nearest_squared = min(nearest_squared, dot(gap, gap));
        }
    }
    return sqrt(nearest_squared);
}

bool vegetation_accepts(
    VegetationSiteRule rule,
    uint* soil_blocks,
    uint seed,
    int2 position,
    int height,
    uint surface_block,
    float slope,
    float2 climate,
    float water_distance
) {
    if (height < rule.altitude_min || height > rule.altitude_max
        || slope < rule.slope_min || slope > rule.slope_max
        || climate.x < rule.temperature_min || climate.x > rule.temperature_max
        || climate.y < rule.humidity_min || climate.y > rule.humidity_max
        || water_distance < rule.water_distance_min || water_distance > rule.water_distance_max) {
        return false;
    }
    if (rule.soil_count > 0u) {
        bool matches_soil = false;
        for (uint soil_index = 0u; soil_index < rule.soil_count; soil_index++) {
            if (soil_blocks[rule.soil_first + soil_index] == surface_block) {
                matches_soil = true;
                break;
            }
        }
        if (!matches_soil) {
            return false;
        }
    }
    float draw = vegetation_hash_unit(
        vegetation_position_hash(seed ^ VEGETATION_DENSITY_SALT, rule.identity_hash, position)
    );
    return draw < rule.density && draw < rule.density * vegetation_group_factor(rule, seed, position);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void vegetation_candidates(uint3 group_id : SV_GroupID, uint3 local_id : SV_GroupThreadID) {
    VegetationGlobals vegetation = vegetation_globals[push_constants.batch_job_offset];
    if (group_id.x >= vegetation.tile_count) {
        return;
    }
    int2* requests = (int2*)vegetation.request_address;
    int2 origin = requests[group_id.x] * VEGETATION_TILE_SIZE;

    for (uint index = local_id.x; index < VEGETATION_HEIGHT_COUNT; index += VEGETATION_THREAD_COUNT) {
        int2 position = origin + int2(int(index % VEGETATION_HEIGHT_SIDE), int(index / VEGETATION_HEIGHT_SIDE)) - 1;
        uint height;
        uint biome_index;
        worldgen_column(position.x, position.y, height, biome_index);
        height = apply_hydrology_carve(position.x, position.y, height);
        shared_columns[index] = (height & 0xFFFFu) | (biome_index << 16u);
    }
    if (local_id.x == 0u) {
        shared_wet_count = 0u;
    }
    GroupMemoryBarrierWithGroupSync();

    if ((vegetation.flags & VEGETATION_FLAG_WATER) != 0u) {
        for (uint index = local_id.x; index < VEGETATION_WET_COUNT; index += VEGETATION_THREAD_COUNT) {
            int2 center = origin - VEGETATION_WET_MARGIN
                + int2(int(index % VEGETATION_WET_SIDE), int(index / VEGETATION_WET_SIDE)) * 4 + 2;
            HydroTileSample sample;
            bool is_wet = sample_hydrology_tile(center.x, center.y, sample) && vegetation_water_kind(sample) != 0u;
            shared_wet_texels[index] = is_wet ? 1u : 0u;
            if (is_wet) {
                InterlockedAdd(shared_wet_count, 1u);
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();

    uint* results = (uint*)vegetation.result_address;
    VegetationSiteRule* rules = (VegetationSiteRule*)vegetation.rules_address;
    uint2* biome_ranges = (uint2*)vegetation.biome_ranges_address;
    uint* biome_members = (uint*)vegetation.biome_members_address;
    uint* soil_blocks = (uint*)vegetation.soil_address;
    uint seed = biome_globals[0].semente;

    for (uint column_index = local_id.x; column_index < VEGETATION_TILE_COLUMNS; column_index += VEGETATION_THREAD_COUNT) {
        int2 local_position = int2(int(column_index & 31u), int(column_index >> 5u));
        int2 position = origin + local_position;
        uint center_index = uint(local_position.x) + 1u + (uint(local_position.y) + 1u) * VEGETATION_HEIGHT_SIDE;
        uint packed_column = shared_columns[center_index];
        uint biome_index = packed_column >> 16u;
        uint2 members = biome_ranges[biome_index];
        // bit i = especie i da lista do bioma quer nascer na coluna
        uint2 candidate_mask = uint2(0u, 0u);

        if (members.y > 0u) {
            int height = int(packed_column & 0xFFFFu);
            float slope = 0.5 * length(float2(
                float(shared_columns[center_index + 1u] & 0xFFFFu)
                    - float(shared_columns[center_index - 1u] & 0xFFFFu),
                float(shared_columns[center_index + VEGETATION_HEIGHT_SIDE] & 0xFFFFu)
                    - float(shared_columns[center_index - VEGETATION_HEIGHT_SIDE] & 0xFFFFu)
            ));
            if (!vegetation_is_submerged(position, height)) {
                ColumnSample column;
                column.height = uint(height);
                column.biome_index = biome_index;
                column.raw_height = float(height);
                column.slope = slope;
                uint surface_block = worldgen_block_at(
                    biome_definitions[biome_index],
                    column,
                    int3(position.x, height, position.y)
                );
                float2 climate = ((vegetation.flags & VEGETATION_FLAG_CLIMATE) != 0u)
                    ? vegetation_climate(position)
                    : float2(0.0, 0.0);
                float water_distance = ((vegetation.flags & VEGETATION_FLAG_WATER) != 0u)
                    ? vegetation_water_distance(local_position)
                    : VEGETATION_WATER_DISTANCE_LIMIT;
                for (uint member = 0u; member < members.y; member++) {
                    VegetationSiteRule rule = rules[biome_members[members.x + member]];
                    if (vegetation_accepts(
                        rule, soil_blocks, seed, position, height, surface_block, slope, climate, water_distance
                    )) {
                        candidate_mask[member >> 5u] |= 1u << (member & 31u);
                    }
                }
            }
        }

        uint result_index = (group_id.x * VEGETATION_TILE_COLUMNS + column_index) * 3u;
        results[result_index] = packed_column;
        results[result_index + 1u] = candidate_mask.x;
        results[result_index + 2u] = candidate_mask.y;
    }
}
