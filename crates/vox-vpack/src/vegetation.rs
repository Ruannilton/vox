use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use serde::Deserialize;
use thiserror::Error;

use crate::format::{VpackBlockTag, VpackVegetationRule, fnv1a_64};

pub const VEGETATION_TILE_SIZE: i32 = 32;
pub const VEGETATION_TILE_COLUMNS: usize = 1024;
pub const MAX_VEGETATION_SPECIES_PER_BIOME: usize = 64;
pub const MAX_VEGETATION_RADIUS: u32 = 32;
pub const MAX_VEGETATION_BLOCK_HEIGHT: u32 = 8;
pub const MAX_VEGETATION_GROUP_DISTANCE: u32 = 512;
pub const VEGETATION_WATER_DISTANCE_LIMIT: f32 = 32.0;

// bit 0 = usa clima | bit 1 = usa distancia da agua | bit 2 = usa grupos
pub const VEGETATION_FLAG_CLIMATE: u32 = 1;
pub const VEGETATION_FLAG_WATER: u32 = 2;
pub const VEGETATION_FLAG_GROUP: u32 = 4;

const DEFAULT_DENSITY: f32 = 0.1;
const DEFAULT_MINIMUM_WATER_DEPTH: f32 = 1.0;
const DEFAULT_STRUCTURE_PRIORITY: i32 = 100;
const DEFAULT_BLOCK_PRIORITY: i32 = 0;
const UNLIMITED_ALTITUDE: i32 = 1_000_000;
const UNLIMITED_VALUE: f32 = 1.0e9;
const DENSITY_SALT: u32 = 0x5EED_0001;
const GROUP_SALT: u32 = 0x5EED_0002;
const EDGE_SALT: u32 = 0x5EED_0003;
const RANK_SALT: u32 = 0x5EED_0004;
const INSTANCE_SALT: u32 = 0x5EED_0005;
const CAVE_SALT: u32 = 0x5EED_0006;
const GROUP_EDGE_LATTICE: i32 = 4;
const GROUP_EDGE_STRENGTH: f32 = 0.35;
const HASH_UNIT: f32 = 1.0 / 16_777_216.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct VegetationSiteRule {
    pub flags: u32,
    pub identity_hash: u32,
    pub soil_first: u32,
    pub soil_count: u32,
    pub altitude_min: i32,
    pub altitude_max: i32,
    pub slope_min: f32,
    pub slope_max: f32,
    pub temperature_min: f32,
    pub temperature_max: f32,
    pub humidity_min: f32,
    pub humidity_max: f32,
    pub water_distance_min: f32,
    pub water_distance_max: f32,
    pub density: f32,
    pub group_radius: f32,
    pub group_distance: i32,
    pub group_outside: f32,
    pub reserved: [u32; 2],
}

const _: () = assert!(core::mem::size_of::<VegetationSiteRule>() == 80);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VegetationContent {
    Block {
        block_id: u16,
        minimum_height: u32,
        maximum_height: u32,
    },
    Structure {
        structure_index: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VegetationLayer {
    Structures,
    Blocks,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VegetationPlace {
    #[default]
    Surface,
    CaveFloor,
    CaveCeiling,
    CaveWall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CavePlant {
    pub species_index: u16,
    pub block_id: u16,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum VegetationCondition {
    Biome,
    WaterDepth,
    Soil,
    Altitude,
    Slope,
    Temperature,
    Humidity,
    WaterDistance,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VegetationWaterDepth {
    pub minimum: f32,
    pub maximum: f32,
    pub can_emerge: bool,
}

#[derive(Clone, Debug)]
pub struct VegetationSpecies {
    pub name: String,
    pub content: VegetationContent,
    pub site: VegetationSiteRule,
    pub place: VegetationPlace,
    pub priority: i32,
    pub water_depth: VegetationWaterDepth,
    squared_conflict_limits: Vec<i32>,
    requirements: Vec<Requirement>,
    conflict_reach: i32,
}

#[derive(Clone, Debug, Default)]
pub struct VegetationRules {
    pub species: Vec<VegetationSpecies>,
    pub biome_species: Vec<Vec<u16>>,
    pub cave_species: Vec<Vec<u16>>,
    pub soil_blocks: Vec<u32>,
}

pub struct VegetationCatalog<'a> {
    pub block_names: &'a [String],
    pub block_tags: &'a [VpackBlockTag],
    pub structure_names: &'a [String],
    pub biome_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VegetationSite {
    pub height: u32,
    pub biome_index: u32,
    pub surface_block: u32,
    pub slope: f32,
    pub temperature: f32,
    pub humidity: f32,
    pub water_distance: f32,
    pub water_depth: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VegetationColumn {
    pub height: u16,
    pub biome_index: u16,
    pub water_blocks: u8,
    // bit i = especie i da lista do bioma quer nascer na coluna
    pub candidates: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VegetationPlacement {
    pub species_index: u16,
    pub ground: [i32; 3],
    pub water_blocks: u8,
    pub instance_seed: u32,
}

#[derive(Default)]
pub struct VegetationField {
    seed: u32,
    tiles: HashMap<[i32; 2], TileState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("area de vegetacao {0:?} ainda sem candidatas")]
pub struct MissingVegetationTile(pub [i32; 2]);

#[derive(Debug, Error, PartialEq)]
pub enum VegetationRulesError {
    #[error("especie '{species}': JSON invalido ({message})")]
    InvalidJson { species: String, message: String },
    #[error("especie '{species}': {message}")]
    InvalidField { species: String, message: String },
    #[error(
        "bioma {biome_index} tem {count} especies; o maximo e {MAX_VEGETATION_SPECIES_PER_BIOME}"
    )]
    TooManySpecies { biome_index: usize, count: usize },
}

#[derive(Clone, Debug)]
struct Requirement {
    species: Vec<u16>,
    radius: i32,
}

struct TileState {
    columns: Box<[VegetationColumn]>,
    decided: Box<[u64]>,
    surviving: Box<[u64]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    priority: i32,
    draw: u32,
    species_index: u16,
    position: [i32; 2],
}

#[derive(Clone, Copy)]
struct Candidate {
    rank: Rank,
    bit: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpeciesDocument {
    #[serde(rename = "name")]
    _name: String,
    block: Option<String>,
    structure: Option<String>,
    #[serde(default)]
    layer: VegetationPlace,
    height: Option<IntegerRange>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    biomes: Vec<usize>,
    #[serde(default)]
    soil: Vec<String>,
    altitude: Option<IntegerRange>,
    slope: Option<NumberRange>,
    temperature: Option<NumberRange>,
    humidity: Option<NumberRange>,
    water_distance: Option<NumberRange>,
    water_depth: Option<WaterDepthDocument>,
    density: Option<f32>,
    spacing: Option<u32>,
    group: Option<GroupDocument>,
    #[serde(default)]
    avoid: Vec<RelationDocument>,
    #[serde(default)]
    near: Vec<RelationDocument>,
    priority: Option<i32>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct IntegerRange {
    min: Option<i32>,
    max: Option<i32>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct NumberRange {
    min: Option<f32>,
    max: Option<f32>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct WaterDepthDocument {
    min: Option<f32>,
    max: Option<f32>,
    #[serde(default)]
    emerge: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupDocument {
    radius: u32,
    distance: u32,
    #[serde(default)]
    outside: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelationDocument {
    species: Option<String>,
    tag: Option<String>,
    radius: u32,
}

impl VegetationWaterDepth {
    const DRY: Self = Self {
        minimum: 0.0,
        maximum: 0.0,
        can_emerge: false,
    };

    fn contains(&self, water_depth: f32) -> bool {
        (self.minimum..=self.maximum).contains(&water_depth.max(0.0))
    }
}

impl VegetationColumn {
    pub fn restrict_to_water_depth(&mut self, rules: &VegetationRules, water_depth: f32) {
        self.water_blocks = water_depth.max(0.0) as u8;
        self.candidates = rules
            .biome_species
            .get(usize::from(self.biome_index))
            .map_or(0, |members| {
                candidate_bits(self.candidates)
                    .filter(|&bit| {
                        let species = &rules.species[usize::from(members[bit as usize])];
                        species.water_depth.contains(water_depth)
                    })
                    .fold(0, |mask, bit| mask | (1 << bit))
            });
    }
}

impl VegetationSpecies {
    pub fn layer(&self) -> VegetationLayer {
        match self.content {
            VegetationContent::Structure { .. } => VegetationLayer::Structures,
            VegetationContent::Block { .. } => VegetationLayer::Blocks,
        }
    }

    pub fn block_height(&self, placement: &VegetationPlacement) -> u32 {
        match self.content {
            VegetationContent::Block {
                minimum_height,
                maximum_height,
                ..
            } => {
                let height = minimum_height
                    + wang_hash(placement.instance_seed) % (maximum_height - minimum_height + 1);
                if placement.water_blocks == 0 || self.water_depth.can_emerge {
                    height
                } else {
                    height.min(u32::from(placement.water_blocks))
                }
            }
            VegetationContent::Structure { .. } => 0,
        }
    }
}

impl VegetationRules {
    pub fn compile(
        sources: &[VpackVegetationRule],
        catalog: &VegetationCatalog<'_>,
    ) -> Result<Self, VegetationRulesError> {
        let mut documents = Vec::with_capacity(sources.len());
        for source in sources {
            let document: SpeciesDocument =
                serde_json::from_str(&source.json_source).map_err(|error| {
                    VegetationRulesError::InvalidJson {
                        species: source.species_name.clone(),
                        message: error.to_string(),
                    }
                })?;
            documents.push((source.species_name.as_str(), document));
        }

        let mut rules = Self {
            species: Vec::with_capacity(documents.len()),
            biome_species: vec![Vec::new(); catalog.biome_count],
            cave_species: vec![Vec::new(); catalog.biome_count],
            soil_blocks: Vec::new(),
        };
        for (species_index, (name, document)) in documents.iter().enumerate() {
            let compiled = compile_species(name, document, catalog, &mut rules.soil_blocks)?;
            rules.species.push(compiled);
            let biome_members = if document.layer == VegetationPlace::Surface {
                &mut rules.biome_species
            } else {
                &mut rules.cave_species
            };
            for (biome_index, members) in biome_members.iter_mut().enumerate() {
                if document.biomes.is_empty() || document.biomes.contains(&biome_index) {
                    members.push(species_index as u16);
                }
            }
            if let Some(&unknown) = document
                .biomes
                .iter()
                .find(|&&index| index >= catalog.biome_count)
            {
                return Err(invalid(name, format!("bioma {unknown} nao existe")));
            }
        }
        for (biome_index, members) in rules.biome_species.iter().enumerate() {
            if members.len() > MAX_VEGETATION_SPECIES_PER_BIOME {
                return Err(VegetationRulesError::TooManySpecies {
                    biome_index,
                    count: members.len(),
                });
            }
        }
        rules.compile_relations(&documents)?;
        Ok(rules)
    }

    pub fn is_empty(&self) -> bool {
        self.species.is_empty()
    }

    pub fn site_candidates(&self, seed: u32, position: [i32; 2], site: &VegetationSite) -> u64 {
        let Some(members) = self.biome_species.get(site.biome_index as usize) else {
            return 0;
        };
        members
            .iter()
            .enumerate()
            .filter(|&(_, &species_index)| {
                let species = &self.species[species_index as usize];
                species.water_depth.contains(site.water_depth)
                    && self.accepts_site(&species.site, seed, position, site)
            })
            .fold(0, |mask, (bit, _)| mask | (1 << bit))
    }

    pub fn has_cave_species(&self) -> bool {
        self.cave_species.iter().any(|members| !members.is_empty())
    }

    pub fn cave_plant(
        &self,
        seed: u32,
        biome_index: u16,
        place: VegetationPlace,
        position: [i32; 3],
        support_block: u32,
    ) -> Option<CavePlant> {
        let [world_x, world_y, world_z] = position;
        let level_seed = wang_hash(seed ^ CAVE_SALT ^ world_y as u32);
        self.cave_species
            .get(usize::from(biome_index))?
            .iter()
            .filter_map(|&species_index| {
                let species = &self.species[usize::from(species_index)];
                let rule = &species.site;
                let soil_start = rule.soil_first as usize;
                let soil = &self.soil_blocks[soil_start..soil_start + rule.soil_count as usize];
                if species.place != place
                    || !(rule.altitude_min..=rule.altitude_max).contains(&world_y)
                    || !(soil.is_empty() || soil.contains(&support_block))
                {
                    return None;
                }
                let chance = rule.density * group_factor(rule, seed, [world_x, world_z]);
                let draw = position_hash(level_seed, rule.identity_hash, [world_x, world_z]);
                (hash_unit(draw) < chance).then_some((species.priority, draw, species_index))
            })
            .max()
            .and_then(|(_, draw, species_index)| {
                match self.species[usize::from(species_index)].content {
                    VegetationContent::Block {
                        block_id,
                        minimum_height,
                        maximum_height,
                    } => Some(CavePlant {
                        species_index,
                        block_id,
                        height: minimum_height
                            + wang_hash(draw ^ INSTANCE_SALT)
                                % (maximum_height - minimum_height + 1),
                    }),
                    VegetationContent::Structure { .. } => None,
                }
            })
    }

    pub fn unmet_condition(
        &self,
        species_index: usize,
        site: &VegetationSite,
    ) -> Option<VegetationCondition> {
        let accepts_biome = self
            .biome_species
            .get(site.biome_index as usize)
            .is_some_and(|members| members.contains(&(species_index as u16)));
        let species = &self.species[species_index];
        if !accepts_biome {
            Some(VegetationCondition::Biome)
        } else if !species.water_depth.contains(site.water_depth) {
            Some(VegetationCondition::WaterDepth)
        } else {
            self.unmet_site_condition(&species.site, site)
        }
    }

    fn unmet_site_condition(
        &self,
        rule: &VegetationSiteRule,
        site: &VegetationSite,
    ) -> Option<VegetationCondition> {
        let soil_start = rule.soil_first as usize;
        let soil = &self.soil_blocks[soil_start..soil_start + rule.soil_count as usize];
        let checks = [
            (
                VegetationCondition::Soil,
                soil.is_empty() || soil.contains(&site.surface_block),
            ),
            (
                VegetationCondition::Altitude,
                (rule.altitude_min..=rule.altitude_max).contains(&(site.height as i32)),
            ),
            (
                VegetationCondition::Slope,
                (rule.slope_min..=rule.slope_max).contains(&site.slope),
            ),
            (
                VegetationCondition::Temperature,
                (rule.temperature_min..=rule.temperature_max).contains(&site.temperature),
            ),
            (
                VegetationCondition::Humidity,
                (rule.humidity_min..=rule.humidity_max).contains(&site.humidity),
            ),
            (
                VegetationCondition::WaterDistance,
                (rule.water_distance_min..=rule.water_distance_max).contains(&site.water_distance),
            ),
        ];
        checks
            .into_iter()
            .find(|&(_, is_met)| !is_met)
            .map(|(condition, _)| condition)
    }

    fn accepts_site(
        &self,
        rule: &VegetationSiteRule,
        seed: u32,
        position: [i32; 2],
        site: &VegetationSite,
    ) -> bool {
        if self.unmet_site_condition(rule, site).is_some() {
            return false;
        }
        let chance = rule.density * group_factor(rule, seed, position);
        hash_unit(position_hash(
            seed ^ DENSITY_SALT,
            rule.identity_hash,
            position,
        )) < chance
    }

    fn compile_relations(
        &mut self,
        documents: &[(&str, SpeciesDocument)],
    ) -> Result<(), VegetationRulesError> {
        let species_count = self.species.len();
        let mut limits = vec![1i32; species_count * species_count];
        for (species_index, (name, document)) in documents.iter().enumerate() {
            let spacing = document.spacing.unwrap_or(1);
            if !(1..=MAX_VEGETATION_RADIUS).contains(&spacing) {
                return Err(invalid(
                    name,
                    format!("'spacing' deve ficar entre 1 e {MAX_VEGETATION_RADIUS}"),
                ));
            }
            let own_limit = &mut limits[species_index * species_count + species_index];
            *own_limit = (*own_limit).max((spacing * spacing) as i32);
            for relation in &document.avoid {
                let (targets, radius) = resolve_relation(name, "avoid", relation, documents)?;
                for target in targets {
                    if target == species_index && relation.species.is_none() {
                        continue;
                    }
                    let limit = radius * radius + 1;
                    for pair in [
                        species_index * species_count + target,
                        target * species_count + species_index,
                    ] {
                        limits[pair] = limits[pair].max(limit);
                    }
                }
            }
            for relation in &document.near {
                let (targets, radius) = resolve_relation(name, "near", relation, documents)?;
                let own_priority = self.species[species_index].priority;
                let stronger: Vec<u16> = targets
                    .iter()
                    .copied()
                    .filter(|&target| self.species[target].priority > own_priority)
                    .map(|target| target as u16)
                    .collect();
                if stronger.is_empty()
                    || (relation.species.is_some() && stronger.len() < targets.len())
                {
                    return Err(invalid(
                        name,
                        "'near' exige uma especie com 'priority' maior".to_owned(),
                    ));
                }
                self.species[species_index].requirements.push(Requirement {
                    species: stronger,
                    radius,
                });
            }
        }
        for (species_index, species) in self.species.iter_mut().enumerate() {
            let row = &limits[species_index * species_count..(species_index + 1) * species_count];
            species.squared_conflict_limits = row.to_vec();
            species.conflict_reach = row
                .iter()
                .map(|&limit| integer_square_root(limit - 1))
                .max()
                .unwrap_or(0);
        }
        Ok(())
    }
}

impl VegetationField {
    pub fn new(seed: u32) -> Self {
        Self {
            seed,
            tiles: HashMap::new(),
        }
    }

    pub fn contains(&self, tile: [i32; 2]) -> bool {
        self.tiles.contains_key(&tile)
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    pub fn insert(&mut self, tile: [i32; 2], columns: Box<[VegetationColumn]>) {
        assert_eq!(columns.len(), VEGETATION_TILE_COLUMNS);
        self.tiles.entry(tile).or_insert_with(|| TileState {
            columns,
            decided: vec![0; VEGETATION_TILE_COLUMNS].into_boxed_slice(),
            surviving: vec![0; VEGETATION_TILE_COLUMNS].into_boxed_slice(),
        });
    }

    pub fn retain(&mut self, mut keep: impl FnMut([i32; 2]) -> bool) {
        self.tiles.retain(|&tile, _| keep(tile));
    }

    pub fn resolve(
        &mut self,
        rules: &VegetationRules,
        tile: [i32; 2],
        layer: VegetationLayer,
    ) -> Result<Vec<VegetationPlacement>, MissingVegetationTile> {
        if !self.contains(tile) {
            return Err(MissingVegetationTile(tile));
        }
        let mut placements = Vec::new();
        for column_index in 0..VEGETATION_TILE_COLUMNS {
            let column = self.tiles[&tile].columns[column_index];
            let position = [
                tile[0] * VEGETATION_TILE_SIZE + (column_index as i32 & 31),
                tile[1] * VEGETATION_TILE_SIZE + (column_index as i32 >> 5),
            ];
            for bit in candidate_bits(column.candidates) {
                let candidate = self.candidate(rules, position, column, bit);
                let species = &rules.species[candidate.rank.species_index as usize];
                if species.layer() != layer || !self.survives(rules, candidate)? {
                    continue;
                }
                placements.push(VegetationPlacement {
                    species_index: candidate.rank.species_index,
                    ground: [position[0], i32::from(column.height), position[1]],
                    water_blocks: column.water_blocks,
                    instance_seed: position_hash(
                        self.seed ^ INSTANCE_SALT,
                        species.site.identity_hash,
                        position,
                    ),
                });
            }
        }
        Ok(placements)
    }

    fn candidate(
        &self,
        rules: &VegetationRules,
        position: [i32; 2],
        column: VegetationColumn,
        bit: u32,
    ) -> Candidate {
        let species_index = rules.biome_species[column.biome_index as usize][bit as usize];
        let species = &rules.species[species_index as usize];
        Candidate {
            rank: Rank {
                priority: species.priority,
                draw: position_hash(self.seed ^ RANK_SALT, species.site.identity_hash, position),
                species_index,
                position,
            },
            bit,
        }
    }

    fn survives(
        &mut self,
        rules: &VegetationRules,
        candidate: Candidate,
    ) -> Result<bool, MissingVegetationTile> {
        let (tile, column_index) = tile_and_column(candidate.rank.position);
        let candidate_mask = 1u64 << candidate.bit;
        let state = self.tiles.get(&tile).ok_or(MissingVegetationTile(tile))?;
        if state.decided[column_index] & candidate_mask != 0 {
            return Ok(state.surviving[column_index] & candidate_mask != 0);
        }
        let outcome =
            self.wins_conflicts(rules, candidate)? && self.meets_requirements(rules, candidate)?;
        let state = self
            .tiles
            .get_mut(&tile)
            .ok_or(MissingVegetationTile(tile))?;
        state.decided[column_index] |= candidate_mask;
        if outcome {
            state.surviving[column_index] |= candidate_mask;
        }
        Ok(outcome)
    }

    fn wins_conflicts(
        &mut self,
        rules: &VegetationRules,
        candidate: Candidate,
    ) -> Result<bool, MissingVegetationTile> {
        let species = &rules.species[candidate.rank.species_index as usize];
        let mut rivals = self.candidates_around(
            rules,
            candidate.rank.position,
            species.conflict_reach,
            |rival, squared_distance| {
                rival > candidate.rank
                    && squared_distance
                        < species.squared_conflict_limits[rival.species_index as usize]
            },
        )?;
        rivals.sort_unstable_by_key(|rival| std::cmp::Reverse(rival.rank));
        for rival in rivals {
            if self.survives(rules, rival)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn meets_requirements(
        &mut self,
        rules: &VegetationRules,
        candidate: Candidate,
    ) -> Result<bool, MissingVegetationTile> {
        for requirement in &rules.species[candidate.rank.species_index as usize].requirements {
            let limit = requirement.radius * requirement.radius + 1;
            let mut providers = self.candidates_around(
                rules,
                candidate.rank.position,
                requirement.radius,
                |provider, squared_distance| {
                    squared_distance < limit
                        && requirement.species.contains(&provider.species_index)
                },
            )?;
            providers.sort_unstable_by_key(|provider| std::cmp::Reverse(provider.rank));
            let mut is_met = false;
            for provider in providers {
                if self.survives(rules, provider)? {
                    is_met = true;
                    break;
                }
            }
            if !is_met {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn candidates_around(
        &self,
        rules: &VegetationRules,
        center: [i32; 2],
        reach: i32,
        mut accepts: impl FnMut(Rank, i32) -> bool,
    ) -> Result<Vec<Candidate>, MissingVegetationTile> {
        let mut found = Vec::new();
        let first_tile = [
            (center[0] - reach).div_euclid(VEGETATION_TILE_SIZE),
            (center[1] - reach).div_euclid(VEGETATION_TILE_SIZE),
        ];
        let last_tile = [
            (center[0] + reach).div_euclid(VEGETATION_TILE_SIZE),
            (center[1] + reach).div_euclid(VEGETATION_TILE_SIZE),
        ];
        for tile_z in first_tile[1]..=last_tile[1] {
            for tile_x in first_tile[0]..=last_tile[0] {
                let tile = [tile_x, tile_z];
                let state = self.tiles.get(&tile).ok_or(MissingVegetationTile(tile))?;
                let origin = tile.map(|coordinate| coordinate * VEGETATION_TILE_SIZE);
                let last_local = VEGETATION_TILE_SIZE - 1;
                let range = [0, 1].map(|axis| {
                    (center[axis] - reach - origin[axis]).max(0)
                        ..=(center[axis] + reach - origin[axis]).min(last_local)
                });
                for local_z in range[1].clone() {
                    for local_x in range[0].clone() {
                        let column = state.columns[(local_x | (local_z << 5)) as usize];
                        if column.candidates == 0 {
                            continue;
                        }
                        let position = [origin[0] + local_x, origin[1] + local_z];
                        let delta = [position[0] - center[0], position[1] - center[1]];
                        let squared_distance = delta[0] * delta[0] + delta[1] * delta[1];
                        for bit in candidate_bits(column.candidates) {
                            let candidate = self.candidate(rules, position, column, bit);
                            if accepts(candidate.rank, squared_distance) {
                                found.push(candidate);
                            }
                        }
                    }
                }
            }
        }
        Ok(found)
    }
}

pub fn vegetation_value_noise(seed: u32, position: [i32; 2]) -> f32 {
    let cell = position.map(|coordinate| coordinate.div_euclid(GROUP_EDGE_LATTICE));
    let blend = position.map(|coordinate| {
        let fraction = coordinate.rem_euclid(GROUP_EDGE_LATTICE) as f32 / GROUP_EDGE_LATTICE as f32;
        fraction * fraction * (3.0 - 2.0 * fraction)
    });
    let corner = |offset_x: i32, offset_z: i32| {
        hash_unit(position_hash(
            seed,
            EDGE_SALT,
            [cell[0] + offset_x, cell[1] + offset_z],
        ))
    };
    let near_edge = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * blend[0];
    let far_edge = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * blend[0];
    near_edge + (far_edge - near_edge) * blend[1]
}

fn group_factor(rule: &VegetationSiteRule, seed: u32, position: [i32; 2]) -> f32 {
    if rule.flags & VEGETATION_FLAG_GROUP == 0 {
        return 1.0;
    }
    let group_seed = seed ^ GROUP_SALT ^ rule.identity_hash;
    let edge = vegetation_value_noise(group_seed, position) * GROUP_EDGE_STRENGTH;
    let cell = position.map(|coordinate| coordinate.div_euclid(rule.group_distance));
    let mut strongest = 0.0f32;
    for offset_z in -1..=1 {
        for offset_x in -1..=1 {
            let group_cell = [cell[0] + offset_x, cell[1] + offset_z];
            let center_hash = position_hash(group_seed, GROUP_SALT, group_cell);
            let size_hash = wang_hash(center_hash);
            let distance = rule.group_distance;
            let center = [
                group_cell[0] * distance + (center_hash % distance as u32) as i32,
                group_cell[1] * distance + ((center_hash >> 16) % distance as u32) as i32,
            ];
            let delta = [position[0] - center[0], position[1] - center[1]];
            let length = ((delta[0] * delta[0] + delta[1] * delta[1]) as f32).sqrt();
            let radius = rule.group_radius * (0.6 + 0.4 * hash_unit(size_hash));
            let depth = ((1.0 - length / radius - edge) * 2.0).clamp(0.0, 1.0);
            strongest = strongest.max(depth * depth * (3.0 - 2.0 * depth));
        }
    }
    rule.group_outside + (1.0 - rule.group_outside) * strongest
}

fn compile_species(
    name: &str,
    document: &SpeciesDocument,
    catalog: &VegetationCatalog<'_>,
    soil_blocks: &mut Vec<u32>,
) -> Result<VegetationSpecies, VegetationRulesError> {
    let content = compile_content(name, document, catalog)?;
    if document.layer != VegetationPlace::Surface
        && matches!(content, VegetationContent::Structure { .. })
    {
        return Err(invalid(
            name,
            "camadas de caverna aceitam apenas 'block'".to_owned(),
        ));
    }
    if matches!(
        document.layer,
        VegetationPlace::CaveCeiling | VegetationPlace::CaveWall
    ) && !document.soil.is_empty()
    {
        return Err(invalid(
            name,
            "'soil' so vale para 'surface' e 'cave_floor'".to_owned(),
        ));
    }
    let default_priority = match content {
        VegetationContent::Structure { .. } => DEFAULT_STRUCTURE_PRIORITY,
        VegetationContent::Block { .. } => DEFAULT_BLOCK_PRIORITY,
    };
    let density = document.density.unwrap_or(DEFAULT_DENSITY);
    if !(0.0..=1.0).contains(&density) {
        return Err(invalid(name, "'density' deve ficar entre 0 e 1".to_owned()));
    }

    let soil_first = soil_blocks.len() as u32;
    for soil in &document.soil {
        let previous_count = soil_blocks.len();
        if let Some(tag) = soil.strip_prefix('#') {
            for entry in catalog
                .block_tags
                .iter()
                .filter(|entry| entry.tag_name == tag)
            {
                soil_blocks.extend(block_index(catalog, &entry.block_name));
            }
        } else {
            soil_blocks.extend(block_index(catalog, soil));
        }
        if soil_blocks.len() == previous_count {
            return Err(invalid(
                name,
                format!("nenhum bloco corresponde ao solo '{soil}'"),
            ));
        }
    }

    let mut flags = 0;
    if document.temperature.is_some() || document.humidity.is_some() {
        flags |= VEGETATION_FLAG_CLIMATE;
    }
    if let Some(range) = document.water_distance {
        flags |= VEGETATION_FLAG_WATER;
        let limits = 0.0..=VEGETATION_WATER_DISTANCE_LIMIT;
        if [range.min, range.max]
            .iter()
            .flatten()
            .any(|limit| !limits.contains(limit))
        {
            return Err(invalid(
                name,
                "'water_distance' deve ficar entre 0 e 32".to_owned(),
            ));
        }
    }
    if let Some(group) = &document.group {
        flags |= VEGETATION_FLAG_GROUP;
        if group.radius == 0
            || group.radius > group.distance
            || group.distance > MAX_VEGETATION_GROUP_DISTANCE
            || !(0.0..=1.0).contains(&group.outside)
        {
            return Err(invalid(
                name,
                format!(
                    "'group' exige 1 <= radius <= distance <= {MAX_VEGETATION_GROUP_DISTANCE} e outside entre 0 e 1"
                ),
            ));
        }
    }
    let (altitude_min, altitude_max) = integer_limits(name, "altitude", document.altitude)?;
    let (slope_min, slope_max) = number_limits(name, "slope", document.slope)?;
    let (temperature_min, temperature_max) =
        number_limits(name, "temperature", document.temperature)?;
    let (humidity_min, humidity_max) = number_limits(name, "humidity", document.humidity)?;
    let (water_distance_min, water_distance_max) =
        number_limits(name, "water_distance", document.water_distance)?;

    Ok(VegetationSpecies {
        name: name.to_owned(),
        content,
        site: VegetationSiteRule {
            flags,
            identity_hash: fnv1a_64(name.as_bytes()) as u32,
            soil_first,
            soil_count: soil_blocks.len() as u32 - soil_first,
            altitude_min,
            altitude_max,
            slope_min,
            slope_max,
            temperature_min,
            temperature_max,
            humidity_min,
            humidity_max,
            water_distance_min,
            water_distance_max,
            density,
            group_radius: document
                .group
                .as_ref()
                .map_or(1.0, |group| group.radius as f32),
            group_distance: document
                .group
                .as_ref()
                .map_or(1, |group| group.distance as i32),
            group_outside: document.group.as_ref().map_or(1.0, |group| group.outside),
            reserved: [0; 2],
        },
        place: document.layer,
        priority: document.priority.unwrap_or(default_priority),
        water_depth: compile_water_depth(name, document)?,
        squared_conflict_limits: Vec::new(),
        requirements: Vec::new(),
        conflict_reach: 0,
    })
}

fn compile_water_depth(
    name: &str,
    document: &SpeciesDocument,
) -> Result<VegetationWaterDepth, VegetationRulesError> {
    let Some(range) = document.water_depth else {
        return Ok(VegetationWaterDepth::DRY);
    };
    if range.emerge && document.structure.is_some() {
        return Err(invalid(
            name,
            "'water_depth.emerge' so vale para 'block'".to_owned(),
        ));
    }
    let (minimum, maximum) = number_limits(
        name,
        "water_depth",
        Some(NumberRange {
            min: range.min.or(Some(DEFAULT_MINIMUM_WATER_DEPTH)),
            max: range.max,
        }),
    )?;
    if minimum < 0.0 {
        return Err(invalid(
            name,
            "'water_depth.min' nao pode ser negativo".to_owned(),
        ));
    }
    Ok(VegetationWaterDepth {
        minimum,
        maximum,
        can_emerge: range.emerge,
    })
}

fn compile_content(
    name: &str,
    document: &SpeciesDocument,
    catalog: &VegetationCatalog<'_>,
) -> Result<VegetationContent, VegetationRulesError> {
    match (&document.block, &document.structure) {
        (Some(block), None) => {
            let block_id = block_index(catalog, block)
                .filter(|&block_id| block_id != 0)
                .ok_or_else(|| invalid(name, format!("bloco '{block}' nao existe")))?;
            let minimum = document.height.and_then(|height| height.min).unwrap_or(1);
            let maximum = document
                .height
                .and_then(|height| height.max)
                .unwrap_or(minimum);
            if minimum < 1 || maximum < minimum || maximum > MAX_VEGETATION_BLOCK_HEIGHT as i32 {
                return Err(invalid(
                    name,
                    format!("'height' deve ficar entre 1 e {MAX_VEGETATION_BLOCK_HEIGHT}"),
                ));
            }
            Ok(VegetationContent::Block {
                block_id: block_id as u16,
                minimum_height: minimum as u32,
                maximum_height: maximum as u32,
            })
        }
        (None, Some(structure)) => {
            if document.height.is_some() {
                return Err(invalid(name, "'height' so vale para 'block'".to_owned()));
            }
            let structure_index = catalog
                .structure_names
                .iter()
                .position(|candidate| candidate == structure)
                .ok_or_else(|| invalid(name, format!("estrutura '{structure}' nao existe")))?;
            Ok(VegetationContent::Structure {
                structure_index: structure_index as u32,
            })
        }
        _ => Err(invalid(
            name,
            "use 'block' ou 'structure', um dos dois".to_owned(),
        )),
    }
}

fn resolve_relation(
    name: &str,
    field: &str,
    relation: &RelationDocument,
    documents: &[(&str, SpeciesDocument)],
) -> Result<(Vec<usize>, i32), VegetationRulesError> {
    if !(1..=MAX_VEGETATION_RADIUS).contains(&relation.radius) {
        return Err(invalid(
            name,
            format!("'{field}.radius' deve ficar entre 1 e {MAX_VEGETATION_RADIUS}"),
        ));
    }
    let targets: Vec<usize> = match (&relation.species, &relation.tag) {
        (Some(species), None) => documents
            .iter()
            .position(|(candidate, _)| candidate == species)
            .into_iter()
            .collect(),
        (None, Some(tag)) => documents
            .iter()
            .enumerate()
            .filter(|(_, (_, document))| document.tags.contains(tag))
            .map(|(index, _)| index)
            .collect(),
        _ => {
            return Err(invalid(
                name,
                format!("cada item de '{field}' usa 'species' ou 'tag', um dos dois"),
            ));
        }
    };
    if targets.is_empty() && relation.species.is_some() {
        return Err(invalid(
            name,
            format!("'{field}' cita uma especie que nao existe"),
        ));
    }
    Ok((targets, relation.radius as i32))
}

fn integer_limits(
    name: &str,
    field: &str,
    range: Option<IntegerRange>,
) -> Result<(i32, i32), VegetationRulesError> {
    let minimum = range
        .and_then(|range| range.min)
        .unwrap_or(-UNLIMITED_ALTITUDE);
    let maximum = range
        .and_then(|range| range.max)
        .unwrap_or(UNLIMITED_ALTITUDE);
    if minimum > maximum {
        return Err(invalid(
            name,
            format!("'{field}.min' maior que '{field}.max'"),
        ));
    }
    Ok((minimum, maximum))
}

fn number_limits(
    name: &str,
    field: &str,
    range: Option<NumberRange>,
) -> Result<(f32, f32), VegetationRulesError> {
    let minimum = range
        .and_then(|range| range.min)
        .unwrap_or(-UNLIMITED_VALUE);
    let maximum = range.and_then(|range| range.max).unwrap_or(UNLIMITED_VALUE);
    if minimum > maximum {
        return Err(invalid(
            name,
            format!("'{field}.min' maior que '{field}.max'"),
        ));
    }
    Ok((minimum, maximum))
}

fn invalid(species: &str, message: String) -> VegetationRulesError {
    VegetationRulesError::InvalidField {
        species: species.to_owned(),
        message,
    }
}

fn block_index(catalog: &VegetationCatalog<'_>, name: &str) -> Option<u32> {
    catalog
        .block_names
        .iter()
        .position(|candidate| candidate == name)
        .map(|index| index as u32)
}

fn candidate_bits(mut candidates: u64) -> impl Iterator<Item = u32> {
    std::iter::from_fn(move || {
        (candidates != 0).then(|| {
            let bit = candidates.trailing_zeros();
            candidates &= candidates - 1;
            bit
        })
    })
}

fn integer_square_root(value: i32) -> i32 {
    (0..=MAX_VEGETATION_RADIUS as i32)
        .rev()
        .find(|root| root * root <= value)
        .unwrap_or(0)
}

fn tile_and_column(position: [i32; 2]) -> ([i32; 2], usize) {
    let tile = position.map(|coordinate| coordinate.div_euclid(VEGETATION_TILE_SIZE));
    let local = position.map(|coordinate| coordinate.rem_euclid(VEGETATION_TILE_SIZE));
    (tile, (local[0] | (local[1] << 5)) as usize)
}

fn hash_unit(hash: u32) -> f32 {
    (hash >> 8) as f32 * HASH_UNIT
}

fn position_hash(seed: u32, salt: u32, position: [i32; 2]) -> u32 {
    wang_hash(wang_hash(wang_hash(seed ^ salt) ^ position[0] as u32) ^ position[1] as u32)
}

fn wang_hash(value: u32) -> u32 {
    let mut value = (value ^ 61) ^ (value >> 16);
    value = value.wrapping_add(value << 3);
    value ^= value >> 4;
    value = value.wrapping_mul(0x27D4_EB2D);
    value ^ (value >> 15)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: u32 = 13388;
    const SITE: VegetationSite = VegetationSite {
        height: 140,
        biome_index: 0,
        surface_block: 1,
        slope: 0.0,
        temperature: 0.0,
        humidity: 0.0,
        water_distance: VEGETATION_WATER_DISTANCE_LIMIT,
        water_depth: 0.0,
    };

    fn compile(sources: &[(&str, &str)]) -> Result<VegetationRules, VegetationRulesError> {
        let sources: Vec<VpackVegetationRule> = sources
            .iter()
            .map(|(name, fields)| VpackVegetationRule {
                species_name: (*name).to_owned(),
                json_source: format!("{{\"name\":\"{name}\",{fields}}}"),
            })
            .collect();
        let block_names = ["ar", "terra", "areia", "flor", "junco"].map(str::to_owned);
        let block_tags = [VpackBlockTag {
            tag_name: "solo".to_owned(),
            block_name: "terra".to_owned(),
        }];
        let structure_names = ["arvore".to_owned()];
        VegetationRules::compile(
            &sources,
            &VegetationCatalog {
                block_names: &block_names,
                block_tags: &block_tags,
                structure_names: &structure_names,
                biome_count: 2,
            },
        )
    }

    fn tile_columns(
        rules: &VegetationRules,
        tile: [i32; 2],
        site_at: impl Fn([i32; 2]) -> VegetationSite,
    ) -> Box<[VegetationColumn]> {
        (0..VEGETATION_TILE_COLUMNS as i32)
            .map(|column| {
                let position = [tile[0] * 32 + (column & 31), tile[1] * 32 + (column >> 5)];
                let site = site_at(position);
                VegetationColumn {
                    height: site.height as u16,
                    biome_index: site.biome_index as u16,
                    water_blocks: site.water_depth as u8,
                    candidates: rules.site_candidates(SEED, position, &site),
                }
            })
            .collect()
    }

    fn resolve_area(
        rules: &VegetationRules,
        tiles: &[[i32; 2]],
        site_at: impl Fn([i32; 2]) -> VegetationSite,
    ) -> Vec<VegetationPlacement> {
        let mut field = VegetationField::new(SEED);
        let mut placements = Vec::new();
        for &tile in tiles {
            for layer in [VegetationLayer::Blocks, VegetationLayer::Structures] {
                loop {
                    match field.resolve(rules, tile, layer) {
                        Ok(found) => {
                            placements.extend(found);
                            break;
                        }
                        Err(MissingVegetationTile(missing)) => {
                            field.insert(missing, tile_columns(rules, missing, &site_at));
                        }
                    }
                }
            }
        }
        placements.sort_unstable_by_key(|placement| (placement.ground, placement.species_index));
        placements
    }

    fn area(first: i32, last: i32) -> Vec<[i32; 2]> {
        (first..=last)
            .flat_map(|tile_x| (first..=last).map(move |tile_z| [tile_x, tile_z]))
            .collect()
    }

    fn squared_distance(first: &VegetationPlacement, second: &VegetationPlacement) -> i32 {
        let delta_x = first.ground[0] - second.ground[0];
        let delta_z = first.ground[2] - second.ground[2];
        delta_x * delta_x + delta_z * delta_z
    }

    #[test]
    fn spacing_separates_plants_of_the_same_species_and_fills_the_gaps() {
        let rules = compile(&[(
            "arvore",
            r#""structure":"arvore","density":0.5,"spacing":6"#,
        )])
        .unwrap();
        let placements = resolve_area(&rules, &area(-1, 1), |_| SITE);
        for (index, first) in placements.iter().enumerate() {
            for second in &placements[index + 1..] {
                assert!(squared_distance(first, second) >= 36);
            }
        }
        let widest_gap = (-24..24)
            .step_by(3)
            .flat_map(|x| (-24..24).step_by(3).map(move |z| [x, z]))
            .map(|[x, z]| {
                placements
                    .iter()
                    .map(|placement| {
                        (placement.ground[0] - x).pow(2) + (placement.ground[2] - z).pow(2)
                    })
                    .min()
                    .unwrap()
            })
            .max()
            .unwrap();
        assert!(widest_gap <= 81, "vao de {widest_gap}");
    }

    #[test]
    fn avoid_works_in_both_directions_and_near_requires_a_winner() {
        let rules = compile(&[
            (
                "arvore",
                r#""structure":"arvore","density":0.02,"spacing":7,"tags":["arvore"]"#,
            ),
            (
                "cogumelo",
                r#""block":"junco","density":0.8,"near":[{"tag":"arvore","radius":3}]"#,
            ),
            (
                "flor",
                r#""block":"flor","density":0.8,"avoid":[{"species":"arvore","radius":4}]"#,
            ),
        ])
        .unwrap();
        let placements = resolve_area(&rules, &area(-2, 2), |_| SITE);
        let of = |species: u16| {
            placements
                .iter()
                .filter(move |placement| placement.species_index == species)
        };
        let inside = |placement: &&VegetationPlacement| {
            placement.ground[0].abs() < 50 && placement.ground[2].abs() < 50
        };
        assert!(of(0).count() > 20 && of(1).count() > 20 && of(2).count() > 200);
        for mushroom in of(1).filter(inside) {
            assert!(of(0).any(|tree| squared_distance(tree, mushroom) <= 9));
        }
        for flower in of(2) {
            assert!(of(0).all(|tree| squared_distance(tree, flower) > 16));
        }
    }

    #[test]
    fn unmet_condition_names_the_rule_that_rejects_a_site() {
        let rules = compile(&[(
            "flor",
            r#""block":"flor","altitude":{"min":70},"water_distance":{"max":4}"#,
        )])
        .unwrap();
        let accepted = VegetationSite {
            height: 80,
            water_distance: 2.0,
            ..SITE
        };
        let rejected_by = |site| rules.unmet_condition(0, &site);
        assert_eq!(rejected_by(accepted), None);
        let low = VegetationSite {
            height: 69,
            ..accepted
        };
        assert_eq!(rejected_by(low), Some(VegetationCondition::Altitude));
        let dry = VegetationSite {
            water_distance: 5.0,
            ..accepted
        };
        assert_eq!(rejected_by(dry), Some(VegetationCondition::WaterDistance));
        let flooded = VegetationSite {
            water_depth: 1.0,
            ..accepted
        };
        assert_eq!(rejected_by(flooded), Some(VegetationCondition::WaterDepth));
        let elsewhere = VegetationSite {
            biome_index: 60,
            ..accepted
        };
        assert_eq!(rejected_by(elsewhere), Some(VegetationCondition::Biome));
    }

    #[test]
    fn higher_priority_wins_and_equal_priorities_share_the_columns() {
        let fields = |priority: i32| format!(r#""block":"flor","density":1,"priority":{priority}"#);
        let count = |sources: &[(&str, &str)]| {
            let rules = compile(sources).unwrap();
            let mut counts = vec![0usize; rules.species.len()];
            for placement in resolve_area(&rules, &area(0, 3), |_| SITE) {
                counts[placement.species_index as usize] += 1;
            }
            counts
        };
        assert_eq!(count(&[("a", &fields(1)), ("b", &fields(2))]), [0, 16384]);
        for share in count(&[("a", &fields(1)), ("b", &fields(1)), ("c", &fields(1))]) {
            assert!((5161..=5761).contains(&share), "parte de {share}");
        }
    }

    #[test]
    fn result_does_not_depend_on_the_order_of_the_tiles() {
        let rules = compile(&[
            ("arvore", r#""structure":"arvore","density":0.3,"spacing":9"#),
            ("flor", r#""block":"flor","density":0.6,"spacing":2,"avoid":[{"species":"arvore","radius":3}]"#),
            ("junco", r#""block":"junco","density":0.6,"group":{"radius":8,"distance":20}"#),
        ])
        .unwrap();
        let mut tiles = area(-2, 2);
        let expected = resolve_area(&rules, &tiles, |_| SITE);
        tiles.reverse();
        assert_eq!(resolve_area(&rules, &tiles, |_| SITE), expected);
        tiles.sort_unstable_by_key(|tile| (tile[0] * 7 + tile[1] * 3).rem_euclid(5));
        assert_eq!(resolve_area(&rules, &tiles, |_| SITE), expected);
    }

    #[test]
    fn dense_spacing_only_needs_nearby_tiles() {
        let rules = compile(&[("flor", r#""block":"flor","density":1,"spacing":8"#)]).unwrap();
        let mut field = VegetationField::new(SEED);
        while let Err(MissingVegetationTile(missing)) =
            field.resolve(&rules, [0, 0], VegetationLayer::Blocks)
        {
            assert!(missing.iter().all(|coordinate| coordinate.abs() <= 3));
            field.insert(missing, tile_columns(&rules, missing, |_| SITE));
        }
        assert!(field.tile_count() <= 25, "{} areas", field.tile_count());
    }

    #[test]
    fn site_conditions_filter_the_candidates() {
        let rules = compile(&[
            ("solo", r##""block":"flor","density":1,"soil":["#solo"]"##),
            ("areia", r#""block":"flor","density":1,"soil":["areia"]"#),
            (
                "margem",
                r#""block":"junco","density":1,"water_distance":{"max":3}"#,
            ),
            (
                "alto",
                r#""block":"flor","density":1,"altitude":{"min":150}"#,
            ),
            (
                "frio",
                r#""block":"flor","density":1,"temperature":{"max":-0.5}"#,
            ),
            ("outro", r#""block":"flor","density":1,"biomes":[1]"#),
        ])
        .unwrap();
        let candidates = |site: VegetationSite| rules.site_candidates(SEED, [3, 4], &site);
        assert_eq!(candidates(SITE), 0b00001);
        assert_eq!(
            candidates(VegetationSite {
                surface_block: 2,
                ..SITE
            }),
            0b00010
        );
        assert_eq!(
            candidates(VegetationSite {
                water_distance: 2.0,
                ..SITE
            }),
            0b00101
        );
        assert_eq!(
            candidates(VegetationSite {
                height: 160,
                ..SITE
            }),
            0b01001
        );
        assert_eq!(
            candidates(VegetationSite {
                temperature: -0.7,
                ..SITE
            }),
            0b10001
        );
        assert_eq!(
            candidates(VegetationSite {
                water_depth: 0.5,
                ..SITE
            }),
            0
        );
        assert_eq!(rules.biome_species[1].len(), 6);
    }

    #[test]
    fn water_depth_separates_land_shore_and_seabed() {
        let rules = compile(&[
            ("terra", r#""block":"flor","density":1"#),
            (
                "margem",
                r#""block":"junco","density":1,"water_depth":{"min":0,"max":2}"#,
            ),
            (
                "submersa",
                r#""block":"junco","density":1,"water_depth":{}"#,
            ),
            (
                "fundo",
                r#""structure":"arvore","density":1,"water_depth":{"min":6,"max":20}"#,
            ),
        ])
        .unwrap();
        for (water_depth, expected) in [
            (-3.0, 0b0011),
            (0.0, 0b0011),
            (0.5, 0b0010),
            (1.0, 0b0110),
            (2.5, 0b0100),
            (6.0, 0b1100),
            (20.5, 0b0100),
            (400.0, 0b0100),
        ] {
            let site = VegetationSite {
                water_depth,
                ..SITE
            };
            assert_eq!(rules.site_candidates(SEED, [3, 4], &site), expected);
            let mut column = VegetationColumn {
                candidates: 0b1111,
                ..VegetationColumn::default()
            };
            column.restrict_to_water_depth(&rules, water_depth);
            assert_eq!(column.candidates, expected, "profundidade {water_depth}");
            assert_eq!(column.water_blocks, water_depth.clamp(0.0, 255.0) as u8);
        }
    }

    #[test]
    fn stacked_blocks_stop_at_the_water_surface_unless_they_emerge() {
        let rules = compile(&[
            ("alga", r#""block":"junco","density":1,"height":{"min":3,"max":8},"water_depth":{"min":0}"#),
            (
                "junco",
                r#""block":"junco","density":1,"height":{"min":3,"max":8},"water_depth":{"min":0,"emerge":true},"priority":-1"#,
            ),
        ])
        .unwrap();
        for water_blocks in [0, 2, 5, 40] {
            let heights = |species_index: usize| -> Vec<u32> {
                (0..200)
                    .map(|instance_seed| {
                        rules.species[species_index].block_height(&VegetationPlacement {
                            species_index: species_index as u16,
                            ground: [0; 3],
                            water_blocks,
                            instance_seed,
                        })
                    })
                    .collect()
            };
            let limit = if water_blocks == 0 {
                8
            } else {
                u32::from(water_blocks).min(8)
            };
            assert_eq!(heights(0).into_iter().max(), Some(limit));
            assert_eq!(heights(1).into_iter().max(), Some(8));
            assert!(heights(1).into_iter().min() >= Some(3));
        }
    }

    #[test]
    fn groups_are_dense_inside_and_empty_outside() {
        let rules = compile(&[(
            "flor",
            r#""block":"flor","density":1,"group":{"radius":8,"distance":40}"#,
        )])
        .unwrap();
        let placements = resolve_area(&rules, &area(-4, 3), |_| SITE);
        let coverage = placements.len() as f32 / (256.0 * 256.0);
        assert!((0.01..0.12).contains(&coverage), "cobertura {coverage}");
        let crowded = placements
            .iter()
            .filter(|plant| {
                placements
                    .iter()
                    .filter(|other| squared_distance(plant, other) <= 2)
                    .count()
                    >= 5
            })
            .count();
        assert!(crowded * 2 > placements.len());
    }

    #[test]
    fn invalid_rules_are_rejected() {
        for fields in [
            r#""block":"flor","structure":"arvore""#,
            r#""density":1"#,
            r#""block":"flor","density":2"#,
            r#""block":"flor","spacing":0"#,
            r#""block":"flor","spacing":33"#,
            r#""block":"flor","altura":3"#,
            r#""block":"flor","height":{"min":3,"max":2}"#,
            r#""block":"flor","soil":["nada"]"#,
            r#""block":"flor","biomes":[2]"#,
            r#""block":"flor","group":{"radius":9,"distance":8}"#,
            r#""block":"flor","near":[{"species":"a","radius":2}]"#,
            r#""block":"flor","avoid":[{"species":"x","radius":2}]"#,
            r#""block":"flor","water_distance":{"max":40}"#,
            r#""block":"flor","water_depth":{"min":-1}"#,
            r#""block":"flor","water_depth":{"max":0.5}"#,
            r#""block":"flor","water_depth":{"min":4,"max":2}"#,
            r#""structure":"arvore","water_depth":{"emerge":true}"#,
        ] {
            assert!(compile(&[("a", fields)]).is_err(), "{fields}");
        }
    }
}
