use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::types::{
    BIOME_MAX_HEIGHT, BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, NOISE_GRAPH_INVALID_ID,
    NOISE_GRAPH_MAX_REGISTERS, NoiseGraphHeader, NoiseNodeOp,
};
use crate::worldgen::{
    FNL_FRACTAL_FBM, FNL_FRACTAL_NONE, FNL_FRACTAL_PINGPONG, FNL_FRACTAL_RIDGED,
    FNL_NOISE_CELLULAR, FNL_NOISE_OPENSIMPLEX2, FNL_NOISE_PERLIN, biome_height, fnl_create_state,
    fnl_get_noise_2d, fnl_get_noise_3d,
};

pub const NOISE_REG_NONE: u32 = u32::MAX;

pub const NOISE_OP_CONSTANT: u32 = 0;
pub const NOISE_OP_CONTEXT_INPUT: u32 = 1;
pub const NOISE_OP_NOISE_2D: u32 = 2;
pub const NOISE_OP_MATH_UNARY: u32 = 3;
pub const NOISE_OP_MATH_BINARY: u32 = 4;
pub const NOISE_OP_INTERPOLATE: u32 = 5;
pub const NOISE_OP_REMAP: u32 = 6;
pub const NOISE_OP_DOMAIN_WARP: u32 = 7;
pub const NOISE_OP_THRESHOLD_GATE: u32 = 8;
pub const NOISE_OP_OUTPUT: u32 = 9;
pub const NOISE_OP_SMOOTH_SELECT: u32 = 10;
pub const NOISE_OP_CLAMP: u32 = 11;
pub const NOISE_OP_TERRACE: u32 = 12;
pub const NOISE_OP_NOISE_3D: u32 = 13;
pub const NOISE_OP_DOMAIN_WARP_3D: u32 = 14;

pub const CONTEXT_INPUT_RAW_X: u32 = 0;
pub const CONTEXT_INPUT_RAW_Z: u32 = 1;
pub const CONTEXT_INPUT_WARPED_X: u32 = 2;
pub const CONTEXT_INPUT_WARPED_Z: u32 = 3;
pub const CONTEXT_INPUT_BASE_HEIGHT: u32 = 4;
pub const CONTEXT_INPUT_ERODED_HEIGHT: u32 = 5;
pub const CONTEXT_INPUT_TEMPERATURE: u32 = 6;
pub const CONTEXT_INPUT_HUMIDITY: u32 = 7;
pub const CONTEXT_INPUT_WORLD_Y: u32 = 8;
pub const CONTEXT_INPUT_DEPTH: u32 = 9;
pub const CONTEXT_INPUT_COLUMN_HEIGHT: u32 = 10;

pub const MATH_UNARY_ABS: u32 = 0;
pub const MATH_UNARY_NEG: u32 = 1;
pub const MATH_UNARY_FLOOR: u32 = 2;
pub const MATH_UNARY_CEIL: u32 = 3;
pub const MATH_UNARY_SQRT: u32 = 4;
pub const MATH_UNARY_SIN: u32 = 5;
pub const MATH_UNARY_COS: u32 = 6;
pub const MATH_UNARY_SATURATE: u32 = 7;
pub const MATH_UNARY_SQUARE: u32 = 8;
pub const MATH_UNARY_INVERT: u32 = 9;

pub const MATH_BINARY_ADD: u32 = 0;
pub const MATH_BINARY_SUB: u32 = 1;
pub const MATH_BINARY_MUL: u32 = 2;
pub const MATH_BINARY_DIV: u32 = 3;
pub const MATH_BINARY_MIN: u32 = 4;
pub const MATH_BINARY_MAX: u32 = 5;
pub const MATH_BINARY_POW: u32 = 6;

pub const INTERP_LERP: u32 = 0;
pub const INTERP_SMOOTHSTEP: u32 = 1;

pub const GATE_GE: u32 = 0;
pub const GATE_GT: u32 = 1;
pub const GATE_LE: u32 = 2;
pub const GATE_LT: u32 = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoiseGraphDocument {
    pub id: String,
    #[serde(default)]
    pub seed_salt: u32,
    #[serde(default)]
    pub default_value: f32,
    pub nodes: Vec<NoiseGraphNode>,
    #[serde(default)]
    pub connections: Vec<NoiseConnection>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoiseGraphNode {
    pub id: u32,
    pub kind: NoiseNodeKind,
    #[serde(default)]
    pub position: [f32; 2],
    #[serde(default)]
    pub sub_op: u32,
    #[serde(default)]
    pub seed_offset: u32,
    #[serde(default)]
    pub noise_type: u32,
    #[serde(default = "default_octaves")]
    pub octaves: u32,
    #[serde(default)]
    pub param0: f32,
    #[serde(default)]
    pub param1: f32,
    #[serde(default)]
    pub param2: f32,
    #[serde(default)]
    pub param3: f32,
    #[serde(default)]
    pub extra0: u32,
    #[serde(default)]
    pub extra1: u32,
    #[serde(default)]
    pub subgraph_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoiseNodeKind {
    Constant,
    ContextInput,
    Noise2D,
    MathUnary,
    MathBinary,
    Interpolate,
    Remap,
    DomainWarp,
    ThresholdGate,
    SmoothSelect,
    Clamp,
    Terrace,
    Noise3D,
    DomainWarp3D,
    SubGraph,
    Output,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoiseConnection {
    pub from_node: u32,
    pub to_node: u32,
    #[serde(default)]
    pub to_slot: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompiledGraphStats {
    pub op_count: u32,
    pub registers_used: u32,
    pub noise_samples: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompiledNoiseGraphs {
    pub graph_ids: Vec<String>,
    pub headers: Vec<NoiseGraphHeader>,
    pub ops: Vec<NoiseNodeOp>,
    pub stats: Vec<CompiledGraphStats>,
}

impl CompiledNoiseGraphs {
    pub fn find_graph_id(&self, name: &str) -> u32 {
        self.graph_ids
            .iter()
            .position(|candidate| candidate == name)
            .map(|index| index as u32)
            .unwrap_or(NOISE_GRAPH_INVALID_ID)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NoiseGraphCompileError {
    #[error("grafo duplicado: {graph_id}")]
    DuplicateGraphId { graph_id: String },
    #[error("grafo '{graph_id}' nao possui no Output")]
    MissingOutputNode { graph_id: String },
    #[error("grafo '{graph_id}' possui no duplicado {node_id}")]
    DuplicateNodeId { graph_id: String, node_id: u32 },
    #[error("grafo '{graph_id}' referencia no inexistente {node_id}")]
    UnknownNodeId { graph_id: String, node_id: u32 },
    #[error("grafo '{graph_id}' contem ciclo no no {node_id}")]
    CycleDetected { graph_id: String, node_id: u32 },
    #[error("subgrafo '{subgraph_id}' nao encontrado a partir de '{graph_id}'")]
    UnknownSubGraph {
        graph_id: String,
        subgraph_id: String,
    },
    #[error("ciclo entre subgrafos detectado envolvendo '{graph_id}'")]
    SubGraphCycleDetected { graph_id: String },
    #[error("grafo '{graph_id}' excedeu o limite de {limit} registradores (necessario: {required})")]
    RegisterLimitExceeded {
        graph_id: String,
        required: usize,
        limit: usize,
    },
    #[error("JSON invalido no grafo '{graph_id}': {message}")]
    InvalidJson { graph_id: String, message: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GraphEvalContext {
    pub raw_x: f32,
    pub raw_z: f32,
    pub warped_x: f32,
    pub warped_z: f32,
    pub base_height: f32,
    pub eroded_height: f32,
    pub temperature: f32,
    pub humidity: f32,
    pub world_y: f32,
    pub depth: f32,
    pub column_height: f32,
}

#[derive(Clone, Debug)]
struct FlattenedNode {
    kind: NoiseNodeKind,
    sub_op: u32,
    seed_offset: u32,
    noise_type: u32,
    octaves: u32,
    param0: f32,
    param1: f32,
    param2: f32,
    param3: f32,
    extra0: u32,
    extra1: u32,
    inputs: [Option<usize>; 3],
}

pub fn compile_noise_graphs(
    documents: &[NoiseGraphDocument],
) -> Result<CompiledNoiseGraphs, NoiseGraphCompileError> {
    let mut doc_map: HashMap<&str, &NoiseGraphDocument> = HashMap::with_capacity(documents.len());
    for document in documents {
        if doc_map.insert(document.id.as_str(), document).is_some() {
            return Err(NoiseGraphCompileError::DuplicateGraphId {
                graph_id: document.id.clone(),
            });
        }
    }

    let mut compiled = CompiledNoiseGraphs {
        graph_ids: Vec::with_capacity(documents.len()),
        headers: Vec::with_capacity(documents.len()),
        ops: Vec::new(),
        stats: Vec::with_capacity(documents.len()),
    };

    for document in documents {
        let mut flat_nodes: Vec<FlattenedNode> = Vec::new();
        let mut active_subgraphs: Vec<String> = Vec::new();
        let root_index = flatten_document(
            document,
            &doc_map,
            0,
            &mut active_subgraphs,
            &mut flat_nodes,
        )?;

        let ordered_indices = topological_sort_flattened(&flat_nodes, root_index);
        let (registers, max_register_used) =
            allocate_registers_linear_scan(&document.id, &flat_nodes, &ordered_indices)?;

        let op_start = compiled.ops.len() as u32;
        let mut noise_samples: u32 = 0;

        for &node_index in &ordered_indices {
            let node = &flat_nodes[node_index];
            let dst_reg = registers[node_index];
            let src_a = node.inputs[0]
                .map(|index| registers[index])
                .unwrap_or(NOISE_REG_NONE);
            let src_b = node.inputs[1]
                .map(|index| registers[index])
                .unwrap_or(NOISE_REG_NONE);
            let src_c = node.inputs[2]
                .map(|index| registers[index])
                .unwrap_or(NOISE_REG_NONE);

            if matches!(
                node.kind,
                NoiseNodeKind::Noise2D
                    | NoiseNodeKind::DomainWarp
                    | NoiseNodeKind::Noise3D
                    | NoiseNodeKind::DomainWarp3D
            ) {
                noise_samples += node.octaves.max(1);
            }

            compiled.ops.push(NoiseNodeOp {
                kind: node_kind_to_opcode(node.kind),
                sub_op: node.sub_op,
                dst_reg,
                src_a,
                src_b,
                src_c,
                jump_if_false: 0,
                seed_offset: node.seed_offset,
                noise_type: node.noise_type,
                octaves: node.octaves,
                param0: node.param0,
                param1: node.param1,
                param2: node.param2,
                param3: node.param3,
                extra0: node.extra0,
                extra1: node.extra1,
            });
        }

        let op_count = compiled.ops.len() as u32 - op_start;
        compiled.graph_ids.push(document.id.clone());
        compiled.headers.push(NoiseGraphHeader {
            op_start,
            op_count,
            seed_salt: document.seed_salt,
            default_value: document.default_value,
        });
        compiled.stats.push(CompiledGraphStats {
            op_count,
            registers_used: max_register_used,
            noise_samples,
        });
    }

    Ok(compiled)
}

pub fn eval_graph_value_cpu(
    compiled: &CompiledNoiseGraphs,
    graph_id: u32,
    seed: u32,
    context: GraphEvalContext,
) -> f32 {
    let Some(header) = compiled.headers.get(graph_id as usize) else {
        return 0.0;
    };
    if header.op_count == 0 {
        return header.default_value;
    }

    let op_start = header.op_start as usize;
    let op_end = op_start.saturating_add(header.op_count as usize);
    let Some(ops) = compiled.ops.get(op_start..op_end) else {
        return header.default_value;
    };

    let mut registers = [0.0f32; NOISE_GRAPH_MAX_REGISTERS];
    let mut output_value = header.default_value;
    let graph_seed = seed ^ header.seed_salt;

    for operation in ops {
        let dst = (operation.dst_reg as usize).min(NOISE_GRAPH_MAX_REGISTERS - 1);
        let value = match operation.kind {
            NOISE_OP_CONSTANT => operation.param0,
            NOISE_OP_CONTEXT_INPUT => match operation.sub_op {
                CONTEXT_INPUT_RAW_X => context.raw_x,
                CONTEXT_INPUT_RAW_Z => context.raw_z,
                CONTEXT_INPUT_WARPED_X => context.warped_x,
                CONTEXT_INPUT_WARPED_Z => context.warped_z,
                CONTEXT_INPUT_BASE_HEIGHT => context.base_height,
                CONTEXT_INPUT_ERODED_HEIGHT => context.eroded_height,
                CONTEXT_INPUT_TEMPERATURE => context.temperature,
                CONTEXT_INPUT_HUMIDITY => context.humidity,
                CONTEXT_INPUT_WORLD_Y => context.world_y,
                CONTEXT_INPUT_DEPTH => context.depth,
                CONTEXT_INPUT_COLUMN_HEIGHT => context.column_height,
                _ => 0.0,
            },
            NOISE_OP_NOISE_2D => {
                let sample_x = read_register_or(&registers, operation.src_a, context.warped_x);
                let sample_z = read_register_or(&registers, operation.src_b, context.warped_z);
                eval_noise_2d_op(graph_seed, operation, sample_x, sample_z)
            }
            NOISE_OP_NOISE_3D => {
                let vertical_stretch = if operation.param3 > 0.0 {
                    operation.param3
                } else {
                    1.0
                };
                let sample_x = read_register_or(&registers, operation.src_a, context.raw_x);
                let sample_y =
                    read_register_or(&registers, operation.src_b, context.world_y * vertical_stretch);
                let sample_z = read_register_or(&registers, operation.src_c, context.raw_z);
                eval_noise_3d_op(graph_seed, operation, sample_x, sample_y, sample_z)
            }
            NOISE_OP_MATH_UNARY => {
                let input = read_register_or(&registers, operation.src_a, 0.0);
                match operation.sub_op {
                    MATH_UNARY_ABS => input.abs(),
                    MATH_UNARY_NEG => -input,
                    MATH_UNARY_FLOOR => input.floor(),
                    MATH_UNARY_CEIL => input.ceil(),
                    MATH_UNARY_SQRT => input.max(0.0).sqrt(),
                    MATH_UNARY_SIN => input.sin(),
                    MATH_UNARY_COS => input.cos(),
                    MATH_UNARY_SATURATE => input.clamp(0.0, 1.0),
                    MATH_UNARY_SQUARE => input * input,
                    MATH_UNARY_INVERT => 1.0 - input,
                    _ => input,
                }
            }
            NOISE_OP_MATH_BINARY => {
                let left = read_register_or(&registers, operation.src_a, operation.param0);
                let right = read_register_or(&registers, operation.src_b, operation.param1);
                match operation.sub_op {
                    MATH_BINARY_ADD => left + right,
                    MATH_BINARY_SUB => left - right,
                    MATH_BINARY_MUL => left * right,
                    MATH_BINARY_DIV => {
                        if right.abs() > 1e-6 {
                            left / right
                        } else {
                            0.0
                        }
                    }
                    MATH_BINARY_MIN => left.min(right),
                    MATH_BINARY_MAX => left.max(right),
                    MATH_BINARY_POW => left.max(0.0).powf(right),
                    _ => left,
                }
            }
            NOISE_OP_INTERPOLATE => {
                let start_val = read_register_or(&registers, operation.src_a, operation.param0);
                let end_val = read_register_or(&registers, operation.src_b, operation.param1);
                let raw_t = read_register_or(&registers, operation.src_c, operation.param2);
                let factor = if operation.sub_op == INTERP_SMOOTHSTEP {
                    let clamped = raw_t.clamp(0.0, 1.0);
                    clamped * clamped * (3.0 - 2.0 * clamped)
                } else {
                    raw_t
                };
                start_val + (end_val - start_val) * factor
            }
            NOISE_OP_REMAP => {
                let input = read_register_or(&registers, operation.src_a, 0.0);
                let span = operation.param1 - operation.param0;
                let mut factor = if span.abs() > 1e-6 {
                    (input - operation.param0) / span
                } else {
                    0.0
                };
                if operation.extra0 != 0 {
                    factor = factor.clamp(0.0, 1.0);
                }
                operation.param2 + factor * (operation.param3 - operation.param2)
            }
            NOISE_OP_DOMAIN_WARP => {
                let sample_x = read_register_or(&registers, operation.src_a, context.warped_x);
                let sample_z = read_register_or(&registers, operation.src_b, context.warped_z);
                let base_coord = if operation.extra0 == 0 {
                    sample_x
                } else {
                    sample_z
                };
                let mut noise_state =
                    fnl_create_state((graph_seed ^ operation.seed_offset) as i32);
                noise_state.noise_type = map_noise_type(operation.noise_type);
                noise_state.frequency = operation.param0;
                noise_state.octaves = operation.octaves.max(1) as i32;
                noise_state.fractal_type = if operation.octaves > 1 {
                    map_fractal_type(operation.sub_op)
                } else {
                    FNL_FRACTAL_NONE
                };
                noise_state.lacunarity = if operation.param2 > 0.0 {
                    operation.param2
                } else {
                    2.0
                };
                noise_state.gain = if operation.param3 > 0.0 {
                    operation.param3
                } else {
                    0.5
                };
                base_coord + fnl_get_noise_2d(noise_state, sample_x, sample_z) * operation.param1
            }
            NOISE_OP_DOMAIN_WARP_3D => {
                let sample_x = read_register_or(&registers, operation.src_a, context.raw_x);
                let sample_y = read_register_or(&registers, operation.src_b, context.world_y);
                let sample_z = read_register_or(&registers, operation.src_c, context.raw_z);
                let base_coord = match operation.extra0 {
                    1 => sample_y,
                    2 => sample_z,
                    _ => sample_x,
                };
                let mut noise_state =
                    fnl_create_state((graph_seed ^ operation.seed_offset) as i32);
                noise_state.noise_type = map_noise_type(operation.noise_type);
                noise_state.frequency = operation.param0;
                noise_state.octaves = operation.octaves.max(1) as i32;
                noise_state.fractal_type = if operation.octaves > 1 {
                    map_fractal_type(operation.sub_op)
                } else {
                    FNL_FRACTAL_NONE
                };
                noise_state.lacunarity = if operation.param2 > 0.0 {
                    operation.param2
                } else {
                    2.0
                };
                noise_state.gain = if operation.param3 > 0.0 {
                    operation.param3
                } else {
                    0.5
                };
                base_coord
                    + fnl_get_noise_3d(noise_state, sample_x, sample_y, sample_z) * operation.param1
            }
            NOISE_OP_THRESHOLD_GATE => {
                let condition_val = read_register_or(&registers, operation.src_a, 0.0);
                let pass_val = read_register_or(&registers, operation.src_b, operation.param1);
                let fail_val = read_register_or(&registers, operation.src_c, operation.param2);
                let passed = match operation.sub_op {
                    GATE_GE => condition_val >= operation.param0,
                    GATE_GT => condition_val > operation.param0,
                    GATE_LE => condition_val <= operation.param0,
                    GATE_LT => condition_val < operation.param0,
                    _ => condition_val >= operation.param0,
                };
                if passed { pass_val } else { fail_val }
            }
            NOISE_OP_SMOOTH_SELECT => {
                let selector = read_register_or(&registers, operation.src_a, 0.0);
                let low = read_register_or(&registers, operation.src_b, operation.param2);
                let high = read_register_or(&registers, operation.src_c, operation.param3);
                let threshold = operation.param0;
                let falloff = operation.param1;
                if falloff <= 1e-6 {
                    if selector >= threshold { high } else { low }
                } else {
                    let t = ((selector - (threshold - falloff)) / (2.0 * falloff)).clamp(0.0, 1.0);
                    let smooth = t * t * (3.0 - 2.0 * t);
                    low + (high - low) * smooth
                }
            }
            NOISE_OP_CLAMP => {
                let input = read_register_or(&registers, operation.src_a, 0.0);
                let min_val = operation.param0.min(operation.param1);
                let max_val = operation.param0.max(operation.param1);
                input.clamp(min_val, max_val)
            }
            NOISE_OP_TERRACE => {
                let input = read_register_or(&registers, operation.src_a, 0.0);
                let steps = operation.param0.max(1.0);
                let edge = operation.param1.clamp(0.01, 1.0);
                let min_val = operation.param2;
                let max_val = operation.param3;
                let span = max_val - min_val;
                if span.abs() <= 1e-6 {
                    input
                } else {
                    let normalized = ((input - min_val) / span).clamp(0.0, 1.0);
                    let scaled = normalized * steps;
                    let idx = scaled.floor();
                    let frac = scaled - idx;
                    let t = ((frac - (1.0 - edge)) / edge).clamp(0.0, 1.0);
                    let smooth_frac = t * t * (3.0 - 2.0 * t);
                    min_val + ((idx + smooth_frac) / steps) * span
                }
            }
            NOISE_OP_OUTPUT => {
                let result = read_register_or(&registers, operation.src_a, header.default_value);
                output_value = result;
                result
            }
            _ => 0.0,
        };
        registers[dst] = value;
    }

    output_value
}

pub fn worldgen_column_topographic_cpu(
    globals: BiomeGlobals,
    biomes: &[BiomeDefinition],
    layers: &[BiomeNoiseLayer],
    compiled_graphs: &CompiledNoiseGraphs,
    world_x: i32,
    world_z: i32,
) -> (u32, u32, f32) {
    worldgen_column_and_climate_cpu(globals, biomes, layers, compiled_graphs, world_x, world_z).0
}

pub fn worldgen_column_and_climate_cpu(
    globals: BiomeGlobals,
    biomes: &[BiomeDefinition],
    layers: &[BiomeNoiseLayer],
    compiled_graphs: &CompiledNoiseGraphs,
    world_x: i32,
    world_z: i32,
) -> ((u32, u32, f32), [f32; 2]) {
    let context = topographic_context(globals, compiled_graphs, world_x, world_z);
    let climate = [context.temperature, context.humidity];
    let biome_count = (globals.num_biomas as usize).min(biomes.len());
    if biome_count == 0 {
        return ((1, 0, 1.0), climate);
    }

    let warped_position = [context.warped_x, context.warped_z];
    let raw_height = globals.sea_level + context.eroded_height * globals.height_scale;
    let signed_altitude = (raw_height - globals.sea_level) / globals.height_scale.max(1.0);

    let is_submerged = raw_height < globals.sea_level;
    let has_domain_biome = biomes.iter().take(biome_count).any(|biome| {
        if is_submerged {
            biome.altura_ideal < 0.0
        } else {
            biome.altura_ideal >= 0.0
        }
    });

    let mut primary_biome: u32 = 0;
    let mut best_distance_sq: f32 = f32::MAX;
    for (index, biome) in biomes.iter().take(biome_count).enumerate() {
        if has_domain_biome {
            let matches_domain = if is_submerged {
                biome.altura_ideal < 0.0
            } else {
                biome.altura_ideal >= 0.0
            };
            if !matches_domain {
                continue;
            }
        }
        let delta_temperature = context.temperature - biome.centro_climatico[0];
        let delta_humidity = context.humidity - biome.centro_climatico[1];
        let delta_altitude = signed_altitude - biome.altura_ideal;
        let weighted_altitude = delta_altitude * biome.peso_altura;
        let distance_sq = delta_temperature * delta_temperature
            + delta_humidity * delta_humidity
            + weighted_altitude * weighted_altitude;
        if distance_sq < best_distance_sq {
            best_distance_sq = distance_sq;
            primary_biome = index as u32;
        }
    }

    let best_distance = best_distance_sq.sqrt();
    let mut micro_accum: f32 = 0.0;
    let mut micro_weight: f32 = 0.0;
    for (index, biome) in biomes.iter().take(biome_count).enumerate() {
        if has_domain_biome {
            let matches_domain = if is_submerged {
                biome.altura_ideal < 0.0
            } else {
                biome.altura_ideal >= 0.0
            };
            if !matches_domain {
                continue;
            }
        }
        let delta_temperature = context.temperature - biome.centro_climatico[0];
        let delta_humidity = context.humidity - biome.centro_climatico[1];
        let delta_altitude = signed_altitude - biome.altura_ideal;
        let weighted_altitude = delta_altitude * biome.peso_altura;
        let distance_to_biome = (delta_temperature * delta_temperature
            + delta_humidity * delta_humidity
            + weighted_altitude * weighted_altitude)
            .sqrt();
        let blend_weight =
            smoothstep_transition_cpu(globals.limiar_transicao, distance_to_biome - best_distance);
        if blend_weight > 0.0 {
            let micro_delta =
                biome_height(*biome, index as u32, globals.semente, warped_position, layers)
                    - biome.altura_base;
            micro_accum += blend_weight * micro_delta;
            micro_weight += blend_weight;
        }
    }
    let micro_offset = if micro_weight > 0.0 {
        micro_accum / micro_weight
    } else {
        0.0
    };
    let land_t = ((raw_height - (globals.sea_level - 8.0)) / 12.0).clamp(0.0, 1.0);
    let land_mask = land_t * land_t * (3.0 - 2.0 * land_t);
    let max_world_height = (globals.sea_level + globals.height_scale)
        .max(256.0)
        .min(BIOME_MAX_HEIGHT);
    let final_height = (raw_height + micro_offset * land_mask).clamp(0.0, max_world_height);
    let clamped_height = (final_height + 0.5)
        .floor()
        .clamp(0.0, max_world_height) as u32;
    ((clamped_height, primary_biome, final_height), climate)
}

pub fn worldgen_climate_cpu(
    globals: BiomeGlobals,
    compiled_graphs: &CompiledNoiseGraphs,
    world_x: i32,
    world_z: i32,
) -> [f32; 2] {
    let context = topographic_context(globals, compiled_graphs, world_x, world_z);
    [context.temperature, context.humidity]
}

fn smoothstep_transition_cpu(threshold: f32, distance_delta: f32) -> f32 {
    if threshold <= 0.0 {
        return if distance_delta <= 0.0 { 1.0 } else { 0.0 };
    }
    let t = ((distance_delta - threshold) / -threshold).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn default_octaves() -> u32 {
    1
}

fn node_kind_to_opcode(kind: NoiseNodeKind) -> u32 {
    match kind {
        NoiseNodeKind::Constant => NOISE_OP_CONSTANT,
        NoiseNodeKind::ContextInput => NOISE_OP_CONTEXT_INPUT,
        NoiseNodeKind::Noise2D => NOISE_OP_NOISE_2D,
        NoiseNodeKind::MathUnary => NOISE_OP_MATH_UNARY,
        NoiseNodeKind::MathBinary => NOISE_OP_MATH_BINARY,
        NoiseNodeKind::Interpolate => NOISE_OP_INTERPOLATE,
        NoiseNodeKind::Remap => NOISE_OP_REMAP,
        NoiseNodeKind::DomainWarp => NOISE_OP_DOMAIN_WARP,
        NoiseNodeKind::ThresholdGate => NOISE_OP_THRESHOLD_GATE,
        NoiseNodeKind::SmoothSelect => NOISE_OP_SMOOTH_SELECT,
        NoiseNodeKind::Clamp => NOISE_OP_CLAMP,
        NoiseNodeKind::Terrace => NOISE_OP_TERRACE,
        NoiseNodeKind::Noise3D => NOISE_OP_NOISE_3D,
        NoiseNodeKind::DomainWarp3D => NOISE_OP_DOMAIN_WARP_3D,
        NoiseNodeKind::SubGraph => NOISE_OP_CONSTANT,
        NoiseNodeKind::Output => NOISE_OP_OUTPUT,
    }
}

fn map_noise_type(noise_type: u32) -> i32 {
    match noise_type {
        1 => FNL_NOISE_PERLIN,
        2 => FNL_NOISE_CELLULAR,
        _ => FNL_NOISE_OPENSIMPLEX2,
    }
}

fn map_fractal_type(fractal_type: u32) -> i32 {
    match fractal_type {
        1 => FNL_FRACTAL_FBM,
        2 => FNL_FRACTAL_RIDGED,
        3 => FNL_FRACTAL_PINGPONG,
        _ => FNL_FRACTAL_NONE,
    }
}

fn read_register_or(registers: &[f32; NOISE_GRAPH_MAX_REGISTERS], register: u32, fallback: f32) -> f32 {
    if register == NOISE_REG_NONE {
        fallback
    } else {
        registers[(register as usize).min(NOISE_GRAPH_MAX_REGISTERS - 1)]
    }
}

fn eval_noise_2d_op(graph_seed: u32, operation: &NoiseNodeOp, sample_x: f32, sample_z: f32) -> f32 {
    let mut noise_state = fnl_create_state((graph_seed ^ operation.seed_offset) as i32);
    noise_state.noise_type = map_noise_type(operation.noise_type);
    noise_state.frequency = operation.param0;
    noise_state.octaves = operation.octaves.max(1) as i32;
    noise_state.fractal_type = if operation.octaves > 1 {
        map_fractal_type(operation.sub_op)
    } else {
        FNL_FRACTAL_NONE
    };
    noise_state.lacunarity = if operation.param1 > 0.0 {
        operation.param1
    } else {
        2.0
    };
    noise_state.gain = if operation.param2 > 0.0 {
        operation.param2
    } else {
        0.5
    };
    fnl_get_noise_2d(noise_state, sample_x, sample_z)
}

fn eval_noise_3d_op(
    graph_seed: u32,
    operation: &NoiseNodeOp,
    sample_x: f32,
    sample_y: f32,
    sample_z: f32,
) -> f32 {
    let mut noise_state = fnl_create_state((graph_seed ^ operation.seed_offset) as i32);
    noise_state.noise_type = map_noise_type(operation.noise_type);
    noise_state.frequency = operation.param0;
    noise_state.octaves = operation.octaves.max(1) as i32;
    noise_state.fractal_type = if operation.octaves > 1 {
        map_fractal_type(operation.sub_op)
    } else {
        FNL_FRACTAL_NONE
    };
    noise_state.lacunarity = if operation.param1 > 0.0 {
        operation.param1
    } else {
        2.0
    };
    noise_state.gain = if operation.param2 > 0.0 {
        operation.param2
    } else {
        0.5
    };
    fnl_get_noise_3d(noise_state, sample_x, sample_y, sample_z)
}

pub fn eval_graph_value_3d_cpu(
    compiled: &CompiledNoiseGraphs,
    graph_id: u32,
    seed: u32,
    context: GraphEvalContext,
) -> f32 {
    eval_graph_value_cpu(compiled, graph_id, seed, context)
}

fn flatten_document(
    document: &NoiseGraphDocument,
    doc_map: &HashMap<&str, &NoiseGraphDocument>,
    seed_salt_xor: u32,
    active_subgraphs: &mut Vec<String>,
    flat_nodes: &mut Vec<FlattenedNode>,
) -> Result<usize, NoiseGraphCompileError> {
    if active_subgraphs.iter().any(|active| active == &document.id) {
        return Err(NoiseGraphCompileError::SubGraphCycleDetected {
            graph_id: document.id.clone(),
        });
    }
    active_subgraphs.push(document.id.clone());

    let mut node_map: HashMap<u32, &NoiseGraphNode> = HashMap::with_capacity(document.nodes.len());
    let mut output_node_id: Option<u32> = None;
    for node in &document.nodes {
        if node_map.insert(node.id, node).is_some() {
            active_subgraphs.pop();
            return Err(NoiseGraphCompileError::DuplicateNodeId {
                graph_id: document.id.clone(),
                node_id: node.id,
            });
        }
        if node.kind == NoiseNodeKind::Output {
            output_node_id = Some(node.id);
        }
    }

    let Some(output_id) = output_node_id else {
        active_subgraphs.pop();
        return Err(NoiseGraphCompileError::MissingOutputNode {
            graph_id: document.id.clone(),
        });
    };

    let mut incoming: HashMap<u32, [Option<u32>; 3]> = HashMap::new();
    for connection in &document.connections {
        if !node_map.contains_key(&connection.from_node) {
            active_subgraphs.pop();
            return Err(NoiseGraphCompileError::UnknownNodeId {
                graph_id: document.id.clone(),
                node_id: connection.from_node,
            });
        }
        if !node_map.contains_key(&connection.to_node) {
            active_subgraphs.pop();
            return Err(NoiseGraphCompileError::UnknownNodeId {
                graph_id: document.id.clone(),
                node_id: connection.to_node,
            });
        }
        if (connection.to_slot as usize) < 3 {
            incoming.entry(connection.to_node).or_insert([None; 3])[connection.to_slot as usize] =
                Some(connection.from_node);
        }
    }

    let mut visiting: HashSet<u32> = HashSet::new();
    let mut resolved: HashMap<u32, usize> = HashMap::new();
    let root_flat_index = flatten_node_recursive(
        document,
        output_id,
        &node_map,
        &incoming,
        doc_map,
        seed_salt_xor,
        active_subgraphs,
        &mut visiting,
        &mut resolved,
        flat_nodes,
    );

    active_subgraphs.pop();
    root_flat_index
}

#[allow(clippy::too_many_arguments)]
fn flatten_node_recursive(
    document: &NoiseGraphDocument,
    node_id: u32,
    node_map: &HashMap<u32, &NoiseGraphNode>,
    incoming: &HashMap<u32, [Option<u32>; 3]>,
    doc_map: &HashMap<&str, &NoiseGraphDocument>,
    seed_salt_xor: u32,
    active_subgraphs: &mut Vec<String>,
    visiting: &mut HashSet<u32>,
    resolved: &mut HashMap<u32, usize>,
    flat_nodes: &mut Vec<FlattenedNode>,
) -> Result<usize, NoiseGraphCompileError> {
    if let Some(&existing) = resolved.get(&node_id) {
        return Ok(existing);
    }
    if !visiting.insert(node_id) {
        return Err(NoiseGraphCompileError::CycleDetected {
            graph_id: document.id.clone(),
            node_id,
        });
    }

    let node = node_map[&node_id];

    if node.kind == NoiseNodeKind::SubGraph {
        let Some(subgraph_name) = node.subgraph_id.as_deref() else {
            visiting.remove(&node_id);
            return Err(NoiseGraphCompileError::UnknownSubGraph {
                graph_id: document.id.clone(),
                subgraph_id: String::new(),
            });
        };
        let Some(&sub_doc) = doc_map.get(subgraph_name) else {
            visiting.remove(&node_id);
            return Err(NoiseGraphCompileError::UnknownSubGraph {
                graph_id: document.id.clone(),
                subgraph_id: subgraph_name.to_owned(),
            });
        };
        let sub_root = flatten_document(
            sub_doc,
            doc_map,
            seed_salt_xor ^ node.seed_offset ^ sub_doc.seed_salt,
            active_subgraphs,
            flat_nodes,
        )?;
        let inlined_value_index = match flat_nodes[sub_root].inputs[0] {
            Some(input_index) if flat_nodes[sub_root].kind == NoiseNodeKind::Output => input_index,
            _ => sub_root,
        };
        visiting.remove(&node_id);
        resolved.insert(node_id, inlined_value_index);
        return Ok(inlined_value_index);
    }

    let mut flat_inputs = [None; 3];
    if let Some(slot_sources) = incoming.get(&node_id) {
        for (slot_index, source_option) in slot_sources.iter().enumerate() {
            if let Some(source_id) = source_option {
                let resolved_source = flatten_node_recursive(
                    document,
                    *source_id,
                    node_map,
                    incoming,
                    doc_map,
                    seed_salt_xor,
                    active_subgraphs,
                    visiting,
                    resolved,
                    flat_nodes,
                )?;
                flat_inputs[slot_index] = Some(resolved_source);
            }
        }
    }

    let flat_index = flat_nodes.len();
    flat_nodes.push(FlattenedNode {
        kind: node.kind,
        sub_op: node.sub_op,
        seed_offset: node.seed_offset ^ seed_salt_xor,
        noise_type: node.noise_type,
        octaves: node.octaves,
        param0: node.param0,
        param1: node.param1,
        param2: node.param2,
        param3: node.param3,
        extra0: node.extra0,
        extra1: node.extra1,
        inputs: flat_inputs,
    });

    visiting.remove(&node_id);
    resolved.insert(node_id, flat_index);
    Ok(flat_index)
}

fn topological_sort_flattened(flat_nodes: &[FlattenedNode], root_index: usize) -> Vec<usize> {
    let mut visited = vec![false; flat_nodes.len()];
    let mut order = Vec::with_capacity(flat_nodes.len());
    visit_postorder(flat_nodes, root_index, &mut visited, &mut order);
    order
}

fn visit_postorder(
    flat_nodes: &[FlattenedNode],
    node_index: usize,
    visited: &mut [bool],
    order: &mut Vec<usize>,
) {
    if visited[node_index] {
        return;
    }
    visited[node_index] = true;
    for input_index in flat_nodes[node_index].inputs.into_iter().flatten() {
        visit_postorder(flat_nodes, input_index, visited, order);
    }
    order.push(node_index);
}

fn allocate_registers_linear_scan(
    graph_id: &str,
    flat_nodes: &[FlattenedNode],
    ordered_indices: &[usize],
) -> Result<(Vec<u32>, u32), NoiseGraphCompileError> {
    let mut last_use: HashMap<usize, usize> = HashMap::with_capacity(ordered_indices.len());
    for (position, &node_index) in ordered_indices.iter().enumerate() {
        for input_index in flat_nodes[node_index].inputs.into_iter().flatten() {
            last_use.insert(input_index, position);
        }
    }

    let mut assigned = vec![NOISE_REG_NONE; flat_nodes.len()];
    let mut active_regs: [Option<(usize, usize)>; NOISE_GRAPH_MAX_REGISTERS] =
        [None; NOISE_GRAPH_MAX_REGISTERS];
    let mut max_register_used: u32 = 0;

    for (position, &node_index) in ordered_indices.iter().enumerate() {
        let mut chosen_register: Option<usize> = None;
        for (reg_index, slot) in active_regs.iter().enumerate() {
            if slot.is_none() {
                chosen_register = Some(reg_index);
                break;
            }
        }

        let Some(reg_index) = chosen_register else {
            return Err(NoiseGraphCompileError::RegisterLimitExceeded {
                graph_id: graph_id.to_owned(),
                required: NOISE_GRAPH_MAX_REGISTERS + 1,
                limit: NOISE_GRAPH_MAX_REGISTERS,
            });
        };

        assigned[node_index] = reg_index as u32;
        max_register_used = max_register_used.max((reg_index + 1) as u32);
        let expire_at = last_use.get(&node_index).copied().unwrap_or(position);
        active_regs[reg_index] = Some((node_index, expire_at));

        for slot in &mut active_regs {
            if let Some((_, end_position)) = *slot
                && end_position <= position
            {
                *slot = None;
            }
        }
    }

    Ok((assigned, max_register_used))
}

fn topographic_context(
    globals: BiomeGlobals,
    compiled_graphs: &CompiledNoiseGraphs,
    world_x: i32,
    world_z: i32,
) -> GraphEvalContext {
    let raw_x = world_x as f32 + globals.offset_mundial[0];
    let raw_z = world_z as f32 + globals.offset_mundial[1];

    let mut warp_x_state = fnl_create_state((globals.semente ^ 0x9E37_79B9) as i32);
    warp_x_state.noise_type = FNL_NOISE_OPENSIMPLEX2;
    let mut warp_z_state = fnl_create_state((globals.semente ^ 0x85EB_CA6B) as i32);
    warp_z_state.noise_type = FNL_NOISE_OPENSIMPLEX2;

    let warped_x = raw_x + fnl_get_noise_2d(warp_x_state, raw_x, raw_z) * globals.forca_distorcao;
    let warped_z = raw_z + fnl_get_noise_2d(warp_z_state, raw_x, raw_z) * globals.forca_distorcao;

    let mut context = GraphEvalContext {
        raw_x,
        raw_z,
        warped_x,
        warped_z,
        ..GraphEvalContext::default()
    };

    let base_height = if globals.terrain_graph_id != NOISE_GRAPH_INVALID_ID {
        eval_graph_value_cpu(
            compiled_graphs,
            globals.terrain_graph_id,
            globals.semente,
            context,
        )
    } else {
        0.0
    };
    context.base_height = base_height;

    let eroded_height = if globals.erosion_graph_id != NOISE_GRAPH_INVALID_ID {
        eval_graph_value_cpu(
            compiled_graphs,
            globals.erosion_graph_id,
            globals.semente,
            context,
        )
    } else {
        base_height
    };
    context.eroded_height = eroded_height;

    let raw_height = globals.sea_level + eroded_height * globals.height_scale;
    let signed_altitude = (raw_height - globals.sea_level) / globals.height_scale.max(1.0);
    let positive_altitude = signed_altitude.max(0.0);

    let mut temperature = if globals.temperature_graph_id != NOISE_GRAPH_INVALID_ID {
        eval_graph_value_cpu(
            compiled_graphs,
            globals.temperature_graph_id,
            globals.semente,
            context,
        )
    } else {
        let mut temp_state = fnl_create_state(globals.semente.wrapping_add(101) as i32);
        temp_state.noise_type = FNL_NOISE_OPENSIMPLEX2;
        temp_state.frequency = globals.frequencia_temperatura;
        fnl_get_noise_2d(temp_state, warped_x, warped_z)
    };
    temperature -= positive_altitude * globals.lapse_rate;
    context.temperature = temperature;

    let humidity = if globals.humidity_graph_id != NOISE_GRAPH_INVALID_ID {
        eval_graph_value_cpu(
            compiled_graphs,
            globals.humidity_graph_id,
            globals.semente,
            context,
        )
    } else {
        let mut hum_state = fnl_create_state(globals.semente.wrapping_add(202) as i32);
        hum_state.noise_type = FNL_NOISE_OPENSIMPLEX2;
        hum_state.frequency = globals.frequencia_umidade;
        fnl_get_noise_2d(hum_state, warped_x, warped_z)
    };
    context.humidity = humidity;
    context
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constant_node(id: u32, value: f32) -> NoiseGraphNode {
        NoiseGraphNode {
            id,
            kind: NoiseNodeKind::Constant,
            position: [0.0, 0.0],
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: value,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        }
    }

    fn output_node(id: u32) -> NoiseGraphNode {
        NoiseGraphNode {
            id,
            kind: NoiseNodeKind::Output,
            position: [0.0, 0.0],
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.0,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        }
    }

    #[test]
    fn compile_and_eval_noise_graph_deterministic() {
        let document = NoiseGraphDocument {
            id: "base_terrain".to_owned(),
            seed_salt: 17,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::Noise2D,
                    position: [0.0, 0.0],
                    sub_op: FNL_FRACTAL_FBM as u32,
                    seed_offset: 100,
                    noise_type: 0,
                    octaves: 4,
                    param0: 0.005,
                    param1: 2.0,
                    param2: 0.5,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 2,
                    kind: NoiseNodeKind::Remap,
                    position: [120.0, 0.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: -1.0,
                    param1: 1.0,
                    param2: 0.0,
                    param3: 1.0,
                    extra0: 1,
                    extra1: 0,
                    subgraph_id: None,
                },
                output_node(3),
            ],
            connections: vec![
                NoiseConnection {
                    from_node: 1,
                    to_node: 2,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 2,
                    to_node: 3,
                    to_slot: 0,
                },
            ],
        };

        let compiled = compile_noise_graphs(&[document]).expect("grafo valido deve compilar");
        assert_eq!(compiled.headers.len(), 1);
        assert_eq!(compiled.stats[0].op_count, 3);
        assert!(compiled.stats[0].registers_used <= NOISE_GRAPH_MAX_REGISTERS as u32);
        assert_eq!(compiled.stats[0].noise_samples, 4);

        let context = GraphEvalContext {
            raw_x: 123.0,
            raw_z: -456.0,
            warped_x: 123.0,
            warped_z: -456.0,
            ..GraphEvalContext::default()
        };
        let first = eval_graph_value_cpu(&compiled, 0, 1337, context);
        let second = eval_graph_value_cpu(&compiled, 0, 1337, context);
        assert_eq!(first, second);
        assert!((0.0..=1.0).contains(&first));
    }

    #[test]
    fn compile_inlines_subgraph_statically() {
        let sub_doc = NoiseGraphDocument {
            id: "sub_const".to_owned(),
            seed_salt: 1,
            default_value: 0.0,
            nodes: vec![constant_node(1, 3.5), output_node(2)],
            connections: vec![NoiseConnection {
                from_node: 1,
                to_node: 2,
                to_slot: 0,
            }],
        };

        let main_doc = NoiseGraphDocument {
            id: "main".to_owned(),
            seed_salt: 2,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 10,
                    kind: NoiseNodeKind::SubGraph,
                    position: [0.0, 0.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: Some("sub_const".to_owned()),
                },
                constant_node(11, 2.0),
                NoiseGraphNode {
                    id: 12,
                    kind: NoiseNodeKind::MathBinary,
                    position: [0.0, 0.0],
                    sub_op: MATH_BINARY_MUL,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                output_node(13),
            ],
            connections: vec![
                NoiseConnection {
                    from_node: 10,
                    to_node: 12,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 11,
                    to_node: 12,
                    to_slot: 1,
                },
                NoiseConnection {
                    from_node: 12,
                    to_node: 13,
                    to_slot: 0,
                },
            ],
        };

        let compiled =
            compile_noise_graphs(&[sub_doc, main_doc]).expect("inlining deve compilar sem erros");
        let main_id = compiled.find_graph_id("main");
        let value = eval_graph_value_cpu(&compiled, main_id, 42, GraphEvalContext::default());
        assert!((value - 7.0).abs() < 1e-5);
    }

    #[test]
    fn compile_detects_intra_graph_and_subgraph_cycles() {
        let cyclic_nodes_doc = NoiseGraphDocument {
            id: "cyclic".to_owned(),
            seed_salt: 0,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::MathUnary,
                    position: [0.0, 0.0],
                    sub_op: MATH_UNARY_ABS,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 2,
                    kind: NoiseNodeKind::MathUnary,
                    position: [0.0, 0.0],
                    sub_op: MATH_UNARY_NEG,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                output_node(3),
            ],
            connections: vec![
                NoiseConnection {
                    from_node: 2,
                    to_node: 1,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 1,
                    to_node: 2,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 2,
                    to_node: 3,
                    to_slot: 0,
                },
            ],
        };

        assert!(matches!(
            compile_noise_graphs(&[cyclic_nodes_doc]),
            Err(NoiseGraphCompileError::CycleDetected { .. })
        ));

        let sub_a = NoiseGraphDocument {
            id: "a".to_owned(),
            seed_salt: 0,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::SubGraph,
                    position: [0.0, 0.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: Some("b".to_owned()),
                },
                output_node(2),
            ],
            connections: vec![NoiseConnection {
                from_node: 1,
                to_node: 2,
                to_slot: 0,
            }],
        };
        let sub_b = NoiseGraphDocument {
            id: "b".to_owned(),
            seed_salt: 0,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::SubGraph,
                    position: [0.0, 0.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: Some("a".to_owned()),
                },
                output_node(2),
            ],
            connections: vec![NoiseConnection {
                from_node: 1,
                to_node: 2,
                to_slot: 0,
            }],
        };

        assert!(matches!(
            compile_noise_graphs(&[sub_a, sub_b]),
            Err(NoiseGraphCompileError::SubGraphCycleDetected { .. })
        ));
    }

    #[test]
    fn compile_enforces_16_register_limit() {
        let mut nodes = Vec::new();
        let mut connections = Vec::new();

        for index in 1..=20u32 {
            nodes.push(constant_node(index, index as f32));
        }

        let mut next_id = 100u32;
        let mut accum_id = 1u32;
        for index in 2..=20u32 {
            nodes.push(NoiseGraphNode {
                id: next_id,
                kind: NoiseNodeKind::MathBinary,
                position: [0.0, 0.0],
                sub_op: MATH_BINARY_ADD,
                seed_offset: 0,
                noise_type: 0,
                octaves: 1,
                param0: 0.0,
                param1: 0.0,
                param2: 0.0,
                param3: 0.0,
                extra0: 0,
                extra1: 0,
                subgraph_id: None,
            });
            connections.push(NoiseConnection {
                from_node: accum_id,
                to_node: next_id,
                to_slot: 0,
            });
            connections.push(NoiseConnection {
                from_node: index,
                to_node: next_id,
                to_slot: 1,
            });
            accum_id = next_id;
            next_id += 1;
        }

        for index in 1..=20u32 {
            nodes.push(NoiseGraphNode {
                id: next_id,
                kind: NoiseNodeKind::MathBinary,
                position: [0.0, 0.0],
                sub_op: MATH_BINARY_ADD,
                seed_offset: 0,
                noise_type: 0,
                octaves: 1,
                param0: 0.0,
                param1: 0.0,
                param2: 0.0,
                param3: 0.0,
                extra0: 0,
                extra1: 0,
                subgraph_id: None,
            });
            connections.push(NoiseConnection {
                from_node: accum_id,
                to_node: next_id,
                to_slot: 0,
            });
            connections.push(NoiseConnection {
                from_node: index,
                to_node: next_id,
                to_slot: 1,
            });
            accum_id = next_id;
            next_id += 1;
        }

        nodes.push(output_node(next_id));
        connections.push(NoiseConnection {
            from_node: accum_id,
            to_node: next_id,
            to_slot: 0,
        });

        let document = NoiseGraphDocument {
            id: "too_many_regs".to_owned(),
            seed_salt: 0,
            default_value: 0.0,
            nodes,
            connections,
        };

        assert!(matches!(
            compile_noise_graphs(&[document]),
            Err(NoiseGraphCompileError::RegisterLimitExceeded { .. })
        ));
    }

    #[test]
    fn topographic_cpu_selects_biome_by_climate_and_altitude() {
        let terrain_doc = NoiseGraphDocument {
            id: "base_terrain".to_owned(),
            seed_salt: 1,
            default_value: 0.5,
            nodes: vec![constant_node(1, 0.5), output_node(2)],
            connections: vec![NoiseConnection {
                from_node: 1,
                to_node: 2,
                to_slot: 0,
            }],
        };
        let compiled = compile_noise_graphs(&[terrain_doc]).expect("deve compilar");

        let globals = BiomeGlobals {
            semente: 1337,
            num_biomas: 2,
            terrain_graph_id: 0,
            sea_level: 28.0,
            height_scale: 40.0,
            lapse_rate: 0.4,
            ..BiomeGlobals::default()
        };
        let biomes = [
            BiomeDefinition {
                centro_climatico: [0.5, 0.5],
                altura_ideal: 0.0,
                peso_altura: 1.0,
                ..BiomeDefinition::default()
            },
            BiomeDefinition {
                centro_climatico: [-0.2, 0.0],
                altura_ideal: 0.5,
                peso_altura: 1.0,
                ..BiomeDefinition::default()
            },
        ];

        let (height, biome_index, raw_height) =
            worldgen_column_topographic_cpu(globals, &biomes, &[], &compiled, 10, 20);
        assert_eq!(height, 48);
        assert!((raw_height - 48.0).abs() < 1e-4);
        assert_eq!(biome_index, 1);
    }

    #[test]
    fn eval_smooth_select_clamp_and_terrace() {
        let smooth_doc = NoiseGraphDocument {
            id: "smooth".to_owned(),
            seed_salt: 0,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::ContextInput,
                    position: [0.0, 0.0],
                    sub_op: CONTEXT_INPUT_BASE_HEIGHT,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                constant_node(2, -1.0),
                constant_node(3, 1.0),
                NoiseGraphNode {
                    id: 4,
                    kind: NoiseNodeKind::SmoothSelect,
                    position: [0.0, 0.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.2,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 5,
                    kind: NoiseNodeKind::Clamp,
                    position: [0.0, 0.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: -0.5,
                    param1: 0.5,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                output_node(6),
            ],
            connections: vec![
                NoiseConnection {
                    from_node: 1,
                    to_node: 4,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 2,
                    to_node: 4,
                    to_slot: 1,
                },
                NoiseConnection {
                    from_node: 3,
                    to_node: 4,
                    to_slot: 2,
                },
                NoiseConnection {
                    from_node: 4,
                    to_node: 5,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 5,
                    to_node: 6,
                    to_slot: 0,
                },
            ],
        };

        let terrace_doc = NoiseGraphDocument {
            id: "terrace".to_owned(),
            seed_salt: 0,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::ContextInput,
                    position: [0.0, 0.0],
                    sub_op: CONTEXT_INPUT_BASE_HEIGHT,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 2,
                    kind: NoiseNodeKind::Terrace,
                    position: [0.0, 0.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 4.0,
                    param1: 0.2,
                    param2: 0.0,
                    param3: 1.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                output_node(3),
            ],
            connections: vec![
                NoiseConnection {
                    from_node: 1,
                    to_node: 2,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 2,
                    to_node: 3,
                    to_slot: 0,
                },
            ],
        };

        let compiled = compile_noise_graphs(&[smooth_doc, terrace_doc]).expect("deve compilar");

        let low_ctx = GraphEvalContext {
            base_height: -0.5,
            ..GraphEvalContext::default()
        };
        let mid_ctx = GraphEvalContext {
            base_height: 0.0,
            ..GraphEvalContext::default()
        };
        let high_ctx = GraphEvalContext {
            base_height: 0.5,
            ..GraphEvalContext::default()
        };
        assert!((eval_graph_value_cpu(&compiled, 0, 1, low_ctx) - (-0.5)).abs() < 1e-5);
        assert!(eval_graph_value_cpu(&compiled, 0, 1, mid_ctx).abs() < 1e-5);
        assert!((eval_graph_value_cpu(&compiled, 0, 1, high_ctx) - 0.5).abs() < 1e-5);

        let plateau_ctx = GraphEvalContext {
            base_height: 0.3,
            ..GraphEvalContext::default()
        };
        let terrace_val = eval_graph_value_cpu(&compiled, 1, 1, plateau_ctx);
        assert!((terrace_val - 0.25).abs() < 1e-5);
    }

    #[test]
    fn core_base_terrain_compiles_within_16_regs_and_spans_ocean_island_continent() {
        let graphs_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../mods/core/worldgen/graphs");
        let mut documents = Vec::new();
        for entry in std::fs::read_dir(&graphs_dir).expect("ler diretorio de grafos") {
            let path = entry.expect("entrada valida").path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".vgraph.json"))
            {
                let raw = std::fs::read_to_string(&path).expect("ler json do grafo");
                let doc: NoiseGraphDocument =
                    serde_json::from_str(&raw).expect("parsear vgraph json");
                documents.push(doc);
            }
        }
        assert_eq!(documents.len(), 8);

        let compiled = compile_noise_graphs(&documents).expect("grafos do core devem compilar");
        let base_id = compiled.find_graph_id("core:base_terrain");
        let erosion_id = compiled.find_graph_id("core:erosion");
        assert_ne!(base_id, NOISE_GRAPH_INVALID_ID);
        assert_ne!(erosion_id, NOISE_GRAPH_INVALID_ID);
        assert!(compiled.stats[base_id as usize].registers_used <= NOISE_GRAPH_MAX_REGISTERS as u32);

        let globals = BiomeGlobals {
            semente: 13388,
            num_biomas: 1,
            terrain_graph_id: base_id,
            erosion_graph_id: erosion_id,
            sea_level: 128.0,
            height_scale: 128.0,
            lapse_rate: 0.55,
            ..BiomeGlobals::default()
        };
        let biomes = [BiomeDefinition::default()];

        let mut ocean_count = 0usize;
        let mut land_count = 0usize;
        let mut high_peak_count = 0usize;
        for sample_z in -24..=24 {
            for sample_x in -24..=24 {
                let (height, _, _) = worldgen_column_topographic_cpu(
                    globals,
                    &biomes,
                    &[],
                    &compiled,
                    sample_x * 96,
                    sample_z * 96,
                );
                assert!(height <= 256, "altura fora da faixa 0..=256: {}", height);
                if height < 128 {
                    ocean_count += 1;
                } else {
                    land_count += 1;
                }
                if height >= 165 {
                    high_peak_count += 1;
                }
            }
        }
        assert!(ocean_count > 0, "esperado oceano na amostra");
        assert!(land_count > 0, "esperado terra na amostra");
        assert!(high_peak_count > 0, "esperado picos elevados na amostra");
    }

    #[test]
    fn core_worldgen_separates_ocean_and_land_biomes() {
        let core_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        let graphs_dir = core_dir.join("worldgen/graphs");
        let mut documents = Vec::new();
        for entry in std::fs::read_dir(&graphs_dir).expect("ler diretorio de grafos") {
            let path = entry.expect("entrada valida").path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".vgraph.json"))
            {
                let raw = std::fs::read_to_string(&path).expect("ler json do grafo");
                let doc: NoiseGraphDocument =
                    serde_json::from_str(&raw).expect("parsear vgraph json");
                documents.push(doc);
            }
        }
        let compiled = compile_noise_graphs(&documents).expect("grafos do core devem compilar");
        let base_id = compiled.find_graph_id("core:base_terrain");
        let erosion_id = compiled.find_graph_id("core:erosion");
        let temperature_id = compiled.find_graph_id("core:temperature");
        let humidity_id = compiled.find_graph_id("core:humidity");
        assert_ne!(base_id, NOISE_GRAPH_INVALID_ID);
        assert_ne!(erosion_id, NOISE_GRAPH_INVALID_ID);
        assert_ne!(temperature_id, NOISE_GRAPH_INVALID_ID);
        assert_ne!(humidity_id, NOISE_GRAPH_INVALID_ID);

        let biomes_dir = core_dir.join("biomes");
        let mut biome_paths = Vec::new();
        for entry in std::fs::read_dir(&biomes_dir).expect("ler diretorio de biomas") {
            let path = entry.expect("entrada valida").path();
            if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            {
                biome_paths.push(path);
            }
        }
        biome_paths.sort();

        let mut biomes = Vec::new();
        let mut ocean_biome_index: Option<u32> = None;
        for path in biome_paths {
            let raw = std::fs::read_to_string(&path).expect("ler json do bioma");
            let value: serde_json::Value = serde_json::from_str(&raw).expect("parsear bioma json");
            if value["underground"].as_bool().unwrap_or(false) {
                continue;
            }
            let name = value["name"].as_str().unwrap_or("");
            if name == "mar_de_algas" {
                ocean_biome_index = Some(biomes.len() as u32);
            }
            biomes.push(BiomeDefinition {
                centro_climatico: [
                    value["climate"]["temperature"].as_f64().unwrap_or(0.0) as f32,
                    value["climate"]["humidity"].as_f64().unwrap_or(0.0) as f32,
                ],
                altura_base: value["base_height"].as_f64().unwrap_or(32.0) as f32,
                altura_ideal: value["ideal_height"].as_f64().unwrap_or(0.0) as f32,
                peso_altura: value["height_weight"].as_f64().unwrap_or(1.0) as f32,
                ..BiomeDefinition::default()
            });
        }
        assert_eq!(biomes.len(), 18);
        let ocean_index = ocean_biome_index.expect("bioma do mar deve existir");

        let globals = BiomeGlobals {
            semente: 13388,
            num_biomas: biomes.len() as u32,
            terrain_graph_id: base_id,
            erosion_graph_id: erosion_id,
            temperature_graph_id: temperature_id,
            humidity_graph_id: humidity_id,
            sea_level: 128.0,
            height_scale: 128.0,
            lapse_rate: 0.55,
            forca_distorcao: 16.0,
            limiar_transicao: 0.1,
            frequencia_temperatura: 0.0005,
            frequencia_umidade: 0.001,
            ..BiomeGlobals::default()
        };

        let mut submerged_count = 0usize;
        let mut emerged_count = 0usize;
        let mut emerged_biomes = HashSet::new();
        for sample_z in -24..=24 {
            for sample_x in -24..=24 {
                let (_, biome_index, final_height) = worldgen_column_topographic_cpu(
                    globals,
                    &biomes,
                    &[],
                    &compiled,
                    sample_x * 96,
                    sample_z * 96,
                );
                if final_height < globals.sea_level {
                    submerged_count += 1;
                    assert_eq!(
                        biome_index, ocean_index,
                        "coluna submersa (y={}) deve escolher oceano",
                        final_height
                    );
                } else {
                    emerged_count += 1;
                    assert_ne!(
                        biome_index, ocean_index,
                        "coluna emersa (y={}) nao deve escolher oceano",
                        final_height
                    );
                    emerged_biomes.insert(biome_index);
                }
            }
        }
        assert!(submerged_count > 0, "esperadas colunas submersas");
        assert!(emerged_count > 0, "esperadas colunas emersas");
        assert!(
            emerged_biomes.len() >= 4,
            "esperados multiplos biomas terrestres, encontrados {}",
            emerged_biomes.len()
        );
    }

    #[test]
    fn noise_graph_3d_evaluates_noise3d_domain_warp3d_and_vertical_context() {
        let document = NoiseGraphDocument {
            id: "test:cave_3d".to_owned(),
            seed_salt: 42,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::DomainWarp3D,
                    position: [0.0, 0.0],
                    sub_op: 0,
                    seed_offset: 3,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.02,
                    param1: 4.0,
                    param2: 2.0,
                    param3: 0.5,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 2,
                    kind: NoiseNodeKind::Noise3D,
                    position: [200.0, 0.0],
                    sub_op: 1,
                    seed_offset: 7,
                    noise_type: 0,
                    octaves: 2,
                    param0: 0.025,
                    param1: 2.0,
                    param2: 0.5,
                    param3: 1.5,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 3,
                    kind: NoiseNodeKind::ContextInput,
                    position: [200.0, 120.0],
                    sub_op: CONTEXT_INPUT_DEPTH,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 4,
                    kind: NoiseNodeKind::MathBinary,
                    position: [400.0, 0.0],
                    sub_op: MATH_BINARY_ADD,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 5,
                    kind: NoiseNodeKind::Output,
                    position: [600.0, 0.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
            ],
            connections: vec![
                NoiseConnection {
                    from_node: 1,
                    to_node: 2,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 2,
                    to_node: 4,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 3,
                    to_node: 4,
                    to_slot: 1,
                },
                NoiseConnection {
                    from_node: 4,
                    to_node: 5,
                    to_slot: 0,
                },
            ],
        };
        let compiled = compile_noise_graphs(&[document]).expect("grafo 3D deve compilar");
        assert_eq!(compiled.stats[0].noise_samples, 3);
        let shallow = GraphEvalContext {
            raw_x: 10.0,
            raw_z: 20.0,
            world_y: 80.0,
            depth: 10.0,
            column_height: 90.0,
            ..GraphEvalContext::default()
        };
        let deep = GraphEvalContext {
            world_y: 20.0,
            depth: 70.0,
            ..shallow
        };
        let v_shallow = eval_graph_value_3d_cpu(&compiled, 0, 13388, shallow);
        let v_deep = eval_graph_value_3d_cpu(&compiled, 0, 13388, deep);
        assert!(v_shallow.is_finite() && v_deep.is_finite());
        assert!((v_deep - v_shallow) > 50.0);
    }
}
