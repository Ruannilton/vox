use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::{Commands, Entity, Query, Res, ResMut, Resource, With, Without};
use bevy_ecs::system::SystemParam;
use glam::Vec3;
use serde_json::Value;
use vox_mod_abi::{
    ChunkTickerDesc, EDIT_CAUSE_GROWTH, EDIT_CAUSE_SPREAD, EDIT_CAUSE_TICKER,
    TICKER_CATCHUP_ANALYTICAL, TICKER_CATCHUP_BURST,
    TICKER_CATCHUP_REALTIME_ONLY, TICKER_DIST_DISTANCE_FALLOFF, TICKER_DIST_ROUND_ROBIN,
    TICKER_DIST_UNIFORM, TICKER_DOMAIN_CHUNK, TICKER_DOMAIN_MOB, TICKER_DOMAIN_STRUCTURE,
    TICKER_DOMAIN_SURFACE, TICKER_DOMAIN_VOXEL_3D, TICKER_SCALE_PER_CHUNK,
    TICKER_SCALE_PER_ENTITY, fnv1a_64_hash,
};

use crate::chunk_ticker::ChunkTickerRegistry;
use crate::ecs::{
    FluidHandle, PendingStructureSpawn, PendingWorldCommands, PlayerTag, Transform,
};
use crate::growth_clock::{
    GrowthClock, GrowthFiring, GrowthMoment, GrowthRules, GrowthTarget, SurfaceGrowthRule,
    chunk_in_growth_radius, chunk_seed, hash_mix, should_fire,
};
use crate::mob::{
    DormantEntityStore, MOB_DEFAULT_MAX_ACTIVE, MobSpawnRequest, MobSpawnerState,
    MobSpeciesCatalog, MobSpeciesId, MobVitals, spawn_mob_with_commands,
};
use crate::mob_components::MobLifecycle;
use crate::mob_lifecycle::{MobDying, damage_mob};
use crate::mob_spawning::{find_open_position_near, standing_position};
use crate::stateful_voxel::StructureInstance;
use crate::tick_schedule::{
    SimulationClock, TICK_PERIOD_FAST, TICK_PERIOD_SLOW, period_elapsed_since_last_run,
};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::chunk_coordinate_from_world;
use crate::voxel_fluid_worker::FluidBridge;
use crate::voxel_mirror::{MirrorManager, MirrorPageState};
use crate::voxel_multiblock::{BudgetedBfsQueue, MAX_BFS_EXPANSIONS_PER_TICK};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate, NEIGHBOR_OFFSETS};
use crate::wasm_ecs_runtime::{
    BlockTagLookup, MirrorHandle, MobTagLookup, StructureTagLookup, WasmFrameContext,
};
use crate::world_conditions::{WorldConditionCatalog, parse_world_condition_json};

const STRUCTURE_OWNER_PREFIX: &str = "structure:";
const MOB_OWNER_PREFIX: &str = "mob:";
const LEAF_DECAY_BFS_TAG: u64 = 0x4C45_4146_4445_4341;
const STRUCTURE_RULE_PERIOD_TICKS: u64 = 30;
const MOB_RULE_PERIOD_TICKS: u64 = 30;
const CHUNK_SPAWN_ATTEMPTS: u64 = 16;
const TOP_LAYER_HEIGHT: u16 = CHUNK_SIZE as u16 - 1;
const DEFAULT_MAX_NEIGHBORS_IN_RADIUS: u32 = 4;
const MAX_SPREAD_RADIUS: i32 = 3;
const MAX_LEAF_DECAY_DISTANCE: i32 = 7;
const AMBIENT_SPAWN_AREA_RADIUS: f32 = 48.0;
const AMBIENT_SPAWN_SEARCH_RADIUS: i32 = 4;
const REFUSED_VOXEL_BACKOFF_TICKS: u64 = 600;
const REFUSED_VOXEL_PRUNE_THRESHOLD: usize = 2048;

#[derive(SystemParam)]
pub(crate) struct MobPopulation<'w> {
    catalog: Res<'w, MobSpeciesCatalog>,
    dormant: Option<Res<'w, DormantEntityStore>>,
    spawner: Option<Res<'w, MobSpawnerState>>,
}

type ActiveMobQuery<'world, 'state> = Query<
    'world,
    'state,
    (
        Entity,
        &'static MobSpeciesId,
        &'static Transform,
        &'static mut MobVitals,
        Option<&'static mut MobLifecycle>,
    ),
    Without<MobDying>,
>;

#[derive(Clone, Debug)]
pub enum VoxelTickerRuleKind {
    StageTransform {
        next_block_id: u32,
        condition_id: Option<u32>,
    },
    ColumnGrowth {
        max_height: i32,
    },
    BlockSpread {
        radius: i32,
        max_neighbors_in_radius: u32,
        target_block_id: Option<u32>,
        target_tag_hash: Option<u64>,
    },
    LeafDecay {
        log_tag_hash: u64,
        max_distance: i32,
    },
    PhaseChange {
        next_block_id: u32,
        condition_id: Option<u32>,
    },
    SaplingGrowth {
        structure_id: u32,
        replaceable_tag_hash: u64,
        condition_id: Option<u32>,
    },
}

#[derive(Clone, Debug)]
pub struct VoxelTickerRule {
    pub block_id: u32,
    pub mean_interval_seconds: f32,
    pub kind: VoxelTickerRuleKind,
}

#[derive(Clone, Debug)]
pub enum SurfaceTickerRuleKind {
    Accumulation {
        place_block_id: u32,
    },
    FloraRegen {
        flora_block_id: u32,
        radius: i32,
        max_neighbors_in_radius: u32,
    },
}

#[derive(Clone, Debug)]
pub struct SurfaceTickerRule {
    pub base_tag_hash: u64,
    pub base_block_ids: Vec<u32>,
    pub mean_interval_seconds: f32,
    pub kind: SurfaceTickerRuleKind,
}

#[derive(Clone, Debug)]
pub enum StructureTickerRuleKind {
    SeedDispersal {
        sapling_block_id: u32,
        min_radius: i32,
        max_radius: i32,
        min_spacing_tag_hash: u64,
    },
    AmbientSpawn {
        mob_species_id: u16,
        max_nearby: usize,
        spawn_offset: Option<[i32; 3]>,
    },
}

#[derive(Clone, Debug)]
pub struct StructureTickerRule {
    pub structure_id: u32,
    pub mean_interval_seconds: f32,
    pub kind: StructureTickerRuleKind,
}

#[derive(Clone, Debug)]
pub enum MobTickerRuleKind {
    AmbientTrigger {
        energy_delta: f32,
        hunger_delta: f32,
    },
    EnvironmentTick {
        hazard_block_tag_hash: u64,
        damage: f32,
    },
}

#[derive(Clone, Debug)]
pub struct MobTickerRule {
    pub species_id: Option<u32>,
    pub mob_tag_hash: Option<u64>,
    pub mean_interval_seconds: f32,
    pub kind: MobTickerRuleKind,
}

#[derive(Clone, Debug)]
pub struct ChunkMobSpawnerRule {
    pub mob_species_id: u16,
    pub max_active: usize,
    pub mean_interval_seconds: f32,
}

#[derive(Resource, Default, Debug)]
pub struct NativeTickerCatalog {
    voxel_rules: HashMap<u32, Vec<VoxelTickerRule>>,
    surface_rules: Vec<SurfaceTickerRule>,
    structure_rules: HashMap<u32, Vec<StructureTickerRule>>,
    mob_rules: Vec<MobTickerRule>,
    chunk_spawners: Vec<ChunkMobSpawnerRule>,
    custom_ticker_descs: Vec<ChunkTickerDesc>,
    tracked_structures: HashSet<u32>,
    growth_clock: GrowthClock,
    growth_rules: Option<GrowthRules>,
    refused_voxels: HashMap<[i32; 3], u64>,
}

impl MobPopulation<'_> {
    fn max_active(&self) -> usize {
        self.spawner
            .as_ref()
            .map_or(MOB_DEFAULT_MAX_ACTIVE, |spawner| spawner.max_active)
    }

    fn dormant_near(&self, species_id: u16, center: Vec3) -> usize {
        self.dormant.as_ref().map_or(0, |dormant| {
            dormant.count_species_near(species_id, center, AMBIENT_SPAWN_AREA_RADIUS)
        })
    }
}

impl NativeTickerCatalog {
    pub fn record_refused_voxel(&mut self, world_voxel: [i32; 3], current_tick: u64) {
        self.refused_voxels
            .insert(world_voxel, current_tick.saturating_add(REFUSED_VOXEL_BACKOFF_TICKS));
        if self.refused_voxels.len() > REFUSED_VOXEL_PRUNE_THRESHOLD {
            self.refused_voxels
                .retain(|_, &mut expires| expires > current_tick);
        }
    }

    pub fn is_voxel_backed_off(&self, world_voxel: [i32; 3], current_tick: u64) -> bool {
        self.refused_voxels
            .get(&world_voxel)
            .is_some_and(|&expires| current_tick < expires)
    }

    pub fn from_assets(assets: &VoxelAssets, conditions: &mut WorldConditionCatalog) -> Self {
        let mut catalog = Self::default();

        let mut block_names = HashMap::with_capacity(assets.block_names.len());
        for (idx, name) in assets.block_names.iter().enumerate() {
            block_names.insert(name.clone(), idx as u32);
        }
        let mut structure_names = HashMap::with_capacity(assets.structure_names.len());
        for (idx, name) in assets.structure_names.iter().enumerate() {
            structure_names.insert(name.clone(), idx as u32);
        }
        let mut mob_names = HashMap::with_capacity(assets.mob_species.len());
        for (idx, species) in assets.mob_species.iter().enumerate() {
            mob_names.insert(species.species_name.clone(), idx as u32);
        }
        let mut block_tags: HashMap<u64, Vec<u32>> = HashMap::new();
        for entry in &assets.block_tags {
            if let Some(&bid) = block_names.get(&entry.block_name) {
                let hash = fnv1a_64_hash(entry.tag_name.as_bytes());
                let list = block_tags.entry(hash).or_default();
                if !list.contains(&bid) {
                    list.push(bid);
                    list.sort_unstable();
                }
            }
        }

        for rule_entry in &assets.block_rules {
            let Some(&block_id) = block_names.get(&rule_entry.block_name) else {
                continue;
            };
            let Ok(root) = serde_json::from_str::<Value>(&rule_entry.json_source) else {
                continue;
            };
            let Some(tickers_arr) = root.get("random_tickers").and_then(Value::as_array) else {
                continue;
            };
            for item in tickers_arr {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let Some(ticker_name) = obj.get("ticker").and_then(Value::as_str) else {
                    continue;
                };
                let mean_interval_seconds = obj
                    .get("mean_interval_seconds")
                    .and_then(Value::as_f64)
                    .unwrap_or(60.0) as f32;
                let condition_id = obj
                    .get("condition")
                    .and_then(|val| parse_world_condition_json(val, &block_names))
                    .map(|cond| conditions.register_condition(cond));

                match ticker_name {
                    "vox:stage_transform" => {
                        if let Some(next_name) = obj.get("next_block").and_then(Value::as_str)
                            && let Some(&next_block_id) = block_names.get(next_name)
                        {
                            catalog.add_voxel_rule(VoxelTickerRule {
                                block_id,
                                mean_interval_seconds,
                                kind: VoxelTickerRuleKind::StageTransform {
                                    next_block_id,
                                    condition_id,
                                },
                            });
                        }
                    }
                    "vox:column_growth" => {
                        let max_height = obj
                            .get("max_height")
                            .and_then(json_as_i64)
                            .unwrap_or(3)
                            .clamp(1, 32) as i32;
                        catalog.add_voxel_rule(VoxelTickerRule {
                            block_id,
                            mean_interval_seconds,
                            kind: VoxelTickerRuleKind::ColumnGrowth { max_height },
                        });
                    }
                    "vox:block_spread" => {
                        let radius = obj
                            .get("radius")
                            .and_then(json_as_i64)
                            .unwrap_or(1)
                            .clamp(1, MAX_SPREAD_RADIUS as i64) as i32;
                        let max_neighbors_in_radius = obj
                            .get("max_neighbors_in_radius")
                            .and_then(json_as_u64)
                            .unwrap_or(DEFAULT_MAX_NEIGHBORS_IN_RADIUS as u64)
                            .max(1) as u32;
                        let target_block_id = obj
                            .get("target_block")
                            .and_then(Value::as_str)
                            .and_then(|name| block_names.get(name).copied());
                        let target_tag_hash = obj
                            .get("target_tag")
                            .and_then(Value::as_str)
                            .map(|tag| fnv1a_64_hash(tag.as_bytes()));
                        catalog.add_voxel_rule(VoxelTickerRule {
                            block_id,
                            mean_interval_seconds,
                            kind: VoxelTickerRuleKind::BlockSpread {
                                radius,
                                max_neighbors_in_radius,
                                target_block_id,
                                target_tag_hash,
                            },
                        });
                    }
                    "vox:leaf_decay" => {
                        let log_tag_hash = obj
                            .get("log_tag")
                            .and_then(Value::as_str)
                            .map(|tag| fnv1a_64_hash(tag.as_bytes()))
                            .unwrap_or_else(|| fnv1a_64_hash(b"log"));
                        let max_distance = obj
                            .get("max_distance")
                            .and_then(json_as_i64)
                            .unwrap_or(4)
                            .clamp(1, MAX_LEAF_DECAY_DISTANCE as i64)
                            as i32;
                        catalog.add_voxel_rule(VoxelTickerRule {
                            block_id,
                            mean_interval_seconds,
                            kind: VoxelTickerRuleKind::LeafDecay {
                                log_tag_hash,
                                max_distance,
                            },
                        });
                    }
                    "vox:phase_change" => {
                        if let Some(next_name) = obj.get("next_block").and_then(Value::as_str)
                            && let Some(&next_block_id) = block_names.get(next_name)
                        {
                            catalog.add_voxel_rule(VoxelTickerRule {
                                block_id,
                                mean_interval_seconds,
                                kind: VoxelTickerRuleKind::PhaseChange {
                                    next_block_id,
                                    condition_id,
                                },
                            });
                        }
                    }
                    "vox:sapling_growth" => {
                        if let Some(struct_name) = obj.get("structure").and_then(Value::as_str)
                            && let Some(&structure_id) = structure_names.get(struct_name)
                        {
                            let replaceable_tag_hash = obj
                                .get("replaceable_tag")
                                .and_then(Value::as_str)
                                .map(|tag| fnv1a_64_hash(tag.as_bytes()))
                                .unwrap_or(0);
                            catalog.add_voxel_rule(VoxelTickerRule {
                                block_id,
                                mean_interval_seconds,
                                kind: VoxelTickerRuleKind::SaplingGrowth {
                                    structure_id,
                                    replaceable_tag_hash,
                                    condition_id,
                                },
                            });
                        }
                    }
                    _ => {}
                }
            }
        }

        for ticker_entry in &assets.world_tickers {
            let Ok(root) = serde_json::from_str::<Value>(&ticker_entry.json_source) else {
                continue;
            };
            let owner_structure = ticker_entry.ticker_name.strip_prefix(STRUCTURE_OWNER_PREFIX);
            let owner_mob = ticker_entry.ticker_name.strip_prefix(MOB_OWNER_PREFIX);
            let items = match &root {
                Value::Array(items) => items.as_slice(),
                single => std::slice::from_ref(single),
            };
            for item in items {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let ticker_id = obj
                    .get("ticker")
                    .or_else(|| obj.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or(&ticker_entry.ticker_name);
                let mean_interval_seconds = obj
                    .get("mean_interval_seconds")
                    .and_then(Value::as_f64)
                    .unwrap_or(60.0) as f32;

                match ticker_id {
                    "vox:surface_accumulation" => {
                        if let (Some(base_tag), Some(place_name)) = (
                            obj.get("base_tag").and_then(Value::as_str),
                            obj.get("place_block").and_then(Value::as_str),
                        ) && let Some(&place_block_id) = block_names.get(place_name)
                        {
                            let base_tag_hash = fnv1a_64_hash(base_tag.as_bytes());
                            let base_block_ids =
                                block_tags.get(&base_tag_hash).cloned().unwrap_or_default();
                            catalog.add_surface_rule(SurfaceTickerRule {
                                base_tag_hash,
                                base_block_ids,
                                mean_interval_seconds,
                                kind: SurfaceTickerRuleKind::Accumulation { place_block_id },
                            });
                        }
                    }
                    "vox:surface_flora_regen" => {
                        if let (Some(base_tag), Some(flora_name)) = (
                            obj.get("base_tag").and_then(Value::as_str),
                            obj.get("flora_block").and_then(Value::as_str),
                        ) && let Some(&flora_block_id) = block_names.get(flora_name)
                        {
                            let base_tag_hash = fnv1a_64_hash(base_tag.as_bytes());
                            let base_block_ids =
                                block_tags.get(&base_tag_hash).cloned().unwrap_or_default();
                            let radius = obj
                                .get("radius")
                                .and_then(json_as_i64)
                                .unwrap_or(2)
                                .clamp(1, MAX_SPREAD_RADIUS as i64) as i32;
                            let max_neighbors_in_radius = obj
                                .get("max_neighbors_in_radius")
                                .and_then(json_as_u64)
                                .unwrap_or(DEFAULT_MAX_NEIGHBORS_IN_RADIUS as u64)
                                .max(1) as u32;
                            catalog.add_surface_rule(SurfaceTickerRule {
                                base_tag_hash,
                                base_block_ids,
                                mean_interval_seconds,
                                kind: SurfaceTickerRuleKind::FloraRegen {
                                    flora_block_id,
                                    radius,
                                    max_neighbors_in_radius,
                                },
                            });
                        }
                    }
                    "vox:structure_seed_dispersal" => {
                        if let (Some(struct_name), Some(sapling_name)) = (
                            obj.get("structure").and_then(Value::as_str).or(owner_structure),
                            obj.get("sapling_block").and_then(Value::as_str),
                        ) && let (Some(&structure_id), Some(&sapling_block_id)) = (
                            structure_names.get(struct_name),
                            block_names.get(sapling_name),
                        ) {
                            let min_radius = obj
                                .get("min_radius")
                                .and_then(json_as_i64)
                                .unwrap_or(4)
                                .clamp(1, 32) as i32;
                            let max_radius = obj
                                .get("max_radius")
                                .and_then(json_as_i64)
                                .unwrap_or(9)
                                .clamp(min_radius as i64, 32) as i32;
                            let min_spacing_tag_hash = obj
                                .get("min_spacing_tag")
                                .and_then(Value::as_str)
                                .map(|tag| fnv1a_64_hash(tag.as_bytes()))
                                .unwrap_or(0);
                            catalog.add_structure_rule(StructureTickerRule {
                                structure_id,
                                mean_interval_seconds,
                                kind: StructureTickerRuleKind::SeedDispersal {
                                    sapling_block_id,
                                    min_radius,
                                    max_radius,
                                    min_spacing_tag_hash,
                                },
                            });
                        }
                    }
                    "vox:structure_ambient_spawn" => {
                        if let (Some(struct_name), Some(mob_name)) = (
                            obj.get("structure").and_then(Value::as_str).or(owner_structure),
                            obj.get("mob_species").and_then(Value::as_str).or(owner_mob),
                        ) && let (Some(&structure_id), Some(&species_id)) =
                            (structure_names.get(struct_name), mob_names.get(mob_name))
                        {
                            let max_nearby = obj
                                .get("max_nearby")
                                .and_then(json_as_u64)
                                .unwrap_or(4) as usize;
                            catalog.add_structure_rule(StructureTickerRule {
                                structure_id,
                                mean_interval_seconds,
                                kind: StructureTickerRuleKind::AmbientSpawn {
                                    mob_species_id: species_id as u16,
                                    max_nearby,
                                    spawn_offset: json_offset(obj.get("spawn_offset")),
                                },
                            });
                        }
                    }
                    "vox:mob_ambient_trigger" => {
                        let species_id = obj
                            .get("mob_species")
                            .and_then(Value::as_str)
                            .or_else(|| owner_mob.filter(|_| !obj.contains_key("mob_tag")))
                            .and_then(|name| mob_names.get(name).copied());
                        let mob_tag_hash = obj
                            .get("mob_tag")
                            .and_then(Value::as_str)
                            .map(|tag| fnv1a_64_hash(tag.as_bytes()));
                        let energy_delta = obj
                            .get("energy_delta")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.05) as f32;
                        let hunger_delta = obj
                            .get("hunger_delta")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0) as f32;
                        catalog.add_mob_rule(MobTickerRule {
                            species_id,
                            mob_tag_hash,
                            mean_interval_seconds,
                            kind: MobTickerRuleKind::AmbientTrigger {
                                energy_delta,
                                hunger_delta,
                            },
                        });
                    }
                    "vox:mob_environment_tick" => {
                        let species_id = obj
                            .get("mob_species")
                            .and_then(Value::as_str)
                            .or_else(|| owner_mob.filter(|_| !obj.contains_key("mob_tag")))
                            .and_then(|name| mob_names.get(name).copied());
                        let mob_tag_hash = obj
                            .get("mob_tag")
                            .and_then(Value::as_str)
                            .map(|tag| fnv1a_64_hash(tag.as_bytes()));
                        let hazard_block_tag_hash = obj
                            .get("hazard_block_tag")
                            .and_then(Value::as_str)
                            .map(|tag| fnv1a_64_hash(tag.as_bytes()))
                            .unwrap_or(0);
                        let damage = obj
                            .get("damage")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.1) as f32;
                        catalog.add_mob_rule(MobTickerRule {
                            species_id,
                            mob_tag_hash,
                            mean_interval_seconds,
                            kind: MobTickerRuleKind::EnvironmentTick {
                                hazard_block_tag_hash,
                                damage,
                            },
                        });
                    }
                    "vox:chunk_mob_spawner" => {
                        if let Some(mob_name) =
                            obj.get("mob_species").and_then(Value::as_str).or(owner_mob)
                            && let Some(&species_id) = mob_names.get(mob_name)
                        {
                            let max_active = obj
                                .get("max_active")
                                .and_then(json_as_u64)
                                .unwrap_or(8) as usize;
                            catalog.add_chunk_spawner(ChunkMobSpawnerRule {
                                mob_species_id: species_id as u16,
                                max_active,
                                mean_interval_seconds,
                            });
                        }
                    }
                    _ => {
                        if let Some(desc) = parse_custom_ticker_desc(ticker_id, obj) {
                            if desc.domain == TICKER_DOMAIN_STRUCTURE
                                && let Some(&structure_id) =
                                    owner_structure.and_then(|name| structure_names.get(name))
                            {
                                catalog.tracked_structures.insert(structure_id);
                            }
                            catalog.custom_ticker_descs.push(desc);
                        }
                    }
                }
            }
        }

        catalog.track_spacing_structures(assets, &structure_names);
        catalog
    }

    pub(crate) fn tracks_structure(&self, structure_id: u32) -> bool {
        self.tracked_structures.contains(&structure_id)
    }

    pub fn add_voxel_rule(&mut self, rule: VoxelTickerRule) {
        self.growth_rules = None;
        self.voxel_rules.entry(rule.block_id).or_default().push(rule);
    }

    pub fn add_surface_rule(&mut self, rule: SurfaceTickerRule) {
        self.growth_rules = None;
        self.surface_rules.push(rule);
    }

    pub fn add_structure_rule(&mut self, rule: StructureTickerRule) {
        self.tracked_structures.insert(rule.structure_id);
        self.structure_rules
            .entry(rule.structure_id)
            .or_default()
            .push(rule);
    }

    pub fn add_mob_rule(&mut self, rule: MobTickerRule) {
        self.mob_rules.push(rule);
    }

    pub fn add_chunk_spawner(&mut self, rule: ChunkMobSpawnerRule) {
        self.chunk_spawners.push(rule);
    }

    pub fn register_interest(&self, registry: &mut ChunkTickerRegistry) {
        for &desc in &self.custom_ticker_descs {
            registry.register_ticker(desc);
        }
    }

    fn track_spacing_structures(
        &mut self,
        assets: &VoxelAssets,
        structure_names: &HashMap<String, u32>,
    ) {
        let spacing_tags: HashSet<u64> = self
            .structure_rules
            .values()
            .flatten()
            .filter_map(|rule| match rule.kind {
                StructureTickerRuleKind::SeedDispersal { min_spacing_tag_hash, .. } => {
                    Some(min_spacing_tag_hash)
                }
                StructureTickerRuleKind::AmbientSpawn { .. } => None,
            })
            .collect();
        self.tracked_structures.extend(
            assets
                .structure_tags
                .iter()
                .filter(|entry| spacing_tags.contains(&fnv1a_64_hash(entry.tag_name.as_bytes())))
                .filter_map(|entry| structure_names.get(&entry.structure_name).copied()),
        );
    }

    fn collect_growth_firings(
        &mut self,
        mirror: &MirrorManager,
        block_tags: &HashMap<u64, Vec<u32>>,
        moment: GrowthMoment,
    ) -> Vec<GrowthFiring> {
        let rules = self.growth_rules.get_or_insert_with(|| GrowthRules {
            voxel_means_by_block: self
                .voxel_rules
                .iter()
                .map(|(&block_id, rules)| {
                    let means = rules.iter().map(|rule| rule.mean_interval_seconds).collect();
                    (block_id, means)
                })
                .collect(),
            surface_rules: self
                .surface_rules
                .iter()
                .map(|rule| {
                    let tagged = block_tags.get(&rule.base_tag_hash).into_iter().flatten();
                    let mut base_block_ids: Vec<u32> =
                        rule.base_block_ids.iter().chain(tagged).copied().collect();
                    base_block_ids.sort_unstable();
                    base_block_ids.dedup();
                    SurfaceGrowthRule {
                        base_block_ids,
                        mean_interval_seconds: rule.mean_interval_seconds,
                    }
                })
                .collect(),
        });
        self.growth_clock.advance(mirror, rules, moment)
    }
}

#[derive(SystemParam)]
pub(crate) struct FloraTickerResources<'w> {
    clock: Res<'w, SimulationClock>,
    catalog: ResMut<'w, NativeTickerCatalog>,
    conditions: Res<'w, WorldConditionCatalog>,
    frame_ctx: Option<Res<'w, WasmFrameContext>>,
    mirror_handle: Option<Res<'w, MirrorHandle>>,
    fluid_handle: Option<Res<'w, FluidHandle>>,
    block_tags: Option<Res<'w, BlockTagLookup>>,
    mob_tags: Option<Res<'w, MobTagLookup>>,
    structure_tags: Option<Res<'w, StructureTagLookup>>,
    bfs_queue: ResMut<'w, BudgetedBfsQueue>,
    pending_world: ResMut<'w, PendingWorldCommands>,
}

pub(crate) fn flora_ticker_apply_system(
    mut commands: Commands,
    resources: FloraTickerResources<'_>,
    players: Query<&Transform, With<PlayerTag>>,
    structure_query: Query<(Entity, &StructureInstance)>,
    mob_population: MobPopulation,
    mut mob_query: ActiveMobQuery,
) {
    let FloraTickerResources {
        clock,
        mut catalog,
        conditions,
        frame_ctx,
        mirror_handle,
        fluid_handle,
        block_tags,
        mob_tags,
        structure_tags,
        mut bfs_queue,
        mut pending_world,
    } = resources;
    let _zone = vox_tracy::zone_span("flora_ticker_apply");
    let Some(mirror_handle) = mirror_handle else {
        return;
    };
    let mirror = mirror_handle.0.read();
    let mob_catalog = &*mob_population.catalog;
    let empty_tags = HashMap::new();
    let block_tags_map = block_tags.as_deref().map_or(&empty_tags, |t| &t.0);
    let mob_tags_map = mob_tags.as_deref().map_or(&empty_tags, |t| &t.0);
    let structure_tags_map = structure_tags.as_deref().map_or(&empty_tags, |t| &t.0);

    for result in bfs_queue.step_budget(&mirror, MAX_BFS_EXPANSIONS_PER_TICK) {
        if result.tag == LEAF_DECAY_BFS_TAG && !result.found_target {
            pending_world.push_block_edit(result.origin, 0, EDIT_CAUSE_TICKER);
        }
    }

    let moment = GrowthMoment {
        world_seed: frame_ctx.as_ref().map_or(0, |context| context.world_seed),
        tick: clock.tick,
        player_chunk: players.iter().next().map_or([0, 0, 0], |transform| {
            chunk_coordinate_from_world(transform.position.to_array())
        }),
    };
    let period_elapsed =
        |period: u64| period_elapsed_since_last_run(clock.tick, period, TICK_PERIOD_FAST);

    for firing in catalog.collect_growth_firings(&mirror, block_tags_map, moment) {
        if catalog.is_voxel_backed_off(firing.world_voxel, moment.tick) {
            continue;
        }
        match firing.target {
            GrowthTarget::Voxel { block_id } => apply_voxel_rule(
                &catalog.voxel_rules[&block_id][firing.rule_index],
                firing.world_voxel,
                block_id,
                firing.rng_seed,
                &mirror,
                &conditions,
                block_tags_map,
                &mut bfs_queue,
                &mut pending_world,
            ),
            GrowthTarget::Surface { .. } => {
                let above = [
                    firing.world_voxel[0],
                    firing.world_voxel[1] + 1,
                    firing.world_voxel[2],
                ];
                if catalog.is_voxel_backed_off(above, moment.tick) {
                    continue;
                }
                apply_surface_rule(
                    &catalog.surface_rules[firing.rule_index],
                    firing.world_voxel,
                    firing.rng_seed,
                    &mirror,
                    &mut pending_world,
                );
            }
        }
    }

    if !catalog.structure_rules.is_empty() && period_elapsed(STRUCTURE_RULE_PERIOD_TICKS) {
        let existing_structures: Vec<StructureInstance> =
            structure_query.iter().map(|(_, instance)| *instance).collect();
        let active_mobs = active_mob_positions(&mob_query);
        for (entity, instance) in &structure_query {
            let chunk = chunk_coordinate_from_world(instance.anchor.map(|axis| axis as f32));
            let Some(rules) = catalog.structure_rules.get(&instance.structure_id) else {
                continue;
            };
            if !chunk_in_growth_radius(chunk, moment.player_chunk) {
                continue;
            }
            let seed = hash_mix(chunk_seed(moment, chunk), entity.to_bits());
            for (rule_index, rule) in rules.iter().enumerate() {
                if !should_fire(
                    seed,
                    rule_index as u64,
                    STRUCTURE_RULE_PERIOD_TICKS,
                    rule.mean_interval_seconds,
                ) {
                    continue;
                }
                apply_structure_rule(
                    rule,
                    instance.anchor,
                    hash_mix(!seed, rule_index as u64),
                    &mirror,
                    &conditions,
                    block_tags_map,
                    structure_tags_map,
                    &existing_structures,
                    &active_mobs,
                    &mob_population,
                    mob_catalog,
                    fluid_handle.as_deref().map(|handle| handle.0.as_ref()),
                    &mut commands,
                    &mut pending_world,
                );
            }
        }
    }

    if !catalog.mob_rules.is_empty() && period_elapsed(MOB_RULE_PERIOD_TICKS) {
        for (entity, &MobSpeciesId(species_id), transform, mut vitals, mut lifecycle) in
            &mut mob_query
        {
            let chunk = chunk_coordinate_from_world(transform.position.to_array());
            if !chunk_in_growth_radius(chunk, moment.player_chunk) {
                continue;
            }
            let seed = hash_mix(chunk_seed(moment, chunk), entity.to_bits());
            for (rule_index, rule) in catalog.mob_rules.iter().enumerate() {
                if let Some(req_species) = rule.species_id
                    && req_species != u32::from(species_id)
                {
                    continue;
                }
                if let Some(tag_hash) = rule.mob_tag_hash
                    && !mob_tags_map
                        .get(&tag_hash)
                        .is_some_and(|list| list.binary_search(&u32::from(species_id)).is_ok())
                {
                    continue;
                }
                if !should_fire(
                    seed,
                    rule_index as u64,
                    MOB_RULE_PERIOD_TICKS,
                    rule.mean_interval_seconds,
                ) {
                    continue;
                }
                match rule.kind {
                    MobTickerRuleKind::AmbientTrigger {
                        energy_delta,
                        hunger_delta,
                    } => {
                        vitals.energy = (vitals.energy + energy_delta).clamp(0.0, 1.0);
                        vitals.hunger = (vitals.hunger + hunger_delta).clamp(0.0, 1.0);
                    }
                    MobTickerRuleKind::EnvironmentTick {
                        hazard_block_tag_hash,
                        damage,
                    } => {
                        let feet = [
                            transform.position.x.floor() as i32,
                            transform.position.y.floor() as i32 - 1,
                            transform.position.z.floor() as i32,
                        ];
                        if let Some(sample) = mirror.voxel_get(feet)
                            && block_tags_map
                                .get(&hazard_block_tag_hash)
                                .is_some_and(|list| list.binary_search(&u32::from(sample.block_id)).is_ok())
                        {
                            damage_mob(
                                &mut vitals,
                                lifecycle.as_deref_mut(),
                                damage,
                                vox_mod_abi::MOB_DEATH_CAUSE_HAZARD,
                                0,
                            );
                        }
                    }
                }
            }
        }
    }

    if !catalog.chunk_spawners.is_empty() && period_elapsed(TICK_PERIOD_SLOW) {
        let seed = hash_mix(moment.world_seed, moment.tick);
        let mut active_mobs = active_mob_positions(&mob_query);
        for (rule_index, spawner) in catalog.chunk_spawners.iter().enumerate() {
            let species_count = active_mobs
                .iter()
                .filter(|(species_id, _)| *species_id == spawner.mob_species_id)
                .count();
            if species_count >= spawner.max_active
                || active_mobs.len() >= mob_population.max_active()
                || !should_fire(
                    seed,
                    rule_index as u64,
                    TICK_PERIOD_SLOW,
                    spawner.mean_interval_seconds,
                )
            {
                continue;
            }
            let Some(spec) = mob_catalog.get(spawner.mob_species_id) else {
                continue;
            };
            let spawn_seed = hash_mix(!seed, rule_index as u64);
            let Some(ground) = pick_open_ground(&mirror, moment.player_chunk, spawn_seed) else {
                continue;
            };
            let fluid = fluid_handle.as_deref().map(|handle| handle.0.as_ref());
            if !spec.can_spawn_at([ground[0], ground[1] + 1, ground[2]], fluid) {
                continue;
            }
            let position = Vec3::new(
                ground[0] as f32 + 0.5,
                ground[1] as f32 + 1.0 + spec.half_extents.y,
                ground[2] as f32 + 0.5,
            );
            let vitals = MobVitals {
                ai_phase: (spawn_seed as u16) % 6,
                ..Default::default()
            };
            spawn_mob_with_commands(&mut commands, ticker_spawn(spec.id, position, vitals));
            active_mobs.push((spec.id, position));
        }
    }
}

fn pick_open_ground(
    mirror: &MirrorManager,
    player_chunk: ChunkCoordinate,
    seed: u64,
) -> Option<[i32; 3]> {
    let mut surface_chunks: Vec<ChunkCoordinate> = mirror
        .pages
        .iter()
        .filter(|&(&coord, &page_index)| {
            let page = &mirror.pool[page_index];
            chunk_in_growth_radius(coord, player_chunk)
                && page.state == MirrorPageState::Materialized
                && page.heights.iter().any(|&height| height < TOP_LAYER_HEIGHT)
        })
        .map(|(&coord, _)| coord)
        .collect();
    surface_chunks.sort_unstable();
    if surface_chunks.is_empty() {
        return None;
    }
    (0..CHUNK_SPAWN_ATTEMPTS).find_map(|attempt| {
        let hash = hash_mix(seed, attempt);
        let coord = surface_chunks[(hash >> 32) as usize % surface_chunks.len()];
        let (local_x, local_z) = ((hash & 31) as u32, ((hash >> 5) & 31) as u32);
        let height = mirror.height_get(coord, local_x, local_z)?;
        (height < TOP_LAYER_HEIGHT).then_some([
            coord[0] * CHUNK_SIZE + local_x as i32,
            coord[1] * CHUNK_SIZE + i32::from(height),
            coord[2] * CHUNK_SIZE + local_z as i32,
        ])
    })
}

#[allow(clippy::too_many_arguments)]
fn apply_voxel_rule(
    rule: &VoxelTickerRule,
    coord: [i32; 3],
    block_id: u32,
    rng_seed: u64,
    mirror: &MirrorManager,
    conditions: &WorldConditionCatalog,
    block_tags: &HashMap<u64, Vec<u32>>,
    bfs_queue: &mut BudgetedBfsQueue,
    pending_world: &mut PendingWorldCommands,
) {
    match rule.kind {
        VoxelTickerRuleKind::StageTransform {
            next_block_id,
            condition_id,
        }
        | VoxelTickerRuleKind::PhaseChange {
            next_block_id,
            condition_id,
        } => {
            if condition_id.is_none_or(|cid| conditions.evaluate(cid, coord, mirror, block_tags)) {
                pending_world.push_block_edit(coord, next_block_id, EDIT_CAUSE_TICKER);
            }
        }
        VoxelTickerRuleKind::ColumnGrowth { max_height } => {
            let above = [coord[0], coord[1] + 1, coord[2]];
            if mirror.voxel_get(above).is_some_and(|sample| sample.block_id != 0) {
                return;
            }
            let mut height = 1i32;
            for step in 1..=max_height {
                let below = [coord[0], coord[1] - step, coord[2]];
                if mirror
                    .voxel_get(below)
                    .is_some_and(|sample| u32::from(sample.block_id) == block_id)
                {
                    height += 1;
                } else {
                    break;
                }
            }
            if height < max_height {
                pending_world.push_block_edit(above, block_id, EDIT_CAUSE_GROWTH);
            }
        }
        VoxelTickerRuleKind::BlockSpread {
            radius,
            max_neighbors_in_radius,
            target_block_id,
            target_tag_hash,
        } => {
            let count = count_block_in_cube(mirror, coord, radius, block_id);
            if count >= max_neighbors_in_radius {
                return;
            }
            let offset_idx = (rng_seed as usize) % NEIGHBOR_OFFSETS.len();
            let offset = NEIGHBOR_OFFSETS[offset_idx];
            let target = [
                coord[0] + offset[0],
                coord[1] + offset[1],
                coord[2] + offset[2],
            ];
            let Some(sample) = mirror.voxel_get(target) else {
                return;
            };
            let target_id = u32::from(sample.block_id);
            let allowed = if let Some(required_id) = target_block_id {
                target_id == required_id
            } else if let Some(tag_hash) = target_tag_hash {
                block_tags
                    .get(&tag_hash)
                    .is_some_and(|list| list.binary_search(&target_id).is_ok())
            } else {
                target_id == 0
            };
            if allowed {
                pending_world.push_block_edit(target, block_id, EDIT_CAUSE_SPREAD);
            }
        }
        VoxelTickerRuleKind::LeafDecay {
            log_tag_hash,
            max_distance,
        } => {
            let target_ids: Vec<u16> = block_tags
                .get(&log_tag_hash)
                .map(|list| {
                    list.iter()
                        .filter_map(|&id| (id <= u16::MAX as u32).then_some(id as u16))
                        .collect()
                })
                .unwrap_or_default();
            let max_nodes = (max_distance * max_distance * 4).clamp(8, 256) as usize;
            bfs_queue.enqueue(
                coord,
                max_nodes,
                vec![block_id as u16],
                target_ids,
                LEAF_DECAY_BFS_TAG,
            );
        }
        VoxelTickerRuleKind::SaplingGrowth {
            structure_id,
            replaceable_tag_hash,
            condition_id,
        } => {
            if condition_id.is_none_or(|cid| conditions.evaluate(cid, coord, mirror, block_tags)) {
                pending_world.structure_spawns.push(PendingStructureSpawn {
                    structure_id,
                    anchor: coord,
                    rotation_yaw: (rng_seed as u32) & 3,
                    instance_seed: rng_seed as u32,
                    replaceable_tag_hash,
                    require_clearance: true,
                    cause: EDIT_CAUSE_GROWTH,
                });
            }
        }
    }
}

fn apply_surface_rule(
    rule: &SurfaceTickerRule,
    coord: [i32; 3],
    rng_seed: u64,
    mirror: &MirrorManager,
    pending_world: &mut PendingWorldCommands,
) {
    let above = [coord[0], coord[1] + 1, coord[2]];
    let Some(above_sample) = mirror.voxel_get(above) else {
        return;
    };
    if above_sample.block_id != 0 {
        return;
    }
    match rule.kind {
        SurfaceTickerRuleKind::Accumulation { place_block_id } => {
            pending_world.push_block_edit(above, place_block_id, EDIT_CAUSE_TICKER);
        }
        SurfaceTickerRuleKind::FloraRegen {
            flora_block_id,
            radius,
            max_neighbors_in_radius,
        } => {
            let density = count_block_in_cube(mirror, above, radius, flora_block_id);
            if density >= max_neighbors_in_radius {
                return;
            }
            let _ = rng_seed;
            pending_world.push_block_edit(above, flora_block_id, EDIT_CAUSE_GROWTH);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_structure_rule(
    rule: &StructureTickerRule,
    anchor: [i32; 3],
    rng_seed: u64,
    mirror: &MirrorManager,
    conditions: &WorldConditionCatalog,
    block_tags: &HashMap<u64, Vec<u32>>,
    structure_tags: &HashMap<u64, Vec<u32>>,
    existing_structures: &[StructureInstance],
    active_mobs: &[(u16, Vec3)],
    mob_population: &MobPopulation,
    mob_catalog: &MobSpeciesCatalog,
    fluid: Option<&FluidBridge>,
    commands: &mut Commands,
    pending_world: &mut PendingWorldCommands,
) {
    match rule.kind {
        StructureTickerRuleKind::SeedDispersal {
            sapling_block_id,
            min_radius,
            max_radius,
            min_spacing_tag_hash,
        } => {
            let angle = ((rng_seed & 0xFFFF) as f32 / 65536.0) * std::f32::consts::TAU;
            let span = (max_radius - min_radius).max(0) as f32;
            let dist = min_radius as f32 + (((rng_seed >> 16) & 0xFFFF) as f32 / 65536.0) * span;
            let target_x = anchor[0] + (angle.cos() * dist).round() as i32;
            let target_z = anchor[2] + (angle.sin() * dist).round() as i32;
            let Some(ground_y) = mirror.column_ground(target_x, target_z, anchor[1] + 8) else {
                return;
            };
            let place_coord = [target_x, ground_y + 1, target_z];
            if mirror
                .voxel_get(place_coord)
                .is_some_and(|sample| sample.block_id != 0)
            {
                return;
            }
            if !conditions.check_placement(sapling_block_id, place_coord, mirror, block_tags) {
                return;
            }
            if min_spacing_tag_hash != 0 {
                let min_dist_sq = min_radius * min_radius;
                let too_close = existing_structures.iter().any(|inst| {
                    if inst.anchor == anchor {
                        return false;
                    }
                    let matches_tag = structure_tags
                        .get(&min_spacing_tag_hash)
                        .is_some_and(|list| list.binary_search(&inst.structure_id).is_ok());
                    if !matches_tag {
                        return false;
                    }
                    let dx = inst.anchor[0] - place_coord[0];
                    let dz = inst.anchor[2] - place_coord[2];
                    dx * dx + dz * dz < min_dist_sq
                });
                if too_close {
                    return;
                }
            }
            pending_world.push_block_edit(place_coord, sapling_block_id, EDIT_CAUSE_SPREAD);
        }
        StructureTickerRuleKind::AmbientSpawn {
            mob_species_id,
            max_nearby,
            spawn_offset,
        } => {
            let center = Vec3::from_array(anchor.map(|axis| axis as f32 + 0.5));
            let nearby = active_mobs
                .iter()
                .filter(|(species_id, position)| {
                    *species_id == mob_species_id
                        && position.distance(center) <= AMBIENT_SPAWN_AREA_RADIUS
                })
                .count()
                + mob_population.dormant_near(mob_species_id, center);
            if nearby >= max_nearby || active_mobs.len() >= mob_population.max_active() {
                return;
            }
            let Some(spec) = mob_catalog.get(mob_species_id) else {
                return;
            };
            let feet_voxel = spawn_offset.map_or_else(
                || {
                    find_open_position_near(
                        spec,
                        mirror,
                        fluid,
                        [anchor[0], anchor[1] + 1, anchor[2]],
                        AMBIENT_SPAWN_SEARCH_RADIUS,
                        rng_seed,
                    )
                },
                |offset| {
                    let feet_voxel = std::array::from_fn(|axis| anchor[axis] + offset[axis]);
                    spec.can_spawn_at(feet_voxel, fluid).then_some(feet_voxel)
                },
            );
            let Some(feet_voxel) = feet_voxel else {
                return;
            };
            spawn_mob_with_commands(
                commands,
                ticker_spawn(
                    spec.id,
                    standing_position(feet_voxel, spec),
                    MobVitals {
                        ai_phase: (rng_seed % 6) as u16,
                        ..Default::default()
                    },
                ),
            );
        }
    }
}

fn active_mob_positions(mob_query: &ActiveMobQuery) -> Vec<(u16, Vec3)> {
    mob_query
        .iter()
        .map(|(_, species_id, transform, _, _)| (species_id.0, transform.position))
        .collect()
}

fn ticker_spawn(species_id: u16, position: Vec3, vitals: MobVitals) -> MobSpawnRequest {
    MobSpawnRequest {
        species_id,
        position,
        yaw_radians: 0.0,
        vitals,
        age_seconds: None,
        mother: None,
        cause: vox_mod_abi::MOB_SPAWN_CAUSE_TICKER,
    }
}

fn count_block_in_cube(
    mirror: &MirrorManager,
    center: [i32; 3],
    radius: i32,
    block_id: u32,
) -> u32 {
    let mut count = 0u32;
    for dx in -radius..=radius {
        for dy in -radius..=radius {
            for dz in -radius..=radius {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                if mirror
                    .voxel_get([center[0] + dx, center[1] + dy, center[2] + dz])
                    .is_some_and(|sample| u32::from(sample.block_id) == block_id)
                {
                    count += 1;
                }
            }
        }
    }
    count
}

fn json_offset(value: Option<&Value>) -> Option<[i32; 3]> {
    let axes = value?.as_array()?;
    if axes.len() != 3 {
        return None;
    }
    let mut offset = [0; 3];
    for (axis, value) in axes.iter().enumerate() {
        offset[axis] = json_as_i64(value)? as i32;
    }
    Some(offset)
}

fn json_as_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|number| number.round() as i64))
}

fn json_as_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_f64().filter(|number| *number >= 0.0).map(|number| number.round() as u64))
}

fn parse_custom_ticker_desc(
    ticker_id: &str,
    obj: &serde_json::Map<String, Value>,
) -> Option<ChunkTickerDesc> {
    let domain = match obj.get("domain").and_then(Value::as_str)? {
        "voxel_3d" => TICKER_DOMAIN_VOXEL_3D,
        "surface" => TICKER_DOMAIN_SURFACE,
        "mob" => TICKER_DOMAIN_MOB,
        "structure" => TICKER_DOMAIN_STRUCTURE,
        "chunk" => TICKER_DOMAIN_CHUNK,
        _ => return None,
    };
    let distribution = match obj.get("distribution").and_then(Value::as_str).unwrap_or("uniform") {
        "distance_falloff" => TICKER_DIST_DISTANCE_FALLOFF,
        "round_robin" => TICKER_DIST_ROUND_ROBIN,
        _ => TICKER_DIST_UNIFORM,
    };
    let scaling_mode = match obj.get("scaling_mode").and_then(Value::as_str).unwrap_or("per_chunk") {
        "per_entity" => TICKER_SCALE_PER_ENTITY,
        _ => TICKER_SCALE_PER_CHUNK,
    };
    let catchup_policy = match obj
        .get("catchup_policy")
        .and_then(Value::as_str)
        .unwrap_or("realtime_only")
    {
        "analytical" => TICKER_CATCHUP_ANALYTICAL,
        "burst" => TICKER_CATCHUP_BURST,
        _ => TICKER_CATCHUP_REALTIME_ONLY,
    };
    let filter_hash = obj
        .get("filter_tag")
        .and_then(Value::as_str)
        .map(|s| fnv1a_64_hash(s.as_bytes()))
        .unwrap_or(0);
    Some(ChunkTickerDesc {
        ticker_id_hash: fnv1a_64_hash(ticker_id.as_bytes()),
        filter_hash,
        domain,
        distribution,
        scaling_mode,
        catchup_policy,
        radius_chunks: obj.get("radius_chunks").and_then(json_as_u64).unwrap_or(6) as u16,
        samples_per_chunk: obj
            .get("samples_per_chunk")
            .and_then(json_as_u64)
            .unwrap_or(1) as u16,
        period_ticks: obj.get("period_ticks").and_then(json_as_u64).unwrap_or(10) as u32,
        mean_interval_seconds: obj
            .get("mean_interval_seconds")
            .and_then(Value::as_f64)
            .unwrap_or(60.0) as f32,
        raw_probability: obj
            .get("raw_probability")
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32,
        max_events_per_tick: obj
            .get("max_events_per_tick")
            .and_then(json_as_u64)
            .unwrap_or(64) as u32,
        filter_kind: 0,
        reserved: 0,
        padding: 0,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bevy_ecs::prelude::{Schedule, World};
    use parking_lot::RwLock;

    use super::*;
    use crate::stateful_voxel::{
        DormantStructureStore, StructureEntityIndex, capture_structure_records,
        dehydrate_structure_entity, spawn_or_hydrate_structure_entity,
    };
    use crate::voxel_engine::StructureInstanceRef;
    use crate::voxel_mirror::MirrorChunkPage;
    use vox_vpack::VpackWorldTicker;

    fn make_world_with_mirror(blocks: &[([i32; 3], u16)]) -> World {
        let mut world = World::new();
        world.insert_resource(SimulationClock { tick: 30, ..Default::default() });
        world.insert_resource(NativeTickerCatalog::default());
        world.insert_resource(WorldConditionCatalog::default());
        world.insert_resource(MobSpeciesCatalog::default());
        world.insert_resource(BudgetedBfsQueue::default());
        world.insert_resource(PendingWorldCommands::default());

        let mut mirror = MirrorManager::new(4, 2);
        let idx = mirror.acquire_page([0, 0, 0]).unwrap();
        let page: &mut MirrorChunkPage = &mut mirror.pool[idx];
        page.state = MirrorPageState::Materialized;
        page.edit_seq = 1;
        for &([x, y, z], block_id) in blocks {
            let ux = x as usize;
            let uy = y as usize;
            let uz = z as usize;
            page.solid[uz | (ux << 5)] |= 1u32 << uy;
            page.ids[uy | (uz << 5) | (ux << 10)] = block_id;
            let h_idx = ux | (uz << 5);
            if page.heights[h_idx] < uy as u16 || page.heights[h_idx] == crate::voxel_mirror::MIRROR_HEIGHT_EMPTY {
                page.heights[h_idx] = uy as u16;
            }
        }
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));
        world
    }

    #[test]
    fn stage_transform_and_column_growth_respect_max_height() {
        let mut world = make_world_with_mirror(&[
            ([2, 2, 2], 5),
            ([6, 1, 6], 8),
            ([6, 2, 6], 8),
            ([6, 3, 6], 8),
        ]);
        {
            let mut catalog = world.resource_mut::<NativeTickerCatalog>();
            catalog.add_voxel_rule(VoxelTickerRule {
                block_id: 5,
                mean_interval_seconds: 0.0,
                kind: VoxelTickerRuleKind::StageTransform {
                    next_block_id: 6,
                    condition_id: None,
                },
            });
            catalog.add_voxel_rule(VoxelTickerRule {
                block_id: 8,
                mean_interval_seconds: 0.0,
                kind: VoxelTickerRuleKind::ColumnGrowth { max_height: 3 },
            });
        }

        let mut schedule = Schedule::default();
        schedule.add_systems(flora_ticker_apply_system);
        schedule.run(&mut world);

        let pending = world.resource::<PendingWorldCommands>();
        assert_eq!(pending.block_edit_requests, vec![([2, 2, 2], 6)]);
    }

    #[test]
    fn block_spread_respects_density_cap() {
        let mut world = make_world_with_mirror(&[
            ([5, 5, 5], 12),
            ([6, 5, 5], 12),
            ([4, 5, 5], 12),
        ]);
        world
            .resource_mut::<NativeTickerCatalog>()
            .add_voxel_rule(VoxelTickerRule {
                block_id: 12,
                mean_interval_seconds: 0.0,
                kind: VoxelTickerRuleKind::BlockSpread {
                    radius: 1,
                    max_neighbors_in_radius: 1,
                    target_block_id: None,
                    target_tag_hash: None,
                },
            });

        let mut schedule = Schedule::default();
        schedule.add_systems(flora_ticker_apply_system);
        schedule.run(&mut world);

        assert!(
            world
                .resource::<PendingWorldCommands>()
                .block_edit_requests
                .is_empty()
        );
    }

    #[test]
    fn leaf_decay_breaks_disconnected_leaf_and_preserves_connected_leaf() {
        let mut world = make_world_with_mirror(&[
            ([2, 5, 2], 20),
            ([10, 5, 10], 20),
            ([11, 5, 10], 21),
        ]);
        let log_hash = fnv1a_64_hash(b"log");
        let mut tags = HashMap::new();
        tags.insert(log_hash, vec![21u32]);
        world.insert_resource(BlockTagLookup(Arc::new(tags)));
        world
            .resource_mut::<NativeTickerCatalog>()
            .add_voxel_rule(VoxelTickerRule {
                block_id: 20,
                mean_interval_seconds: 0.0,
                kind: VoxelTickerRuleKind::LeafDecay {
                    log_tag_hash: log_hash,
                    max_distance: 3,
                },
            });

        let mut schedule = Schedule::default();
        schedule.add_systems(flora_ticker_apply_system);
        schedule.run(&mut world);
        schedule.run(&mut world);

        let edits = &world.resource::<PendingWorldCommands>().block_edit_requests;
        assert_eq!(edits, &vec![([2, 5, 2], 0)]);
    }

    #[test]
    fn sapling_growth_dispersal_and_chunk_mob_spawner_work() {
        let mut blocks = Vec::new();
        for x in 0..16 {
            for z in 0..16 {
                blocks.push(([x, 3, z], 1u16));
            }
        }
        blocks.push(([8, 4, 8], 30u16));
        let mut world = make_world_with_mirror(&blocks);
        {
            let mut catalog = world.resource_mut::<NativeTickerCatalog>();
            catalog.add_voxel_rule(VoxelTickerRule {
                block_id: 30,
                mean_interval_seconds: 0.0,
                kind: VoxelTickerRuleKind::SaplingGrowth {
                    structure_id: 4,
                    replaceable_tag_hash: 0,
                    condition_id: None,
                },
            });
            catalog.add_structure_rule(StructureTickerRule {
                structure_id: 4,
                mean_interval_seconds: 0.0,
                kind: StructureTickerRuleKind::SeedDispersal {
                    sapling_block_id: 30,
                    min_radius: 3,
                    max_radius: 5,
                    min_spacing_tag_hash: fnv1a_64_hash(b"tree"),
                },
            });
            catalog.add_chunk_spawner(ChunkMobSpawnerRule {
                mob_species_id: 0,
                max_active: 2,
                mean_interval_seconds: 0.0,
            });
        }
        world.spawn(StructureInstance {
            structure_id: 4,
            anchor: [8, 4, 8],
            ..Default::default()
        });

        let mut schedule = Schedule::default();
        schedule.add_systems(flora_ticker_apply_system);
        schedule.run(&mut world);
        world.flush();

        let pending = world.resource::<PendingWorldCommands>();
        assert_eq!(pending.structure_spawns.len(), 1);
        assert_eq!(pending.structure_spawns[0].structure_id, 4);
        assert_eq!(pending.block_edit_requests.len(), 1);
        assert_eq!(pending.block_edit_requests[0].1, 30);

        let mut mob_query = world.query::<&MobSpeciesId>();
        assert_eq!(mob_query.iter(&world).count(), 1);
    }

    fn ticker_assets(world_tickers: &[(&str, &str)]) -> VoxelAssets {
        VoxelAssets {
            block_names: vec!["core:air".into(), "mod:sapling".into()],
            structure_names: ["mod:tree", "mod:old_tree", "mod:hive", "mod:rock"]
                .map(String::from)
                .to_vec(),
            structure_definitions: vec![Default::default(); 4],
            structure_tags: vec![vox_vpack::VpackStructureTag {
                tag_name: "tree".into(),
                structure_name: "mod:old_tree".into(),
            }],
            mob_species: ["mod:sheep", "mod:wasp"]
                .map(|name| vox_vpack::VpackMobSpecies {
                    species_name: name.into(),
                    json_source: "{}".into(),
                })
                .to_vec(),
            world_tickers: world_tickers
                .iter()
                .map(|&(owner, json)| VpackWorldTicker {
                    ticker_name: owner.into(),
                    json_source: json.into(),
                })
                .collect(),
            ..Default::default()
        }
    }

    fn catalog_from(assets: &VoxelAssets) -> NativeTickerCatalog {
        NativeTickerCatalog::from_assets(assets, &mut WorldConditionCatalog::default())
    }

    #[test]
    fn ticker_lists_and_objects_produce_the_same_rules() {
        let object = r#"{"id": "vox:structure_seed_dispersal", "structure": "mod:tree",
            "sapling_block": "mod:sapling", "min_radius": 4.0, "mean_interval_seconds": 300.0}"#;
        let list = r#"[{"ticker": "vox:structure_seed_dispersal",
            "sapling_block": "mod:sapling", "min_radius": 4.0, "mean_interval_seconds": 300.0}]"#;
        let from_object = catalog_from(&ticker_assets(&[("structure:mod:tree", object)]));
        let from_list = catalog_from(&ticker_assets(&[("structure:mod:tree", list)]));
        assert_eq!(from_object.structure_rules[&0].len(), 1);
        assert_eq!(
            format!("{:?}", from_object.structure_rules),
            format!("{:?}", from_list.structure_rules)
        );
    }

    #[test]
    fn mob_ticker_list_registers_every_item_and_defaults_to_its_own_species() {
        let list = r#"[
            {"ticker": "vox:mob_ambient_trigger", "energy_delta": 0.1},
            {"ticker": "vox:mob_ambient_trigger", "mob_tag": "prey"},
            {"ticker": "vox:mob_environment_tick", "mob_species": "mod:sheep"},
            {"ticker": "vox:chunk_mob_spawner", "max_active": 3},
            {"id": "mod:storm", "domain": "chunk"}
        ]"#;
        let catalog = catalog_from(&ticker_assets(&[("mob:mod:wasp", list)]));
        let species: Vec<Option<u32>> =
            catalog.mob_rules.iter().map(|rule| rule.species_id).collect();
        assert_eq!(species, [Some(1), None, Some(0)]);
        assert_eq!(catalog.chunk_spawners[0].mob_species_id, 1);
        assert_eq!(catalog.custom_ticker_descs.len(), 1);
    }

    #[test]
    fn structures_without_components_are_tracked_only_when_tickers_need_them() {
        let assets = ticker_assets(&[
            (
                "structure:mod:tree",
                r#"[{"ticker": "vox:structure_seed_dispersal", "sapling_block": "mod:sapling",
                    "min_spacing_tag": "tree", "mean_interval_seconds": 0.0}]"#,
            ),
            ("structure:mod:hive", r#"[{"ticker": "mod:buzz", "domain": "structure"}]"#),
        ]);
        let tracked = [true, true, true, false];
        let catalog = catalog_from(&assets);
        assert_eq!([0, 1, 2, 3].map(|id| catalog.tracks_structure(id)), tracked);
        let view = crate::voxel_multiblock::MultiblockAssetsView::from_voxel_assets(&assets);
        for (definition, expected) in view.structure_definitions.iter().zip(tracked) {
            let emits_spawn = definition.event_mask & vox_vpack::STRUCTURE_EVENT_ON_SPAWN != 0;
            assert_eq!(emits_spawn, expected);
        }
    }

    #[test]
    fn structure_without_components_disperses_seeds_and_leaves_no_saved_state() {
        let ground: Vec<([i32; 3], u16)> = (0..32)
            .flat_map(|x| (0..32).map(move |z| ([x, 3, z], 1u16)))
            .collect();
        let mut world = make_world_with_mirror(&ground);
        world.insert_resource(StructureEntityIndex::default());
        world.insert_resource(DormantStructureStore::default());
        world.insert_resource(catalog_from(&ticker_assets(&[(
            "structure:mod:tree",
            r#"[{"ticker": "vox:structure_seed_dispersal", "sapling_block": "mod:sapling",
                "mean_interval_seconds": 0.0}]"#,
        )])));
        let instance = |structure_id| StructureInstanceRef {
            structure_id,
            instance_index: structure_id,
            instance_generation: 1,
            rotation_yaw: 0,
            anchor: [16, 4, 16],
        };
        assert!(spawn_or_hydrate_structure_entity(&mut world, instance(3), &[]).is_none());
        assert!(spawn_or_hydrate_structure_entity(&mut world, instance(0), &[]).is_some());

        let mut schedule = Schedule::default();
        schedule.add_systems(flora_ticker_apply_system);
        schedule.run(&mut world);
        let edits = &world.resource::<PendingWorldCommands>().block_edit_requests;
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].1, 1);

        assert!(capture_structure_records(&world).is_empty());
        dehydrate_structure_entity(&mut world, instance(0));
        assert!(capture_structure_records(&world).is_empty());
        assert_eq!(world.query::<&StructureInstance>().iter(&world).count(), 0);
        assert!(spawn_or_hydrate_structure_entity(&mut world, instance(0), &[]).is_some());
    }
}
