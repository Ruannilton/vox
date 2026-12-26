use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex, RwLock};

use crate::voxel_fluid::{
    DormantFluidRun, FLUID_MASS_UNIT, FluidChunkStorage, FluidDensePage, FluidManager, FluidSample,
    FluidSolidChunkCache, GENERATED_WATER_FLUID_ID, fluid_chunk_and_local, fluid_local_index,
};
use crate::voxel_fluid_bodies::WaterBodyRegistry;
use crate::voxel_fluid_equilibrium::EquilibriumPlanRunner;
use crate::voxel_fluid_gpu::{FLUID_OCCUPANCY_WORDS_PER_SLOT, pack_fluid_page_y_to_x};
use crate::voxel_hydrology::HydroTile;
use crate::voxel_mirror::{MirrorManager, MirrorPageState};
use crate::voxel_types::{CHUNK_SIZE, CHUNK_VOXEL_COUNT, ChunkCoordinate};
use crate::voxel_water_settlement::{
    GeneratedWater, SETTLED_LEVELS_PER_VOXEL, SettledWaterTile, settle_generated_water,
};

const FLUID_FRONTIER_AUDIT_INTERVAL_MS: u64 = 250;
const FLUID_FRONTIER_AUDIT_CHUNKS_PER_TICK: usize = 2;
const FLUID_SUBSTEPS_PER_TICK: usize = 4;

const FLUID_PACK_TIME_SHARE_DIVISOR: u32 = 4;
const FLUID_RESERVED_PAGE_DIVISOR: usize = 4;

const GENERATED_STATE_MASS_TOLERANCE: u16 = FLUID_MASS_UNIT / 64;

pub(crate) type FluidCapture = BTreeMap<ChunkCoordinate, Vec<DormantFluidRun>>;

#[derive(Default)]
pub(crate) struct FluidRestore {
    pub(crate) chunks: Vec<(ChunkCoordinate, Vec<DormantFluidRun>)>,
    pub(crate) edited_solids: Vec<(ChunkCoordinate, Vec<(u16, bool)>)>,
}

pub(crate) struct GeneratedWaterSource {
    pub(crate) hydrology_tiles: Vec<Arc<HydroTile>>,
    pub(crate) sea_level: i32,
    pub(crate) sample_height: Box<dyn Fn(i32, i32) -> i32 + Send + Sync>,
}

struct FluidSolidSources {
    mirror: Arc<RwLock<MirrorManager>>,
    generated_water: GeneratedWater,
    edited_chunks: HashMap<ChunkCoordinate, [u32; 1024]>,
}

struct FluidStepPacer {
    substep_interval: Duration,
    next_substep: Instant,
}

pub enum FluidCommand {
    VoxelEdited {
        chunk: ChunkCoordinate,
        world_voxel: [i32; 3],
        new_is_solid: bool,
    },
    DehydrateChunk {
        coord: ChunkCoordinate,
    },
    RehydrateChunk {
        coord: ChunkCoordinate,
    },
    AddMass {
        world_voxel: [i32; 3],
        fluid_id: u8,
        delta_mass: i32,
    },
    Capture {
        reply: Sender<FluidCapture>,
    },
}

pub enum FluidGpuDelta {
    Upsert {
        coord: ChunkCoordinate,
        occupancy: Box<[u32; FLUID_OCCUPANCY_WORDS_PER_SLOT]>,
        cells: Box<[u32; CHUNK_VOXEL_COUNT]>,
    },
    Drained {
        coord: ChunkCoordinate,
    },
    Remove {
        coord: ChunkCoordinate,
    },
}

pub struct FluidSnapshotPage {
    pub fluid_id: Box<[u8; CHUNK_VOXEL_COUNT]>,
    pub mass: Box<[u16; CHUNK_VOXEL_COUNT]>,
    pub flow_xz: Box<[[i8; 2]; CHUNK_VOXEL_COUNT]>,
}

#[derive(Default, Clone)]
pub struct FluidReadSnapshot {
    chunks: HashMap<ChunkCoordinate, Arc<FluidSnapshotPage>>,
    drained_or_dormant: HashSet<ChunkCoordinate>,
    generated_water: GeneratedWater,
}

impl FluidReadSnapshot {
    pub fn fluid_sample_at(&self, world_voxel: [i32; 3]) -> FluidSample {
        let (coord, local) = fluid_chunk_and_local(world_voxel);
        if let Some(page) = self.chunks.get(&coord) {
            let idx = fluid_local_index(local[0], local[1], local[2]);
            let mass = page.mass[idx];
            return FluidSample {
                fluid_id: page.fluid_id[idx],
                mass,
                fill_fraction: (mass as f32 / FLUID_MASS_UNIT as f32).clamp(0.0, 1.0),
                flow_xz: [
                    page.flow_xz[idx][0] as f32 / 127.0,
                    page.flow_xz[idx][1] as f32 / 127.0,
                ],
                body_id: 0,
            };
        }
        if self.drained_or_dormant.contains(&coord) {
            return FluidSample::default();
        }
        if let Some(column) = self
            .generated_water
            .column_at(world_voxel[0], world_voxel[2])
        {
            let mass = column.mass_at(world_voxel[1]);
            if mass > 0 {
                return FluidSample {
                    fluid_id: GENERATED_WATER_FLUID_ID,
                    mass,
                    fill_fraction: (mass as f32 / FLUID_MASS_UNIT as f32).clamp(0.0, 1.0),
                    ..FluidSample::default()
                };
            }
        }
        FluidSample::default()
    }
}

pub struct FluidBridge {
    commands: Mutex<VecDeque<FluidCommand>>,
    wake_condvar: Condvar,
    gpu_deltas: Mutex<HashMap<ChunkCoordinate, FluidGpuDelta>>,
    settled_water: Mutex<Vec<Arc<SettledWaterTile>>>,
    generated_water: OnceLock<GeneratedWater>,
    read_snapshot: Mutex<Arc<FluidReadSnapshot>>,
    stop_requested: AtomicBool,
}

impl Default for FluidBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl FluidBridge {
    pub fn new() -> Self {
        Self {
            commands: Mutex::new(VecDeque::new()),
            wake_condvar: Condvar::new(),
            gpu_deltas: Mutex::new(HashMap::new()),
            settled_water: Mutex::new(Vec::new()),
            generated_water: OnceLock::new(),
            read_snapshot: Mutex::new(Arc::new(FluidReadSnapshot::default())),
            stop_requested: AtomicBool::new(false),
        }
    }

    pub(crate) fn take_settled_water(&self) -> Vec<Arc<SettledWaterTile>> {
        self.settled_water
            .try_lock()
            .map(|mut tiles| std::mem::take(&mut *tiles))
            .unwrap_or_default()
    }

    pub(crate) fn publish_generated_water(&self, generated_water: GeneratedWater) {
        let _ = self.generated_water.set(generated_water);
    }

    pub(crate) fn generated_water(&self) -> Option<&GeneratedWater> {
        self.generated_water.get()
    }

    pub(crate) fn is_water_known(&self) -> bool {
        self.generated_water.get().is_some()
    }

    #[cfg(test)]
    pub(crate) fn publish_uniform_water(&self, surface_y: u16) {
        let generated_water = GeneratedWater::uniform([0, 0], 0, surface_y);
        let mut snapshot = FluidReadSnapshot::clone(&self.read_snapshot.lock());
        snapshot.generated_water = GeneratedWater::uniform([0, 0], 0, surface_y);
        *self.read_snapshot.lock() = Arc::new(snapshot);
        self.publish_generated_water(generated_water);
    }

    pub fn enqueue_voxel_edit(
        &self,
        chunk: ChunkCoordinate,
        world_voxel: [i32; 3],
        new_is_solid: bool,
    ) {
        self.commands.lock().push_back(FluidCommand::VoxelEdited {
            chunk,
            world_voxel,
            new_is_solid,
        });
        self.wake_condvar.notify_one();
    }

    pub fn enqueue_dehydrate(&self, coord: ChunkCoordinate) {
        self.commands
            .lock()
            .push_back(FluidCommand::DehydrateChunk { coord });
        self.wake_condvar.notify_one();
    }

    pub fn enqueue_rehydrate(&self, coord: ChunkCoordinate) {
        self.commands
            .lock()
            .push_back(FluidCommand::RehydrateChunk { coord });
        self.wake_condvar.notify_one();
    }

    pub fn requeue_gpu_delta_if_absent(&self, delta: FluidGpuDelta) {
        let coord = match &delta {
            FluidGpuDelta::Upsert { coord, .. }
            | FluidGpuDelta::Drained { coord }
            | FluidGpuDelta::Remove { coord } => *coord,
        };
        let mut guard = self.gpu_deltas.lock();
        guard.entry(coord).or_insert(delta);
    }

    pub fn enqueue_add_mass(&self, world_voxel: [i32; 3], fluid_id: u8, delta_mass: i32) {
        self.commands.lock().push_back(FluidCommand::AddMass {
            world_voxel,
            fluid_id,
            delta_mass,
        });
        self.wake_condvar.notify_one();
    }

    pub(crate) fn request_capture(&self) -> Receiver<FluidCapture> {
        let (reply, receiver) = mpsc::channel();
        self.commands
            .lock()
            .push_back(FluidCommand::Capture { reply });
        self.wake_condvar.notify_one();
        receiver
    }

    pub fn sample_at(&self, world_voxel: [i32; 3]) -> FluidSample {
        let snap = Arc::clone(&self.read_snapshot.lock());
        snap.fluid_sample_at(world_voxel)
    }

    fn has_pending_gpu_deltas(&self) -> bool {
        !self.gpu_deltas.lock().is_empty()
    }

    pub fn try_take_gpu_deltas(&self, max_count: usize) -> Vec<FluidGpuDelta> {
        let Some(mut guard) = self.gpu_deltas.try_lock() else {
            return Vec::new();
        };
        let mut taken = Vec::with_capacity(max_count.min(guard.len()));
        while taken.len() < max_count {
            let Some(&coord) = guard.keys().next() else {
                break;
            };
            if let Some(delta) = guard.remove(&coord) {
                taken.push(delta);
            }
        }
        taken
    }

    pub fn request_stop(&self) {
        self.stop_requested.store(true, Ordering::Release);
        self.wake_condvar.notify_all();
    }
}

pub(crate) fn spawn_fluid_worker(
    bridge: Arc<FluidBridge>,
    mirror: Arc<RwLock<MirrorManager>>,
    generation: GeneratedWaterSource,
    max_dense_pages: usize,
    active_brick_budget: u32,
    sim_hz: u32,
    restore: FluidRestore,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("vox-fluid-sim".to_owned())
        .spawn(move || {
            let mut fluid = FluidManager::new(max_dense_pages, active_brick_budget);
            let mut bodies = WaterBodyRegistry::new();
            let mut equilibrium_runner = EquilibriumPlanRunner::default();
            let sea_level = generation.sea_level;
            let settled_tiles = {
                let _zone = vox_tracy::zone_span("water_settlement");
                settle_generated_water(
                    &generation.hydrology_tiles,
                    sea_level,
                    &generation.sample_height,
                )
            };
            let generated_water = GeneratedWater::from_tiles(&settled_tiles);
            *bridge.settled_water.lock() = settled_tiles;
            let mut snapshot_state = FluidReadSnapshot {
                generated_water: generated_water.clone(),
                ..FluidReadSnapshot::default()
            };
            *bridge.read_snapshot.lock() = Arc::new(snapshot_state.clone());
            bridge.publish_generated_water(generated_water.clone());
            let mut solid_sources = FluidSolidSources {
                mirror,
                generated_water: generated_water.clone(),
                edited_chunks: HashMap::new(),
            };
            let restored_chunks = restore.chunks.len();
            apply_restore(restore, &mut fluid, &mut snapshot_state, &mut solid_sources);
            if restored_chunks > 0 {
                *bridge.read_snapshot.lock() = Arc::new(snapshot_state.clone());
            }
            let mut departed_chunks: HashSet<ChunkCoordinate> = HashSet::new();
            let mut solid_cache = FluidSolidChunkCache::new();
            let step_interval = Duration::from_secs(1) / sim_hz.max(1);
            let mut pacer = FluidStepPacer::new(step_interval, Instant::now());
            let mut last_publish = Instant::now();
            let mut last_pack_duration = Duration::ZERO;
            let audit_interval = Duration::from_millis(FLUID_FRONTIER_AUDIT_INTERVAL_MS);
            let mut last_equilibrium_survey = Instant::now();
            let mut last_audit = Instant::now();
            let mut pending_commands = Vec::new();
            #[cfg(debug_assertions)]
            let mut journal_capture = crate::debug::journal::fluid_capture::FluidCapture::default();

            loop {
                if bridge.stop_requested.load(Ordering::Acquire) {
                    break;
                }

                pending_commands.clear();
                {
                    let mut guard = bridge.commands.lock();
                    while let Some(cmd) = guard.pop_front() {
                        pending_commands.push(cmd);
                    }
                }

                if !pending_commands.is_empty() {
                    let commands_batch = std::mem::take(&mut pending_commands);
                    for cmd in commands_batch {
                        match cmd {
                            FluidCommand::VoxelEdited {
                                chunk,
                                world_voxel,
                                new_is_solid,
                            } => {
                                let candidates = candidate_chunks_for_edit(chunk, world_voxel);
                                solid_sources.remember_edit(chunk, world_voxel, new_is_solid);
                                solid_sources.snapshot(&candidates, &mut solid_cache);
                                let mut near_water = fluid.fluid_sample_at(world_voxel).mass > 0;
                                if !near_water {
                                    'scan: for dx in -2..=2 {
                                        for dz in -2..=2 {
                                            let wx = world_voxel[0] + dx;
                                            let wz = world_voxel[2] + dz;
                                            if generated_water.column_at(wx, wz).is_some_and(
                                                |column| {
                                                    column.surface_level > 0
                                                        && column.surface_level
                                                            >= (world_voxel[1] - 2)
                                                                * SETTLED_LEVELS_PER_VOXEL
                                                },
                                            ) {
                                                near_water = true;
                                                break 'scan;
                                            }
                                            if fluid
                                                .fluid_sample_at([wx, world_voxel[1], wz])
                                                .mass
                                                > 0
                                            {
                                                near_water = true;
                                                break 'scan;
                                            }
                                        }
                                    }
                                }
                                if near_water {
                                    let is_solid_before_edit = |p: [i32; 3]| -> bool {
                                        (!new_is_solid && p == world_voxel)
                                            || solid_cache.is_solid_world(p)
                                    };
                                    for &cand in &candidates {
                                        if fluid.hydrate_chunk_from_generation(
                                            cand,
                                            &generated_water,
                                            &is_solid_before_edit,
                                            &mut bodies,
                                        ) {
                                            bodies.label_chunk_and_merge(&mut fluid, cand);
                                        }
                                    }
                                }
                                let is_solid = |p: [i32; 3]| solid_cache.is_solid_world(p);
                                fluid.on_voxel_edit(
                                    world_voxel,
                                    new_is_solid,
                                    &is_solid,
                                    &mut bodies,
                                );
                                bodies.process_topology_events(&mut fluid, &is_solid);
                                if !new_is_solid {
                                    fluid.wake_region(world_voxel, 2);
                                }
                            }
                            FluidCommand::DehydrateChunk { coord } => {
                                departed_chunks.insert(coord);
                            }
                            FluidCommand::RehydrateChunk { coord } => {
                                departed_chunks.remove(&coord);
                                if fluid.hydrate_chunk(coord) {
                                    bodies.label_chunk_and_merge(&mut fluid, coord);
                                    snapshot_state.drained_or_dormant.remove(&coord);
                                } else if fluid.chunks.get(&coord)
                                    == Some(&FluidChunkStorage::Drained)
                                {
                                    fluid.dirty_chunks.insert(coord);
                                }
                            }
                            FluidCommand::AddMass {
                                world_voxel,
                                fluid_id,
                                delta_mass,
                            } => {
                                let (target_coord, _) = fluid_chunk_and_local(world_voxel);
                                if !matches!(
                                    fluid.chunks.get(&target_coord),
                                    Some(FluidChunkStorage::Dense(_) | FluidChunkStorage::Drained)
                                ) && !fluid.dormant_store.contains_chunk(target_coord)
                                {
                                    solid_sources.snapshot(&[target_coord], &mut solid_cache);
                                    let is_solid = |p: [i32; 3]| solid_cache.is_solid_world(p);
                                    fluid.hydrate_chunk_from_generation(
                                        target_coord,
                                        &generated_water,
                                        &is_solid,
                                        &mut bodies,
                                    );
                                }
                                fluid.add_mass(world_voxel, fluid_id, delta_mass);
                            }
                            FluidCommand::Capture { reply } => {
                                let _zone = vox_tracy::zone_span("save_capture_fluids");
                                let _ = reply.send(fluid.capture_chunks(|coord, runs| {
                                    solid_sources.is_generated_state(coord, runs)
                                }));
                            }
                        }
                    }
                    pending_commands = Vec::new();
                }

                #[cfg(debug_assertions)]
                journal_capture.capture_active(&fluid);

                for coord in select_evictions(&fluid, &departed_chunks, &equilibrium_runner) {
                    departed_chunks.remove(&coord);
                    fluid.dehydrate_chunk(coord);
                    bridge
                        .gpu_deltas
                        .lock()
                        .insert(coord, FluidGpuDelta::Remove { coord });
                    snapshot_state.chunks.remove(&coord);
                    snapshot_state.drained_or_dormant.insert(coord);
                    *bridge.read_snapshot.lock() = Arc::new(snapshot_state.clone());
                }

                if fluid.dense_page_count() > 0 && last_audit.elapsed() >= audit_interval {
                    last_audit = Instant::now();
                    let audit_coords =
                        fluid.dense_coords_for_audit(FLUID_FRONTIER_AUDIT_CHUNKS_PER_TICK);
                    if !audit_coords.is_empty() {
                        let mut solid_coords = Vec::with_capacity(audit_coords.len() * 7);
                        for &c in &audit_coords {
                            for nc in [
                                c,
                                [c[0] + 1, c[1], c[2]],
                                [c[0] - 1, c[1], c[2]],
                                [c[0], c[1] + 1, c[2]],
                                [c[0], c[1] - 1, c[2]],
                                [c[0], c[1], c[2] + 1],
                                [c[0], c[1], c[2] - 1],
                            ] {
                                if !solid_coords.contains(&nc) {
                                    solid_coords.push(nc);
                                }
                            }
                        }
                        solid_sources.snapshot(&solid_coords, &mut solid_cache);
                        fluid.audit_sleeping_frontiers(&audit_coords, |p| {
                            solid_cache.is_solid_world(p)
                        });
                    }
                }

                equilibrium_runner.enqueue_settled_bricks(&mut fluid);
                if equilibrium_runner.active_plan().is_none()
                    && equilibrium_runner.has_pending_seeds()
                    && last_equilibrium_survey.elapsed()
                        >= equilibrium_runner.survey_interval(step_interval)
                {
                    last_equilibrium_survey = Instant::now();
                    let survey_coords = collect_dense_and_neighbors(&fluid);
                    solid_sources.snapshot(&survey_coords, &mut solid_cache);
                    let is_solid = |p: [i32; 3]| solid_cache.is_solid_world(p);
                    let is_known_chunk = |coord| solid_cache.contains_chunk(coord);
                    for coord in
                        equilibrium_runner.start_next_plan(&fluid, &is_solid, &is_known_chunk)
                    {
                        hydrate_or_reserve_chunk(
                            &mut fluid,
                            &generated_water,
                            &mut bodies,
                            coord,
                            &is_solid,
                        );
                    }
                }

                let has_active = fluid.has_active_dense_pages();
                let is_moving = has_active || equilibrium_runner.active_plan().is_some();
                let due_substeps = if is_moving {
                    pacer.take_due_substeps(Instant::now())
                } else {
                    pacer.reset(Instant::now());
                    0
                };
                if due_substeps > 0 && has_active {
                    let active_and_neighbors = collect_active_and_neighbors(&fluid);
                    solid_sources.snapshot(&active_and_neighbors, &mut solid_cache);
                    let is_solid = |p: [i32; 3]| solid_cache.is_solid_world(p);
                    for _ in 0..due_substeps {
                        fluid.apply_boundary_conditions(sea_level, &[], &bodies);
                        fluid.step_simulation_with_seeder(is_solid, |fm, nb_coord| {
                            hydrate_or_reserve_chunk(
                                fm,
                                &generated_water,
                                &mut bodies,
                                nb_coord,
                                &is_solid,
                            );
                        });
                    }
                    bodies.process_topology_events(&mut fluid, &is_solid);
                }
                if due_substeps > 0
                    && let Some(plan) = equilibrium_runner.active_plan()
                {
                    solid_sources.snapshot(plan.chunks(), &mut solid_cache);
                    let is_solid = |p: [i32; 3]| solid_cache.is_solid_world(p);
                    for _ in 0..due_substeps {
                        equilibrium_runner.step_plan(&mut fluid, &is_solid);
                    }
                }

                #[cfg(debug_assertions)]
                journal_capture.capture_active(&fluid);

                let publish_due = !is_moving
                    || last_publish.elapsed()
                        >= publish_interval(
                            pacer.substep_interval,
                            step_interval,
                            last_pack_duration,
                            bridge.has_pending_gpu_deltas(),
                        );
                let dirty = if publish_due {
                    fluid.take_dirty_chunks(fluid.pages.len().max(64))
                } else {
                    Vec::new()
                };
                if !dirty.is_empty() {
                    let _zone = vox_tracy::zone_span("fluid_pack_delta");
                    last_publish = Instant::now();
                    let mut deltas = bridge.gpu_deltas.lock();
                    for coord in dirty {
                        match fluid.chunks.get(&coord).copied() {
                            Some(FluidChunkStorage::Dense(page_index)) => {
                                let page = &fluid.pages[page_index];
                                let mut occupancy = Box::new([0u32; FLUID_OCCUPANCY_WORDS_PER_SLOT]);
                                let mut cells = Box::new([0u32; CHUNK_VOXEL_COUNT]);
                                pack_fluid_page_y_to_x(page, &mut occupancy, &mut cells);
                                deltas.insert(
                                    coord,
                                    FluidGpuDelta::Upsert {
                                        coord,
                                        occupancy,
                                        cells,
                                    },
                                );
                                snapshot_state.drained_or_dormant.remove(&coord);
                                snapshot_state.chunks.insert(
                                    coord,
                                    Arc::new(FluidSnapshotPage {
                                        fluid_id: page.fluid_id.clone(),
                                        mass: page.mass.clone(),
                                        flow_xz: page.flow_xz.clone(),
                                    }),
                                );
                            }
                            Some(FluidChunkStorage::Drained) => {
                                deltas.insert(coord, FluidGpuDelta::Drained { coord });
                                snapshot_state.chunks.remove(&coord);
                                snapshot_state.drained_or_dormant.insert(coord);
                            }
                            _ => {
                                deltas.insert(coord, FluidGpuDelta::Remove { coord });
                                snapshot_state.chunks.remove(&coord);
                            }
                        }
                    }
                    drop(deltas);
                    *bridge.read_snapshot.lock() = Arc::new(snapshot_state.clone());
                    last_pack_duration = last_publish.elapsed();
                }

                let wait_dur = if fluid.has_active_dense_pages()
                    || equilibrium_runner.active_plan().is_some()
                {
                    pacer.time_until_next_substep(Instant::now())
                } else if equilibrium_runner.has_pending_seeds() {
                    equilibrium_runner.survey_interval(step_interval)
                } else if fluid.dense_page_count() > 0 {
                    audit_interval
                } else {
                    Duration::from_millis(250)
                };
                let mut guard = bridge.commands.lock();
                if guard.is_empty() && !bridge.stop_requested.load(Ordering::Acquire) {
                    let _ = bridge.wake_condvar.wait_for(&mut guard, wait_dur);
                }
            }
            #[cfg(debug_assertions)]
            journal_capture.capture_final(&fluid);
        })
        .expect("Failed to spawn vox-fluid-sim thread")
}

impl FluidSolidSources {
    fn remember_edit(&mut self, chunk: ChunkCoordinate, world_voxel: [i32; 3], is_solid: bool) {
        let Some(mut solid_bits) = self.current_bits(&self.mirror.read(), chunk) else {
            return;
        };
        let (_, local) = fluid_chunk_and_local(world_voxel);
        let word = &mut solid_bits[local[2] | (local[0] << 5)];
        *word = (*word & !(1 << local[1])) | (u32::from(is_solid) << local[1]);
        self.edited_chunks.insert(chunk, solid_bits);
    }

    fn is_generated_state(&self, coord: ChunkCoordinate, runs: &[DormantFluidRun]) -> bool {
        if self.edited_chunks.contains_key(&coord)
            || runs.iter().any(|run| run.fluid_id != GENERATED_WATER_FLUID_ID)
        {
            return false;
        }
        let Some(solid_bits) = self.current_bits(&self.mirror.read(), coord) else {
            return false;
        };
        let mut masses = vec![0u16; CHUNK_VOXEL_COUNT];
        for run in runs {
            let start = usize::from(run.start_index);
            masses[start..start + usize::from(run.count)].fill(run.mass);
        }
        let axis = 0..CHUNK_SIZE as usize;
        axis.clone().all(|local_x| {
            axis.clone().all(|local_z| {
                let column = self.generated_water.column_at(
                    coord[0] * CHUNK_SIZE + local_x as i32,
                    coord[2] * CHUNK_SIZE + local_z as i32,
                );
                let solid_column = solid_bits[local_z | (local_x << 5)];
                axis.clone().all(|local_y| {
                    let generated = column
                        .filter(|_| solid_column & (1 << local_y) == 0)
                        .map_or(0, |column| {
                            column.mass_at(coord[1] * CHUNK_SIZE + local_y as i32)
                        });
                    masses[fluid_local_index(local_x, local_y, local_z)].abs_diff(generated)
                        <= GENERATED_STATE_MASS_TOLERANCE
                })
            })
        })
    }

    fn snapshot(&self, coords: &[ChunkCoordinate], solid_cache: &mut FluidSolidChunkCache) {
        solid_cache.clear();
        let mirror = self.mirror.read();
        for &coord in coords {
            if let Some(solid_bits) = self.current_bits(&mirror, coord) {
                solid_cache.insert_chunk(coord, solid_bits);
            }
        }
    }

    fn current_bits(&self, mirror: &MirrorManager, coord: ChunkCoordinate) -> Option<[u32; 1024]> {
        mirror
            .pages
            .get(&coord)
            .map(|&page_index| &mirror.pool[page_index])
            .filter(|page| page.state == MirrorPageState::Materialized)
            .map(|page| *page.solid)
            .or_else(|| self.edited_chunks.get(&coord).copied())
            .or_else(|| self.generated_water.terrain_solid_bits(coord))
    }
}

impl FluidStepPacer {
    fn new(step_interval: Duration, now: Instant) -> Self {
        Self {
            substep_interval: step_interval / FLUID_SUBSTEPS_PER_TICK as u32,
            next_substep: now,
        }
    }

    fn reset(&mut self, now: Instant) {
        self.next_substep = now;
    }

    fn take_due_substeps(&mut self, now: Instant) -> usize {
        let mut due_substeps = 0;
        while self.next_substep <= now {
            if due_substeps == FLUID_SUBSTEPS_PER_TICK {
                self.next_substep = now + self.substep_interval;
                break;
            }
            self.next_substep += self.substep_interval;
            due_substeps += 1;
        }
        due_substeps
    }

    fn time_until_next_substep(&self, now: Instant) -> Duration {
        self.next_substep
            .saturating_duration_since(now)
            .max(Duration::from_millis(1))
    }
}

fn apply_restore(
    restore: FluidRestore,
    fluid: &mut FluidManager,
    snapshot: &mut FluidReadSnapshot,
    solid_sources: &mut FluidSolidSources,
) {
    for (coord, runs) in restore.chunks {
        fluid.dormant_store.restore_chunk(coord, runs);
        snapshot.drained_or_dormant.insert(coord);
    }
    for (coord, edits) in restore.edited_solids {
        let Some(mut solid_bits) = solid_sources.generated_water.terrain_solid_bits(coord) else {
            continue;
        };
        for (voxel_index, is_solid) in edits {
            let voxel_index = usize::from(voxel_index);
            let (local_x, local_z, local_y) =
                (voxel_index & 31, (voxel_index >> 5) & 31, voxel_index >> 10);
            let word = &mut solid_bits[local_z | (local_x << 5)];
            *word = (*word & !(1 << local_y)) | (u32::from(is_solid) << local_y);
        }
        solid_sources.edited_chunks.insert(coord, solid_bits);
    }
}

fn publish_interval(
    substep_interval: Duration,
    step_interval: Duration,
    last_pack_duration: Duration,
    has_pending_deltas: bool,
) -> Duration {
    if has_pending_deltas {
        return step_interval;
    }
    (last_pack_duration * FLUID_PACK_TIME_SHARE_DIVISOR).clamp(substep_interval, step_interval)
}

fn candidate_chunks_for_edit(
    chunk: ChunkCoordinate,
    world_voxel: [i32; 3],
) -> Vec<ChunkCoordinate> {
    let mut coords = Vec::with_capacity(4);
    coords.push(chunk);
    let lx = world_voxel[0] - chunk[0] * CHUNK_SIZE;
    let ly = world_voxel[1] - chunk[1] * CHUNK_SIZE;
    let lz = world_voxel[2] - chunk[2] * CHUNK_SIZE;
    if lx <= 2 {
        coords.push([chunk[0] - 1, chunk[1], chunk[2]]);
    } else if lx >= CHUNK_SIZE - 3 {
        coords.push([chunk[0] + 1, chunk[1], chunk[2]]);
    }
    if ly <= 2 {
        coords.push([chunk[0], chunk[1] - 1, chunk[2]]);
    } else if ly >= CHUNK_SIZE - 3 {
        coords.push([chunk[0], chunk[1] + 1, chunk[2]]);
    }
    if lz <= 2 {
        coords.push([chunk[0], chunk[1], chunk[2] - 1]);
    } else if lz >= CHUNK_SIZE - 3 {
        coords.push([chunk[0], chunk[1], chunk[2] + 1]);
    }
    coords
}

fn hydrate_or_reserve_chunk<F>(
    fluid: &mut FluidManager,
    generated_water: &GeneratedWater,
    bodies: &mut WaterBodyRegistry,
    coord: ChunkCoordinate,
    is_solid: &F,
) where
    F: Fn([i32; 3]) -> bool,
{
    if fluid.hydrate_chunk_from_generation(
        coord,
        generated_water,
        is_solid,
        bodies,
    ) {
        bodies.label_chunk_and_merge(fluid, coord);
    } else {
        let _ = fluid.ensure_dense_page(coord);
    }
}

fn collect_active_and_neighbors(fluid: &FluidManager) -> Vec<ChunkCoordinate> {
    collect_pages_and_neighbors(fluid, |page| page.has_active_bricks())
}

fn collect_dense_and_neighbors(fluid: &FluidManager) -> Vec<ChunkCoordinate> {
    collect_pages_and_neighbors(fluid, |_| true)
}

fn collect_pages_and_neighbors(
    fluid: &FluidManager,
    is_selected: impl Fn(&FluidDensePage) -> bool,
) -> Vec<ChunkCoordinate> {
    let mut coords = HashSet::new();
    for (&coord, storage) in &fluid.chunks {
        if let FluidChunkStorage::Dense(index) = *storage
            && is_selected(&fluid.pages[index])
        {
            for neighbor in [
                coord,
                [coord[0] + 1, coord[1], coord[2]],
                [coord[0] - 1, coord[1], coord[2]],
                [coord[0], coord[1] + 1, coord[2]],
                [coord[0], coord[1] - 1, coord[2]],
                [coord[0], coord[1], coord[2] + 1],
                [coord[0], coord[1], coord[2] - 1],
            ] {
                coords.insert(neighbor);
            }
        }
    }
    coords.into_iter().collect()
}

fn select_evictions(
    fluid: &FluidManager,
    departed_chunks: &HashSet<ChunkCoordinate>,
    equilibrium_runner: &EquilibriumPlanRunner,
) -> Vec<ChunkCoordinate> {
    let reserved_pages = fluid.pages.len() / FLUID_RESERVED_PAGE_DIVISOR;
    let missing_pages = reserved_pages.saturating_sub(fluid.free_page_count());
    if missing_pages == 0 {
        return Vec::new();
    }
    departed_chunks
        .iter()
        .copied()
        .filter(|coord| {
            matches!(
                fluid.chunks.get(coord),
                Some(FluidChunkStorage::Dense(index)) if !fluid.pages[*index].has_active_bricks()
            ) && equilibrium_runner
                .active_plan()
                .is_none_or(|plan| !plan.chunks().contains(coord))
        })
        .take(missing_pages)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacer_spreads_substeps_and_drops_backlog() {
        let start = Instant::now();
        let step_interval = Duration::from_millis(48);
        let mut pacer = FluidStepPacer::new(step_interval, start);
        let taken: Vec<usize> = (0..12)
            .map(|tick| pacer.take_due_substeps(start + Duration::from_millis(tick * 12)))
            .collect();
        assert_eq!(taken, vec![1; 12]);
        let after_stall = start + Duration::from_secs(5);
        assert_eq!(pacer.take_due_substeps(after_stall), FLUID_SUBSTEPS_PER_TICK);
        assert_eq!(pacer.take_due_substeps(after_stall), 0);
        assert_eq!(
            pacer.time_until_next_substep(after_stall),
            Duration::from_millis(12)
        );
    }

    #[test]
    fn publish_rate_falls_back_to_tick_when_gpu_or_packing_lags() {
        let substep = Duration::from_millis(12);
        let step = Duration::from_millis(48);
        let quick = Duration::from_micros(200);
        assert_eq!(publish_interval(substep, step, quick, false), substep);
        assert_eq!(publish_interval(substep, step, quick, true), step);
        assert_eq!(
            publish_interval(substep, step, Duration::from_millis(6), false),
            Duration::from_millis(24)
        );
        assert_eq!(
            publish_interval(substep, step, Duration::from_millis(40), false),
            step
        );
    }

    #[test]
    fn save_fluids_skip_water_that_matches_generation() {
        let generated_water = GeneratedWater::uniform([0, 0], 0, 40);
        let mut sources = FluidSolidSources {
            mirror: Arc::new(RwLock::new(MirrorManager::new(1, 1))),
            generated_water: generated_water.clone(),
            edited_chunks: HashMap::new(),
        };
        let mut fluid = FluidManager::new(8, 256);
        let mut bodies = WaterBodyRegistry::new();
        let coordinates = [[0, 0, 0], [1, 0, 0], [2, 0, 0], [0, 1, 0]];
        for coord in coordinates {
            assert!(fluid.hydrate_chunk_from_generation(
                coord,
                &generated_water,
                &|world_voxel| world_voxel[1] <= 0,
                &mut bodies,
            ));
        }
        let captured = |fluid: &FluidManager, sources: &FluidSolidSources| {
            fluid
                .capture_chunks(|coord, runs| sources.is_generated_state(coord, runs))
                .into_keys()
                .collect::<Vec<_>>()
        };
        assert!(captured(&fluid, &sources).is_empty());

        let index = fluid_local_index(4, 20, 4);
        let page_index = fluid.ensure_dense_page([1, 0, 0]).expect("pagina densa");
        fluid.pages[page_index].mass[index] += GENERATED_STATE_MASS_TOLERANCE;
        assert!(captured(&fluid, &sources).is_empty());

        fluid.pages[page_index].mass[index] = 0;
        fluid.dehydrate_chunk([1, 0, 0]);
        fluid.dormant_store.store_drained([3, 0, 0]);
        sources.edited_chunks.insert([2, 0, 0], [1; 1024]);
        assert_eq!(
            captured(&fluid, &sources),
            vec![[1, 0, 0], [2, 0, 0], [3, 0, 0]]
        );
    }
}
