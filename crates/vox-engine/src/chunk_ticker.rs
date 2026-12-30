use std::collections::{BTreeMap, HashMap, HashSet};

use bevy_ecs::prelude::{Query, Res, ResMut, Resource, With};
use vox_mod_abi::{
    ChunkTickerDesc, MESSAGE_RANDOM_CHUNK_TICK, MESSAGE_RANDOM_MOB_TICK,
    MESSAGE_RANDOM_STRUCTURE_TICK, MESSAGE_RANDOM_SURFACE_TICK, MESSAGE_RANDOM_VOXEL_TICK,
    RANDOM_TICK_FLAG_IS_CATCHUP, RANDOM_TICK_FLAG_IS_SURFACE, RandomChunkTickMessage,
    RandomMobTickMessage, RandomStructureTickMessage, RandomSurfaceTickMessage,
    RandomVoxelTickMessage, TICKER_CATCHUP_REALTIME_ONLY, TICKER_DIST_UNIFORM,
    TICKER_DOMAIN_CHUNK, TICKER_DOMAIN_MOB, TICKER_DOMAIN_STRUCTURE, TICKER_DOMAIN_SURFACE,
    TICKER_DOMAIN_VOXEL_3D, TICKER_SCALE_PER_ENTITY, fnv1a_64_hash,
};
use vox_save::region_of_chunk;

use crate::ecs::{PlayerTag, Transform};
use crate::simulation_scheduler::{ScheduledSystem, SimulationScheduler};
use crate::spatial_index::SpatialEntityGrid;
use crate::stateful_voxel::StructureInstance;
use crate::tick_schedule::{
    SimulationClock, TICK_PERIOD_FAST, TICKS_PER_SECOND, period_elapsed_since_last_run,
};
use crate::voxel_engine::chunk_coordinate_from_world;
use crate::voxel_mirror::{MIRROR_HEIGHT_EMPTY, MirrorPageState};
use crate::voxel_types::{CHUNK_SIZE, CHUNK_VOXEL_COUNT, ChunkCoordinate};
use crate::wasm_ecs_runtime::{DynamicMessageBus, EventRouter, MirrorHandle, WasmFrameContext};
use crate::world_regions::RegionCoordinate;

pub const MAX_TICKER_CHUNKS_PER_TICK: usize = 32;
pub const MAX_RANDOM_TICK_EVENTS_PER_TICK: usize = 256;
pub const DEFAULT_TICKER_RADIUS_CHUNKS: u16 = 6;
pub const DEFAULT_VOXEL_SAMPLES_PER_CHUNK: u16 = 3;
pub const DEFAULT_SURFACE_SAMPLES_PER_CHUNK: u16 = 2;
const SURFACE_DOMAIN_SIZE: u32 = (CHUNK_SIZE * CHUNK_SIZE) as u32;

#[derive(Resource, Debug)]
pub struct ChunkTickerRegistry {
    tickers: Vec<ChunkTickerDesc>,
    block_interest_mask: Vec<bool>,
    mob_interest_mask: Vec<bool>,
    structure_interest_mask: Vec<bool>,
    voxel_wildcard: bool,
    surface_wildcard: bool,
    mob_wildcard: bool,
    structure_wildcard: bool,
    chunk_wildcard: bool,
    ticker_cursors: Vec<usize>,
    last_chunk_tick: HashMap<ChunkCoordinate, u64>,
    loaded_chunks: HashSet<ChunkCoordinate>,
    pending_catchup: Vec<(ChunkCoordinate, u32)>,
    last_router_sync_len: usize,
    extra_block_interest: Vec<u32>,
    extra_mob_interest: Vec<u32>,
    extra_structure_interest: Vec<u32>,
}

impl Default for ChunkTickerRegistry {
    fn default() -> Self {
        let mut registry = Self {
            tickers: Vec::new(),
            block_interest_mask: Vec::new(),
            mob_interest_mask: Vec::new(),
            structure_interest_mask: Vec::new(),
            voxel_wildcard: false,
            surface_wildcard: false,
            mob_wildcard: false,
            structure_wildcard: false,
            chunk_wildcard: false,
            ticker_cursors: Vec::new(),
            last_chunk_tick: HashMap::new(),
            loaded_chunks: HashSet::new(),
            pending_catchup: Vec::new(),
            last_router_sync_len: usize::MAX,
            extra_block_interest: Vec::new(),
            extra_mob_interest: Vec::new(),
            extra_structure_interest: Vec::new(),
        };
        registry.register_default_tickers();
        registry
    }
}

impl ChunkTickerRegistry {
    pub fn register_default_tickers(&mut self) {
        self.register_ticker(ChunkTickerDesc {
            ticker_id_hash: fnv1a_64_hash(b"vox:default_voxel_3d"),
            filter_hash: 0,
            domain: TICKER_DOMAIN_VOXEL_3D,
            distribution: TICKER_DIST_UNIFORM,
            scaling_mode: 0,
            catchup_policy: 1,
            radius_chunks: DEFAULT_TICKER_RADIUS_CHUNKS,
            samples_per_chunk: DEFAULT_VOXEL_SAMPLES_PER_CHUNK,
            period_ticks: 3,
            mean_interval_seconds: 0.0,
            raw_probability: 1.0,
            max_events_per_tick: MAX_RANDOM_TICK_EVENTS_PER_TICK as u32,
            filter_kind: 0,
            reserved: 0,
            padding: 0,
        });
        self.register_ticker(ChunkTickerDesc {
            ticker_id_hash: fnv1a_64_hash(b"vox:default_surface"),
            filter_hash: 0,
            domain: TICKER_DOMAIN_SURFACE,
            distribution: TICKER_DIST_UNIFORM,
            scaling_mode: 0,
            catchup_policy: 1,
            radius_chunks: DEFAULT_TICKER_RADIUS_CHUNKS,
            samples_per_chunk: DEFAULT_SURFACE_SAMPLES_PER_CHUNK,
            period_ticks: 3,
            mean_interval_seconds: 0.0,
            raw_probability: 1.0,
            max_events_per_tick: MAX_RANDOM_TICK_EVENTS_PER_TICK as u32,
            filter_kind: 0,
            reserved: 0,
            padding: 0,
        });
        self.register_ticker(ChunkTickerDesc {
            ticker_id_hash: fnv1a_64_hash(b"vox:default_mob"),
            filter_hash: 0,
            domain: TICKER_DOMAIN_MOB,
            distribution: TICKER_DIST_UNIFORM,
            scaling_mode: 0,
            catchup_policy: TICKER_CATCHUP_REALTIME_ONLY,
            radius_chunks: DEFAULT_TICKER_RADIUS_CHUNKS,
            samples_per_chunk: 1,
            period_ticks: 10,
            mean_interval_seconds: 0.0,
            raw_probability: 1.0,
            max_events_per_tick: 64,
            filter_kind: 0,
            reserved: 0,
            padding: 0,
        });
        self.register_ticker(ChunkTickerDesc {
            ticker_id_hash: fnv1a_64_hash(b"vox:default_structure"),
            filter_hash: 0,
            domain: TICKER_DOMAIN_STRUCTURE,
            distribution: TICKER_DIST_UNIFORM,
            scaling_mode: 0,
            catchup_policy: 1,
            radius_chunks: DEFAULT_TICKER_RADIUS_CHUNKS,
            samples_per_chunk: 1,
            period_ticks: 30,
            mean_interval_seconds: 0.0,
            raw_probability: 1.0,
            max_events_per_tick: 32,
            filter_kind: 0,
            reserved: 0,
            padding: 0,
        });
        self.register_ticker(ChunkTickerDesc {
            ticker_id_hash: fnv1a_64_hash(b"vox:default_chunk"),
            filter_hash: 0,
            domain: TICKER_DOMAIN_CHUNK,
            distribution: TICKER_DIST_UNIFORM,
            scaling_mode: 0,
            catchup_policy: TICKER_CATCHUP_REALTIME_ONLY,
            radius_chunks: DEFAULT_TICKER_RADIUS_CHUNKS,
            samples_per_chunk: 1,
            period_ticks: 30,
            mean_interval_seconds: 0.0,
            raw_probability: 1.0,
            max_events_per_tick: 16,
            filter_kind: 0,
            reserved: 0,
            padding: 0,
        });
    }

    pub fn register_ticker(&mut self, mut desc: ChunkTickerDesc) {
        desc.period_ticks = desc.period_ticks.max(1);
        if let Some(existing) = self
            .tickers
            .iter_mut()
            .find(|item| item.ticker_id_hash == desc.ticker_id_hash)
        {
            *existing = desc;
            return;
        }
        self.tickers.push(desc);
        self.ticker_cursors.push(0);
    }

    pub fn tickers(&self) -> &[ChunkTickerDesc] {
        &self.tickers
    }

    #[cfg(test)]
    fn take_due_tickers(
        &mut self,
        tick: u64,
        chunk_count: usize,
        visit_count: usize,
    ) -> Vec<(ChunkTickerDesc, usize)> {
        self.take_due_tickers_with_interval(tick, chunk_count, visit_count, TICK_PERIOD_FAST)
    }

    fn take_due_tickers_with_interval(
        &mut self,
        tick: u64,
        chunk_count: usize,
        visit_count: usize,
        run_interval_ticks: u64,
    ) -> Vec<(ChunkTickerDesc, usize)> {
        let effective_interval = run_interval_ticks.max(1);
        self.tickers
            .iter()
            .zip(self.ticker_cursors.iter_mut())
            .filter(|(desc, _)| {
                period_elapsed_since_last_run(
                    tick,
                    u64::from(desc.period_ticks),
                    effective_interval,
                )
            })
            .map(|(desc, cursor)| {
                let start_cursor = *cursor % chunk_count;
                *cursor = (start_cursor + visit_count) % chunk_count;
                let run_interval = u64::from(desc.period_ticks).max(effective_interval);
                let revisit_ticks = run_interval * chunk_count as u64 / visit_count as u64;
                let due_ticker = ChunkTickerDesc {
                    period_ticks: revisit_ticks as u32,
                    ..*desc
                };
                (due_ticker, start_cursor)
            })
            .collect()
    }

    pub fn add_block_interest(&mut self, block_id: u32) {
        if !self.extra_block_interest.contains(&block_id) {
            self.extra_block_interest.push(block_id);
        }
        let idx = block_id as usize;
        if idx >= self.block_interest_mask.len() {
            self.block_interest_mask.resize(idx + 1, false);
        }
        self.block_interest_mask[idx] = true;
    }

    pub fn add_mob_interest(&mut self, species_id: u32) {
        if !self.extra_mob_interest.contains(&species_id) {
            self.extra_mob_interest.push(species_id);
        }
        let idx = species_id as usize;
        if idx >= self.mob_interest_mask.len() {
            self.mob_interest_mask.resize(idx + 1, false);
        }
        self.mob_interest_mask[idx] = true;
    }

    pub fn add_structure_interest(&mut self, structure_id: u32) {
        if !self.extra_structure_interest.contains(&structure_id) {
            self.extra_structure_interest.push(structure_id);
        }
        let idx = structure_id as usize;
        if idx >= self.structure_interest_mask.len() {
            self.structure_interest_mask.resize(idx + 1, false);
        }
        self.structure_interest_mask[idx] = true;
    }

    pub fn set_chunk_interest(&mut self, enabled: bool) {
        self.chunk_wildcard = enabled;
    }

    pub fn rebuild_interest_from_router(
        &mut self,
        bus: &DynamicMessageBus,
        router: &EventRouter,
    ) {
        self.block_interest_mask.fill(false);
        self.mob_interest_mask.fill(false);
        self.structure_interest_mask.fill(false);
        self.voxel_wildcard = false;
        self.surface_wildcard = false;
        self.mob_wildcard = false;
        self.structure_wildcard = false;
        self.chunk_wildcard = false;

        for &id in &self.extra_block_interest {
            mark_mask(&mut self.block_interest_mask, id);
        }
        for &id in &self.extra_mob_interest {
            mark_mask(&mut self.mob_interest_mask, id);
        }
        for &id in &self.extra_structure_interest {
            mark_mask(&mut self.structure_interest_mask, id);
        }

        if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_VOXEL_TICK) {
            let (wild, ids) = router.collected_u32_interest(handle, 28);
            self.voxel_wildcard |= wild;
            for id in ids {
                mark_mask(&mut self.block_interest_mask, id);
            }
        }
        if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_SURFACE_TICK) {
            let (wild, ids) = router.collected_u32_interest(handle, 28);
            self.surface_wildcard |= wild;
            for id in ids {
                mark_mask(&mut self.block_interest_mask, id);
            }
        }
        if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_MOB_TICK) {
            let (wild, ids) = router.collected_u32_interest(handle, 36);
            self.mob_wildcard |= wild;
            for id in ids {
                mark_mask(&mut self.mob_interest_mask, id);
            }
        }
        if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_STRUCTURE_TICK) {
            let (wild, ids) = router.collected_u32_interest(handle, 16);
            self.structure_wildcard |= wild;
            for id in ids {
                mark_mask(&mut self.structure_interest_mask, id);
            }
        }
        if let Some(handle) = bus.handle_by_name(MESSAGE_RANDOM_CHUNK_TICK) {
            self.chunk_wildcard |= router.has_routes_for_message(handle);
        }
        self.last_router_sync_len = router.route_count();
    }

    pub fn has_any_interest(&self) -> bool {
        self.voxel_wildcard
            || self.surface_wildcard
            || self.mob_wildcard
            || self.structure_wildcard
            || self.chunk_wildcard
            || self.block_interest_mask.iter().any(|&v| v)
            || self.mob_interest_mask.iter().any(|&v| v)
            || self.structure_interest_mask.iter().any(|&v| v)
    }

    pub fn is_block_interesting(&self, block_id: u32, is_surface: bool) -> bool {
        if block_id == 0 {
            return false;
        }
        if is_surface && self.surface_wildcard {
            return true;
        }
        if !is_surface && self.voxel_wildcard {
            return true;
        }
        self.block_interest_mask
            .get(block_id as usize)
            .copied()
            .unwrap_or(false)
    }

    pub fn is_mob_interesting(&self, species_id: u32) -> bool {
        self.mob_wildcard
            || self
                .mob_interest_mask
                .get(species_id as usize)
                .copied()
                .unwrap_or(false)
    }

    pub fn is_structure_interesting(&self, structure_id: u32) -> bool {
        self.structure_wildcard
            || self
                .structure_interest_mask
                .get(structure_id as usize)
                .copied()
                .unwrap_or(false)
    }

    pub fn record_chunk_unloaded(&mut self, coord: ChunkCoordinate, tick: u64) {
        self.loaded_chunks.remove(&coord);
        self.last_chunk_tick.insert(coord, tick);
    }

    pub fn record_chunk_loaded(&mut self, coord: ChunkCoordinate, tick: u64) {
        self.loaded_chunks.insert(coord);
        if let Some(prev_tick) = self.last_chunk_tick.remove(&coord)
            && tick > prev_tick
        {
            let elapsed = (tick - prev_tick).min(u32::MAX as u64) as u32;
            self.pending_catchup.push((coord, elapsed));
        }
    }

    pub(crate) fn chunk_ticks_at(&self, tick: u64) -> BTreeMap<ChunkCoordinate, u64> {
        let mut ticks: BTreeMap<ChunkCoordinate, u64> = self
            .last_chunk_tick
            .iter()
            .map(|(&coordinate, &last_tick)| (coordinate, last_tick))
            .collect();
        ticks.extend(
            self.loaded_chunks
                .iter()
                .map(|&coordinate| (coordinate, tick)),
        );
        ticks
    }

    pub(crate) fn restore_chunk_ticks(&mut self, ticks: BTreeMap<ChunkCoordinate, u64>) {
        for (coordinate, tick) in ticks {
            if !self.loaded_chunks.contains(&coordinate) {
                self.last_chunk_tick.entry(coordinate).or_insert(tick);
            }
        }
    }

    pub(crate) fn extract_chunk_ticks(
        &mut self,
        region: RegionCoordinate,
        tick: u64,
    ) -> BTreeMap<ChunkCoordinate, u64> {
        let is_inside = |coordinate: ChunkCoordinate| region_of_chunk(coordinate) == region;
        let mut ticks: BTreeMap<ChunkCoordinate, u64> = self
            .last_chunk_tick
            .extract_if(|&coordinate, _| is_inside(coordinate))
            .collect();
        ticks.extend(
            self.loaded_chunks
                .extract_if(|&coordinate| is_inside(coordinate))
                .map(|coordinate| (coordinate, tick)),
        );
        ticks
    }

    pub fn drain_pending_catchup(&mut self) -> Vec<(ChunkCoordinate, u32)> {
        std::mem::take(&mut self.pending_catchup)
    }
}

pub fn compute_sample_probability(
    desc: &ChunkTickerDesc,
    domain_size: u32,
    entity_count: u32,
) -> f32 {
    if desc.mean_interval_seconds > 0.0 {
        let effective_domain = match desc.domain {
            TICKER_DOMAIN_MOB if desc.scaling_mode == TICKER_SCALE_PER_ENTITY => {
                entity_count.max(1)
            }
            TICKER_DOMAIN_MOB | TICKER_DOMAIN_CHUNK => 1,
            _ => domain_size.max(1),
        };
        let cycles =
            (desc.mean_interval_seconds as f64 * TICKS_PER_SECOND as f64) / desc.period_ticks.max(1) as f64;
        let expected_hits = cycles * (desc.samples_per_chunk.max(1) as f64 / effective_domain as f64);
        if expected_hits <= 0.0 {
            return 1.0;
        }
        return (1.0 - (-1.0 / expected_hits).exp()).clamp(0.0, 1.0) as f32;
    }
    desc.raw_probability.clamp(0.0, 1.0)
}

pub fn deterministic_sample_seed(
    world_seed: u64,
    tick: u64,
    chunk: ChunkCoordinate,
    ticker_hash: u64,
    sample_index: u32,
) -> u64 {
    let mut state = world_seed ^ tick.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    state ^= (chunk[0] as u32 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state ^= (chunk[1] as u32 as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^= (chunk[2] as u32 as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    state ^= ticker_hash ^ (sample_index as u64).wrapping_mul(0xA076_1D64_78BD_642F);
    state ^= state >> 30;
    state = state.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state ^= state >> 27;
    state = state.wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^ (state >> 31)
}

pub(crate) fn chunk_ticker_step_system(
    clock: Res<SimulationClock>,
    scheduler: Option<Res<SimulationScheduler>>,
    frame_ctx: Res<WasmFrameContext>,
    mirror_handle: Option<Res<MirrorHandle>>,
    spatial_grid: Option<Res<SpatialEntityGrid>>,
    router: Res<EventRouter>,
    mut registry: ResMut<ChunkTickerRegistry>,
    mut bus: ResMut<DynamicMessageBus>,
    players: Query<&Transform, With<PlayerTag>>,
    structures: Query<(bevy_ecs::prelude::Entity, &StructureInstance)>,
) {
    let _zone = vox_tracy::zone_span("chunk_ticker_step");
    if registry.last_router_sync_len != router.route_count() {
        registry.rebuild_interest_from_router(&bus, &router);
    }
    if !registry.has_any_interest() {
        return;
    }

    let player_chunk = players
        .iter()
        .next()
        .map(|transform| chunk_coordinate_from_world(transform.position.to_array()))
        .unwrap_or([0, 0, 0]);

    let voxel_handle = bus.handle_by_name(MESSAGE_RANDOM_VOXEL_TICK);
    let surface_handle = bus.handle_by_name(MESSAGE_RANDOM_SURFACE_TICK);
    let mob_handle = bus.handle_by_name(MESSAGE_RANDOM_MOB_TICK);
    let structure_handle = bus.handle_by_name(MESSAGE_RANDOM_STRUCTURE_TICK);
    let chunk_handle = bus.handle_by_name(MESSAGE_RANDOM_CHUNK_TICK);

    let mut emitted_total = 0usize;
    let world_seed = frame_ctx.world_seed;
    let tick = clock.tick;

    let catchup_chunks = registry.drain_pending_catchup();
    if let Some(mirror_res) = &mirror_handle {
        let mirror = mirror_res.0.read();
        let mut candidate_chunks: Vec<ChunkCoordinate> = mirror
            .pages
            .iter()
            .filter_map(|(&coord, &page_idx)| {
                let page = &mirror.pool[page_idx];
                (page.state == MirrorPageState::Materialized).then_some(coord)
            })
            .collect();
        candidate_chunks.sort_unstable();

        if !candidate_chunks.is_empty() {
            let chunk_count = candidate_chunks.len();
            let visit_count = chunk_count.min(MAX_TICKER_CHUNKS_PER_TICK);
            let run_interval = scheduler.as_ref().map_or(TICK_PERIOD_FAST, |scheduler| {
                scheduler.period_ticks(ScheduledSystem::ChunkTickers)
            });
            let due_tickers = registry.take_due_tickers_with_interval(
                tick,
                chunk_count,
                visit_count,
                run_interval,
            );

            let mut structures_by_chunk: HashMap<ChunkCoordinate, Vec<(bevy_ecs::prelude::Entity, StructureInstance)>> =
                HashMap::new();
            for (entity, &instance) in &structures {
                let s_chunk = chunk_coordinate_from_world([
                    instance.anchor[0] as f32,
                    instance.anchor[1] as f32,
                    instance.anchor[2] as f32,
                ]);
                structures_by_chunk
                    .entry(s_chunk)
                    .or_default()
                    .push((entity, instance));
            }

            for offset in 0..visit_count {
                if emitted_total >= MAX_RANDOM_TICK_EVENTS_PER_TICK {
                    break;
                }
                for (desc, start_cursor) in &due_tickers {
                    if emitted_total >= MAX_RANDOM_TICK_EVENTS_PER_TICK {
                        break;
                    }
                    let coord = candidate_chunks[(start_cursor + offset) % chunk_count];
                    let dx = coord[0] - player_chunk[0];
                    let dy = coord[1] - player_chunk[1];
                    let dz = coord[2] - player_chunk[2];
                    let dist_sq = (dx * dx + dy * dy + dz * dz) as u32;
                    let radius = desc.radius_chunks as u32;
                    if dist_sq > radius * radius {
                        continue;
                    }
                    let elapsed = catchup_chunks
                        .iter()
                        .find(|(c, _)| *c == coord)
                        .map_or(1u32, |(_, e)| *e);
                    let is_catchup = elapsed > 1;
                    if is_catchup && desc.catchup_policy == TICKER_CATCHUP_REALTIME_ONLY {
                        continue;
                    }

                    match desc.domain {
                        TICKER_DOMAIN_VOXEL_3D => {
                            let Some(handle) = voxel_handle else {
                                continue;
                            };
                            let prob = compute_sample_probability(desc, CHUNK_VOXEL_COUNT as u32, 0);
                            for sample_idx in 0..desc.samples_per_chunk {
                                if emitted_total >= MAX_RANDOM_TICK_EVENTS_PER_TICK {
                                    break;
                                }
                                let seed = deterministic_sample_seed(
                                    world_seed,
                                    tick,
                                    coord,
                                    desc.ticker_id_hash,
                                    u32::from(sample_idx),
                                );
                                if sample_unit(seed ^ 0x11) > prob {
                                    continue;
                                }
                                let lx = (seed & 31) as i32;
                                let ly = ((seed >> 5) & 31) as i32;
                                let lz = ((seed >> 10) & 31) as i32;
                                let world_voxel = [
                                    coord[0] * CHUNK_SIZE + lx,
                                    coord[1] * CHUNK_SIZE + ly,
                                    coord[2] * CHUNK_SIZE + lz,
                                ];
                                let Some(sample) = mirror.voxel_get(world_voxel) else {
                                    continue;
                                };
                                let block_id = u32::from(sample.block_id);
                                if !registry.is_block_interesting(block_id, false) {
                                    continue;
                                }
                                let mut flags = 0u32;
                                if is_catchup {
                                    flags |= RANDOM_TICK_FLAG_IS_CATCHUP;
                                }
                                let msg = RandomVoxelTickMessage {
                                    ticker_id_hash: desc.ticker_id_hash,
                                    rng_seed: seed,
                                    x: world_voxel[0],
                                    y: world_voxel[1],
                                    z: world_voxel[2],
                                    block_id,
                                    elapsed_ticks: elapsed,
                                    flags,
                                };
                                bus.push_current(handle, bytemuck::bytes_of(&msg));
                                emitted_total += 1;
                            }
                        }
                        TICKER_DOMAIN_SURFACE => {
                            let Some(handle) = surface_handle else {
                                continue;
                            };
                            let prob = compute_sample_probability(desc, SURFACE_DOMAIN_SIZE, 0);
                            for sample_idx in 0..desc.samples_per_chunk {
                                if emitted_total >= MAX_RANDOM_TICK_EVENTS_PER_TICK {
                                    break;
                                }
                                let seed = deterministic_sample_seed(
                                    world_seed,
                                    tick,
                                    coord,
                                    desc.ticker_id_hash,
                                    u32::from(sample_idx),
                                );
                                if sample_unit(seed ^ 0x22) > prob {
                                    continue;
                                }
                                let lx = (seed & 31) as u32;
                                let lz = ((seed >> 5) & 31) as u32;
                                let Some(top_y) = mirror.height_get(coord, lx, lz) else {
                                    continue;
                                };
                                if top_y == MIRROR_HEIGHT_EMPTY {
                                    continue;
                                }
                                let world_voxel = [
                                    coord[0] * CHUNK_SIZE + lx as i32,
                                    coord[1] * CHUNK_SIZE + top_y as i32,
                                    coord[2] * CHUNK_SIZE + lz as i32,
                                ];
                                let Some(sample) = mirror.voxel_get(world_voxel) else {
                                    continue;
                                };
                                let block_id = u32::from(sample.block_id);
                                if !registry.is_block_interesting(block_id, true) {
                                    continue;
                                }
                                let mut flags = RANDOM_TICK_FLAG_IS_SURFACE;
                                if is_catchup {
                                    flags |= RANDOM_TICK_FLAG_IS_CATCHUP;
                                }
                                let msg = RandomSurfaceTickMessage {
                                    ticker_id_hash: desc.ticker_id_hash,
                                    rng_seed: seed,
                                    x: world_voxel[0],
                                    y: world_voxel[1],
                                    z: world_voxel[2],
                                    block_id,
                                    elapsed_ticks: elapsed,
                                    flags,
                                };
                                bus.push_current(handle, bytemuck::bytes_of(&msg));
                                emitted_total += 1;
                            }
                        }
                        TICKER_DOMAIN_MOB => {
                            let Some(handle) = mob_handle else {
                                continue;
                            };
                            let Some(grid) = &spatial_grid else {
                                continue;
                            };
                            let entries = grid.entities_in_chunk(coord);
                            if entries.is_empty() {
                                continue;
                            }
                            let prob = compute_sample_probability(desc, 1, entries.len() as u32);
                            let seed = deterministic_sample_seed(
                                world_seed,
                                tick,
                                coord,
                                desc.ticker_id_hash,
                                0,
                            );
                            if sample_unit(seed ^ 0x33) > prob {
                                continue;
                            }
                            let picked = &entries[(seed as usize) % entries.len()];
                            let species_id = picked.species_id.map_or(u32::MAX, u32::from);
                            if !picked.is_player && !registry.is_mob_interesting(species_id) {
                                continue;
                            }
                            let msg = RandomMobTickMessage {
                                ticker_id_hash: desc.ticker_id_hash,
                                rng_seed: seed,
                                entity_bits: picked.entity.to_bits(),
                                chunk_x: coord[0],
                                chunk_y: coord[1],
                                chunk_z: coord[2],
                                species_id,
                                mobs_in_chunk: entries.len() as u32,
                                elapsed_ticks: elapsed,
                            };
                            bus.push_current(handle, bytemuck::bytes_of(&msg));
                            emitted_total += 1;
                        }
                        TICKER_DOMAIN_STRUCTURE => {
                            let Some(handle) = structure_handle else {
                                continue;
                            };
                            let Some(list) = structures_by_chunk.get(&coord) else {
                                continue;
                            };
                            let seed = deterministic_sample_seed(
                                world_seed,
                                tick,
                                coord,
                                desc.ticker_id_hash,
                                0,
                            );
                            let (entity, instance) = list[(seed as usize) % list.len()];
                            if !registry.is_structure_interesting(instance.structure_id) {
                                continue;
                            }
                            let msg = RandomStructureTickMessage {
                                ticker_id_hash: desc.ticker_id_hash,
                                rng_seed: seed,
                                structure_id: instance.structure_id,
                                instance_index: instance.instance_index,
                                instance_generation: instance.instance_generation,
                                rotation_yaw: instance.rotation_yaw,
                                anchor_x: instance.anchor[0],
                                anchor_y: instance.anchor[1],
                                anchor_z: instance.anchor[2],
                                elapsed_ticks: elapsed,
                                entity_bits: entity.to_bits(),
                            };
                            bus.push_current(handle, bytemuck::bytes_of(&msg));
                            emitted_total += 1;
                        }
                        TICKER_DOMAIN_CHUNK if registry.chunk_wildcard => {
                            let Some(handle) = chunk_handle else {
                                continue;
                            };
                            let seed = deterministic_sample_seed(
                                world_seed,
                                tick,
                                coord,
                                desc.ticker_id_hash,
                                0,
                            );
                            let prob = compute_sample_probability(desc, 1, 1);
                            if sample_unit(seed ^ 0x44) > prob {
                                continue;
                            }
                            let mut flags = 0u32;
                            if is_catchup {
                                flags |= RANDOM_TICK_FLAG_IS_CATCHUP;
                            }
                            let msg = RandomChunkTickMessage {
                                ticker_id_hash: desc.ticker_id_hash,
                                rng_seed: seed,
                                chunk_x: coord[0],
                                chunk_y: coord[1],
                                chunk_z: coord[2],
                                distance_chunks_sq: dist_sq,
                                elapsed_ticks: elapsed,
                                flags,
                            };
                            bus.push_current(handle, bytemuck::bytes_of(&msg));
                            emitted_total += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

fn mark_mask(mask: &mut Vec<bool>, id: u32) {
    let idx = id as usize;
    if idx >= mask.len() {
        mask.resize(idx + 1, false);
    }
    mask[idx] = true;
}

fn sample_unit(seed: u64) -> f32 {
    ((seed >> 40) as f32) * (1.0 / ((1u64 << 24) as f32))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bevy_ecs::prelude::{IntoScheduleConfigs, Schedule, World};
    use glam::Vec3;
    use parking_lot::RwLock;

    use super::*;
    use crate::spatial_index::SpatialEntityEntry;
    use crate::tick_schedule::{FixedTickSet, configure_fixed_tick_sets};
    use crate::voxel_mirror::MirrorManager;

    #[test]
    fn chunk_ticker_filters_early_and_emits_across_domains() {
        let mut world = World::new();
        world.insert_resource(SimulationClock {
            tick: 30,
            fixed_delta_seconds: 1.0 / 60.0,
        });
        world.insert_resource(WasmFrameContext {
            world_seed: 1337,
            tick: 30,
            ..Default::default()
        });
        world.insert_resource(DynamicMessageBus::default());
        world.insert_resource(EventRouter::default());

        let solid_table = [false, true, true];
        let mirror = Arc::new(RwLock::new(MirrorManager::new(4, 2)));
        {
            let mut guard = mirror.write();
            let idx = guard.acquire_page([0, 0, 0]).unwrap();
            guard.fill_empty(idx, &solid_table);
            guard.journal_apply([0, 0, 0], [5, 10, 5], 2, &solid_table);
        }
        world.insert_resource(MirrorHandle(mirror));

        let mut grid = SpatialEntityGrid::default();
        let mob = world.spawn_empty().id();
        grid.insert(SpatialEntityEntry {
            entity: mob,
            position: Vec3::new(5.0, 11.0, 5.0),
            species_id: Some(3),
            is_player: false,
        });
        world.insert_resource(grid);

        let mut registry = ChunkTickerRegistry::default();
        registry.add_block_interest(2);
        registry.add_mob_interest(3);
        registry.set_chunk_interest(true);
        registry.last_router_sync_len = 0;
        assert!(registry.is_block_interesting(2, false));
        assert!(!registry.is_block_interesting(1, false));
        assert!(registry.is_mob_interesting(3));
        assert!(!registry.is_mob_interesting(7));
        world.insert_resource(registry);

        let mut schedule = Schedule::default();
        schedule.add_systems(chunk_ticker_step_system);
        schedule.run(&mut world);

        assert!(world.resource::<DynamicMessageBus>().current_len() >= 1);

        let desc_entity = ChunkTickerDesc {
            domain: TICKER_DOMAIN_MOB,
            scaling_mode: TICKER_SCALE_PER_ENTITY,
            period_ticks: 3,
            samples_per_chunk: 1,
            mean_interval_seconds: 10.0,
            ..Default::default()
        };
        let p_one = compute_sample_probability(&desc_entity, 1, 1);
        let p_ten = compute_sample_probability(&desc_entity, 1, 10);
        assert!(p_ten > p_one);

        let seed_a = deterministic_sample_seed(42, 30, [0, 0, 0], 99, 0);
        let seed_b = deterministic_sample_seed(42, 30, [0, 0, 0], 99, 0);
        assert_eq!(seed_a, seed_b);
    }
    #[test]
    fn default_clocks_fire_in_the_fixed_schedule_at_their_period() {
        let counts = count_events_per_ticker(1, 600, &[]);
        assert_eq!(counts.tick_runs("vox:default_voxel_3d"), 200);
        assert_eq!(counts.tick_runs("vox:default_surface"), 200);
        assert_eq!(counts.tick_runs("vox:default_mob"), 60);
        assert_eq!(counts.tick_runs("vox:default_structure"), 20);
        assert_eq!(counts.tick_runs("vox:default_chunk"), 20);
    }

    #[test]
    fn custom_periods_fire_at_their_own_rate() {
        let periods = [1u16, 2, 7, 20, 60];
        let counts = count_events_per_ticker(1, 4200, &periods);
        for (period, expected) in periods.into_iter().zip([1400u32, 1400, 600, 210, 70]) {
            assert_eq!(counts.tick_runs(&format!("test:period_{period}")), expected);
        }
    }

    #[test]
    fn chunks_with_only_non_solid_plants_receive_voxel_ticks() {
        const PLANT_BLOCK_ID: u32 = 2;
        let mut world = World::new();
        world.insert_resource(SimulationClock { tick: 30, ..Default::default() });
        world.insert_resource(WasmFrameContext { world_seed: 1337, ..Default::default() });
        world.insert_resource(DynamicMessageBus::default());
        world.insert_resource(EventRouter::default());

        let solid_table = [false, true, false];
        let mut mirror = MirrorManager::new(2, 2);
        for coord in [[0, 0, 0], [1, 0, 0]] {
            let page = mirror.acquire_page(coord).unwrap();
            mirror.fill_empty(page, &solid_table);
        }
        for index in 0..CHUNK_VOXEL_COUNT as i32 {
            let voxel = [index & 31, index >> 5 & 31, index >> 10];
            mirror.journal_apply([0, 0, 0], voxel, PLANT_BLOCK_ID, &solid_table);
        }
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));

        let mut registry = ChunkTickerRegistry::default();
        registry.add_block_interest(PLANT_BLOCK_ID);
        registry.last_router_sync_len = 0;
        world.insert_resource(registry);

        let mut schedule = Schedule::default();
        schedule.add_systems(chunk_ticker_step_system);
        schedule.run(&mut world);

        let bus = world.resource::<DynamicMessageBus>();
        let ticks: Vec<RandomVoxelTickMessage> = payloads(bus, MESSAGE_RANDOM_VOXEL_TICK)
            .into_iter()
            .map(bytemuck::pod_read_unaligned)
            .collect();
        assert_eq!(ticks.len(), usize::from(DEFAULT_VOXEL_SAMPLES_PER_CHUNK));
        assert!(ticks.iter().all(|tick| tick.block_id == PLANT_BLOCK_ID && tick.x < CHUNK_SIZE));
        assert!(payloads(bus, MESSAGE_RANDOM_SURFACE_TICK).is_empty());
    }

    #[test]
    fn slow_clocks_visit_every_loaded_chunk() {
        for chunk_count in [64usize, 160, 320] {
            let ticks = 30 * chunk_count.div_ceil(MAX_TICKER_CHUNKS_PER_TICK) as u64;
            let counts = count_events_per_ticker(chunk_count, ticks, &[]);
            assert_eq!(counts.chunks("vox:default_structure").len(), chunk_count);
        }
    }

    #[test]
    fn mean_interval_accounts_for_the_time_between_visits() {
        for chunk_count in [32usize, 128] {
            let mut registry = ChunkTickerRegistry::default();
            registry.register_ticker(ChunkTickerDesc {
                ticker_id_hash: 7,
                domain: TICKER_DOMAIN_CHUNK,
                samples_per_chunk: 1,
                period_ticks: 10,
                mean_interval_seconds: 60.0,
                ..Default::default()
            });
            let due = registry.take_due_tickers(30, chunk_count, 32);
            let (desc, _) = due.iter().find(|(desc, _)| desc.ticker_id_hash == 7).unwrap();
            let seconds_between_visits = 10.0 * (chunk_count as f32 / 32.0) / TICKS_PER_SECOND;
            let mean_seconds = seconds_between_visits / compute_sample_probability(desc, 1, 1);
            assert!((mean_seconds / 60.0 - 1.0).abs() < 0.02, "{mean_seconds}");
        }
    }

    #[derive(Default)]
    struct TickerEventCounts {
        ticks_by_ticker: HashMap<u64, std::collections::HashSet<u64>>,
        chunks_by_ticker: HashMap<u64, std::collections::HashSet<ChunkCoordinate>>,
    }

    impl TickerEventCounts {
        fn tick_runs(&self, ticker_name: &str) -> u32 {
            self.ticks_by_ticker
                .get(&fnv1a_64_hash(ticker_name.as_bytes()))
                .map_or(0, |ticks| ticks.len() as u32)
        }

        fn chunks(&self, ticker_name: &str) -> Vec<ChunkCoordinate> {
            self.chunks_by_ticker
                .get(&fnv1a_64_hash(ticker_name.as_bytes()))
                .map_or_else(Vec::new, |chunks| chunks.iter().copied().collect())
        }

        fn record(&mut self, ticker_id_hash: u64, tick: u64, chunk: ChunkCoordinate) {
            self.ticks_by_ticker.entry(ticker_id_hash).or_default().insert(tick);
            self.chunks_by_ticker.entry(ticker_id_hash).or_default().insert(chunk);
        }
    }

    fn count_events_per_ticker(
        chunk_count: usize,
        ticks: u64,
        chunk_ticker_periods: &[u16],
    ) -> TickerEventCounts {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        world.insert_resource(WasmFrameContext { world_seed: 1337, ..Default::default() });
        world.insert_resource(DynamicMessageBus::default());
        world.insert_resource(EventRouter::default());

        let solid_table = [false, true, true];
        let mirror = Arc::new(RwLock::new(MirrorManager::new(chunk_count as u32, 2)));
        let mut grid = SpatialEntityGrid::default();
        let mut mirror_guard = mirror.write();
        for index in 0..chunk_count {
            let coord = [index as i32 % 8, index as i32 / 64, index as i32 / 8 % 8];
            let page = mirror_guard.acquire_page(coord).unwrap();
            mirror_guard.fill_empty(page, &solid_table);
            let origin = coord.map(|axis| axis * CHUNK_SIZE);
            for (x, z) in (0..CHUNK_SIZE).flat_map(|x| (0..CHUNK_SIZE).map(move |z| (x, z))) {
                let layers = if chunk_count == 1 { CHUNK_SIZE } else { 1 };
                for y in 0..layers {
                    mirror_guard.journal_apply(
                        coord,
                        [origin[0] + x, origin[1] + y, origin[2] + z],
                        2,
                        &solid_table,
                    );
                }
            }
            let mob = world.spawn_empty().id();
            grid.insert(SpatialEntityEntry {
                entity: mob,
                position: Vec3::new(origin[0] as f32, origin[1] as f32, origin[2] as f32),
                species_id: Some(3),
                is_player: false,
            });
            world.spawn(StructureInstance { structure_id: 4, anchor: origin, ..Default::default() });
        }
        drop(mirror_guard);
        world.insert_resource(MirrorHandle(mirror));
        world.insert_resource(grid);

        let mut registry = ChunkTickerRegistry::default();
        for ticker in &mut registry.tickers {
            ticker.radius_chunks = 64;
        }
        for &period in chunk_ticker_periods {
            registry.register_ticker(ChunkTickerDesc {
                ticker_id_hash: fnv1a_64_hash(format!("test:period_{period}").as_bytes()),
                domain: TICKER_DOMAIN_CHUNK,
                radius_chunks: 64,
                samples_per_chunk: 1,
                period_ticks: u32::from(period),
                raw_probability: 1.0,
                max_events_per_tick: 64,
                ..Default::default()
            });
        }
        registry.add_block_interest(2);
        registry.add_mob_interest(3);
        registry.add_structure_interest(4);
        registry.set_chunk_interest(true);
        registry.last_router_sync_len = 0;
        world.insert_resource(registry);

        let mut schedule = Schedule::default();
        configure_fixed_tick_sets(&mut schedule);
        schedule.add_systems(chunk_ticker_step_system.in_set(FixedTickSet::Fast));

        let mut counts = TickerEventCounts::default();
        for _ in 0..ticks {
            world.resource_mut::<SimulationClock>().advance_tick();
            schedule.run(&mut world);
            let tick = world.resource::<SimulationClock>().tick;
            let mut bus = world.resource_mut::<DynamicMessageBus>();
            collect_ticker_events(&bus, tick, &mut counts);
            bus.rotate_frame();
        }
        counts
    }

    fn collect_ticker_events(bus: &DynamicMessageBus, tick: u64, counts: &mut TickerEventCounts) {
        let voxel_chunk = |x: i32, y: i32, z: i32| [x, y, z].map(|axis| axis.div_euclid(CHUNK_SIZE));
        for payload in payloads(bus, MESSAGE_RANDOM_VOXEL_TICK) {
            let msg: RandomVoxelTickMessage = bytemuck::pod_read_unaligned(payload);
            counts.record(msg.ticker_id_hash, tick, voxel_chunk(msg.x, msg.y, msg.z));
        }
        for payload in payloads(bus, MESSAGE_RANDOM_SURFACE_TICK) {
            let msg: RandomSurfaceTickMessage = bytemuck::pod_read_unaligned(payload);
            counts.record(msg.ticker_id_hash, tick, voxel_chunk(msg.x, msg.y, msg.z));
        }
        for payload in payloads(bus, MESSAGE_RANDOM_MOB_TICK) {
            let msg: RandomMobTickMessage = bytemuck::pod_read_unaligned(payload);
            counts.record(msg.ticker_id_hash, tick, [msg.chunk_x, msg.chunk_y, msg.chunk_z]);
        }
        for payload in payloads(bus, MESSAGE_RANDOM_STRUCTURE_TICK) {
            let msg: RandomStructureTickMessage = bytemuck::pod_read_unaligned(payload);
            let chunk = voxel_chunk(msg.anchor_x, msg.anchor_y, msg.anchor_z);
            counts.record(msg.ticker_id_hash, tick, chunk);
        }
        for payload in payloads(bus, MESSAGE_RANDOM_CHUNK_TICK) {
            let msg: RandomChunkTickMessage = bytemuck::pod_read_unaligned(payload);
            counts.record(msg.ticker_id_hash, tick, [msg.chunk_x, msg.chunk_y, msg.chunk_z]);
        }
    }

    fn payloads<'bus>(
        bus: &'bus DynamicMessageBus,
        message_name: &str,
    ) -> Vec<&'bus [u8]> {
        let handle = bus.handle_by_name(message_name).unwrap();
        bus.iter_current_for_handle(handle)
    }
}
