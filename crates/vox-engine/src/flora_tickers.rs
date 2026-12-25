use std::collections::HashMap;

use bevy_ecs::prelude::{Commands, Entity, Query, Res, ResMut, Resource};
use glam::Vec3;
use serde_json::Value;
use vox_mod_abi::{
    ChunkTickerDesc, EDIT_CAUSE_GROWTH, EDIT_CAUSE_SPREAD, EDIT_CAUSE_TICKER,
    MESSAGE_RANDOM_CHUNK_TICK, MESSAGE_RANDOM_MOB_TICK, MESSAGE_RANDOM_STRUCTURE_TICK,
    MESSAGE_RANDOM_SURFACE_TICK, MESSAGE_RANDOM_VOXEL_TICK, RandomChunkTickMessage,
    RandomMobTickMessage, RandomStructureTickMessage, RandomSurfaceTickMessage,
    RandomVoxelTickMessage, TICKER_CATCHUP_ANALYTICAL, TICKER_CATCHUP_BURST,
    TICKER_CATCHUP_REALTIME_ONLY, TICKER_DIST_DISTANCE_FALLOFF, TICKER_DIST_ROUND_ROBIN,
    TICKER_DIST_UNIFORM, TICKER_DOMAIN_CHUNK, TICKER_DOMAIN_MOB, TICKER_DOMAIN_STRUCTURE,
    TICKER_DOMAIN_SURFACE, TICKER_DOMAIN_VOXEL_3D, TICKER_SCALE_PER_CHUNK,
    TICKER_SCALE_PER_ENTITY, fnv1a_64_hash,
};

use crate::chunk_ticker::ChunkTickerRegistry;
use crate::ecs::{PendingStructureSpawn, PendingWorldCommands, Transform};
use crate::mob::{
    MobSpeciesCatalog, MobSpeciesId, MobVitals, spawn_mob_with_commands,
};
use crate::stateful_voxel::StructureInstance;
use crate::tick_schedule::SimulationClock;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_mirror::MirrorManager;
use crate::voxel_multiblock::{BudgetedBfsQueue, MAX_BFS_EXPANSIONS_PER_TICK};
use crate::voxel_types::{CHUNK_SIZE, NEIGHBOR_OFFSETS};
use crate::wasm_ecs_runtime::{
    BlockTagLookup, DynamicMessageBus, MirrorHandle, MobTagLookup, StructureTagLookup,
};
use crate::world_conditions::{WorldConditionCatalog, parse_world_condition_json};

const LEAF_DECAY_BFS_TAG: u64 = 0x4C45_4146_4445_4341;
const TICKS_PER_SECOND: f32 = 60.0;
const DEFAULT_MAX_NEIGHBORS_IN_RADIUS: u32 = 4;
const MAX_SPREAD_RADIUS: i32 = 3;
const MAX_LEAF_DECAY_DISTANCE: i32 = 7;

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
}

impl NativeTickerCatalog {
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
            let Some(obj) = root.as_object() else {
                continue;
            };
            let ticker_id = obj
                .get("id")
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
                        obj.get("structure").and_then(Value::as_str),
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
                        obj.get("structure").and_then(Value::as_str),
                        obj.get("mob_species").and_then(Value::as_str),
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
                            },
                        });
                    }
                }
                "vox:mob_ambient_trigger" => {
                    let species_id = obj
                        .get("mob_species")
                        .and_then(Value::as_str)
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
                    if let Some(mob_name) = obj.get("mob_species").and_then(Value::as_str)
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
                        catalog.custom_ticker_descs.push(desc);
                    }
                }
            }
        }

        catalog
    }

    pub fn add_voxel_rule(&mut self, rule: VoxelTickerRule) {
        self.voxel_rules.entry(rule.block_id).or_default().push(rule);
    }

    pub fn add_surface_rule(&mut self, rule: SurfaceTickerRule) {
        self.surface_rules.push(rule);
    }

    pub fn add_structure_rule(&mut self, rule: StructureTickerRule) {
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
        for &block_id in self.voxel_rules.keys() {
            registry.add_block_interest(block_id);
        }
        for rule in &self.surface_rules {
            for &block_id in &rule.base_block_ids {
                registry.add_block_interest(block_id);
            }
        }
        for &structure_id in self.structure_rules.keys() {
            registry.add_structure_interest(structure_id);
        }
        for rule in &self.mob_rules {
            if let Some(species_id) = rule.species_id {
                registry.add_mob_interest(species_id);
            }
        }
        if !self.chunk_spawners.is_empty() {
            registry.set_chunk_interest(true);
        }
        for &desc in &self.custom_ticker_descs {
            registry.register_ticker(desc);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn flora_ticker_apply_system(
    mut commands: Commands,
    clock: Res<SimulationClock>,
    catalog: Res<NativeTickerCatalog>,
    conditions: Res<WorldConditionCatalog>,
    mob_catalog: Res<MobSpeciesCatalog>,
    bus: Res<DynamicMessageBus>,
    mirror_handle: Option<Res<MirrorHandle>>,
    block_tags: Option<Res<BlockTagLookup>>,
    mob_tags: Option<Res<MobTagLookup>>,
    structure_tags: Option<Res<StructureTagLookup>>,
    mut bfs_queue: ResMut<BudgetedBfsQueue>,
    mut pending_world: ResMut<PendingWorldCommands>,
    structure_query: Query<&StructureInstance>,
    mut mob_query: Query<(Entity, &MobSpeciesId, &Transform, &mut MobVitals)>,
) {
    let _zone = vox_tracy::zone_span("flora_ticker_apply");
    let Some(mirror_handle) = mirror_handle else {
        return;
    };
    let mirror = mirror_handle.0.read();
    let empty_tags = HashMap::new();
    let block_tags_map = block_tags.as_deref().map_or(&empty_tags, |t| &t.0);
    let mob_tags_map = mob_tags.as_deref().map_or(&empty_tags, |t| &t.0);
    let structure_tags_map = structure_tags.as_deref().map_or(&empty_tags, |t| &t.0);

    for result in bfs_queue.step_budget(&mirror, MAX_BFS_EXPANSIONS_PER_TICK) {
        if result.tag == LEAF_DECAY_BFS_TAG && !result.found_target {
            pending_world.push_block_edit(result.origin, 0, EDIT_CAUSE_TICKER);
        }
    }

    if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_VOXEL_TICK) {
        for payload in bus.iter_current_for_handle(handle) {
            if payload.len() != std::mem::size_of::<RandomVoxelTickMessage>() {
                continue;
            }
            let msg: RandomVoxelTickMessage = bytemuck::pod_read_unaligned(payload);
            let Some(rules) = catalog.voxel_rules.get(&msg.block_id) else {
                continue;
            };
            let coord = [msg.x, msg.y, msg.z];
            for (rule_index, rule) in rules.iter().enumerate() {
                if !should_fire(msg.rng_seed, rule_index as u64, msg.elapsed_ticks, rule.mean_interval_seconds) {
                    continue;
                }
                apply_voxel_rule(
                    rule,
                    coord,
                    msg.block_id,
                    msg.rng_seed,
                    &mirror,
                    &conditions,
                    block_tags_map,
                    &mut bfs_queue,
                    &mut pending_world,
                );
            }
        }
    }

    if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_SURFACE_TICK)
        && !catalog.surface_rules.is_empty()
    {
        for payload in bus.iter_current_for_handle(handle) {
            if payload.len() != std::mem::size_of::<RandomSurfaceTickMessage>() {
                continue;
            }
            let msg: RandomSurfaceTickMessage = bytemuck::pod_read_unaligned(payload);
            let coord = [msg.x, msg.y, msg.z];
            for (rule_index, rule) in catalog.surface_rules.iter().enumerate() {
                let matches_base = rule.base_block_ids.binary_search(&msg.block_id).is_ok()
                    || block_tags_map
                        .get(&rule.base_tag_hash)
                        .is_some_and(|list| list.binary_search(&msg.block_id).is_ok());
                if !matches_base {
                    continue;
                }
                if !should_fire(msg.rng_seed, rule_index as u64, msg.elapsed_ticks, rule.mean_interval_seconds) {
                    continue;
                }
                apply_surface_rule(rule, coord, msg.rng_seed, &mirror, &mut pending_world);
            }
        }
    }

    if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_STRUCTURE_TICK)
        && !catalog.structure_rules.is_empty()
    {
        let existing_structures: Vec<StructureInstance> = structure_query.iter().copied().collect();
        let active_mob_count = mob_query.iter().count();
        for payload in bus.iter_current_for_handle(handle) {
            if payload.len() != std::mem::size_of::<RandomStructureTickMessage>() {
                continue;
            }
            let msg: RandomStructureTickMessage = bytemuck::pod_read_unaligned(payload);
            let Some(rules) = catalog.structure_rules.get(&msg.structure_id) else {
                continue;
            };
            let anchor = [msg.anchor_x, msg.anchor_y, msg.anchor_z];
            for (rule_index, rule) in rules.iter().enumerate() {
                if !should_fire(msg.rng_seed, rule_index as u64, msg.elapsed_ticks, rule.mean_interval_seconds) {
                    continue;
                }
                apply_structure_rule(
                    rule,
                    anchor,
                    msg.rng_seed,
                    &mirror,
                    &conditions,
                    block_tags_map,
                    structure_tags_map,
                    &existing_structures,
                    active_mob_count,
                    &mob_catalog,
                    &mut commands,
                    &mut pending_world,
                );
            }
        }
    }

    if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_MOB_TICK)
        && !catalog.mob_rules.is_empty()
    {
        for payload in bus.iter_current_for_handle(handle) {
            if payload.len() != std::mem::size_of::<RandomMobTickMessage>() {
                continue;
            }
            let msg: RandomMobTickMessage = bytemuck::pod_read_unaligned(payload);
            let Some(entity) = Entity::try_from_bits(msg.entity_bits) else {
                continue;
            };
            let Ok((_, &MobSpeciesId(species_id), transform, mut vitals)) = mob_query.get_mut(entity)
            else {
                continue;
            };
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
                if !should_fire(msg.rng_seed, rule_index as u64, msg.elapsed_ticks, rule.mean_interval_seconds) {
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
                            vitals.health = (vitals.health - damage).max(0.0);
                        }
                    }
                }
            }
        }
    }

    if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_CHUNK_TICK)
        && !catalog.chunk_spawners.is_empty()
    {
        let mut active_mobs = mob_query.iter().count();
        for payload in bus.iter_current_for_handle(handle) {
            if payload.len() != std::mem::size_of::<RandomChunkTickMessage>() {
                continue;
            }
            let msg: RandomChunkTickMessage = bytemuck::pod_read_unaligned(payload);
            for (rule_index, spawner) in catalog.chunk_spawners.iter().enumerate() {
                if active_mobs >= spawner.max_active {
                    continue;
                }
                if !should_fire(msg.rng_seed, rule_index as u64, msg.elapsed_ticks, spawner.mean_interval_seconds) {
                    continue;
                }
                let Some(spec) = mob_catalog.get(spawner.mob_species_id) else {
                    continue;
                };
                let hash = hash_mix(msg.rng_seed, clock.tick ^ rule_index as u64);
                let local_x = (hash as i32).rem_euclid(CHUNK_SIZE);
                let local_z = ((hash >> 16) as i32).rem_euclid(CHUNK_SIZE);
                let world_x = msg.chunk_x * CHUNK_SIZE + local_x;
                let world_z = msg.chunk_z * CHUNK_SIZE + local_z;
                let top_y = (msg.chunk_y + 1) * CHUNK_SIZE - 1;
                if let Some(ground_y) = mirror.column_ground(world_x, world_z, top_y) {
                    let pos = Vec3::new(
                        world_x as f32 + 0.5,
                        ground_y as f32 + 1.0 + spec.half_extents.y,
                        world_z as f32 + 0.5,
                    );
                    let vitals = MobVitals {
                        ai_phase: (hash as u16) % 6,
                        ..Default::default()
                    };
                    spawn_mob_with_commands(&mut commands, spec, pos, 0.0, vitals);
                    active_mobs += 1;
                }
            }
        }
    }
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
    active_mob_count: usize,
    mob_catalog: &MobSpeciesCatalog,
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
        } => {
            if active_mob_count >= max_nearby {
                return;
            }
            let Some(spec) = mob_catalog.get(mob_species_id) else {
                return;
            };
            let pos = Vec3::new(
                anchor[0] as f32 + 1.5,
                anchor[1] as f32 + 1.0 + spec.half_extents.y,
                anchor[2] as f32 + 1.5,
            );
            spawn_mob_with_commands(commands, spec, pos, 0.0, MobVitals::default());
        }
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

fn should_fire(rng_seed: u64, salt: u64, elapsed_ticks: u32, mean_interval_seconds: f32) -> bool {
    if mean_interval_seconds <= 0.0 {
        return true;
    }
    let dt = elapsed_ticks.max(1) as f32;
    let lambda = dt / (mean_interval_seconds * TICKS_PER_SECOND);
    let probability = (1.0 - (-lambda).exp()).clamp(0.0, 1.0);
    let sample = ((hash_mix(rng_seed, salt) >> 40) as f32) / ((1u32 << 24) as f32);
    sample < probability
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

fn hash_mix(a: u64, b: u64) -> u64 {
    let mut state = a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^ (state >> 31)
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
    use crate::voxel_mirror::{MirrorChunkPage, MirrorPageState};

    fn make_world_with_mirror(blocks: &[([i32; 3], u16)]) -> World {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        world.insert_resource(NativeTickerCatalog::default());
        world.insert_resource(WorldConditionCatalog::default());
        world.insert_resource(MobSpeciesCatalog::default());
        world.insert_resource(DynamicMessageBus::default());
        world.insert_resource(BudgetedBfsQueue::default());
        world.insert_resource(PendingWorldCommands::default());

        let mut mirror = MirrorManager::new(4, 2);
        let idx = mirror.acquire_page([0, 0, 0]).unwrap();
        let page: &mut MirrorChunkPage = &mut mirror.pool[idx];
        page.state = MirrorPageState::Materialized;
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
        {
            let mut bus = world.resource_mut::<DynamicMessageBus>();
            let handle = bus.handle_by_name(MESSAGE_RANDOM_VOXEL_TICK).unwrap();
            let msg_stage = RandomVoxelTickMessage {
                x: 2,
                y: 2,
                z: 2,
                block_id: 5,
                elapsed_ticks: 600,
                ..Default::default()
            };
            let msg_cactus = RandomVoxelTickMessage {
                x: 6,
                y: 3,
                z: 6,
                block_id: 8,
                elapsed_ticks: 60,
                ..Default::default()
            };
            bus.push_current(handle, bytemuck::bytes_of(&msg_stage));
            bus.push_current(handle, bytemuck::bytes_of(&msg_cactus));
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
                    max_neighbors_in_radius: 2,
                    target_block_id: None,
                    target_tag_hash: None,
                },
            });
        {
            let mut bus = world.resource_mut::<DynamicMessageBus>();
            let handle = bus.handle_by_name(MESSAGE_RANDOM_VOXEL_TICK).unwrap();
            let msg = RandomVoxelTickMessage {
                x: 5,
                y: 5,
                z: 5,
                block_id: 12,
                rng_seed: 1,
                ..Default::default()
            };
            bus.push_current(handle, bytemuck::bytes_of(&msg));
        }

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
        {
            let mut bus = world.resource_mut::<DynamicMessageBus>();
            let handle = bus.handle_by_name(MESSAGE_RANDOM_VOXEL_TICK).unwrap();
            for coord in [[2, 5, 2], [10, 5, 10]] {
                let msg = RandomVoxelTickMessage {
                    x: coord[0],
                    y: coord[1],
                    z: coord[2],
                    block_id: 20,
                    ..Default::default()
                };
                bus.push_current(handle, bytemuck::bytes_of(&msg));
            }
        }

        let mut schedule = Schedule::default();
        schedule.add_systems(flora_ticker_apply_system);
        schedule.run(&mut world);
        world.resource_mut::<DynamicMessageBus>().rotate_frame();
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
        {
            let mut bus = world.resource_mut::<DynamicMessageBus>();
            let vh = bus.handle_by_name(MESSAGE_RANDOM_VOXEL_TICK).unwrap();
            let vmsg = RandomVoxelTickMessage {
                x: 8,
                y: 4,
                z: 8,
                block_id: 30,
                ..Default::default()
            };
            bus.push_current(vh, bytemuck::bytes_of(&vmsg));

            let sh = bus.handle_by_name(MESSAGE_RANDOM_STRUCTURE_TICK).unwrap();
            let smsg = RandomStructureTickMessage {
                structure_id: 4,
                anchor_x: 8,
                anchor_y: 4,
                anchor_z: 8,
                rng_seed: 12345,
                ..Default::default()
            };
            bus.push_current(sh, bytemuck::bytes_of(&smsg));

            let ch = bus.handle_by_name(MESSAGE_RANDOM_CHUNK_TICK).unwrap();
            let cmsg = RandomChunkTickMessage {
                chunk_x: 0,
                chunk_y: 0,
                chunk_z: 0,
                rng_seed: 99,
                ..Default::default()
            };
            bus.push_current(ch, bytemuck::bytes_of(&cmsg));
        }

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
}
