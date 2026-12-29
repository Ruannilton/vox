use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::format::{VpackBlockTag, VpackOreRule, fnv1a_64};
use crate::types::{
    MAX_ORE_PROXIMITY_RADIUS, MAX_ORE_RULES, MAX_ORE_VEIN_SIZE, OreBiomeChance, OreProximityRule,
    OreReplacePair, OreRuleGpu,
};

pub const ORE_CELL_SIZE: i32 = 16;
pub const ORE_CHUNK_SIZE: i32 = 32;
pub const ORE_CELLS_PER_CHUNK_AXIS: i32 = 2;

pub const ORE_SHAPE_CLUSTER: u32 = 0;
pub const ORE_SHAPE_ELLIPSOID: u32 = 1;
pub const ORE_SHAPE_SHEET: u32 = 2;
pub const ORE_SHAPE_SCATTERED: u32 = 3;

pub const ORE_AIR_ANY: u32 = 0;
pub const ORE_AIR_AVOID: u32 = 1;
pub const ORE_AIR_REQUIRE: u32 = 2;

// bit 0 = triangular distribution | bit 1 = uses climate bounds
pub const ORE_FLAG_TRIANGULAR: u32 = 1;
pub const ORE_FLAG_CLIMATE: u32 = 2;

// bit 0 = matches hydrological water
pub const ORE_PROXIMITY_FLAG_HYDROLOGY_WATER: u32 = 1;

const UNLIMITED_ALTITUDE: i32 = 1_000_000;
const UNLIMITED_VALUE: f32 = 1.0e9;
const MAX_VEINS_PER_CHUNK: f32 = 64.0;
const FACE_OFFSETS_6: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OreVeinShape {
    #[default]
    Cluster,
    Ellipsoid,
    Sheet,
    Scattered,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OreAirExposure {
    #[default]
    Any,
    Avoid,
    Require,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OreDistributionKind {
    #[default]
    Uniform,
    Triangular,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OreIntRange {
    pub min: Option<i32>,
    pub max: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OreFloatRange {
    pub min: Option<f32>,
    pub max: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OreDistributionDocument {
    #[serde(default)]
    pub kind: OreDistributionKind,
    pub peak: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OreReplaceDocument {
    pub host: String,
    pub block: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OreBiomeChanceDocument {
    pub biome: String,
    pub chance: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OreProximityDocument {
    pub block: Option<String>,
    pub tag: Option<String>,
    #[serde(default = "default_proximity_radius")]
    pub radius: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OreRuleDocument {
    pub name: String,
    pub block: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub host_blocks: Vec<String>,
    #[serde(default)]
    pub replace_map: Vec<OreReplaceDocument>,
    #[serde(default)]
    pub biomes: Vec<String>,
    #[serde(default)]
    pub biome_chances: Vec<OreBiomeChanceDocument>,
    pub altitude: Option<OreIntRange>,
    pub depth: Option<OreIntRange>,
    pub distribution: Option<OreDistributionDocument>,
    pub temperature: Option<OreFloatRange>,
    pub humidity: Option<OreFloatRange>,
    #[serde(default = "default_veins_per_chunk")]
    pub veins_per_chunk: f32,
    #[serde(default = "default_chance")]
    pub chance: f32,
    #[serde(default = "default_vein_size")]
    pub vein_size: OreIntRange,
    #[serde(default)]
    pub vein_shape: OreVeinShape,
    #[serde(default)]
    pub air_exposure: OreAirExposure,
    #[serde(default)]
    pub air_exposure_discard_chance: f32,
    #[serde(default)]
    pub avoid_blocks: Vec<OreProximityDocument>,
    #[serde(default)]
    pub near_blocks: Vec<OreProximityDocument>,
    #[serde(default)]
    pub priority: i32,
}

pub struct OreCatalog<'a> {
    pub block_names: &'a [String],
    pub block_tags: &'a [VpackBlockTag],
    pub biome_names: &'a [String],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompiledOreRules {
    pub rules: Vec<OreRuleGpu>,
    pub host_blocks: Vec<u32>,
    pub replace_pairs: Vec<OreReplacePair>,
    pub biome_chances: Vec<OreBiomeChance>,
    pub proximity_rules: Vec<OreProximityRule>,
    pub proximity_blocks: Vec<u32>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum OreRulesError {
    #[error("regra de minerio '{ore}': JSON invalido ({message})")]
    InvalidJson { ore: String, message: String },
    #[error("regra de minerio '{ore}': {message}")]
    InvalidField { ore: String, message: String },
    #[error("quantidade de regras de minerio ({0}) excede o maximo ({MAX_ORE_RULES})")]
    TooManyRules(usize),
}

impl CompiledOreRules {
    pub fn compile(
        sources: &[VpackOreRule],
        catalog: &OreCatalog<'_>,
    ) -> Result<Self, OreRulesError> {
        if sources.len() > MAX_ORE_RULES {
            return Err(OreRulesError::TooManyRules(sources.len()));
        }
        let mut block_by_name = HashMap::with_capacity(catalog.block_names.len());
        for (index, name) in catalog.block_names.iter().enumerate() {
            block_by_name.insert(name.as_str(), index as u32);
        }
        let mut blocks_by_tag: HashMap<&str, Vec<u32>> = HashMap::new();
        for entry in catalog.block_tags {
            if let Some(&block_id) = block_by_name.get(entry.block_name.as_str()) {
                blocks_by_tag
                    .entry(entry.tag_name.as_str())
                    .or_default()
                    .push(block_id);
            }
        }
        let mut biome_by_name = HashMap::with_capacity(catalog.biome_names.len());
        for (index, name) in catalog.biome_names.iter().enumerate() {
            biome_by_name.insert(name.as_str(), index as u32);
        }

        let mut parsed = Vec::with_capacity(sources.len());
        for source in sources {
            let document: OreRuleDocument =
                serde_json::from_str(&source.json_source).map_err(|error| {
                    OreRulesError::InvalidJson {
                        ore: source.ore_name.clone(),
                        message: error.to_string(),
                    }
                })?;
            parsed.push((source.ore_name.as_str(), document));
        }
        parsed.sort_by(|left, right| {
            right
                .1
                .priority
                .cmp(&left.1.priority)
                .then_with(|| left.0.cmp(right.0))
        });

        let mut compiled = Self::default();
        for (ore_name, document) in parsed {
            let rule = compile_single_rule(
                ore_name,
                &document,
                &block_by_name,
                &blocks_by_tag,
                &biome_by_name,
                catalog.biome_names.len(),
                &mut compiled,
            )?;
            compiled.rules.push(rule);
        }
        Ok(compiled)
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

pub fn evaluate_chunk_ores_cpu(
    compiled: &CompiledOreRules,
    seed: u32,
    chunk_coord: [i32; 3],
    surface_height: impl Fn(i32, i32) -> i32,
    sample_base_block: impl Fn(i32, i32, i32) -> u32,
    sample_biome: impl Fn(i32, i32, i32) -> u32,
    sample_climate: impl Fn(i32, i32, i32) -> [f32; 2],
) -> Vec<u32> {
    let origin = chunk_coord.map(|value| value * ORE_CHUNK_SIZE);
    let mut chunk = vec![0u32; (ORE_CHUNK_SIZE * ORE_CHUNK_SIZE * ORE_CHUNK_SIZE) as usize];
    for local_z in 0..ORE_CHUNK_SIZE {
        for local_y in 0..ORE_CHUNK_SIZE {
            for local_x in 0..ORE_CHUNK_SIZE {
                let index = local_index(local_x, local_y, local_z);
                chunk[index] = sample_base_block(
                    origin[0] + local_x,
                    origin[1] + local_y,
                    origin[2] + local_z,
                );
            }
        }
    }

    let read_block = |chunk_data: &[u32], world_x: i32, world_y: i32, world_z: i32| -> u32 {
        let local_x = world_x - origin[0];
        let local_y = world_y - origin[1];
        let local_z = world_z - origin[2];
        if (0..ORE_CHUNK_SIZE).contains(&local_x)
            && (0..ORE_CHUNK_SIZE).contains(&local_y)
            && (0..ORE_CHUNK_SIZE).contains(&local_z)
        {
            chunk_data[local_index(local_x, local_y, local_z)]
        } else {
            sample_base_block(world_x, world_y, world_z)
        }
    };

    let base_cell = chunk_coord.map(|value| value * ORE_CELLS_PER_CHUNK_AXIS);
    for rule in &compiled.rules {
        for cell_z in (base_cell[2] - 1)..=(base_cell[2] + ORE_CELLS_PER_CHUNK_AXIS) {
            for cell_y in (base_cell[1] - 1)..=(base_cell[1] + ORE_CELLS_PER_CHUNK_AXIS) {
                for cell_x in (base_cell[0] - 1)..=(base_cell[0] + ORE_CELLS_PER_CHUNK_AXIS) {
                    let cell_seed = hash_combine(&[
                        seed,
                        rule.identity_hash,
                        cell_x as u32,
                        cell_y as u32,
                        cell_z as u32,
                    ]);
                    let center_x = cell_x * ORE_CELL_SIZE + ORE_CELL_SIZE / 2;
                    let center_y = cell_y * ORE_CELL_SIZE + ORE_CELL_SIZE / 2;
                    let center_z = cell_z * ORE_CELL_SIZE + ORE_CELL_SIZE / 2;
                    let biome_index = sample_biome(center_x, center_y, center_z);
                    let biome_mult = biome_multiplier(compiled, rule, biome_index);
                    if biome_mult <= 0.0 {
                        continue;
                    }
                    let expected = (rule.veins_per_chunk / 8.0) * biome_mult;
                    let mut vein_count = expected.floor() as u32;
                    if hash_unit(hash_combine(&[cell_seed, 0xBEEF])) < (expected - vein_count as f32)
                    {
                        vein_count += 1;
                    }
                    for vein_index in 0..vein_count {
                        let vein_seed = hash_combine(&[cell_seed, vein_index, 0x7A11]);
                        if rule.chance < 1.0
                            && hash_unit(hash_combine(&[vein_seed, 1])) >= rule.chance
                        {
                            continue;
                        }
                        let anchor = [
                            cell_x * ORE_CELL_SIZE
                                + (hash_combine(&[vein_seed, 2]) % ORE_CELL_SIZE as u32) as i32,
                            cell_y * ORE_CELL_SIZE
                                + (hash_combine(&[vein_seed, 3]) % ORE_CELL_SIZE as u32) as i32,
                            cell_z * ORE_CELL_SIZE
                                + (hash_combine(&[vein_seed, 4]) % ORE_CELL_SIZE as u32) as i32,
                        ];
                        if anchor[1] < rule.altitude_min || anchor[1] > rule.altitude_max {
                            continue;
                        }
                        let anchor_depth = surface_height(anchor[0], anchor[2]) - anchor[1];
                        if anchor_depth < rule.depth_min || anchor_depth > rule.depth_max {
                            continue;
                        }
                        if (rule.flags & ORE_FLAG_TRIANGULAR) != 0 {
                            let span = (rule.distribution_peak - rule.altitude_min)
                                .abs()
                                .max((rule.altitude_max - rule.distribution_peak).abs())
                                .max(1) as f32;
                            let accept = (1.0
                                - (anchor[1] - rule.distribution_peak).abs() as f32 / span)
                                .max(0.0);
                            if hash_unit(hash_combine(&[vein_seed, 5])) >= accept {
                                continue;
                            }
                        }
                        if (rule.flags & ORE_FLAG_CLIMATE) != 0 {
                            let climate = sample_climate(anchor[0], anchor[1], anchor[2]);
                            if climate[0] < rule.temperature_min
                                || climate[0] > rule.temperature_max
                                || climate[1] < rule.humidity_min
                                || climate[1] > rule.humidity_max
                            {
                                continue;
                            }
                        }
                        let size_span = (rule.vein_size_max - rule.vein_size_min + 1).max(1);
                        let vein_size =
                            rule.vein_size_min + (hash_combine(&[vein_seed, 6]) % size_span);
                        let offsets = generate_vein_offsets(vein_seed, vein_size, rule.vein_shape);
                        let mut writes = Vec::new();
                        for (offset_index, offset) in offsets.iter().enumerate() {
                            let world_x = anchor[0] + offset[0];
                            let world_y = anchor[1] + offset[1];
                            let world_z = anchor[2] + offset[2];
                            let local_x = world_x - origin[0];
                            let local_y = world_y - origin[1];
                            let local_z = world_z - origin[2];
                            if !(0..ORE_CHUNK_SIZE).contains(&local_x)
                                || !(0..ORE_CHUNK_SIZE).contains(&local_y)
                                || !(0..ORE_CHUNK_SIZE).contains(&local_z)
                            {
                                continue;
                            }
                            if world_y < rule.altitude_min || world_y > rule.altitude_max {
                                continue;
                            }
                            let depth = surface_height(world_x, world_z) - world_y;
                            if depth < rule.depth_min || depth > rule.depth_max {
                                continue;
                            }
                            let idx = local_index(local_x, local_y, local_z);
                            let host = chunk[idx];
                            if !rule_accepts_host(compiled, rule, host) {
                                continue;
                            }
                            let exposed = FACE_OFFSETS_6.iter().any(|face| {
                                read_block(
                                    &chunk,
                                    world_x + face[0],
                                    world_y + face[1],
                                    world_z + face[2],
                                ) == 0
                            });
                            if (rule.air_exposure_mode == ORE_AIR_AVOID && exposed)
                                || (rule.air_exposure_mode == ORE_AIR_REQUIRE && !exposed)
                            {
                                continue;
                            }
                            if exposed
                                && rule.air_exposure_discard_chance > 0.0
                                && hash_unit(hash_combine(&[
                                    vein_seed,
                                    offset_index as u32,
                                    0xA1B2,
                                ])) < rule.air_exposure_discard_chance
                            {
                                continue;
                            }
                            if violates_proximity(
                                compiled,
                                rule.avoid_first,
                                rule.avoid_count,
                                [world_x, world_y, world_z],
                                true,
                                |x, y, z| read_block(&chunk, x, y, z),
                            ) || violates_proximity(
                                compiled,
                                rule.near_first,
                                rule.near_count,
                                [world_x, world_y, world_z],
                                false,
                                |x, y, z| read_block(&chunk, x, y, z),
                            ) {
                                continue;
                            }
                            writes.push((idx, resolve_replacement(compiled, rule, host)));
                        }
                        for (idx, block_id) in writes {
                            chunk[idx] = block_id;
                        }
                    }
                }
            }
        }
    }
    chunk
}

fn compile_single_rule(
    ore_name: &str,
    document: &OreRuleDocument,
    block_by_name: &HashMap<&str, u32>,
    blocks_by_tag: &HashMap<&str, Vec<u32>>,
    biome_by_name: &HashMap<&str, u32>,
    biome_count: usize,
    compiled: &mut CompiledOreRules,
) -> Result<OreRuleGpu, OreRulesError> {
    let default_block_id = *block_by_name
        .get(document.block.as_str())
        .ok_or_else(|| OreRulesError::InvalidField {
            ore: ore_name.to_owned(),
            message: format!("bloco '{}' nao encontrado", document.block),
        })?;
    if !(0.0..=MAX_VEINS_PER_CHUNK).contains(&document.veins_per_chunk) {
        return Err(OreRulesError::InvalidField {
            ore: ore_name.to_owned(),
            message: format!("'veins_per_chunk' deve ficar entre 0 e {MAX_VEINS_PER_CHUNK}"),
        });
    }
    if !(0.0..=1.0).contains(&document.chance) {
        return Err(OreRulesError::InvalidField {
            ore: ore_name.to_owned(),
            message: "'chance' deve ficar entre 0 e 1".to_owned(),
        });
    }
    if !(0.0..=1.0).contains(&document.air_exposure_discard_chance) {
        return Err(OreRulesError::InvalidField {
            ore: ore_name.to_owned(),
            message: "'air_exposure_discard_chance' deve ficar entre 0 e 1".to_owned(),
        });
    }
    let vein_size_min = document.vein_size.min.unwrap_or(1).max(1) as u32;
    let vein_size_max = document
        .vein_size
        .max
        .unwrap_or(vein_size_min as i32)
        .max(vein_size_min as i32) as u32;
    if vein_size_max > MAX_ORE_VEIN_SIZE {
        return Err(OreRulesError::InvalidField {
            ore: ore_name.to_owned(),
            message: format!("'vein_size.max' deve ser <= {MAX_ORE_VEIN_SIZE}"),
        });
    }

    let host_first = compiled.host_blocks.len() as u32;
    for host_ref in &document.host_blocks {
        let resolved = resolve_block_or_tag(ore_name, host_ref, block_by_name, blocks_by_tag)?;
        compiled.host_blocks.extend_from_slice(&resolved);
    }
    let host_count = compiled.host_blocks.len() as u32 - host_first;

    let replace_first = compiled.replace_pairs.len() as u32;
    for entry in &document.replace_map {
        let host_id = *block_by_name
            .get(entry.host.as_str())
            .ok_or_else(|| OreRulesError::InvalidField {
                ore: ore_name.to_owned(),
                message: format!("replace_map.host '{}' nao encontrado", entry.host),
            })?;
        let ore_id = *block_by_name
            .get(entry.block.as_str())
            .ok_or_else(|| OreRulesError::InvalidField {
                ore: ore_name.to_owned(),
                message: format!("replace_map.block '{}' nao encontrado", entry.block),
            })?;
        compiled.replace_pairs.push(OreReplacePair {
            host_block_id: host_id,
            ore_block_id: ore_id,
        });
    }
    let replace_count = compiled.replace_pairs.len() as u32 - replace_first;

    let mut biome_chance_map: HashMap<u32, f32> = HashMap::new();
    if !document.biomes.is_empty() {
        for index in 0..biome_count {
            biome_chance_map.insert(index as u32, 0.0);
        }
        for biome_name in &document.biomes {
            let biome_index = *biome_by_name
                .get(biome_name.as_str())
                .ok_or_else(|| OreRulesError::InvalidField {
                    ore: ore_name.to_owned(),
                    message: format!("bioma '{biome_name}' nao encontrado"),
                })?;
            biome_chance_map.insert(biome_index, 1.0);
        }
    }
    for entry in &document.biome_chances {
        if entry.chance < 0.0 || !entry.chance.is_finite() {
            return Err(OreRulesError::InvalidField {
                ore: ore_name.to_owned(),
                message: format!("biome_chances['{}'] deve ser >= 0", entry.biome),
            });
        }
        let biome_index = *biome_by_name
            .get(entry.biome.as_str())
            .ok_or_else(|| OreRulesError::InvalidField {
                ore: ore_name.to_owned(),
                message: format!("bioma '{}' nao encontrado", entry.biome),
            })?;
        biome_chance_map.insert(biome_index, entry.chance);
    }
    let mut biome_entries: Vec<(u32, f32)> = biome_chance_map.into_iter().collect();
    biome_entries.sort_unstable_by_key(|(biome_index, _)| *biome_index);
    let biome_chance_first = compiled.biome_chances.len() as u32;
    for (biome_index, multiplier) in biome_entries {
        compiled.biome_chances.push(OreBiomeChance {
            biome_index,
            multiplier,
        });
    }
    let biome_chance_count = compiled.biome_chances.len() as u32 - biome_chance_first;

    let avoid_first = compiled.proximity_rules.len() as u32;
    for entry in &document.avoid_blocks {
        push_proximity_rule(ore_name, entry, block_by_name, blocks_by_tag, compiled)?;
    }
    let avoid_count = compiled.proximity_rules.len() as u32 - avoid_first;

    let near_first = compiled.proximity_rules.len() as u32;
    for entry in &document.near_blocks {
        push_proximity_rule(ore_name, entry, block_by_name, blocks_by_tag, compiled)?;
    }
    let near_count = compiled.proximity_rules.len() as u32 - near_first;

    let altitude_min = document
        .altitude
        .as_ref()
        .and_then(|range| range.min)
        .unwrap_or(0);
    let altitude_max = document
        .altitude
        .as_ref()
        .and_then(|range| range.max)
        .unwrap_or(UNLIMITED_ALTITUDE);
    let depth_min = document
        .depth
        .as_ref()
        .and_then(|range| range.min)
        .unwrap_or(0);
    let depth_max = document
        .depth
        .as_ref()
        .and_then(|range| range.max)
        .unwrap_or(UNLIMITED_ALTITUDE);

    let mut flags = 0u32;
    let distribution_peak = match document.distribution.as_ref() {
        Some(dist) if dist.kind == OreDistributionKind::Triangular => {
            flags |= ORE_FLAG_TRIANGULAR;
            dist.peak.unwrap_or((altitude_min + altitude_max) / 2)
        }
        _ => (altitude_min + altitude_max) / 2,
    };
    if document.temperature.is_some() || document.humidity.is_some() {
        flags |= ORE_FLAG_CLIMATE;
    }

    Ok(OreRuleGpu {
        identity_hash: fnv1a_64(ore_name.as_bytes()) as u32,
        default_block_id,
        flags,
        vein_shape: match document.vein_shape {
            OreVeinShape::Cluster => ORE_SHAPE_CLUSTER,
            OreVeinShape::Ellipsoid => ORE_SHAPE_ELLIPSOID,
            OreVeinShape::Sheet => ORE_SHAPE_SHEET,
            OreVeinShape::Scattered => ORE_SHAPE_SCATTERED,
        },
        air_exposure_mode: match document.air_exposure {
            OreAirExposure::Any => ORE_AIR_ANY,
            OreAirExposure::Avoid => ORE_AIR_AVOID,
            OreAirExposure::Require => ORE_AIR_REQUIRE,
        },
        altitude_min,
        altitude_max,
        depth_min,
        depth_max,
        distribution_peak,
        vein_size_min,
        vein_size_max,
        veins_per_chunk: document.veins_per_chunk,
        chance: document.chance,
        air_exposure_discard_chance: document.air_exposure_discard_chance,
        temperature_min: document
            .temperature
            .as_ref()
            .and_then(|range| range.min)
            .unwrap_or(-UNLIMITED_VALUE),
        temperature_max: document
            .temperature
            .as_ref()
            .and_then(|range| range.max)
            .unwrap_or(UNLIMITED_VALUE),
        humidity_min: document
            .humidity
            .as_ref()
            .and_then(|range| range.min)
            .unwrap_or(-UNLIMITED_VALUE),
        humidity_max: document
            .humidity
            .as_ref()
            .and_then(|range| range.max)
            .unwrap_or(UNLIMITED_VALUE),
        host_first,
        host_count,
        replace_first,
        replace_count,
        biome_chance_first,
        biome_chance_count,
        avoid_first,
        avoid_count,
        near_first,
        near_count,
        priority: document.priority,
        reserved: [0; 2],
    })
}

fn push_proximity_rule(
    ore_name: &str,
    entry: &OreProximityDocument,
    block_by_name: &HashMap<&str, u32>,
    blocks_by_tag: &HashMap<&str, Vec<u32>>,
    compiled: &mut CompiledOreRules,
) -> Result<(), OreRulesError> {
    if !(1..=MAX_ORE_PROXIMITY_RADIUS).contains(&entry.radius) {
        return Err(OreRulesError::InvalidField {
            ore: ore_name.to_owned(),
            message: format!("'radius' deve ficar entre 1 e {MAX_ORE_PROXIMITY_RADIUS}"),
        });
    }
    let block_first = compiled.proximity_blocks.len() as u32;
    let mut flags = 0u32;
    match (entry.block.as_deref(), entry.tag.as_deref()) {
        (Some(block_name), None) => {
            if matches!(block_name, "air" | "core:air") {
                compiled.proximity_blocks.push(0);
            } else if matches!(block_name, "water" | "core:water") {
                flags |= ORE_PROXIMITY_FLAG_HYDROLOGY_WATER;
            } else {
                let block_id = *block_by_name.get(block_name).ok_or_else(|| {
                    OreRulesError::InvalidField {
                        ore: ore_name.to_owned(),
                        message: format!("bloco de proximidade '{block_name}' nao encontrado"),
                    }
                })?;
                compiled.proximity_blocks.push(block_id);
            }
        }
        (None, Some(tag_name)) => {
            let trimmed = tag_name.strip_prefix('#').unwrap_or(tag_name);
            let blocks = blocks_by_tag
                .get(trimmed)
                .ok_or_else(|| OreRulesError::InvalidField {
                    ore: ore_name.to_owned(),
                    message: format!("tag de proximidade '#{trimmed}' nao encontrada"),
                })?;
            compiled.proximity_blocks.extend_from_slice(blocks);
        }
        _ => {
            return Err(OreRulesError::InvalidField {
                ore: ore_name.to_owned(),
                message: "regra de proximidade exige exatamente 'block' ou 'tag'".to_owned(),
            });
        }
    }
    let block_count = compiled.proximity_blocks.len() as u32 - block_first;
    compiled.proximity_rules.push(OreProximityRule {
        block_first,
        block_count,
        radius: entry.radius,
        flags,
    });
    Ok(())
}

fn resolve_block_or_tag(
    ore_name: &str,
    reference: &str,
    block_by_name: &HashMap<&str, u32>,
    blocks_by_tag: &HashMap<&str, Vec<u32>>,
) -> Result<Vec<u32>, OreRulesError> {
    if let Some(tag_name) = reference.strip_prefix('#') {
        blocks_by_tag
            .get(tag_name)
            .cloned()
            .ok_or_else(|| OreRulesError::InvalidField {
                ore: ore_name.to_owned(),
                message: format!("tag '#{tag_name}' nao encontrada"),
            })
    } else {
        block_by_name
            .get(reference)
            .copied()
            .map(|block_id| vec![block_id])
            .ok_or_else(|| OreRulesError::InvalidField {
                ore: ore_name.to_owned(),
                message: format!("bloco '{reference}' nao encontrado"),
            })
    }
}

fn biome_multiplier(compiled: &CompiledOreRules, rule: &OreRuleGpu, biome_index: u32) -> f32 {
    if rule.biome_chance_count == 0 {
        return 1.0;
    }
    let start = rule.biome_chance_first as usize;
    let end = start + rule.biome_chance_count as usize;
    compiled
        .biome_chances
        .get(start..end)
        .and_then(|entries| {
            entries
                .iter()
                .find(|entry| entry.biome_index == biome_index)
                .map(|entry| entry.multiplier)
        })
        .unwrap_or(1.0)
}

fn rule_accepts_host(compiled: &CompiledOreRules, rule: &OreRuleGpu, host_block: u32) -> bool {
    if rule.host_count == 0 {
        return host_block != 0;
    }
    let start = rule.host_first as usize;
    let end = start + rule.host_count as usize;
    compiled
        .host_blocks
        .get(start..end)
        .is_some_and(|hosts| hosts.contains(&host_block))
}

fn resolve_replacement(compiled: &CompiledOreRules, rule: &OreRuleGpu, host_block: u32) -> u32 {
    let start = rule.replace_first as usize;
    let end = start + rule.replace_count as usize;
    compiled
        .replace_pairs
        .get(start..end)
        .and_then(|pairs| {
            pairs
                .iter()
                .find(|pair| pair.host_block_id == host_block)
                .map(|pair| pair.ore_block_id)
        })
        .unwrap_or(rule.default_block_id)
}

fn violates_proximity(
    compiled: &CompiledOreRules,
    first: u32,
    count: u32,
    world_pos: [i32; 3],
    reject_when_found: bool,
    read_block: impl Fn(i32, i32, i32) -> u32,
) -> bool {
    let start = first as usize;
    let end = start + count as usize;
    let Some(rules) = compiled.proximity_rules.get(start..end) else {
        return false;
    };
    for prox in rules {
        let b_start = prox.block_first as usize;
        let b_end = b_start + prox.block_count as usize;
        let targets = compiled.proximity_blocks.get(b_start..b_end).unwrap_or(&[]);
        let radius = prox.radius as i32;
        let radius_sq = radius * radius;
        let mut found = false;
        'scan: for dz in -radius..=radius {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if (dx == 0 && dy == 0 && dz == 0)
                        || dx * dx + dy * dy + dz * dz > radius_sq
                    {
                        continue;
                    }
                    let neighbor = read_block(world_pos[0] + dx, world_pos[1] + dy, world_pos[2] + dz);
                    if targets.contains(&neighbor) {
                        found = true;
                        break 'scan;
                    }
                }
            }
        }
        if reject_when_found == found {
            return true;
        }
    }
    false
}

fn generate_vein_offsets(anchor_hash: u32, size: u32, shape: u32) -> Vec<[i32; 3]> {
    let mut offsets = vec![[0, 0, 0]];
    if size <= 1 {
        return offsets;
    }
    let max_radius = 7i32;
    let target_len = size as usize;
    match shape {
        ORE_SHAPE_ELLIPSOID => {
            let radius_xz = ((size as f32 * 0.35).cbrt() * 1.4).round().max(1.0) as i32;
            let radius_y = ((radius_xz as f32) * 0.8).round().max(1.0) as i32;
            let mut candidates = Vec::new();
            for dz in -radius_xz..=radius_xz {
                for dy in -radius_y..=radius_y {
                    for dx in -radius_xz..=radius_xz {
                        if dx == 0 && dy == 0 && dz == 0 {
                            continue;
                        }
                        let dist = (dx as f32 / radius_xz as f32).powi(2)
                            + (dy as f32 / radius_y as f32).powi(2)
                            + (dz as f32 / radius_xz as f32).powi(2);
                        if dist <= 1.0 {
                            let score = dist
                                + hash_unit(hash_combine(&[
                                    anchor_hash,
                                    dx as u32,
                                    dy as u32,
                                    dz as u32,
                                ])) * 0.35;
                            candidates.push((score, [dx, dy, dz]));
                        }
                    }
                }
            }
            candidates.sort_by(|left, right| left.0.total_cmp(&right.0));
            for (_, coord) in candidates.into_iter().take(target_len - 1) {
                offsets.push(coord);
            }
        }
        ORE_SHAPE_SHEET => {
            let radius = ((size as f32).sqrt() as i32).clamp(1, max_radius);
            let mut candidates = Vec::new();
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    let dy = ((hash_unit(hash_combine(&[anchor_hash, dx as u32, dz as u32])) - 0.5)
                        * 1.2)
                        .round() as i32;
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    let dist = dx * dx + dz * dz;
                    if dist <= radius * radius + 1 {
                        let score = dist as f32
                            + hash_unit(hash_combine(&[
                                anchor_hash,
                                dx as u32,
                                dy as u32,
                                dz as u32,
                                0x5EED,
                            ])) * 1.5;
                        candidates.push((score, [dx, dy, dz]));
                    }
                }
            }
            candidates.sort_by(|left, right| left.0.total_cmp(&right.0));
            for (_, coord) in candidates.into_iter().take(target_len - 1) {
                offsets.push(coord);
            }
        }
        ORE_SHAPE_SCATTERED => {
            let mut attempts = 0u32;
            while offsets.len() < target_len && attempts < size * 10 {
                let dx = (hash_combine(&[anchor_hash, attempts, 1]) % 9) as i32 - 4;
                let dy = (hash_combine(&[anchor_hash, attempts, 2]) % 7) as i32 - 3;
                let dz = (hash_combine(&[anchor_hash, attempts, 3]) % 9) as i32 - 4;
                let coord = [dx, dy, dz];
                if !offsets.contains(&coord) {
                    offsets.push(coord);
                }
                attempts += 1;
            }
        }
        _ => {
            let mut cursor = [0i32; 3];
            let mut step = 0u32;
            while offsets.len() < target_len && step < size * 8 {
                let direction = (hash_combine(&[anchor_hash, step, 0xC105]) % 6) as usize;
                let next = [
                    cursor[0] + FACE_OFFSETS_6[direction][0],
                    cursor[1] + FACE_OFFSETS_6[direction][1],
                    cursor[2] + FACE_OFFSETS_6[direction][2],
                ];
                if next.iter().all(|axis| axis.abs() <= max_radius) {
                    cursor = next;
                    if !offsets.contains(&cursor) {
                        offsets.push(cursor);
                    }
                }
                step += 1;
            }
        }
    }
    offsets
}

fn local_index(local_x: i32, local_y: i32, local_z: i32) -> usize {
    (local_x | (local_z << 5) | (local_y << 10)) as usize
}

fn wang_hash(mut value: u32) -> u32 {
    value = (value ^ 61) ^ (value >> 16);
    value = value.wrapping_add(value << 3);
    value ^= value >> 4;
    value = value.wrapping_mul(0x27D4_EB2D);
    value ^ (value >> 15)
}

fn hash_combine(values: &[u32]) -> u32 {
    let mut state = 0x9E37_79B9u32;
    for &item in values {
        state = wang_hash(state ^ item);
    }
    state
}

fn hash_unit(value: u32) -> f32 {
    (value & 0x00FF_FFFF) as f32 / 16_777_216.0
}

fn default_proximity_radius() -> u32 {
    2
}

fn default_veins_per_chunk() -> f32 {
    8.0
}

fn default_chance() -> f32 {
    1.0
}

fn default_vein_size() -> OreIntRange {
    OreIntRange {
        min: Some(4),
        max: Some(8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ores_compile_sort_by_priority_and_evaluate_deterministically() {
        let block_names = vec![
            "core:air".to_owned(),
            "core:stone".to_owned(),
            "core:deepslate".to_owned(),
            "core:iron_ore".to_owned(),
            "core:deepslate_iron_ore".to_owned(),
            "core:diamond_ore".to_owned(),
        ];
        let block_tags = vec![
            VpackBlockTag {
                tag_name: "core:natural_stone".to_owned(),
                block_name: "core:stone".to_owned(),
            },
            VpackBlockTag {
                tag_name: "core:natural_stone".to_owned(),
                block_name: "core:deepslate".to_owned(),
            },
        ];
        let biome_names = vec!["core:prado".to_owned(), "core:deserto".to_owned()];
        let catalog = OreCatalog {
            block_names: &block_names,
            block_tags: &block_tags,
            biome_names: &biome_names,
        };
        let sources = vec![
            VpackOreRule {
                ore_name: "core:iron".to_owned(),
                json_source: r##"{
                    "name": "core:iron",
                    "block": "core:iron_ore",
                    "host_blocks": ["#core:natural_stone"],
                    "replace_map": [{"host": "core:deepslate", "block": "core:deepslate_iron_ore"}],
                    "biomes": ["core:prado"],
                    "altitude": {"min": 4, "max": 64},
                    "veins_per_chunk": 16.0,
                    "vein_size": {"min": 4, "max": 8},
                    "priority": 10
                }"##
                .to_owned(),
            },
            VpackOreRule {
                ore_name: "core:diamond".to_owned(),
                json_source: r##"{
                    "name": "core:diamond",
                    "block": "core:diamond_ore",
                    "host_blocks": ["#core:natural_stone"],
                    "altitude": {"min": 4, "max": 28},
                    "veins_per_chunk": 12.0,
                    "vein_size": {"min": 3, "max": 6},
                    "air_exposure": "avoid",
                    "priority": 50
                }"##
                .to_owned(),
            },
        ];
        let compiled = CompiledOreRules::compile(&sources, &catalog).expect("minerio compila");
        assert_eq!(compiled.rules.len(), 2);
        assert!(compiled.rules[0].priority > compiled.rules[1].priority);

        let chunk_a = evaluate_chunk_ores_cpu(
            &compiled,
            13388,
            [0, 0, 0],
            |_, _| 100,
            |_, y, _| if y < 16 { 2 } else { 1 },
            |_, _, _| 0,
            |_, _, _| [0.0, 0.0],
        );
        let chunk_b = evaluate_chunk_ores_cpu(
            &compiled,
            13388,
            [0, 0, 0],
            |_, _| 100,
            |_, y, _| if y < 16 { 2 } else { 1 },
            |_, _, _| 0,
            |_, _, _| [0.0, 0.0],
        );
        assert_eq!(chunk_a, chunk_b);
        assert!(chunk_a.contains(&3));
        assert!(chunk_a.contains(&4));
        assert!(chunk_a.contains(&5));
    }

    #[test]
    fn ores_rejects_invalid_vein_size_and_proximity_radius() {
        let block_names = vec!["core:air".to_owned(), "core:stone".to_owned()];
        let catalog = OreCatalog {
            block_names: &block_names,
            block_tags: &[],
            biome_names: &[],
        };
        let bad_vein = vec![VpackOreRule {
            ore_name: "core:bad".to_owned(),
            json_source: r#"{"name":"core:bad","block":"core:stone","vein_size":{"min":1,"max":128}}"#
                .to_owned(),
        }];
        assert!(CompiledOreRules::compile(&bad_vein, &catalog).is_err());

        let bad_radius = vec![VpackOreRule {
            ore_name: "core:bad2".to_owned(),
            json_source: r#"{"name":"core:bad2","block":"core:stone","avoid_blocks":[{"block":"core:air","radius":12}]}"#
                .to_owned(),
        }];
        assert!(CompiledOreRules::compile(&bad_radius, &catalog).is_err());
    }
}
