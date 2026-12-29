use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::noise_graph::{CompiledNoiseGraphs, GraphEvalContext, eval_graph_value_3d_cpu};
use crate::types::{
    BIOME_FLAG_UNDERGROUND, BIOME_NOISE_TYPE_CELLULAR, BIOME_NOISE_TYPE_PERLIN,
    BIOME_NOISE_TYPE_SIMPLEX, BiomeDefinition, MAX_UNDERGROUND_BIOMES,
    MAX_UNDERGROUND_FLOOR_DEPTH, NOISE_GRAPH_INVALID_ID, UndergroundBiomeGpu,
    UndergroundClimateGpu,
};
use crate::worldgen::{
    FNL_FRACTAL_FBM, FNL_FRACTAL_NONE, FNL_NOISE_CELLULAR, FNL_NOISE_OPENSIMPLEX2,
    FNL_NOISE_PERLIN, fnl_create_state, fnl_get_noise_3d,
};

pub const UNDERGROUND_CLIMATE_GRID_STEP: i32 = 4;
// bit 0 = enabled | bit 1 = carving allowed
pub const UNDERGROUND_BIOME_FLAG_ENABLED: u32 = 1;
pub const UNDERGROUND_BIOME_FLAG_ALLOW_CARVING: u32 = 2;

const CLIMATE_TEMP_SALT: u32 = 0x51F0_1001;
const CLIMATE_HUM_SALT: u32 = 0x51F0_2002;
const CLIMATE_WEIRD_SALT: u32 = 0x51F0_3003;
const MAX_CLIMATE_OCTAVES: u32 = 4;
const MAX_WORLD_ALTITUDE: i32 = 32_767;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UndergroundClimateDocument {
    #[serde(default = "default_temp_frequency")]
    pub temperature_frequency: f32,
    #[serde(default = "default_hum_frequency")]
    pub humidity_frequency: f32,
    #[serde(default = "default_weird_frequency")]
    pub weirdness_frequency: f32,
    #[serde(default = "default_vertical_scale")]
    pub vertical_scale: f32,
    #[serde(default)]
    pub noise_type: u32,
    #[serde(default = "default_octaves")]
    pub octaves: u32,
    #[serde(default)]
    pub temperature_graph: Option<String>,
    #[serde(default)]
    pub humidity_graph: Option<String>,
    #[serde(default)]
    pub weirdness_graph: Option<String>,
    #[serde(default)]
    pub seed_offset: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UndergroundBiomeDocument {
    pub biome_index: u32,
    #[serde(default)]
    pub depth_min: i32,
    #[serde(default = "default_depth_max")]
    pub depth_max: i32,
    #[serde(default)]
    pub altitude_min: i32,
    #[serde(default = "default_max_altitude")]
    pub altitude_max: i32,
    #[serde(default)]
    pub climate_target: [f32; 3],
    #[serde(default = "default_one")]
    pub climate_weight: f32,
    #[serde(default)]
    pub deep_block: u32,
    #[serde(default)]
    pub floor_block: u32,
    #[serde(default)]
    pub subsurface_block: u32,
    #[serde(default)]
    pub wall_block: u32,
    #[serde(default)]
    pub ceiling_block: u32,
    #[serde(default = "default_one_u32")]
    pub floor_depth: u32,
    #[serde(default = "default_one")]
    pub cave_width_scale: f32,
    #[serde(default = "default_true")]
    pub cave_carving: bool,
    #[serde(default)]
    pub surface_biomes: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UndergroundBiomesPayload {
    #[serde(default)]
    pub climate: UndergroundClimateDocument,
    #[serde(default)]
    pub biomes: Vec<UndergroundBiomeDocument>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompiledUndergroundBiomes {
    pub climate: UndergroundClimateGpu,
    pub biomes: Vec<UndergroundBiomeGpu>,
    pub surface_filters: Vec<u32>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum UndergroundBiomesError {
    #[error("biomas subterraneos invalidos: JSON ({0})")]
    InvalidJson(String),
    #[error("biomas subterraneos invalidos: {0}")]
    InvalidField(String),
    #[error("grafo climatico subterraneo '{0}' nao encontrado")]
    UnknownGraph(String),
}

impl Default for UndergroundClimateDocument {
    fn default() -> Self {
        Self {
            temperature_frequency: 0.004,
            humidity_frequency: 0.0045,
            weirdness_frequency: 0.005,
            vertical_scale: 1.5,
            noise_type: BIOME_NOISE_TYPE_SIMPLEX,
            octaves: 2,
            temperature_graph: None,
            humidity_graph: None,
            weirdness_graph: None,
            seed_offset: 0,
        }
    }
}

impl Default for CompiledUndergroundBiomes {
    fn default() -> Self {
        Self {
            climate: UndergroundClimateGpu {
                temperature_frequency: 0.004,
                humidity_frequency: 0.0045,
                weirdness_frequency: 0.005,
                vertical_scale: 1.5,
                noise_type: BIOME_NOISE_TYPE_SIMPLEX,
                octaves: 2,
                temperature_graph_id: NOISE_GRAPH_INVALID_ID,
                humidity_graph_id: NOISE_GRAPH_INVALID_ID,
                weirdness_graph_id: NOISE_GRAPH_INVALID_ID,
                seed_offset: 0,
                flags: 0,
                reserved: 0,
            },
            biomes: Vec::new(),
            surface_filters: Vec::new(),
        }
    }
}

impl CompiledUndergroundBiomes {
    pub fn from_json_or_fallback(
        json_source: &str,
        fallback_biomes: &[BiomeDefinition],
        surface_biome_count: usize,
        compiled_graphs: &CompiledNoiseGraphs,
    ) -> Result<Self, UndergroundBiomesError> {
        if json_source.trim().is_empty() {
            return Ok(Self::synthesize_from_biome_definitions(
                fallback_biomes,
                surface_biome_count,
            ));
        }
        let payload: UndergroundBiomesPayload = serde_json::from_str(json_source)
            .map_err(|error| UndergroundBiomesError::InvalidJson(error.to_string()))?;
        Self::compile(&payload, compiled_graphs)
    }

    pub fn synthesize_from_biome_definitions(
        biomes: &[BiomeDefinition],
        surface_biome_count: usize,
    ) -> Self {
        let mut result = Self::default();
        for (index, biome) in biomes.iter().enumerate().skip(surface_biome_count) {
            if (biome.flags & BIOME_FLAG_UNDERGROUND) == 0 {
                continue;
            }
            result.biomes.push(UndergroundBiomeGpu {
                biome_index: index as u32,
                flags: UNDERGROUND_BIOME_FLAG_ENABLED | UNDERGROUND_BIOME_FLAG_ALLOW_CARVING,
                depth_min: biome.cave_depth_range[0] as i32,
                depth_max: biome.cave_depth_range[1] as i32,
                altitude_min: 0,
                altitude_max: MAX_WORLD_ALTITUDE,
                climate_target: [biome.centro_climatico[0], biome.centro_climatico[1], 0.0],
                climate_weight: 1.0,
                deep_block: biome.bloco_profundo,
                floor_block: biome.bloco_superficie,
                subsurface_block: biome.bloco_subsuperficie,
                wall_block: biome.bloco_profundo,
                ceiling_block: biome.bloco_profundo,
                floor_depth: 1,
                cave_width_scale: 1.0,
                surface_filter_first: 0,
                surface_filter_count: 0,
                reserved: 0,
            });
        }
        result
    }

    pub fn compile(
        payload: &UndergroundBiomesPayload,
        compiled_graphs: &CompiledNoiseGraphs,
    ) -> Result<Self, UndergroundBiomesError> {
        let climate_doc = &payload.climate;
        if climate_doc.temperature_frequency <= 0.0
            || climate_doc.humidity_frequency <= 0.0
            || climate_doc.weirdness_frequency <= 0.0
            || climate_doc.vertical_scale <= 0.0
        {
            return Err(UndergroundBiomesError::InvalidField(
                "frequencias e vertical_scale do clima subterraneo devem ser > 0".to_owned(),
            ));
        }
        if !(1..=MAX_CLIMATE_OCTAVES).contains(&climate_doc.octaves) {
            return Err(UndergroundBiomesError::InvalidField(format!(
                "octaves climatico deve ficar entre 1 e {MAX_CLIMATE_OCTAVES}"
            )));
        }
        if payload.biomes.len() > MAX_UNDERGROUND_BIOMES {
            return Err(UndergroundBiomesError::InvalidField(format!(
                "quantidade de biomas subterraneos ({}) excede o maximo ({MAX_UNDERGROUND_BIOMES})",
                payload.biomes.len()
            )));
        }

        let resolve_graph = |name: Option<&String>| -> Result<u32, UndergroundBiomesError> {
            match name.map(|value| value.trim()) {
                Some(graph_name) if !graph_name.is_empty() => {
                    let id = compiled_graphs.find_graph_id(graph_name);
                    if id == NOISE_GRAPH_INVALID_ID {
                        return Err(UndergroundBiomesError::UnknownGraph(graph_name.to_owned()));
                    }
                    Ok(id)
                }
                _ => Ok(NOISE_GRAPH_INVALID_ID),
            }
        };

        let climate = UndergroundClimateGpu {
            temperature_frequency: climate_doc.temperature_frequency,
            humidity_frequency: climate_doc.humidity_frequency,
            weirdness_frequency: climate_doc.weirdness_frequency,
            vertical_scale: climate_doc.vertical_scale,
            noise_type: climate_doc.noise_type,
            octaves: climate_doc.octaves,
            temperature_graph_id: resolve_graph(climate_doc.temperature_graph.as_ref())?,
            humidity_graph_id: resolve_graph(climate_doc.humidity_graph.as_ref())?,
            weirdness_graph_id: resolve_graph(climate_doc.weirdness_graph.as_ref())?,
            seed_offset: climate_doc.seed_offset,
            flags: 0,
            reserved: 0,
        };

        let mut biomes = Vec::with_capacity(payload.biomes.len());
        let mut surface_filters = Vec::new();
        for (index, biome) in payload.biomes.iter().enumerate() {
            if biome.depth_max < biome.depth_min {
                return Err(UndergroundBiomesError::InvalidField(format!(
                    "biomes[{index}].depth_max deve ser >= depth_min"
                )));
            }
            if biome.altitude_max < biome.altitude_min {
                return Err(UndergroundBiomesError::InvalidField(format!(
                    "biomes[{index}].altitude_max deve ser >= altitude_min"
                )));
            }
            if !(1..=MAX_UNDERGROUND_FLOOR_DEPTH).contains(&biome.floor_depth) {
                return Err(UndergroundBiomesError::InvalidField(format!(
                    "biomes[{index}].floor_depth deve ficar entre 1 e {MAX_UNDERGROUND_FLOOR_DEPTH}"
                )));
            }
            if !(0.25..=2.5).contains(&biome.cave_width_scale) {
                return Err(UndergroundBiomesError::InvalidField(format!(
                    "biomes[{index}].cave_width_scale deve ficar entre 0.25 e 2.5"
                )));
            }
            let filter_first = surface_filters.len() as u32;
            surface_filters.extend_from_slice(&biome.surface_biomes);
            let mut flags = UNDERGROUND_BIOME_FLAG_ENABLED;
            if biome.cave_carving {
                flags |= UNDERGROUND_BIOME_FLAG_ALLOW_CARVING;
            }
            biomes.push(UndergroundBiomeGpu {
                biome_index: biome.biome_index,
                flags,
                depth_min: biome.depth_min,
                depth_max: biome.depth_max,
                altitude_min: biome.altitude_min,
                altitude_max: biome.altitude_max,
                climate_target: biome.climate_target,
                climate_weight: if biome.climate_weight > 0.0 {
                    biome.climate_weight
                } else {
                    1.0
                },
                deep_block: biome.deep_block,
                floor_block: biome.floor_block,
                subsurface_block: biome.subsurface_block,
                wall_block: biome.wall_block,
                ceiling_block: biome.ceiling_block,
                floor_depth: biome.floor_depth,
                cave_width_scale: biome.cave_width_scale,
                surface_filter_first: filter_first,
                surface_filter_count: biome.surface_biomes.len() as u32,
                reserved: 0,
            });
        }

        Ok(Self {
            climate,
            biomes,
            surface_filters,
        })
    }
}

pub fn sample_underground_climate_lattice_cpu(
    compiled: &CompiledUndergroundBiomes,
    compiled_graphs: &CompiledNoiseGraphs,
    seed: u32,
    world_position: [i32; 3],
    column_height: i32,
) -> [f32; 3] {
    let step = UNDERGROUND_CLIMATE_GRID_STEP;
    let base = world_position.map(|value| value.div_euclid(step));
    let frac = [
        (world_position[0] - base[0] * step) as f32 / step as f32,
        (world_position[1] - base[1] * step) as f32 / step as f32,
        (world_position[2] - base[2] * step) as f32 / step as f32,
    ];
    let mut corners = [[0.0f32; 3]; 8];
    for (index, corner) in corners.iter_mut().enumerate() {
        let cx = (base[0] + (index & 1) as i32) * step;
        let cy = (base[1] + ((index >> 1) & 1) as i32) * step;
        let cz = (base[2] + ((index >> 2) & 1) as i32) * step;
        *corner = sample_underground_climate_exact_cpu(
            compiled,
            compiled_graphs,
            seed,
            [cx, cy, cz],
            column_height,
        );
    }
    let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    let x00 = lerp3(corners[0], corners[1], frac[0]);
    let x10 = lerp3(corners[2], corners[3], frac[0]);
    let x01 = lerp3(corners[4], corners[5], frac[0]);
    let x11 = lerp3(corners[6], corners[7], frac[0]);
    let y0 = lerp3(x00, x10, frac[1]);
    let y1 = lerp3(x01, x11, frac[1]);
    lerp3(y0, y1, frac[2])
}

pub fn select_underground_biome_cpu(
    compiled: &CompiledUndergroundBiomes,
    surface_biome_index: u32,
    world_y: i32,
    depth: i32,
    climate: [f32; 3],
) -> Option<(usize, &UndergroundBiomeGpu)> {
    let mut best: Option<(usize, &UndergroundBiomeGpu, f32)> = None;
    for (entry_index, biome) in compiled.biomes.iter().enumerate() {
        if (biome.flags & UNDERGROUND_BIOME_FLAG_ENABLED) == 0 {
            continue;
        }
        if depth < biome.depth_min
            || depth > biome.depth_max
            || world_y < biome.altitude_min
            || world_y > biome.altitude_max
        {
            continue;
        }
        if biome.surface_filter_count > 0 {
            let start = biome.surface_filter_first as usize;
            let end = start + biome.surface_filter_count as usize;
            if let Some(allowed) = compiled.surface_filters.get(start..end)
                && !allowed.contains(&surface_biome_index)
            {
                continue;
            }
        }
        let dt = climate[0] - biome.climate_target[0];
        let dh = climate[1] - biome.climate_target[1];
        let dw = climate[2] - biome.climate_target[2];
        let distance_sq = (dt * dt + dh * dh + dw * dw) * biome.climate_weight;
        if best.is_none_or(|(_, _, best_dist)| distance_sq < best_dist) {
            best = Some((entry_index, biome, distance_sq));
        }
    }
    best.map(|(entry_index, biome, _)| (entry_index, biome))
}

pub fn evaluate_underground_biome_cpu(
    compiled: &CompiledUndergroundBiomes,
    compiled_graphs: &CompiledNoiseGraphs,
    seed: u32,
    surface_biome_index: u32,
    column_height: i32,
    world_position: [i32; 3],
) -> Option<u32> {
    let depth = column_height - world_position[1];
    if depth < 0 || compiled.biomes.is_empty() {
        return None;
    }
    let climate = sample_underground_climate_lattice_cpu(
        compiled,
        compiled_graphs,
        seed,
        world_position,
        column_height,
    );
    select_underground_biome_cpu(
        compiled,
        surface_biome_index,
        world_position[1],
        depth,
        climate,
    )
    .map(|(_, biome)| biome.biome_index)
}

fn sample_underground_climate_exact_cpu(
    compiled: &CompiledUndergroundBiomes,
    compiled_graphs: &CompiledNoiseGraphs,
    seed: u32,
    world_position: [i32; 3],
    column_height: i32,
) -> [f32; 3] {
    let climate = &compiled.climate;
    let base_seed = seed ^ climate.seed_offset;
    let context = GraphEvalContext {
        raw_x: world_position[0] as f32,
        raw_z: world_position[2] as f32,
        warped_x: world_position[0] as f32,
        warped_z: world_position[2] as f32,
        world_y: world_position[1] as f32,
        depth: (column_height - world_position[1]) as f32,
        column_height: column_height as f32,
        ..GraphEvalContext::default()
    };
    let sample_channel = |graph_id: u32, salt: u32, frequency: f32| {
        if graph_id != NOISE_GRAPH_INVALID_ID {
            eval_graph_value_3d_cpu(compiled_graphs, graph_id, base_seed ^ salt, context)
        } else {
            let mut state = fnl_create_state((base_seed ^ salt) as i32);
            state.noise_type = match climate.noise_type {
                BIOME_NOISE_TYPE_PERLIN => FNL_NOISE_PERLIN,
                BIOME_NOISE_TYPE_CELLULAR => FNL_NOISE_CELLULAR,
                _ => FNL_NOISE_OPENSIMPLEX2,
            };
            state.frequency = frequency;
            state.octaves = climate.octaves.max(1) as i32;
            state.fractal_type = if climate.octaves > 1 {
                FNL_FRACTAL_FBM
            } else {
                FNL_FRACTAL_NONE
            };
            fnl_get_noise_3d(
                state,
                world_position[0] as f32,
                world_position[1] as f32 * climate.vertical_scale,
                world_position[2] as f32,
            )
        }
    };
    [
        sample_channel(
            climate.temperature_graph_id,
            CLIMATE_TEMP_SALT,
            climate.temperature_frequency,
        ),
        sample_channel(
            climate.humidity_graph_id,
            CLIMATE_HUM_SALT,
            climate.humidity_frequency,
        ),
        sample_channel(
            climate.weirdness_graph_id,
            CLIMATE_WEIRD_SALT,
            climate.weirdness_frequency,
        ),
    ]
}

fn default_temp_frequency() -> f32 {
    0.004
}

fn default_hum_frequency() -> f32 {
    0.0045
}

fn default_weird_frequency() -> f32 {
    0.005
}

fn default_vertical_scale() -> f32 {
    1.5
}

fn default_octaves() -> u32 {
    2
}

fn default_depth_max() -> i32 {
    160
}

fn default_max_altitude() -> i32 {
    MAX_WORLD_ALTITUDE
}

fn default_one() -> f32 {
    1.0
}

fn default_one_u32() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underground_biomes_selects_by_3d_climate_depth_and_surface_filter() {
        let graphs = CompiledNoiseGraphs::default();
        let payload = UndergroundBiomesPayload {
            climate: UndergroundClimateDocument::default(),
            biomes: vec![
                UndergroundBiomeDocument {
                    biome_index: 18,
                    depth_min: 0,
                    depth_max: 60,
                    altitude_min: 0,
                    altitude_max: 256,
                    climate_target: [0.5, 0.5, 0.0],
                    climate_weight: 1.0,
                    deep_block: 10,
                    floor_block: 11,
                    subsurface_block: 12,
                    wall_block: 10,
                    ceiling_block: 10,
                    floor_depth: 1,
                    cave_width_scale: 1.1,
                    cave_carving: true,
                    surface_biomes: vec![0, 1],
                },
                UndergroundBiomeDocument {
                    biome_index: 19,
                    depth_min: 40,
                    depth_max: 160,
                    altitude_min: 0,
                    altitude_max: 100,
                    climate_target: [-0.5, -0.5, 0.0],
                    climate_weight: 1.0,
                    deep_block: 20,
                    floor_block: 21,
                    subsurface_block: 22,
                    wall_block: 20,
                    ceiling_block: 20,
                    floor_depth: 2,
                    cave_width_scale: 1.4,
                    cave_carving: true,
                    surface_biomes: Vec::new(),
                },
            ],
        };
        let compiled = CompiledUndergroundBiomes::compile(&payload, &graphs).expect("compila");
        let shallow = select_underground_biome_cpu(&compiled, 0, 90, 20, [0.4, 0.4, 0.0]);
        assert_eq!(shallow.map(|(_, biome)| biome.biome_index), Some(18));
        let filtered_out = select_underground_biome_cpu(&compiled, 5, 90, 20, [0.4, 0.4, 0.0]);
        assert!(filtered_out.is_none());
        let deep = select_underground_biome_cpu(&compiled, 5, 50, 90, [-0.4, -0.4, 0.0]);
        assert_eq!(deep.map(|(_, biome)| biome.biome_index), Some(19));
    }

    #[test]
    fn underground_biomes_synthesizes_fallback_from_biome_definitions() {
        let surface = BiomeDefinition::default();
        let cave = BiomeDefinition {
            flags: BIOME_FLAG_UNDERGROUND,
            cave_depth_range: [20, 120],
            bloco_superficie: 7,
            bloco_subsuperficie: 8,
            bloco_profundo: 9,
            centro_climatico: [0.2, 0.3],
            ..BiomeDefinition::default()
        };
        let compiled =
            CompiledUndergroundBiomes::synthesize_from_biome_definitions(&[surface, cave], 1);
        assert_eq!(compiled.biomes.len(), 1);
        assert_eq!(compiled.biomes[0].biome_index, 1);
        assert_eq!(compiled.biomes[0].floor_block, 7);
        assert_eq!(compiled.biomes[0].depth_min, 20);
        assert_eq!(compiled.biomes[0].depth_max, 120);
    }
}
