use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::noise_graph::{
    CompiledNoiseGraphs, GraphEvalContext, eval_graph_value_3d_cpu,
};
use crate::types::{
    BIOME_NOISE_TYPE_CELLULAR, BIOME_NOISE_TYPE_PERLIN, BIOME_NOISE_TYPE_SIMPLEX, CaveConfigGpu,
    CaveLayerGpu, MAX_CAVE_LAYERS, MAX_CAVE_WATER_GUARD_RADIUS, NOISE_GRAPH_INVALID_ID,
};
use crate::worldgen::{
    FNL_FRACTAL_FBM, FNL_FRACTAL_NONE, FNL_FRACTAL_PINGPONG, FNL_FRACTAL_RIDGED,
    FNL_NOISE_CELLULAR, FNL_NOISE_OPENSIMPLEX2, FNL_NOISE_PERLIN, fnl_create_state,
    fnl_get_noise_2d, fnl_get_noise_3d,
};

// bit 0 = enabled
pub const CAVE_CONFIG_FLAG_ENABLED: u32 = 1;
// bit 0 = layer enabled
pub const CAVE_LAYER_FLAG_ENABLED: u32 = 1;

pub const CAVE_LAYER_KIND_TUNNEL: u32 = 0;
pub const CAVE_LAYER_KIND_CAVERN: u32 = 1;
pub const CAVE_LAYER_KIND_FISSURE: u32 = 2;

pub const CAVE_GRAPH_MODE_OR: u32 = 0;
pub const CAVE_GRAPH_MODE_AND: u32 = 1;
pub const CAVE_GRAPH_MODE_REPLACE: u32 = 2;

pub const CAVE_DEFAULT_MINIMUM_ROOF: i32 = 8;
pub const CAVE_DEFAULT_MAXIMUM_DEPTH: i32 = 160;
pub const CAVE_DEFAULT_WORLD_FLOOR: i32 = 4;
pub const CAVE_DEFAULT_SEA_MARGIN: i32 = 3;
pub const CAVE_DEFAULT_WATER_GUARD_RADIUS: i32 = 8;
pub const CAVE_DEFAULT_ENTRANCE_FREQUENCY: f32 = 0.008;
pub const CAVE_DEFAULT_ENTRANCE_START: f32 = 0.45;
pub const CAVE_DEFAULT_ENTRANCE_FULL: f32 = 0.65;
pub const CAVE_DEFAULT_TUNNEL_FREQUENCY: f32 = 0.0125;
pub const CAVE_DEFAULT_VERTICAL_STRETCH: f32 = 1.8;
pub const CAVE_DEFAULT_TUNNEL_WIDTH: f32 = 0.13;
pub const CAVE_DEFAULT_DEEP_WIDENING: f32 = 0.05;

const MAX_CAVE_OCTAVES: u32 = 6;
const MAX_WORLD_ALTITUDE: i32 = 32_767;
const TUNNEL_SEED_MIX: u32 = 0x5BD1_E995;
const LAYER_SEED_MIX: u32 = 0x9E37_79B9;
const WARP_SEED_MIX: u32 = 0x85EB_CA6B;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaveLayerKind {
    #[default]
    Tunnel,
    Cavern,
    Fissure,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaveGraphMode {
    #[default]
    Or,
    And,
    Replace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaveNoiseType {
    #[default]
    Simplex,
    Perlin,
    Cellular,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaveFractalType {
    #[default]
    None,
    Fbm,
    Ridged,
    Pingpong,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaveEntranceDocument {
    #[serde(default)]
    pub noise_type: CaveNoiseType,
    #[serde(default = "default_octaves")]
    pub octaves: u32,
    #[serde(default = "default_entrance_frequency")]
    pub frequency: f32,
    #[serde(default = "default_entrance_start")]
    pub start: f32,
    #[serde(default = "default_entrance_full")]
    pub full: f32,
    #[serde(default = "default_entrance_seed_offset")]
    pub seed_offset: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaveLayerDocument {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: CaveLayerKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub noise_type: CaveNoiseType,
    #[serde(default)]
    pub fractal_type: CaveFractalType,
    #[serde(default = "default_octaves")]
    pub octaves: u32,
    #[serde(default)]
    pub seed_offset: u32,
    #[serde(default)]
    pub depth_min: i32,
    #[serde(default = "default_maximum_depth")]
    pub depth_max: i32,
    #[serde(default = "default_world_floor")]
    pub altitude_min: i32,
    #[serde(default = "default_max_altitude")]
    pub altitude_max: i32,
    #[serde(default = "default_tunnel_frequency")]
    pub frequency: f32,
    #[serde(default = "default_vertical_stretch")]
    pub vertical_stretch: f32,
    #[serde(default = "default_tunnel_width")]
    pub threshold: f32,
    #[serde(default = "default_deep_widening")]
    pub deep_widening: f32,
    #[serde(default = "default_lacunarity")]
    pub lacunarity: f32,
    #[serde(default = "default_gain")]
    pub gain: f32,
    #[serde(default)]
    pub warp_amplitude: f32,
    #[serde(default = "default_warp_frequency")]
    pub warp_frequency: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaveConfigDocument {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_world_floor")]
    pub world_floor: i32,
    #[serde(default = "default_maximum_depth")]
    pub maximum_depth: i32,
    #[serde(default = "default_minimum_roof")]
    pub minimum_roof: i32,
    #[serde(default = "default_sea_margin")]
    pub sea_margin: i32,
    #[serde(default = "default_water_guard_radius")]
    pub water_guard_radius: i32,
    #[serde(default)]
    pub entrances: CaveEntranceDocument,
    #[serde(default = "default_layers")]
    pub layers: Vec<CaveLayerDocument>,
    #[serde(default)]
    pub cave_graph: Option<String>,
    #[serde(default)]
    pub cave_graph_mode: CaveGraphMode,
    #[serde(default = "default_cave_graph_threshold")]
    pub cave_graph_threshold: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompiledCaveConfig {
    pub config: CaveConfigGpu,
    pub layers: Vec<CaveLayerGpu>,
    pub cave_graph_id: u32,
    pub cave_graph_mode: u32,
    pub cave_graph_threshold: f32,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CaveConfigError {
    #[error("configuracao de cavernas invalida: JSON ({0})")]
    InvalidJson(String),
    #[error("configuracao de cavernas invalida: {0}")]
    InvalidField(String),
    #[error("grafo de cavernas '{0}' nao encontrado")]
    UnknownGraph(String),
}

impl Default for CaveEntranceDocument {
    fn default() -> Self {
        Self {
            noise_type: CaveNoiseType::Simplex,
            octaves: 1,
            frequency: CAVE_DEFAULT_ENTRANCE_FREQUENCY,
            start: CAVE_DEFAULT_ENTRANCE_START,
            full: CAVE_DEFAULT_ENTRANCE_FULL,
            seed_offset: 3u32.wrapping_mul(TUNNEL_SEED_MIX),
        }
    }
}

impl Default for CaveLayerDocument {
    fn default() -> Self {
        Self {
            name: "default_tunnels".to_owned(),
            kind: CaveLayerKind::Tunnel,
            enabled: true,
            noise_type: CaveNoiseType::Simplex,
            fractal_type: CaveFractalType::None,
            octaves: 1,
            seed_offset: 0,
            depth_min: 0,
            depth_max: CAVE_DEFAULT_MAXIMUM_DEPTH,
            altitude_min: CAVE_DEFAULT_WORLD_FLOOR,
            altitude_max: MAX_WORLD_ALTITUDE,
            frequency: CAVE_DEFAULT_TUNNEL_FREQUENCY,
            vertical_stretch: CAVE_DEFAULT_VERTICAL_STRETCH,
            threshold: CAVE_DEFAULT_TUNNEL_WIDTH,
            deep_widening: CAVE_DEFAULT_DEEP_WIDENING,
            lacunarity: 2.0,
            gain: 0.5,
            warp_amplitude: 0.0,
            warp_frequency: 0.01,
        }
    }
}

impl Default for CaveConfigDocument {
    fn default() -> Self {
        Self {
            enabled: true,
            world_floor: CAVE_DEFAULT_WORLD_FLOOR,
            maximum_depth: CAVE_DEFAULT_MAXIMUM_DEPTH,
            minimum_roof: CAVE_DEFAULT_MINIMUM_ROOF,
            sea_margin: CAVE_DEFAULT_SEA_MARGIN,
            water_guard_radius: CAVE_DEFAULT_WATER_GUARD_RADIUS,
            entrances: CaveEntranceDocument::default(),
            layers: default_layers(),
            cave_graph: None,
            cave_graph_mode: CaveGraphMode::Or,
            cave_graph_threshold: 0.5,
        }
    }
}

impl Default for CompiledCaveConfig {
    fn default() -> Self {
        Self::compile(&CaveConfigDocument::default(), &CompiledNoiseGraphs::default())
            .expect("configuracao padrao de cavernas invalida")
    }
}

impl CompiledCaveConfig {
    pub fn from_json_or_default(
        json_source: &str,
        compiled_graphs: &CompiledNoiseGraphs,
    ) -> Result<Self, CaveConfigError> {
        let document = if json_source.trim().is_empty() {
            CaveConfigDocument::default()
        } else {
            serde_json::from_str::<CaveConfigDocument>(json_source)
                .map_err(|error| CaveConfigError::InvalidJson(error.to_string()))?
        };
        Self::compile(&document, compiled_graphs)
    }

    pub fn compile(
        document: &CaveConfigDocument,
        compiled_graphs: &CompiledNoiseGraphs,
    ) -> Result<Self, CaveConfigError> {
        validate_document(document)?;

        let cave_graph_id = match document.cave_graph.as_deref().map(str::trim) {
            Some(graph_name) if !graph_name.is_empty() => {
                let id = compiled_graphs.find_graph_id(graph_name);
                if id == NOISE_GRAPH_INVALID_ID {
                    return Err(CaveConfigError::UnknownGraph(graph_name.to_owned()));
                }
                id
            }
            _ => NOISE_GRAPH_INVALID_ID,
        };

        let config = CaveConfigGpu {
            flags: if document.enabled {
                CAVE_CONFIG_FLAG_ENABLED
            } else {
                0
            },
            world_floor: document.world_floor,
            maximum_depth: document.maximum_depth,
            minimum_roof: document.minimum_roof,
            sea_margin: document.sea_margin,
            water_guard_radius: document.water_guard_radius,
            entrance_noise_type: noise_type_to_u32(document.entrances.noise_type),
            entrance_octaves: document.entrances.octaves,
            entrance_frequency: document.entrances.frequency,
            entrance_start: document.entrances.start,
            entrance_full: document.entrances.full,
            entrance_seed_offset: document.entrances.seed_offset,
        };

        let layers = document
            .layers
            .iter()
            .enumerate()
            .map(|(index, layer)| {
                let default_seed_offset = if layer.seed_offset == 0 && index == 0 {
                    0
                } else {
                    layer.seed_offset
                };
                CaveLayerGpu {
                    kind: layer_kind_to_u32(layer.kind),
                    flags: if layer.enabled {
                        CAVE_LAYER_FLAG_ENABLED
                    } else {
                        0
                    },
                    noise_type: noise_type_to_u32(layer.noise_type),
                    fractal_type: fractal_type_to_u32(layer.fractal_type),
                    octaves: layer.octaves,
                    seed_offset: default_seed_offset,
                    depth_min: layer.depth_min,
                    depth_max: layer.depth_max,
                    altitude_min: layer.altitude_min,
                    altitude_max: layer.altitude_max,
                    frequency: layer.frequency,
                    vertical_stretch: layer.vertical_stretch,
                    threshold: layer.threshold,
                    deep_widening: layer.deep_widening,
                    lacunarity: layer.lacunarity,
                    gain: layer.gain,
                    warp_amplitude: layer.warp_amplitude,
                    warp_frequency: layer.warp_frequency,
                    reserved: [0; 2],
                }
            })
            .collect();

        Ok(Self {
            config,
            layers,
            cave_graph_id,
            cave_graph_mode: graph_mode_to_u32(document.cave_graph_mode),
            cave_graph_threshold: document.cave_graph_threshold,
        })
    }

    pub fn is_enabled(&self) -> bool {
        (self.config.flags & CAVE_CONFIG_FLAG_ENABLED) != 0
    }
}

pub fn cave_roof_thickness_cpu(
    compiled: &CompiledCaveConfig,
    world_x: i32,
    world_z: i32,
    seed: u32,
) -> i32 {
    let mut state = fnl_create_state((seed ^ compiled.config.entrance_seed_offset) as i32);
    state.noise_type = gpu_noise_type_to_fnl(compiled.config.entrance_noise_type);
    state.frequency = compiled.config.entrance_frequency;
    state.octaves = compiled.config.entrance_octaves.max(1) as i32;
    state.fractal_type = if compiled.config.entrance_octaves > 1 {
        FNL_FRACTAL_FBM
    } else {
        FNL_FRACTAL_NONE
    };
    let noise = fnl_get_noise_2d(state, world_x as f32, world_z as f32);
    let opening = smoothstep(
        compiled.config.entrance_start,
        compiled.config.entrance_full,
        noise,
    );
    (compiled.config.minimum_roof as f32 * (1.0 - opening)).ceil() as i32
}

pub fn evaluate_cave_carve_cpu(
    compiled: &CompiledCaveConfig,
    compiled_graphs: &CompiledNoiseGraphs,
    seed: u32,
    column_height: i32,
    allows_carving: bool,
    world_position: [i32; 3],
    width_scale: f32,
) -> bool {
    if !compiled.is_enabled() || !allows_carving {
        return false;
    }
    let [world_x, mut world_y, world_z] = world_position;
    let mut depth = (column_height - world_y).max(-1);
    if depth == -1 && world_y == column_height + 1 {
        depth = 0;
        world_y -= 1;
    }
    if depth < 0
        || depth > compiled.config.maximum_depth
        || world_y < compiled.config.world_floor
    {
        return false;
    }
    let minimum_roof = compiled.config.minimum_roof;
    if depth < minimum_roof && depth < cave_roof_thickness_cpu(compiled, world_x, world_z, seed) {
        return false;
    }

    let safe_width_scale = width_scale.clamp(0.0, 4.0);
    let layers_hit = if compiled.cave_graph_id != NOISE_GRAPH_INVALID_ID
        && compiled.cave_graph_mode == CAVE_GRAPH_MODE_REPLACE
    {
        false
    } else {
        compiled
            .layers
            .iter()
            .enumerate()
            .any(|(layer_index, layer)| {
                evaluate_layer_cpu(
                    seed,
                    layer_index as u32,
                    layer,
                    depth,
                    [world_x, world_y, world_z],
                    safe_width_scale,
                )
            })
    };

    if compiled.cave_graph_id == NOISE_GRAPH_INVALID_ID {
        return layers_hit;
    }
    let graph_context = GraphEvalContext {
        raw_x: world_x as f32,
        raw_z: world_z as f32,
        warped_x: world_x as f32,
        warped_z: world_z as f32,
        world_y: world_y as f32,
        depth: depth as f32,
        column_height: column_height as f32,
        ..GraphEvalContext::default()
    };
    let graph_value = eval_graph_value_3d_cpu(
        compiled_graphs,
        compiled.cave_graph_id,
        seed,
        graph_context,
    );
    let graph_hit = graph_value >= compiled.cave_graph_threshold;
    match compiled.cave_graph_mode {
        CAVE_GRAPH_MODE_AND => layers_hit && graph_hit,
        CAVE_GRAPH_MODE_REPLACE => graph_hit,
        _ => layers_hit || graph_hit,
    }
}

fn evaluate_layer_cpu(
    seed: u32,
    layer_index: u32,
    layer: &CaveLayerGpu,
    depth: i32,
    world_position: [i32; 3],
    width_scale: f32,
) -> bool {
    if (layer.flags & CAVE_LAYER_FLAG_ENABLED) == 0 {
        return false;
    }
    let [world_x, world_y, world_z] = world_position;
    if depth < layer.depth_min
        || depth > layer.depth_max
        || world_y < layer.altitude_min
        || world_y > layer.altitude_max
    {
        return false;
    }
    let depth_span = (layer.depth_max - layer.depth_min).max(1) as f32;
    let depth_ratio = ((depth - layer.depth_min) as f32 / depth_span).clamp(0.0, 1.0);
    let width = (layer.threshold + layer.deep_widening * depth_ratio) * width_scale;
    if width <= 0.0 {
        return false;
    }

    let mut sample_x = world_x as f32;
    let mut sample_y = world_y as f32 * layer.vertical_stretch;
    let mut sample_z = world_z as f32;
    let base_seed = seed
        ^ layer.seed_offset
        ^ layer_index.wrapping_add(1).wrapping_mul(LAYER_SEED_MIX);

    if layer.warp_amplitude > 0.0 && layer.warp_frequency > 0.0 {
        let mut warp_state = fnl_create_state((base_seed ^ WARP_SEED_MIX) as i32);
        warp_state.noise_type = FNL_NOISE_OPENSIMPLEX2;
        warp_state.frequency = layer.warp_frequency;
        warp_state.octaves = 1;
        warp_state.fractal_type = FNL_FRACTAL_NONE;
        sample_x += fnl_get_noise_3d(warp_state, sample_x, sample_y, sample_z)
            * layer.warp_amplitude;
        warp_state.seed = (base_seed ^ WARP_SEED_MIX.rotate_left(7)) as i32;
        sample_z += fnl_get_noise_3d(warp_state, sample_x, sample_y, sample_z)
            * layer.warp_amplitude;
        warp_state.seed = (base_seed ^ WARP_SEED_MIX.rotate_left(13)) as i32;
        sample_y += fnl_get_noise_3d(warp_state, sample_x, sample_y, sample_z)
            * layer.warp_amplitude
            * 0.5;
    }

    let mut state = fnl_create_state(base_seed as i32);
    state.noise_type = gpu_noise_type_to_fnl(layer.noise_type);
    state.fractal_type = if layer.octaves > 1 {
        gpu_fractal_type_to_fnl(layer.fractal_type)
    } else {
        FNL_FRACTAL_NONE
    };
    state.frequency = layer.frequency;
    state.octaves = layer.octaves.max(1) as i32;
    state.lacunarity = if layer.lacunarity > 0.0 {
        layer.lacunarity
    } else {
        2.0
    };
    state.gain = if layer.gain > 0.0 { layer.gain } else { 0.5 };

    match layer.kind {
        CAVE_LAYER_KIND_CAVERN => {
            fnl_get_noise_3d(state, sample_x, sample_y, sample_z) > (1.0 - width)
        }
        CAVE_LAYER_KIND_FISSURE => {
            fnl_get_noise_3d(state, sample_x, sample_y, sample_z).abs() <= width
        }
        _ => {
            let first_seed = if layer.seed_offset == 0 && layer_index == 0 {
                seed ^ TUNNEL_SEED_MIX
            } else {
                base_seed
            };
            let second_seed = if layer.seed_offset == 0 && layer_index == 0 {
                seed ^ 2u32.wrapping_mul(TUNNEL_SEED_MIX)
            } else {
                base_seed ^ TUNNEL_SEED_MIX
            };
            state.seed = first_seed as i32;
            if fnl_get_noise_3d(state, sample_x, sample_y, sample_z).abs() > width {
                return false;
            }
            state.seed = second_seed as i32;
            fnl_get_noise_3d(state, sample_x, sample_y, sample_z).abs() <= width
        }
    }
}

fn validate_document(document: &CaveConfigDocument) -> Result<(), CaveConfigError> {
    if document.world_floor < 0 {
        return Err(CaveConfigError::InvalidField(
            "'world_floor' deve ser >= 0".to_owned(),
        ));
    }
    if document.maximum_depth < 0 {
        return Err(CaveConfigError::InvalidField(
            "'maximum_depth' deve ser >= 0".to_owned(),
        ));
    }
    if document.minimum_roof < 0 {
        return Err(CaveConfigError::InvalidField(
            "'minimum_roof' deve ser >= 0".to_owned(),
        ));
    }
    if !(0..=MAX_CAVE_WATER_GUARD_RADIUS).contains(&document.water_guard_radius) {
        return Err(CaveConfigError::InvalidField(format!(
            "'water_guard_radius' deve ficar entre 0 e {MAX_CAVE_WATER_GUARD_RADIUS}"
        )));
    }
    if document.entrances.frequency <= 0.0 || !document.entrances.frequency.is_finite() {
        return Err(CaveConfigError::InvalidField(
            "'entrances.frequency' deve ser > 0".to_owned(),
        ));
    }
    if !(1..=MAX_CAVE_OCTAVES).contains(&document.entrances.octaves) {
        return Err(CaveConfigError::InvalidField(format!(
            "'entrances.octaves' deve ficar entre 1 e {MAX_CAVE_OCTAVES}"
        )));
    }
    if document.entrances.full <= document.entrances.start {
        return Err(CaveConfigError::InvalidField(
            "'entrances.full' deve ser maior que 'entrances.start'".to_owned(),
        ));
    }
    if document.layers.len() > MAX_CAVE_LAYERS {
        return Err(CaveConfigError::InvalidField(format!(
            "numero de camadas ({}) excede o maximo ({MAX_CAVE_LAYERS})",
            document.layers.len()
        )));
    }
    for (index, layer) in document.layers.iter().enumerate() {
        if !(1..=MAX_CAVE_OCTAVES).contains(&layer.octaves) {
            return Err(CaveConfigError::InvalidField(format!(
                "layers[{index}].octaves deve ficar entre 1 e {MAX_CAVE_OCTAVES}"
            )));
        }
        if layer.frequency <= 0.0 || !layer.frequency.is_finite() {
            return Err(CaveConfigError::InvalidField(format!(
                "layers[{index}].frequency deve ser > 0"
            )));
        }
        if layer.threshold <= 0.0 || !layer.threshold.is_finite() {
            return Err(CaveConfigError::InvalidField(format!(
                "layers[{index}].threshold deve ser > 0"
            )));
        }
        if layer.vertical_stretch <= 0.0 || !layer.vertical_stretch.is_finite() {
            return Err(CaveConfigError::InvalidField(format!(
                "layers[{index}].vertical_stretch deve ser > 0"
            )));
        }
        if layer.depth_max < layer.depth_min {
            return Err(CaveConfigError::InvalidField(format!(
                "layers[{index}].depth_max deve ser >= depth_min"
            )));
        }
        if layer.altitude_max < layer.altitude_min {
            return Err(CaveConfigError::InvalidField(format!(
                "layers[{index}].altitude_max deve ser >= altitude_min"
            )));
        }
    }
    Ok(())
}

fn default_true() -> bool {
    true
}

fn default_octaves() -> u32 {
    1
}

fn default_world_floor() -> i32 {
    CAVE_DEFAULT_WORLD_FLOOR
}

fn default_maximum_depth() -> i32 {
    CAVE_DEFAULT_MAXIMUM_DEPTH
}

fn default_minimum_roof() -> i32 {
    CAVE_DEFAULT_MINIMUM_ROOF
}

fn default_sea_margin() -> i32 {
    CAVE_DEFAULT_SEA_MARGIN
}

fn default_water_guard_radius() -> i32 {
    CAVE_DEFAULT_WATER_GUARD_RADIUS
}

fn default_entrance_frequency() -> f32 {
    CAVE_DEFAULT_ENTRANCE_FREQUENCY
}

fn default_entrance_start() -> f32 {
    CAVE_DEFAULT_ENTRANCE_START
}

fn default_entrance_full() -> f32 {
    CAVE_DEFAULT_ENTRANCE_FULL
}

fn default_entrance_seed_offset() -> u32 {
    3u32.wrapping_mul(TUNNEL_SEED_MIX)
}

fn default_max_altitude() -> i32 {
    MAX_WORLD_ALTITUDE
}

fn default_tunnel_frequency() -> f32 {
    CAVE_DEFAULT_TUNNEL_FREQUENCY
}

fn default_vertical_stretch() -> f32 {
    CAVE_DEFAULT_VERTICAL_STRETCH
}

fn default_tunnel_width() -> f32 {
    CAVE_DEFAULT_TUNNEL_WIDTH
}

fn default_deep_widening() -> f32 {
    CAVE_DEFAULT_DEEP_WIDENING
}

fn default_lacunarity() -> f32 {
    2.0
}

fn default_gain() -> f32 {
    0.5
}

fn default_warp_frequency() -> f32 {
    0.01
}

fn default_cave_graph_threshold() -> f32 {
    0.5
}

fn default_layers() -> Vec<CaveLayerDocument> {
    vec![CaveLayerDocument::default()]
}

fn noise_type_to_u32(noise_type: CaveNoiseType) -> u32 {
    match noise_type {
        CaveNoiseType::Simplex => BIOME_NOISE_TYPE_SIMPLEX,
        CaveNoiseType::Perlin => BIOME_NOISE_TYPE_PERLIN,
        CaveNoiseType::Cellular => BIOME_NOISE_TYPE_CELLULAR,
    }
}

fn gpu_noise_type_to_fnl(noise_type: u32) -> i32 {
    match noise_type {
        BIOME_NOISE_TYPE_PERLIN => FNL_NOISE_PERLIN,
        BIOME_NOISE_TYPE_CELLULAR => FNL_NOISE_CELLULAR,
        _ => FNL_NOISE_OPENSIMPLEX2,
    }
}

fn fractal_type_to_u32(fractal_type: CaveFractalType) -> u32 {
    match fractal_type {
        CaveFractalType::None => 0,
        CaveFractalType::Fbm => 1,
        CaveFractalType::Ridged => 2,
        CaveFractalType::Pingpong => 3,
    }
}

fn gpu_fractal_type_to_fnl(fractal_type: u32) -> i32 {
    match fractal_type {
        1 => FNL_FRACTAL_FBM,
        2 => FNL_FRACTAL_RIDGED,
        3 => FNL_FRACTAL_PINGPONG,
        _ => FNL_FRACTAL_NONE,
    }
}

fn layer_kind_to_u32(kind: CaveLayerKind) -> u32 {
    match kind {
        CaveLayerKind::Tunnel => CAVE_LAYER_KIND_TUNNEL,
        CaveLayerKind::Cavern => CAVE_LAYER_KIND_CAVERN,
        CaveLayerKind::Fissure => CAVE_LAYER_KIND_FISSURE,
    }
}

fn graph_mode_to_u32(mode: CaveGraphMode) -> u32 {
    match mode {
        CaveGraphMode::Or => CAVE_GRAPH_MODE_OR,
        CaveGraphMode::And => CAVE_GRAPH_MODE_AND,
        CaveGraphMode::Replace => CAVE_GRAPH_MODE_REPLACE,
    }
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let span = edge1 - edge0;
    let factor = if span.abs() > 1e-6 {
        ((value - edge0) / span).clamp(0.0, 1.0)
    } else if value >= edge1 {
        1.0
    } else {
        0.0
    };
    factor * factor * (3.0 - 2.0 * factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caves_default_compiles_and_respects_floor_roof_and_carving() {
        let graphs = CompiledNoiseGraphs::default();
        let compiled =
            CompiledCaveConfig::from_json_or_default("", &graphs).expect("default valido");
        assert!(compiled.is_enabled());
        assert_eq!(compiled.layers.len(), 1);
        assert!(!evaluate_cave_carve_cpu(
            &compiled,
            &graphs,
            13388,
            150,
            false,
            [10, 60, 10],
            1.0
        ));
        assert!(!evaluate_cave_carve_cpu(
            &compiled,
            &graphs,
            13388,
            150,
            true,
            [10, 3, 10],
            1.0
        ));
        let mut carved_count = 0usize;
        for z in 0..32 {
            for y in 20..120 {
                for x in 0..32 {
                    if evaluate_cave_carve_cpu(
                        &compiled,
                        &graphs,
                        13388,
                        150,
                        true,
                        [x, y, z],
                        1.0,
                    ) {
                        carved_count += 1;
                    }
                }
            }
        }
        assert!(carved_count > 0);
    }

    #[test]
    fn caves_validation_rejects_excessive_layers_and_invalid_water_guard() {
        let graphs = CompiledNoiseGraphs::default();
        let mut document = CaveConfigDocument::default();
        document.water_guard_radius = MAX_CAVE_WATER_GUARD_RADIUS + 1;
        assert!(CompiledCaveConfig::compile(&document, &graphs).is_err());

        document.water_guard_radius = 8;
        document.layers = vec![CaveLayerDocument::default(); MAX_CAVE_LAYERS + 1];
        assert!(CompiledCaveConfig::compile(&document, &graphs).is_err());
    }
}
