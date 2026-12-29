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
public static const uint NOISE_OP_NOISE_3D = 13u;
public static const uint NOISE_OP_DOMAIN_WARP_3D = 14u;

// bit 0 = caves | bit 1 = underground biomes | bit 2 = ores
public static const uint UNDERGROUND_FLAG_CAVES = 1u;
public static const uint UNDERGROUND_FLAG_BIOMES = 2u;
public static const uint UNDERGROUND_FLAG_ORES = 4u;

// bit 0 = enabled
public static const uint CAVE_CONFIG_FLAG_ENABLED = 1u;
// bit 0 = layer enabled
public static const uint CAVE_LAYER_FLAG_ENABLED = 1u;
public static const uint CAVE_LAYER_KIND_TUNNEL = 0u;
public static const uint CAVE_LAYER_KIND_CAVERN = 1u;
public static const uint CAVE_LAYER_KIND_FISSURE = 2u;
public static const uint CAVE_GRAPH_MODE_OR = 0u;
public static const uint CAVE_GRAPH_MODE_AND = 1u;
public static const uint CAVE_GRAPH_MODE_REPLACE = 2u;

// bit 0 = enabled | bit 1 = carving allowed
public static const uint UNDERGROUND_BIOME_FLAG_ENABLED = 1u;
public static const uint UNDERGROUND_BIOME_FLAG_ALLOW_CARVING = 2u;
public static const uint UNDERGROUND_BIOME_NONE = 0xFFFFFFFFu;

public struct ColumnSample {
    public uint  height;
    public uint  biome_index;
    public float raw_height;
    public float slope;
    public uint  allows_carving;
    public uint  underground_biome_entry;
    public float cave_width_scale;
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
    public float world_y;
    public float depth;
    public float column_height;
};

float worldgen_single_noise_2d(fnl_state state, int seed, float x, float y) {
    if (state.noise_type == FNL_NOISE_PERLIN) {
        return _fnlSinglePerlin2D(seed, x, y);
    }
    if (state.noise_type == FNL_NOISE_CELLULAR) {
        return _fnlSingleCellular2D(state, seed, x, y);
    }
    return _fnlSingleSimplex2D(seed, x, y);
}

float worldgen_single_noise_3d(fnl_state state, int seed, float x, float y, float z) {
    if (state.noise_type == FNL_NOISE_PERLIN) {
        return _fnlSinglePerlin3D(seed, x, y, z);
    }
    if (state.noise_type == FNL_NOISE_CELLULAR) {
        return _fnlSingleCellular3D(state, seed, x, y, z);
    }
    return _fnlSingleOpenSimplex23D(seed, x, y, z);
}

float worldgen_simplex_3d(int seed, float frequency, float3 position) {
    float x = position.x * frequency;
    float y = position.y * frequency;
    float z = position.z * frequency;
    const float R3 = 2.0 / 3.0;
    float r = (x + y + z) * R3;
    return _fnlSingleOpenSimplex23D(seed, r - x, r - y, r - z);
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
    noise_state.octaves = max(octaves, 1);
    noise_state.lacunarity = lacunarity > 0.0 ? lacunarity : 2.0;
    noise_state.gain = gain > 0.0 ? gain : 0.5;
    float x = position.x * noise_state.frequency;
    float y = position.y * noise_state.frequency;
    if (noise_state.noise_type == FNL_NOISE_OPENSIMPLEX2) {
        const float SQRT3 = 1.7320508075688772935274463415059;
        const float F2 = 0.5 * (SQRT3 - 1.0);
        float t = (x + y) * F2;
        x += t;
        y += t;
    }
    if (noise_state.fractal_type == FNL_FRACTAL_NONE) {
        return worldgen_single_noise_2d(noise_state, seed, x, y);
    }
    int cur_seed = seed;
    float sum = 0.0;
    float amp = _fnlCalculateFractalBounding(noise_state);
    [loop]
    for (int i = 0; i < noise_state.octaves; i++) {
        float noise = worldgen_single_noise_2d(noise_state, cur_seed++, x, y);
        if (noise_state.fractal_type == FNL_FRACTAL_RIDGED) {
            noise = abs(noise);
            sum += (noise * -2.0 + 1.0) * amp;
            amp *= lerp(1.0, 1.0 - noise, noise_state.weighted_strength);
        } else if (noise_state.fractal_type == FNL_FRACTAL_PINGPONG) {
            noise = _fnlPingPong((noise + 1.0) * noise_state.ping_pong_strength);
            sum += (noise - 0.5) * 2.0 * amp;
            amp *= lerp(1.0, noise, noise_state.weighted_strength);
        } else {
            sum += noise * amp;
            amp *= lerp(1.0, (noise + 1.0) * 0.5, noise_state.weighted_strength);
        }
        x *= noise_state.lacunarity;
        y *= noise_state.lacunarity;
        amp *= noise_state.gain;
    }
    return sum;
}

public float worldgen_noise_2d(int seed, int noise_type, float frequency, int octaves, float2 position) {
    return worldgen_noise_2d_fractal(
        seed,
        noise_type,
        octaves > 1 ? FNL_FRACTAL_FBM : FNL_FRACTAL_NONE,
        frequency,
        octaves,
        2.0,
        0.5,
        position
    );
}

public float worldgen_noise_3d_fractal(
    int seed,
    int noise_type,
    int fractal_type,
    float frequency,
    int octaves,
    float lacunarity,
    float gain,
    float3 position
) {
    fnl_state noise_state = fnlCreateState(seed);
    noise_state.noise_type = noise_type;
    noise_state.fractal_type = octaves > 1 ? fractal_type : FNL_FRACTAL_NONE;
    noise_state.frequency = frequency;
    noise_state.octaves = max(octaves, 1);
    noise_state.lacunarity = lacunarity > 0.0 ? lacunarity : 2.0;
    noise_state.gain = gain > 0.0 ? gain : 0.5;
    float x = position.x * noise_state.frequency;
    float y = position.y * noise_state.frequency;
    float z = position.z * noise_state.frequency;
    if (noise_state.noise_type == FNL_NOISE_OPENSIMPLEX2) {
        const float R3 = 2.0 / 3.0;
        float r = (x + y + z) * R3;
        x = r - x;
        y = r - y;
        z = r - z;
    }
    if (noise_state.fractal_type == FNL_FRACTAL_NONE) {
        return worldgen_single_noise_3d(noise_state, seed, x, y, z);
    }
    int cur_seed = seed;
    float sum = 0.0;
    float amp = _fnlCalculateFractalBounding(noise_state);
    [loop]
    for (int i = 0; i < noise_state.octaves; i++) {
        float noise = worldgen_single_noise_3d(noise_state, cur_seed++, x, y, z);
        if (noise_state.fractal_type == FNL_FRACTAL_RIDGED) {
            noise = abs(noise);
            sum += (noise * -2.0 + 1.0) * amp;
            amp *= lerp(1.0, 1.0 - noise, noise_state.weighted_strength);
        } else if (noise_state.fractal_type == FNL_FRACTAL_PINGPONG) {
            noise = _fnlPingPong((noise + 1.0) * noise_state.ping_pong_strength);
            sum += (noise - 0.5) * 2.0 * amp;
            amp *= lerp(1.0, noise, noise_state.weighted_strength);
        } else {
            sum += noise * amp;
            amp *= lerp(1.0, (noise + 1.0) * 0.5, noise_state.weighted_strength);
        }
        x *= noise_state.lacunarity;
        y *= noise_state.lacunarity;
        z *= noise_state.lacunarity;
        amp *= noise_state.gain;
    }
    return sum;
}

int graph_fractal_type(uint fractal_type) {
    switch (fractal_type) {
    case 1u: return FNL_FRACTAL_FBM;
    case 2u: return FNL_FRACTAL_RIDGED;
    case 3u: return FNL_FRACTAL_PINGPONG;
    default: return FNL_FRACTAL_NONE;
    }
}

float eval_graph_value_impl(uint graph_id, uint seed, GraphEvalContext ctx, bool allow_3d) {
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

    [loop]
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
            case 8u: value = ctx.world_y; break;
            case 9u: value = ctx.depth; break;
            case 10u: value = ctx.column_height; break;
            default: value = 0.0; break;
            }
        } else if (op.kind == NOISE_OP_NOISE_2D || op.kind == NOISE_OP_DOMAIN_WARP) {
            float sx = (op.src_a == NOISE_REG_NONE) ? ctx.warped_x : regs[min(op.src_a, 15u)];
            float sz = (op.src_b == NOISE_REG_NONE) ? ctx.warped_z : regs[min(op.src_b, 15u)];
            bool is_warp = op.kind == NOISE_OP_DOMAIN_WARP;
            float n = worldgen_noise_2d_fractal(
                int(graph_seed ^ op.seed_offset),
                biome_noise_type(op.noise_type),
                graph_fractal_type(op.sub_op),
                op.param0,
                int(max(op.octaves, 1u)),
                is_warp ? op.param2 : op.param1,
                is_warp ? op.param3 : op.param2,
                float2(sx, sz)
            );
            if (is_warp) {
                float base_coord = (op.extra0 == 0u) ? sx : sz;
                value = base_coord + n * op.param1;
            } else {
                value = n;
            }
        } else if (allow_3d && (op.kind == NOISE_OP_NOISE_3D || op.kind == NOISE_OP_DOMAIN_WARP_3D)) {
            bool is_warp = op.kind == NOISE_OP_DOMAIN_WARP_3D;
            float vertical_stretch = (!is_warp && op.param3 > 0.0) ? op.param3 : 1.0;
            float sx = (op.src_a == NOISE_REG_NONE) ? ctx.raw_x : regs[min(op.src_a, 15u)];
            float sy = (op.src_b == NOISE_REG_NONE) ? (ctx.world_y * vertical_stretch) : regs[min(op.src_b, 15u)];
            float sz = (op.src_c == NOISE_REG_NONE) ? ctx.raw_z : regs[min(op.src_c, 15u)];
            float n = worldgen_noise_3d_fractal(
                int(graph_seed ^ op.seed_offset),
                biome_noise_type(op.noise_type),
                graph_fractal_type(op.sub_op),
                op.param0,
                int(max(op.octaves, 1u)),
                is_warp ? op.param2 : op.param1,
                is_warp ? op.param3 : op.param2,
                float3(sx, sy, sz)
            );
            if (is_warp) {
                float base_coord = (op.extra0 == 1u) ? sy : ((op.extra0 == 2u) ? sz : sx);
                value = base_coord + n * op.param1;
            } else {
                value = n;
            }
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

public float eval_graph_value(uint graph_id, uint seed, GraphEvalContext ctx) {
    return eval_graph_value_impl(graph_id, seed, ctx, false);
}

public float eval_graph_value_3d(uint graph_id, uint seed, GraphEvalContext ctx) {
    return eval_graph_value_impl(graph_id, seed, ctx, true);
}

public float worldgen_noise_2d_default(int seed, int noise_type, float2 position) {
    return worldgen_noise_2d_fractal(seed, noise_type, FNL_FRACTAL_NONE, 0.01, 1, 2.0, 0.5, position);
}

public float worldgen_noise_2d_freq(int seed, int noise_type, float frequency, float2 position) {
    return worldgen_noise_2d_fractal(seed, noise_type, FNL_FRACTAL_NONE, frequency, 1, 2.0, 0.5, position);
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
    return worldgen_noise_3d_fractal(seed, noise_type, FNL_FRACTAL_NONE, frequency, 1, 2.0, 0.5, position);
}

public uint biome_seed_cave_tunnel(uint seed, uint tunnel_index) {
    return seed ^ ((tunnel_index + 1u) * 0x5BD1E995u);
}

public float3 sample_underground_climate_3d(int3 world_pos, int column_height) {
    UndergroundGlobals ug = underground_globals[0];
    if (ug.underground_climate_address == 0ull) {
        return float3(0.0, 0.0, 0.0);
    }
    UndergroundClimateGpu climate = *((UndergroundClimateGpu*)ug.underground_climate_address);
    uint base_seed = biome_globals[0].semente ^ climate.seed_offset;
    GraphEvalContext ctx;
    ctx.raw_x = float(world_pos.x);
    ctx.raw_z = float(world_pos.z);
    ctx.warped_x = float(world_pos.x);
    ctx.warped_z = float(world_pos.z);
    ctx.base_height = 0.0;
    ctx.eroded_height = 0.0;
    ctx.temperature = 0.0;
    ctx.humidity = 0.0;
    ctx.world_y = float(world_pos.y);
    ctx.depth = float(column_height - world_pos.y);
    ctx.column_height = float(column_height);

    uint graph_ids[3] = {
        climate.temperature_graph_id,
        climate.humidity_graph_id,
        climate.weirdness_graph_id
    };
    uint salts[3] = { 0x51F01001u, 0x51F02002u, 0x51F03003u };
    float freqs[3] = {
        climate.temperature_frequency,
        climate.humidity_frequency,
        climate.weirdness_frequency
    };
    float3 result = float3(0.0, 0.0, 0.0);
    int noise_type = biome_noise_type(climate.noise_type);
    int octaves = int(max(climate.octaves, 1u));
    int fractal = (climate.octaves > 1u) ? FNL_FRACTAL_FBM : FNL_FRACTAL_NONE;
    float3 sample_pos = float3(float(world_pos.x), float(world_pos.y) * climate.vertical_scale, float(world_pos.z));
    [loop]
    for (uint channel = 0u; channel < 3u; channel++) {
        if (graph_ids[channel] != NOISE_GRAPH_INVALID_ID) {
            result[channel] = eval_graph_value_3d(graph_ids[channel], base_seed ^ salts[channel], ctx);
        } else {
            result[channel] = worldgen_noise_3d_fractal(
                int(base_seed ^ salts[channel]),
                noise_type,
                fractal,
                freqs[channel],
                octaves,
                2.0,
                0.5,
                sample_pos
            );
        }
    }
    return result;
}

public uint select_underground_biome(uint surface_biome_index, int world_y, int depth, float3 climate) {
    UndergroundGlobals ug = underground_globals[0];
    if ((ug.flags & UNDERGROUND_FLAG_BIOMES) == 0u
        || ug.underground_biome_count == 0u
        || ug.underground_biomes_address == 0ull) {
        return UNDERGROUND_BIOME_NONE;
    }
    UndergroundBiomeGpu* biomes = (UndergroundBiomeGpu*)ug.underground_biomes_address;
    uint* surface_filters = (uint*)ug.underground_surface_filters_address;
    uint best_entry = UNDERGROUND_BIOME_NONE;
    float best_dist_sq = 1e30;
    for (uint i = 0u; i < ug.underground_biome_count; i++) {
        UndergroundBiomeGpu b = biomes[i];
        if ((b.flags & UNDERGROUND_BIOME_FLAG_ENABLED) == 0u) continue;
        if (depth < b.depth_min || depth > b.depth_max || world_y < b.altitude_min || world_y > b.altitude_max) {
            continue;
        }
        if (b.surface_filter_count > 0u && ug.underground_surface_filters_address != 0ull) {
            bool allowed = false;
            for (uint j = 0u; j < b.surface_filter_count; j++) {
                if (surface_filters[b.surface_filter_first + j] == surface_biome_index) {
                    allowed = true;
                    break;
                }
            }
            if (!allowed) continue;
        }
        float dt = climate.x - b.climate_target_x;
        float dh = climate.y - b.climate_target_y;
        float dw = climate.z - b.climate_target_z;
        float dist_sq = (dt * dt + dh * dh + dw * dw) * b.climate_weight;
        if (dist_sq < best_dist_sq) {
            best_dist_sq = dist_sq;
            best_entry = i;
        }
    }
    return best_entry;
}

public bool column_allows_caves(int world_x, int world_z, uint column_height) {
    BiomeGlobals globals = biome_globals[0];
    UndergroundGlobals ug = underground_globals[0];
    int sea_margin = CAVE_SEA_MARGIN;
    int water_guard_radius = CAVE_WATER_STEP * CAVE_WATER_STEPS;
    if (ug.cave_config_address != 0ull) {
        if ((ug.flags & UNDERGROUND_FLAG_CAVES) == 0u) {
            return false;
        }
        CaveConfigGpu cfg = *((CaveConfigGpu*)ug.cave_config_address);
        if ((cfg.flags & CAVE_CONFIG_FLAG_ENABLED) == 0u) {
            return false;
        }
        sea_margin = cfg.sea_margin;
        water_guard_radius = cfg.water_guard_radius;
    }
    if (float(column_height) <= globals.sea_level + float(sea_margin)) {
        return false;
    }
    if (water_guard_radius <= 0) {
        return true;
    }
    int steps = (water_guard_radius + CAVE_WATER_STEP - 1) / CAVE_WATER_STEP;
    for (int step_z = -steps; step_z <= steps; step_z++) {
        for (int step_x = -steps; step_x <= steps; step_x++) {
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
    UndergroundGlobals ug = underground_globals[0];
    int noise_seed = int(biome_seed_cave_tunnel(seed, 2u));
    int noise_type = WORLDGEN_NOISE_OPENSIMPLEX2;
    int fractal = FNL_FRACTAL_NONE;
    float frequency = CAVE_ENTRANCE_FREQUENCY;
    int octaves = 1;
    float start_val = CAVE_ENTRANCE_START;
    float full_val = CAVE_ENTRANCE_FULL;
    float min_roof = float(CAVE_MINIMUM_ROOF);
    if (ug.cave_config_address != 0ull) {
        CaveConfigGpu cfg = *((CaveConfigGpu*)ug.cave_config_address);
        noise_seed = int(seed ^ cfg.entrance_seed_offset);
        noise_type = biome_noise_type(cfg.entrance_noise_type);
        fractal = (cfg.entrance_octaves > 1u) ? FNL_FRACTAL_FBM : FNL_FRACTAL_NONE;
        frequency = cfg.entrance_frequency;
        octaves = int(max(cfg.entrance_octaves, 1u));
        start_val = cfg.entrance_start;
        full_val = cfg.entrance_full;
        min_roof = float(cfg.minimum_roof);
    }
    float noise = worldgen_noise_2d_fractal(
        noise_seed,
        noise_type,
        fractal,
        frequency,
        octaves,
        2.0,
        0.5,
        float2(float(world_x), float(world_z))
    );
    float opening = smoothstep(start_val, full_val, noise);
    return int(ceil(min_roof * (1.0 - opening)));
}

bool evaluate_cave_layer(uint seed, uint layer_index, CaveLayerGpu layer, int depth, int3 world_pos, float width_scale) {
    if ((layer.flags & CAVE_LAYER_FLAG_ENABLED) == 0u) {
        return false;
    }
    if (depth < layer.depth_min || depth > layer.depth_max || world_pos.y < layer.altitude_min || world_pos.y > layer.altitude_max) {
        return false;
    }
    float depth_span = float(max(layer.depth_max - layer.depth_min, 1));
    float depth_ratio = clamp(float(depth - layer.depth_min) / depth_span, 0.0, 1.0);
    float width = (layer.threshold + layer.deep_widening * depth_ratio) * width_scale;
    if (width <= 0.0) {
        return false;
    }
    float3 sample_pos = float3(float(world_pos.x), float(world_pos.y) * layer.vertical_stretch, float(world_pos.z));
    uint base_seed = seed ^ layer.seed_offset ^ ((layer_index + 1u) * 0x9E3779B9u);
    if (layer.warp_amplitude > 0.0 && layer.warp_frequency > 0.0) {
        uint warp_salts[3] = { 0x85EBCA6Bu, 0x5E5E535Au, 0x94D7110Bu };
        [loop]
        for (uint axis = 0u; axis < 3u; axis++) {
            float offset = worldgen_simplex_3d(int(base_seed ^ warp_salts[axis]), layer.warp_frequency, sample_pos) * layer.warp_amplitude;
            if (axis == 0u) {
                sample_pos.x += offset;
            } else if (axis == 1u) {
                sample_pos.z += offset;
            } else {
                sample_pos.y += offset * 0.5;
            }
        }
    }
    int noise_type = biome_noise_type(layer.noise_type);
    int fractal = (layer.octaves > 1u) ? graph_fractal_type(layer.fractal_type) : FNL_FRACTAL_NONE;
    int octaves = int(max(layer.octaves, 1u));
    float lacunarity = layer.lacunarity > 0.0 ? layer.lacunarity : 2.0;
    float gain = layer.gain > 0.0 ? layer.gain : 0.5;
    uint first_seed = (layer.seed_offset == 0u && layer_index == 0u) ? (seed ^ 0x5BD1E995u) : base_seed;
    uint second_seed = (layer.seed_offset == 0u && layer_index == 0u) ? (seed ^ (2u * 0x5BD1E995u)) : (base_seed ^ 0x5BD1E995u);
    uint passes = (layer.kind == CAVE_LAYER_KIND_CAVERN || layer.kind == CAVE_LAYER_KIND_FISSURE) ? 1u : 2u;
    [loop]
    for (uint pass = 0u; pass < passes; pass++) {
        uint pass_seed = (pass == 0u) ? first_seed : second_seed;
        float sample = worldgen_noise_3d_fractal(int(pass_seed), noise_type, fractal, layer.frequency, octaves, lacunarity, gain, sample_pos);
        if (layer.kind == CAVE_LAYER_KIND_CAVERN) {
            return sample > (1.0 - width);
        }
        if (abs(sample) > width) {
            return false;
        }
    }
    return true;
}

public bool cave_carves(ColumnSample column, int3 voxel_world_position) {
    int depth = max(int(column.height) - voxel_world_position.y, -1);
    if (depth == -1 && voxel_world_position.y == int(column.height) + 1) {
        depth = 0;
        voxel_world_position.y -= 1;
    }
    if (column.allows_carving == 0u || depth < 0) {
        return false;
    }
    uint seed = biome_globals[0].semente;
    UndergroundGlobals ug = underground_globals[0];
    if (ug.cave_config_address != 0ull) {
        if ((ug.flags & UNDERGROUND_FLAG_CAVES) == 0u) {
            return false;
        }
        CaveConfigGpu cfg = *((CaveConfigGpu*)ug.cave_config_address);
        if ((cfg.flags & CAVE_CONFIG_FLAG_ENABLED) == 0u
            || depth > cfg.maximum_depth
            || voxel_world_position.y < cfg.world_floor) {
            return false;
        }
        if (column.underground_biome_entry != UNDERGROUND_BIOME_NONE && ug.underground_biomes_address != 0ull) {
            UndergroundBiomeGpu ug_biome = ((UndergroundBiomeGpu*)ug.underground_biomes_address)[column.underground_biome_entry];
            if ((ug_biome.flags & UNDERGROUND_BIOME_FLAG_ALLOW_CARVING) == 0u) {
                return false;
            }
        }
        if (depth < cfg.minimum_roof && depth < cave_roof_thickness(voxel_world_position.x, voxel_world_position.z, seed)) {
            return false;
        }
        float safe_width_scale = clamp(column.cave_width_scale, 0.0, 4.0);
        bool layers_hit = false;
        if (!(ug.cave_graph_id != NOISE_GRAPH_INVALID_ID && ug.cave_graph_mode == CAVE_GRAPH_MODE_REPLACE)
            && ug.cave_layers_address != 0ull) {
            CaveLayerGpu* layers = (CaveLayerGpu*)ug.cave_layers_address;
            for (uint layer_index = 0u; layer_index < ug.cave_layer_count; layer_index++) {
                if (evaluate_cave_layer(seed, layer_index, layers[layer_index], depth, voxel_world_position, safe_width_scale)) {
                    layers_hit = true;
                    break;
                }
            }
        }
        if (ug.cave_graph_id == NOISE_GRAPH_INVALID_ID) {
            return layers_hit;
        }
        GraphEvalContext ctx;
        ctx.raw_x = float(voxel_world_position.x);
        ctx.raw_z = float(voxel_world_position.z);
        ctx.warped_x = float(voxel_world_position.x);
        ctx.warped_z = float(voxel_world_position.z);
        ctx.base_height = 0.0;
        ctx.eroded_height = 0.0;
        ctx.temperature = 0.0;
        ctx.humidity = 0.0;
        ctx.world_y = float(voxel_world_position.y);
        ctx.depth = float(depth);
        ctx.column_height = float(column.height);
        bool graph_hit = eval_graph_value_3d(ug.cave_graph_id, seed, ctx) >= ug.cave_graph_threshold;
        if (ug.cave_graph_mode == CAVE_GRAPH_MODE_AND) return layers_hit && graph_hit;
        if (ug.cave_graph_mode == CAVE_GRAPH_MODE_REPLACE) return graph_hit;
        return layers_hit || graph_hit;
    }

    if (depth > CAVE_MAXIMUM_DEPTH || voxel_world_position.y < CAVE_WORLD_FLOOR) {
        return false;
    }
    float width = CAVE_TUNNEL_WIDTH
        + CAVE_DEEP_WIDENING * float(depth) / float(CAVE_MAXIMUM_DEPTH);
    float3 position = float3(voxel_world_position) * float3(1.0, CAVE_VERTICAL_STRETCH, 1.0);
    [loop]
    for (uint tunnel_index = 0u; tunnel_index < 2u; tunnel_index++) {
        float tunnel = worldgen_simplex_3d(
            int(biome_seed_cave_tunnel(seed, tunnel_index)),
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
