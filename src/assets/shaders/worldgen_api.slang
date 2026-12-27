__exported import common;
#include "./lib/FastNoiseLite.slang"

public static const uint BIOME_FLAG_ALLOW_PLANTS = 1u;
public static const uint BIOME_FLAG_UNDERGROUND = 2u;

public static const float CAVE_TUNNEL_FREQUENCY = 0.0125;
public static const float CAVE_VERTICAL_STRETCH = 1.8;
public static const float CAVE_TUNNEL_WIDTH = 0.13;
public static const float CAVE_DEEP_WIDENING = 0.05;
public static const float CAVE_ENTRANCE_FREQUENCY = 0.008;
public static const float CAVE_ENTRANCE_START = 0.45;
public static const float CAVE_ENTRANCE_FULL = 0.65;
public static const int CAVE_MINIMUM_ROOF = 8;
public static const int CAVE_MAXIMUM_DEPTH = 160;
public static const int CAVE_WORLD_FLOOR = 4;
public static const int CAVE_SEA_MARGIN = 3;
public static const int CAVE_WATER_STEP = 4;
public static const int CAVE_WATER_STEPS = 2;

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

public static const int WORLDGEN_FRACTAL_NONE = FNL_FRACTAL_NONE;
public static const int WORLDGEN_FRACTAL_FBM = FNL_FRACTAL_FBM;
public static const int WORLDGEN_FRACTAL_RIDGED = FNL_FRACTAL_RIDGED;
public static const int WORLDGEN_FRACTAL_PINGPONG = FNL_FRACTAL_PINGPONG;

public static const uint NOISE_GRAPH_INVALID_ID = 0xFFFFFFFFu;
public static const uint NOISE_REG_NONE = 0xFFFFFFFFu;

public static const uint NOISE_OP_CONSTANT = 0u;
public static const uint NOISE_OP_CONTEXT_INPUT = 1u;
public static const uint NOISE_OP_NOISE_2D = 2u;
public static const uint NOISE_OP_MATH_UNARY = 3u;
public static const uint NOISE_OP_MATH_BINARY = 4u;
public static const uint NOISE_OP_INTERPOLATE = 5u;
public static const uint NOISE_OP_REMAP = 6u;
public static const uint NOISE_OP_DOMAIN_WARP = 7u;
public static const uint NOISE_OP_THRESHOLD_GATE = 8u;
public static const uint NOISE_OP_OUTPUT = 9u;
public static const uint NOISE_OP_SMOOTH_SELECT = 10u;
public static const uint NOISE_OP_CLAMP = 11u;
public static const uint NOISE_OP_TERRACE = 12u;

public struct ColumnSample {
    public uint  height;
    public uint  biome_index;
    public float raw_height;
    public float slope;
    public uint  allows_carving;
};

public struct GraphEvalContext {
    public float raw_x;
    public float raw_z;
    public float warped_x;
    public float warped_z;
    public float base_height;
    public float eroded_height;
    public float temperature;
    public float humidity;
};

public float worldgen_noise_2d(int seed, int noise_type, float frequency, int octaves, float2 position) {
    fnl_state noise_state = fnlCreateState(seed);
    noise_state.noise_type = noise_type;
    noise_state.frequency = frequency;
    noise_state.octaves = octaves;
    noise_state.fractal_type = octaves > 1 ? FNL_FRACTAL_FBM : FNL_FRACTAL_NONE;
    noise_state.lacunarity = 2.0;
    noise_state.gain = 0.5;
    return fnlGetNoise2D(noise_state, position.x, position.y);
}

public float worldgen_noise_2d_fractal(
    int seed,
    int noise_type,
    int fractal_type,
    float frequency,
    int octaves,
    float lacunarity,
    float gain,
    float2 position
) {
    fnl_state noise_state = fnlCreateState(seed);
    noise_state.noise_type = noise_type;
    noise_state.fractal_type = octaves > 1 ? fractal_type : FNL_FRACTAL_NONE;
    noise_state.frequency = frequency;
    noise_state.octaves = octaves;
    noise_state.lacunarity = lacunarity > 0.0 ? lacunarity : 2.0;
    noise_state.gain = gain > 0.0 ? gain : 0.5;
    return fnlGetNoise2D(noise_state, position.x, position.y);
}

int graph_fractal_type(uint fractal_type) {
    switch (fractal_type) {
    case 1u: return FNL_FRACTAL_FBM;
    case 2u: return FNL_FRACTAL_RIDGED;
    case 3u: return FNL_FRACTAL_PINGPONG;
    default: return FNL_FRACTAL_NONE;
    }
}

public float eval_graph_value(uint graph_id, uint seed, GraphEvalContext ctx) {
    BiomeGlobals globals = biome_globals[0];
    if (graph_id == NOISE_GRAPH_INVALID_ID
        || graph_id >= globals.num_graphs
        || globals.graph_headers_address == 0ull
        || globals.graph_ops_address == 0ull) {
        return 0.0;
    }

    NoiseGraphHeader* headers = (NoiseGraphHeader*)globals.graph_headers_address;
    NoiseNodeOp* ops = (NoiseNodeOp*)globals.graph_ops_address;
    NoiseGraphHeader header = headers[graph_id];
    if (header.op_count == 0u) {
        return header.default_value;
    }

    float regs[16];
    for (uint i = 0u; i < 16u; i++) {
        regs[i] = 0.0;
    }

    float output_value = header.default_value;
    uint graph_seed = seed ^ header.seed_salt;

    for (uint i = 0u; i < header.op_count; i++) {
        NoiseNodeOp op = ops[header.op_start + i];
        uint dst = min(op.dst_reg, 15u);
        float value = 0.0;

        if (op.kind == NOISE_OP_CONSTANT) {
            value = op.param0;
        } else if (op.kind == NOISE_OP_CONTEXT_INPUT) {
            switch (op.sub_op) {
            case 0u: value = ctx.raw_x; break;
            case 1u: value = ctx.raw_z; break;
            case 2u: value = ctx.warped_x; break;
            case 3u: value = ctx.warped_z; break;
            case 4u: value = ctx.base_height; break;
            case 5u: value = ctx.eroded_height; break;
            case 6u: value = ctx.temperature; break;
            case 7u: value = ctx.humidity; break;
            default: value = 0.0; break;
            }
        } else if (op.kind == NOISE_OP_NOISE_2D) {
            float sx = (op.src_a == NOISE_REG_NONE) ? ctx.warped_x : regs[min(op.src_a, 15u)];
            float sz = (op.src_b == NOISE_REG_NONE) ? ctx.warped_z : regs[min(op.src_b, 15u)];
            value = worldgen_noise_2d_fractal(
                int(graph_seed ^ op.seed_offset),
                biome_noise_type(op.noise_type),
                graph_fractal_type(op.sub_op),
                op.param0,
                int(max(op.octaves, 1u)),
                op.param1,
                op.param2,
                float2(sx, sz)
            );
        } else if (op.kind == NOISE_OP_MATH_UNARY) {
            float input = (op.src_a == NOISE_REG_NONE) ? 0.0 : regs[min(op.src_a, 15u)];
            switch (op.sub_op) {
            case 0u: value = abs(input); break;
            case 1u: value = -input; break;
            case 2u: value = floor(input); break;
            case 3u: value = ceil(input); break;
            case 4u: value = sqrt(max(input, 0.0)); break;
            case 5u: value = sin(input); break;
            case 6u: value = cos(input); break;
            case 7u: value = clamp(input, 0.0, 1.0); break;
            case 8u: value = input * input; break;
            case 9u: value = 1.0 - input; break;
            default: value = input; break;
            }
        } else if (op.kind == NOISE_OP_MATH_BINARY) {
            float lhs = (op.src_a == NOISE_REG_NONE) ? op.param0 : regs[min(op.src_a, 15u)];
            float rhs = (op.src_b == NOISE_REG_NONE) ? op.param1 : regs[min(op.src_b, 15u)];
            switch (op.sub_op) {
            case 0u: value = lhs + rhs; break;
            case 1u: value = lhs - rhs; break;
            case 2u: value = lhs * rhs; break;
            case 3u: value = abs(rhs) > 1e-6 ? (lhs / rhs) : 0.0; break;
            case 4u: value = min(lhs, rhs); break;
            case 5u: value = max(lhs, rhs); break;
            case 6u: value = pow(max(lhs, 0.0), rhs); break;
            default: value = lhs; break;
            }
        } else if (op.kind == NOISE_OP_INTERPOLATE) {
            float a = (op.src_a == NOISE_REG_NONE) ? op.param0 : regs[min(op.src_a, 15u)];
            float b = (op.src_b == NOISE_REG_NONE) ? op.param1 : regs[min(op.src_b, 15u)];
            float t = (op.src_c == NOISE_REG_NONE) ? op.param2 : regs[min(op.src_c, 15u)];
            if (op.sub_op == 1u) {
                float c = clamp(t, 0.0, 1.0);
                t = c * c * (3.0 - 2.0 * c);
            }
            value = a + (b - a) * t;
        } else if (op.kind == NOISE_OP_REMAP) {
            float input = (op.src_a == NOISE_REG_NONE) ? 0.0 : regs[min(op.src_a, 15u)];
            float span = op.param1 - op.param0;
            float t = abs(span) > 1e-6 ? ((input - op.param0) / span) : 0.0;
            if (op.extra0 != 0u) {
                t = clamp(t, 0.0, 1.0);
            }
            value = op.param2 + t * (op.param3 - op.param2);
        } else if (op.kind == NOISE_OP_DOMAIN_WARP) {
            float sx = (op.src_a == NOISE_REG_NONE) ? ctx.warped_x : regs[min(op.src_a, 15u)];
            float sz = (op.src_b == NOISE_REG_NONE) ? ctx.warped_z : regs[min(op.src_b, 15u)];
            float base_coord = (op.extra0 == 0u) ? sx : sz;
            float n = worldgen_noise_2d_fractal(
                int(graph_seed ^ op.seed_offset),
                biome_noise_type(op.noise_type),
                graph_fractal_type(op.sub_op),
                op.param0,
                int(max(op.octaves, 1u)),
                op.param2,
                op.param3,
                float2(sx, sz)
            );
            value = base_coord + n * op.param1;
        } else if (op.kind == NOISE_OP_THRESHOLD_GATE) {
            float cond_val = (op.src_a == NOISE_REG_NONE) ? 0.0 : regs[min(op.src_a, 15u)];
            float pass_val = (op.src_b == NOISE_REG_NONE) ? op.param1 : regs[min(op.src_b, 15u)];
            float fail_val = (op.src_c == NOISE_REG_NONE) ? op.param2 : regs[min(op.src_c, 15u)];
            bool passed = false;
            switch (op.sub_op) {
            case 1u: passed = cond_val > op.param0; break;
            case 2u: passed = cond_val <= op.param0; break;
            case 3u: passed = cond_val < op.param0; break;
            default: passed = cond_val >= op.param0; break;
            }
            value = passed ? pass_val : fail_val;
        } else if (op.kind == NOISE_OP_SMOOTH_SELECT) {
            float selector = (op.src_a == NOISE_REG_NONE) ? 0.0 : regs[min(op.src_a, 15u)];
            float low = (op.src_b == NOISE_REG_NONE) ? op.param2 : regs[min(op.src_b, 15u)];
            float high = (op.src_c == NOISE_REG_NONE) ? op.param3 : regs[min(op.src_c, 15u)];
            float threshold = op.param0;
            float falloff = op.param1;
            if (falloff <= 1e-6) {
                value = (selector >= threshold) ? high : low;
            } else {
                float t = clamp((selector - (threshold - falloff)) / (2.0 * falloff), 0.0, 1.0);
                float smooth = t * t * (3.0 - 2.0 * t);
                value = low + (high - low) * smooth;
            }
        } else if (op.kind == NOISE_OP_CLAMP) {
            float input = (op.src_a == NOISE_REG_NONE) ? 0.0 : regs[min(op.src_a, 15u)];
            float min_val = min(op.param0, op.param1);
            float max_val = max(op.param0, op.param1);
            value = clamp(input, min_val, max_val);
        } else if (op.kind == NOISE_OP_TERRACE) {
            float input = (op.src_a == NOISE_REG_NONE) ? 0.0 : regs[min(op.src_a, 15u)];
            float steps = max(op.param0, 1.0);
            float edge = clamp(op.param1, 0.01, 1.0);
            float min_val = op.param2;
            float max_val = op.param3;
            float span = max_val - min_val;
            if (abs(span) <= 1e-6) {
                value = input;
            } else {
                float normalized = clamp((input - min_val) / span, 0.0, 1.0);
                float scaled = normalized * steps;
                float idx = floor(scaled);
                float frac = scaled - idx;
                float t = clamp((frac - (1.0 - edge)) / edge, 0.0, 1.0);
                float smooth_frac = t * t * (3.0 - 2.0 * t);
                value = min_val + ((idx + smooth_frac) / steps) * span;
            }
        } else if (op.kind == NOISE_OP_OUTPUT) {
            value = (op.src_a == NOISE_REG_NONE) ? header.default_value : regs[min(op.src_a, 15u)];
            output_value = value;
        }

        regs[dst] = value;
    }

    return output_value;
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
    uint sample_block(BiomeDefinition definition, ColumnSample column, int3 voxel_world_position, uint seed);
};

public interface IWorldPipeline {
    void evaluate_column(int world_x, int world_z, out uint out_height, out uint out_biome_index);
    uint evaluate_block(BiomeDefinition biome, ColumnSample column, int3 voxel_world_position);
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

public uint worldgen_block_at(BiomeDefinition biome, ColumnSample column, int3 voxel_world_position) {
    ActiveWorldPipeline pipeline;
    return pipeline.evaluate_block(biome, column, voxel_world_position);
}

public bool sample_hydrology_tile(int world_x, int world_z, out HydroTileSample out_sample) {
    out_sample.packed_heights = 0u;
    out_sample.packed_flow_meta = 0u;
    uint64_t header_addr = biome_globals[0].hydrology_table_address;
    if (header_addr == 0ull) return false;
    HydrologyTableHeader* header = (HydrologyTableHeader*)header_addr;
    if (header.region_size == 0u || header.tile_res == 0u) return false;
    int rsize = int(header.region_size);
    int rx = hydrology_region_of(world_x, rsize);
    int rz = hydrology_region_of(world_z, rsize);
    uint tile_index = find_hydrology_region((HydrologyTableSlot*)header.slots_address, header.window_side, rx, rz);
    if (tile_index == HYDROLOGY_TILE_INVALID) return false;
    int lx = clamp(world_x - rx * rsize, 0, rsize - 1);
    int lz = clamp(world_z - rz * rsize, 0, rsize - 1);
    uint tx = uint(lx * int(header.tile_res) / rsize);
    uint tz = uint(lz * int(header.tile_res) / rsize);
    HydroTileSample* tiles = (HydroTileSample*)header.tiles_address;
    out_sample = tiles[tile_index * header.tile_res * header.tile_res + tx + tz * header.tile_res];
    return true;
}

public uint apply_hydrology_carve(int world_x, int world_z, uint column_height) {
    float fx = (float(world_x) + 0.5) * 0.25 - 0.5;
    float fz = (float(world_z) + 0.5) * 0.25 - 0.5;
    int bx = int(floor(fx));
    int bz = int(floor(fz));
    float tx = frac(fx);
    float tz = frac(fz);

    float carve_weight = 0.0;
    float weighted_bed = 0.0;
    for (int dz = 0; dz <= 1; dz++) {
        for (int dx = 0; dx <= 1; dx++) {
            int sx = (bx + dx) * 4 + 2;
            int sz = (bz + dz) * 4 + 2;
            HydroTileSample s;
            if (sample_hydrology_tile(sx, sz, s)) {
                uint hydro_kind = (s.packed_flow_meta >> 16u) & 3u;
                if (hydro_kind == 2u || hydro_kind == 3u) {
                    int bed_y = int(s.packed_heights << 16u) >> 16;
                    float w = ((dx == 0) ? (1.0 - tx) : tx) * ((dz == 0) ? (1.0 - tz) : tz);
                    carve_weight += w;
                    weighted_bed += w * float(bed_y);
                }
            }
        }
    }
    if (carve_weight <= 0.05) {
        return column_height;
    }
    float avg_bed = weighted_bed / carve_weight;
    float blend = smoothstep(0.05, 0.80, carve_weight);
    float carved = lerp(float(column_height), min(float(column_height), avg_bed), blend);
    return uint(max(1, int(round(carved))));
}

public float worldgen_noise_3d(int seed, int noise_type, float frequency, float3 position) {
    fnl_state noise_state = fnlCreateState(seed);
    noise_state.noise_type = noise_type;
    noise_state.frequency = frequency;
    return fnlGetNoise3D(noise_state, position.x, position.y, position.z);
}

public uint biome_seed_cave_tunnel(uint seed, uint tunnel_index) {
    return seed ^ ((tunnel_index + 1u) * 0x5BD1E995u);
}

public bool column_allows_caves(int world_x, int world_z, uint column_height) {
    BiomeGlobals globals = biome_globals[0];
    if (float(column_height) <= globals.sea_level + float(CAVE_SEA_MARGIN)) {
        return false;
    }
    for (int step_z = -CAVE_WATER_STEPS; step_z <= CAVE_WATER_STEPS; step_z++) {
        for (int step_x = -CAVE_WATER_STEPS; step_x <= CAVE_WATER_STEPS; step_x++) {
            HydroTileSample sample;
            bool is_known = sample_hydrology_tile(
                world_x + step_x * CAVE_WATER_STEP,
                world_z + step_z * CAVE_WATER_STEP,
                sample
            );
            if (!is_known || ((sample.packed_flow_meta >> 16u) & 3u) != 0u) {
                return false;
            }
        }
    }
    return true;
}

public int cave_roof_thickness(int world_x, int world_z, uint seed) {
    float entrance_noise = worldgen_noise_2d_freq(
        int(biome_seed_cave_tunnel(seed, 2u)),
        WORLDGEN_NOISE_OPENSIMPLEX2,
        CAVE_ENTRANCE_FREQUENCY,
        float2(float(world_x), float(world_z))
    );
    float opening = smoothstep(CAVE_ENTRANCE_START, CAVE_ENTRANCE_FULL, entrance_noise);
    return int(ceil(float(CAVE_MINIMUM_ROOF) * (1.0 - opening)));
}

public bool cave_carves(ColumnSample column, int3 voxel_world_position) {
    int depth = max(int(column.height) - voxel_world_position.y, -1);
    if (depth == -1 && voxel_world_position.y == int(column.height) + 1) {
        depth = 0;
        voxel_world_position.y -= 1;
    }
    if (column.allows_carving == 0u
        || depth < 0
        || depth > CAVE_MAXIMUM_DEPTH
        || voxel_world_position.y < CAVE_WORLD_FLOOR) {
        return false;
    }
    uint seed = biome_globals[0].semente;
    float width = CAVE_TUNNEL_WIDTH
        + CAVE_DEEP_WIDENING * float(depth) / float(CAVE_MAXIMUM_DEPTH);
    float3 position = float3(voxel_world_position) * float3(1.0, CAVE_VERTICAL_STRETCH, 1.0);
    for (uint tunnel_index = 0u; tunnel_index < 2u; tunnel_index++) {
        float tunnel = worldgen_noise_3d(
            int(biome_seed_cave_tunnel(seed, tunnel_index)),
            WORLDGEN_NOISE_OPENSIMPLEX2,
            CAVE_TUNNEL_FREQUENCY,
            position
        );
        if (abs(tunnel) > width) {
            return false;
        }
    }
    return depth >= CAVE_MINIMUM_ROOF
        || depth >= cave_roof_thickness(voxel_world_position.x, voxel_world_position.z, seed);
}

public uint lookup_hydrology_region_tile(int rx, int rz) {
    uint64_t header_addr = biome_globals[0].hydrology_table_address;
    if (header_addr == 0ull) return 0xFFFFFFFFu;
    HydrologyTableHeader* header = (HydrologyTableHeader*)header_addr;
    if (header.region_size == 0u || header.tile_res == 0u) return 0xFFFFFFFFu;
    return find_hydrology_region((HydrologyTableSlot*)header.slots_address, header.window_side, rx, rz);
}

public uint apply_hydrology_carve_cached(
    int world_x,
    int world_z,
    uint column_height,
    int rx0,
    int rz0,
    uint tile00,
    uint tile10,
    uint tile01,
    uint tile11
) {
    if (tile00 == 0xFFFFFFFFu && tile10 == 0xFFFFFFFFu && tile01 == 0xFFFFFFFFu && tile11 == 0xFFFFFFFFu) {
        return column_height;
    }
    uint64_t header_addr = biome_globals[0].hydrology_table_address;
    if (header_addr == 0ull) return column_height;
    HydrologyTableHeader* header = (HydrologyTableHeader*)header_addr;
    if (header.region_size == 0u || header.tile_res == 0u) return column_height;
    int rsize = int(header.region_size);
    int tres = int(header.tile_res);
    HydroTileSample* tiles = (HydroTileSample*)header.tiles_address;

    float fx = (float(world_x) + 0.5) * 0.25 - 0.5;
    float fz = (float(world_z) + 0.5) * 0.25 - 0.5;
    int bx = int(floor(fx));
    int bz = int(floor(fz));
    float tx = frac(fx);
    float tz = frac(fz);

    float carve_weight = 0.0;
    float weighted_bed = 0.0;
    for (int dz = 0; dz <= 1; dz++) {
        for (int dx = 0; dx <= 1; dx++) {
            int sx = (bx + dx) * 4 + 2;
            int sz = (bz + dz) * 4 + 2;
            int rx = (sx >= 0) ? (sx / rsize) : ((sx - rsize + 1) / rsize);
            int rz = (sz >= 0) ? (sz / rsize) : ((sz - rsize + 1) / rsize);
            uint tile_idx = 0xFFFFFFFFu;
            if ((rx == rx0 || rx == rx0 + 1) && (rz == rz0 || rz == rz0 + 1)) {
                if (rz == rz0) {
                    tile_idx = (rx == rx0) ? tile00 : tile10;
                } else {
                    tile_idx = (rx == rx0) ? tile01 : tile11;
                }
            }
            if (tile_idx != 0xFFFFFFFFu) {
                int lx = clamp(sx - rx * rsize, 0, rsize - 1);
                int lz = clamp(sz - rz * rsize, 0, rsize - 1);
                uint ux = uint(lx * tres / rsize);
                uint uz = uint(lz * tres / rsize);
                HydroTileSample s = tiles[tile_idx * header.tile_res * header.tile_res + ux + uz * header.tile_res];
                uint hydro_kind = (s.packed_flow_meta >> 16u) & 3u;
                if (hydro_kind == 2u || hydro_kind == 3u) {
                    int bed_y = int(s.packed_heights << 16u) >> 16;
                    float w = ((dx == 0) ? (1.0 - tx) : tx) * ((dz == 0) ? (1.0 - tz) : tz);
                    carve_weight += w;
                    weighted_bed += w * float(bed_y);
                }
            }
        }
    }
    if (carve_weight <= 0.05) {
        return column_height;
    }
    float avg_bed = weighted_bed / carve_weight;
    float blend = smoothstep(0.05, 0.80, carve_weight);
    float carved = lerp(float(column_height), min(float(column_height), avg_bed), blend);
    return uint(max(1, int(round(carved))));
}
