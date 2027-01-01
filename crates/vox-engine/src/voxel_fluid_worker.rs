use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex, RwLock};
use vox_save::region_of_chunk;

use crate::job_system::{JobPriority, JobSystem};
use crate::voxel_fluid::{
    DormantFluidRun, FLUID_MASS_UNIT, FluidChunkStorage, FluidDensePage, FluidManager, FluidSample,
    FluidSolidChunkCache, GENERATED_WATER_FLUID_ID, fluid_chunk_and_local, fluid_local_index,
};
use crate::voxel_fluid_bodies::WaterBodyRegistry;
use crate::voxel_fluid_equilibrium::EquilibriumPlanRunner;
use crate::voxel_fluid_gpu::{FLUID_OCCUPANCY_WORDS_PER_SLOT, pack_fluid_page_y_to_x};
use crate::voxel_hydrology::hydrology_region_coord;
use crate::voxel_hydrology_stream::HydrologyStream;
use crate::voxel_mirror::{MirrorManager, MirrorPageState};
use crate::voxel_types::{CHUNK_SIZE, CHUNK_VOXEL_COUNT, ChunkCoordinate};
use crate::voxel_water_settlement::{GeneratedWater, SETTLED_LEVELS_PER_VOXEL, SettledWaterTile};
use crate::world_edits::ChunkEdits;
use crate::world_regions::{RegionCoordinate, RegionGate};

const FLUID_FRONTIER_AUDIT_INTERVAL_MS: u64 = 250;
const FLUID_FRONTIER_AUDIT_CHUNKS_PER_TICK: usize = 2;
const FLUID_SUBSTEPS_PER_TICK: usize = 4;

const FLUID_PACK_TIME_SHARE_DIVISOR: u32 = 4;
const FLUID_RESERVED_PAGE_DIVISOR: usize = 4;
const PACK_PARALLEL_THRESHOLD: usize = 3;
const PACK_PARALLEL_MIN_BATCH: usize = 1;

const GENERATED_STATE_MASS_TOLERANCE: u16 = FLUID_MASS_UNIT / 64;

type EditedSolids = Vec<(ChunkCoordinate, Vec<(u16, bool)>)>;
type PackedFluidDelta = (
    ChunkCoordinate,
    Box<[u32; FLUID_OCCUPANCY_WORDS_PER_SLOT]>,
    Box<[u32; CHUNK_VOXEL_COUNT]>,
);
pub(crate) type FluidCapture = BTreeMap<ChunkCoordinate, Vec<DormantFluidRun>>;

struct FluidSolidSources {
    mirror: Arc<RwLock<MirrorManager>>,
    generated_water: GeneratedWater,
    edited_chunks: HashMap<ChunkCoordinate, [u32; 1024]>,
}

struct SettledRegions {
    stream: Option<Arc<HydrologyStream>>,
    revision: u64,
    tiles: BTreeMap<[i32; 2], Arc<SettledWaterTile>>,
    departing: Vec<[i32; 2]>,
    pending_solids: HashMap<[i32; 2], EditedSolids>,
    delayed_commands: Vec<FluidCommand>,
    region_gate: RegionGate,
}

struct FluidStepPacer {
    substep_interval: Duration,
    max_substeps: usize,
    next_substep: Instant,
}

pub(crate) enum FluidCommand {
    VoxelEdited {
        chunk: ChunkCoordinate,
        world_voxel: [i32; 3],
        new_is_solid: bool,
    },
    VegetationPlaced {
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
    RestoreRegion(RestoredFluidRegion),
    ExtractRegion {
        region: RegionCoordinate,
        reply: SyncSender<FluidCapture>,
    },
    Capture {
        reply: SyncSender<FluidCapture>,
    },
}

pub(crate) struct RestoredFluidRegion {
    region: RegionCoordinate,
    chunks: FluidCapture,
    edits: HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
    solid_table: Arc<Vec<bool>>,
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

type FluidWakeHook = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct FluidSimulationHandle {
    driver: Arc<FluidDriver>,
}

struct FluidDriver {
    bridge: Arc<FluidBridge>,
    job_system: Arc<JobSystem>,
    schedule: Mutex<FluidScheduleState>,
    idle_condvar: Condvar,
    sim_state: Mutex<FluidSimState>,
}

struct FluidScheduleState {
    in_flight: bool,
    queued_immediate: bool,
    timer_token: u64,
    stopping: bool,
}

struct FluidSimState {
    fluid: FluidManager,
    bodies: WaterBodyRegistry,
    equilibrium_runner: EquilibriumPlanRunner,
    snapshot_state: FluidReadSnapshot,
    solid_sources: FluidSolidSources,
    settled_regions: SettledRegions,
    has_new_saved_regions: bool,
    nearby_chunks: HashSet<ChunkCoordinate>,
    solid_cache: FluidSolidChunkCache,
    step_interval: Duration,
    pacer: FluidStepPacer,
    last_publish: Instant,
    last_pack_duration: Duration,
    audit_interval: Duration,
    last_equilibrium_survey: Instant,
    last_audit: Instant,
    sea_level: i32,
    pending_commands: Vec<FluidCommand>,
    #[cfg(debug_assertions)]
    journal_capture: crate::debug::journal::fluid_capture::FluidCapture,
    #[cfg(debug_assertions)]
    final_journal_captured: bool,
}

struct FluidJobPanicGuard {
    driver: Arc<FluidDriver>,
    armed: bool,
}

pub struct FluidBridge {
    commands: Mutex<VecDeque<FluidCommand>>,
    wake_hook: Mutex<Option<FluidWakeHook>>,
    gpu_deltas: Mutex<HashMap<ChunkCoordinate, FluidGpuDelta>>,
    read_snapshot: Mutex<Arc<FluidReadSnapshot>>,
    stop_requested: AtomicBool,
    water_is_streamed: AtomicBool,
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
            wake_hook: Mutex::new(None),
            gpu_deltas: Mutex::new(HashMap::new()),
            read_snapshot: Mutex::new(Arc::new(FluidReadSnapshot::default())),
            stop_requested: AtomicBool::new(false),
            water_is_streamed: AtomicBool::new(false),
        }
    }

    fn set_wake_hook(&self, hook: Option<FluidWakeHook>) {
        *self.wake_hook.lock() = hook;
    }

    fn notify_wake(&self) {
        let hook = self.wake_hook.lock().clone();
        if let Some(hook) = hook {
            hook();
        }
    }

    pub(crate) fn generated_water(&self) -> GeneratedWater {
        self.read_snapshot.lock().generated_water.clone()
    }

    pub(crate) fn is_water_known(&self, world_voxel: [i32; 3]) -> bool {
        !self.water_is_streamed.load(Ordering::Acquire)
            || self
                .read_snapshot
                .lock()
                .generated_water
                .region_tile(world_voxel[0], world_voxel[2])
                .is_some()
    }

    pub(crate) fn mark_water_streamed(&self) {
        self.water_is_streamed.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn publish_uniform_water(&self, surface_y: u16) {
        let mut snapshot = FluidReadSnapshot::clone(&self.read_snapshot.lock());
        snapshot.generated_water = GeneratedWater::uniform([0, 0], 0, surface_y);
        *self.read_snapshot.lock() = Arc::new(snapshot);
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
        self.notify_wake();
    }

    pub(crate) fn enqueue_vegetation(
        &self,
        chunk: ChunkCoordinate,
        world_voxel: [i32; 3],
        new_is_solid: bool,
    ) {
        self.commands
            .lock()
            .push_back(FluidCommand::VegetationPlaced {
                chunk,
                world_voxel,
                new_is_solid,
            });
        self.notify_wake();
    }

    pub fn enqueue_dehydrate(&self, coord: ChunkCoordinate) {
        self.commands
            .lock()
            .push_back(FluidCommand::DehydrateChunk { coord });
        self.notify_wake();
    }

    pub fn enqueue_rehydrate(&self, coord: ChunkCoordinate) {
        self.commands
            .lock()
            .push_back(FluidCommand::RehydrateChunk { coord });
        self.notify_wake();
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
        self.notify_wake();
    }

    pub(crate) fn enqueue_restore_region(
        &self,
        region: RegionCoordinate,
        chunks: FluidCapture,
        edits: HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
        solid_table: Arc<Vec<bool>>,
    ) {
        self.commands
            .lock()
            .push_back(FluidCommand::RestoreRegion(RestoredFluidRegion {
                region,
                chunks,
                edits,
                solid_table,
            }));
        self.notify_wake();
    }

    pub(crate) fn request_region_extraction(
        &self,
        region: RegionCoordinate,
    ) -> Receiver<FluidCapture> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.commands
            .lock()
            .push_back(FluidCommand::ExtractRegion { region, reply });
        self.notify_wake();
        receiver
    }

    pub(crate) fn request_capture(&self) -> Receiver<FluidCapture> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.commands
            .lock()
            .push_back(FluidCommand::Capture { reply });
        self.notify_wake();
        receiver
    }

    pub(crate) fn snapshot(&self) -> Arc<FluidReadSnapshot> {
        Arc::clone(&self.read_snapshot.lock())
    }

    pub fn sample_at(&self, world_voxel: [i32; 3]) -> FluidSample {
        let snap = self.snapshot();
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
        self.notify_wake();
    }
}

impl FluidSimulationHandle {
    pub(crate) fn is_finished(&self) -> bool {
        self.driver.schedule.lock().stopping
            || self.driver.bridge.stop_requested.load(Ordering::Acquire)
    }

    pub(crate) fn apply_scheduler_config(
        &self,
        config: &vox_config::SimulationSchedulerConfig,
    ) {
        let step_interval =
            Duration::from_secs_f64(f64::from(config.fluid_interval_ticks.max(1)) / 60.0);
        let audit_interval =
            Duration::from_secs_f64(f64::from(config.fluid_audit_interval_ticks.max(1)) / 60.0);
        let substeps = config.fluid_substeps_per_tick.max(1) as usize;
        {
            let mut sim_state = self.driver.sim_state.lock();
            sim_state.step_interval = step_interval;
            sim_state.audit_interval = audit_interval;
            sim_state.pacer.reconfigure(step_interval, substeps);
        }
        schedule_fluid_now(&self.driver);
    }

    pub(crate) fn stop_and_wait(&self) {
        self.driver.bridge.request_stop();
        self.driver.bridge.set_wake_hook(None);
        {
            let mut schedule = self.driver.schedule.lock();
            schedule.stopping = true;
            schedule.queued_immediate = false;
            schedule.timer_token = schedule.timer_token.wrapping_add(1);
            while schedule.in_flight {
                self.driver.idle_condvar.wait(&mut schedule);
            }
        }
        #[cfg(debug_assertions)]
        {
            let mut sim_state = self.driver.sim_state.lock();
            let state = &mut *sim_state;
            if !state.final_journal_captured {
                state.journal_capture.capture_final(&state.fluid);
                state.final_journal_captured = true;
            }
        }
    }
}

impl Drop for FluidSimulationHandle {
    fn drop(&mut self) {
        self.stop_and_wait();
    }
}

impl Drop for FluidJobPanicGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut schedule = self.driver.schedule.lock();
        schedule.in_flight = false;
        self.driver.idle_condvar.notify_all();
    }
}

pub(crate) fn start_fluid_simulation(
    bridge: Arc<FluidBridge>,
    mirror: Arc<RwLock<MirrorManager>>,
    sea_level: i32,
    hydrology: Option<Arc<HydrologyStream>>,
    max_dense_pages: usize,
    active_brick_budget: u32,
    sim_hz: u32,
    region_gate: RegionGate,
    job_system: Arc<JobSystem>,
) -> FluidSimulationHandle {
    if hydrology.is_some() {
        bridge.mark_water_streamed();
    }
    let step_interval = Duration::from_secs(1) / sim_hz.max(1);
    let now = Instant::now();
    let driver = Arc::new(FluidDriver {
        bridge: Arc::clone(&bridge),
        job_system,
        schedule: Mutex::new(FluidScheduleState {
            in_flight: false,
            queued_immediate: false,
            timer_token: 0,
            stopping: false,
        }),
        idle_condvar: Condvar::new(),
        sim_state: Mutex::new(FluidSimState {
            fluid: FluidManager::new(max_dense_pages, active_brick_budget),
            bodies: WaterBodyRegistry::new(),
            equilibrium_runner: EquilibriumPlanRunner::default(),
            snapshot_state: FluidReadSnapshot::default(),
            solid_sources: FluidSolidSources {
                mirror,
                generated_water: GeneratedWater::default(),
                edited_chunks: HashMap::new(),
            },
            settled_regions: SettledRegions::new(hydrology.clone(), region_gate),
            has_new_saved_regions: false,
            nearby_chunks: HashSet::new(),
            solid_cache: FluidSolidChunkCache::new(),
            step_interval,
            pacer: FluidStepPacer::new(step_interval, now),
            last_publish: now,
            last_pack_duration: Duration::ZERO,
            audit_interval: Duration::from_millis(FLUID_FRONTIER_AUDIT_INTERVAL_MS),
            last_equilibrium_survey: now,
            last_audit: now,
            sea_level,
            pending_commands: Vec::new(),
            #[cfg(debug_assertions)]
            journal_capture: crate::debug::journal::fluid_capture::FluidCapture::default(),
            #[cfg(debug_assertions)]
            final_journal_captured: false,
        }),
    });
    let wake_driver: Weak<FluidDriver> = Arc::downgrade(&driver);
    bridge.set_wake_hook(Some(Arc::new(move || {
        if let Some(driver) = wake_driver.upgrade() {
            schedule_fluid_now(&driver);
        }
    })));
    if let Some(stream) = hydrology.as_ref() {
        let stream_driver: Weak<FluidDriver> = Arc::downgrade(&driver);
        stream.add_publish_listener(Arc::new(move || {
            if let Some(driver) = stream_driver.upgrade() {
                schedule_fluid_now(&driver);
            }
        }));
    }
    schedule_fluid_now(&driver);
    FluidSimulationHandle { driver }
}

fn schedule_fluid_now(driver: &Arc<FluidDriver>) {
    let should_submit = {
        let mut schedule = driver.schedule.lock();
        if schedule.stopping || schedule.queued_immediate {
            false
        } else {
            schedule.timer_token = schedule.timer_token.wrapping_add(1);
            if schedule.in_flight {
                schedule.queued_immediate = true;
                false
            } else {
                schedule.in_flight = true;
                true
            }
        }
    };
    if should_submit {
        let worker_driver = Arc::clone(driver);
        let submitted = driver
            .job_system
            .submit(JobPriority::Simulation, move || {
                run_fluid_job(worker_driver);
            });
        if !submitted {
            let mut schedule = driver.schedule.lock();
            schedule.in_flight = false;
            driver.idle_condvar.notify_all();
        }
    }
}

fn schedule_fluid_delayed(driver: &Arc<FluidDriver>, delay: Duration, expected_token: u64) {
    let timer_driver = Arc::clone(driver);
    let _ = driver
        .job_system
        .submit_after(delay, JobPriority::Simulation, move || {
            let should_run = {
                let mut schedule = timer_driver.schedule.lock();
                if schedule.stopping || schedule.in_flight || schedule.timer_token != expected_token
                {
                    false
                } else {
                    schedule.in_flight = true;
                    true
                }
            };
            if should_run {
                run_fluid_job(timer_driver);
            }
        });
}

fn run_fluid_job(driver: Arc<FluidDriver>) {
    let _zone = vox_tracy::zone_span("job_fluid_step");
    let mut panic_guard = FluidJobPanicGuard {
        driver: Arc::clone(&driver),
        armed: true,
    };
    if driver.bridge.stop_requested.load(Ordering::Acquire) {
        let mut schedule = driver.schedule.lock();
        schedule.in_flight = false;
        schedule.queued_immediate = false;
        schedule.stopping = true;
        driver.idle_condvar.notify_all();
        panic_guard.armed = false;
        return;
    }

    let next_delay = {
        let mut sim_state = driver.sim_state.lock();
        let sim = &mut *sim_state;
        let bridge = &driver.bridge;
        let job_system = &driver.job_system;

        sim.pending_commands.clear();
        {
            let mut guard = bridge.commands.lock();
            while let Some(cmd) = guard.pop_front() {
                sim.pending_commands.push(cmd);
            }
        }

        if sim.settled_regions.follow_stream(
            &mut sim.fluid,
            &mut sim.snapshot_state,
            &mut sim.solid_sources,
        ) {
            *bridge.read_snapshot.lock() = Arc::new(sim.snapshot_state.clone());
            sim.pending_commands
                .splice(0..0, sim.settled_regions.take_delayed_commands());
        } else if std::mem::take(&mut sim.has_new_saved_regions) {
            sim.pending_commands
                .splice(0..0, sim.settled_regions.take_delayed_commands());
        }
        sim.settled_regions
            .delay_unsettled_commands(&mut sim.pending_commands);
        let generated_water = sim.solid_sources.generated_water.clone();

        if !sim.pending_commands.is_empty() {
            let commands_batch = std::mem::take(&mut sim.pending_commands);
            for cmd in commands_batch {
                let cmd = match cmd {
                    FluidCommand::VegetationPlaced {
                        chunk,
                        world_voxel,
                        new_is_solid,
                    } if !sim.fluid.has_own_water_state(chunk) => {
                        sim.solid_sources
                            .remember_edit(chunk, world_voxel, new_is_solid);
                        continue;
                    }
                    cmd => cmd,
                };
                match cmd {
                    FluidCommand::VoxelEdited {
                        chunk,
                        world_voxel,
                        new_is_solid,
                    }
                    | FluidCommand::VegetationPlaced {
                        chunk,
                        world_voxel,
                        new_is_solid,
                    } => {
                        let candidates = candidate_chunks_for_edit(chunk, world_voxel);
                        sim.solid_sources
                            .remember_edit(chunk, world_voxel, new_is_solid);
                        sim.solid_sources.snapshot(&candidates, &mut sim.solid_cache);
                        let mut near_water = sim.fluid.fluid_sample_at(world_voxel).mass > 0;
                        if !near_water {
                            'scan: for dx in -2..=2 {
                                for dz in -2..=2 {
                                    let wx = world_voxel[0] + dx;
                                    let wz = world_voxel[2] + dz;
                                    if generated_water.column_at(wx, wz).is_some_and(|column| {
                                        column.surface_level > 0
                                            && column.surface_level
                                                >= (world_voxel[1] - 2) * SETTLED_LEVELS_PER_VOXEL
                                    }) {
                                        near_water = true;
                                        break 'scan;
                                    }
                                    if sim.fluid.fluid_sample_at([wx, world_voxel[1], wz]).mass > 0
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
                                    || sim.solid_cache.is_solid_world(p)
                            };
                            for &cand in &candidates {
                                if sim.fluid.hydrate_chunk_from_generation(
                                    cand,
                                    &generated_water,
                                    &is_solid_before_edit,
                                    &mut sim.bodies,
                                ) {
                                    sim.bodies.label_chunk_and_merge(&mut sim.fluid, cand);
                                }
                            }
                        }
                        let is_solid = |p: [i32; 3]| sim.solid_cache.is_solid_world(p);
                        sim.fluid.on_voxel_edit(
                            world_voxel,
                            new_is_solid,
                            &is_solid,
                            &mut sim.bodies,
                        );
                        sim.bodies
                            .process_topology_events(&mut sim.fluid, &is_solid);
                        if !new_is_solid {
                            sim.fluid.wake_region(world_voxel, 2);
                        }
                    }
                    FluidCommand::DehydrateChunk { coord } => {
                        sim.nearby_chunks.remove(&coord);
                    }
                    FluidCommand::RehydrateChunk { coord } => {
                        sim.nearby_chunks.insert(coord);
                        if sim.fluid.hydrate_chunk(coord) {
                            sim.bodies.label_chunk_and_merge(&mut sim.fluid, coord);
                            sim.snapshot_state.drained_or_dormant.remove(&coord);
                        } else if sim.fluid.chunks.get(&coord) == Some(&FluidChunkStorage::Drained)
                        {
                            sim.fluid.dirty_chunks.insert(coord);
                        }
                    }
                    FluidCommand::AddMass {
                        world_voxel,
                        fluid_id,
                        delta_mass,
                    } => {
                        let (target_coord, _) = fluid_chunk_and_local(world_voxel);
                        if !matches!(
                            sim.fluid.chunks.get(&target_coord),
                            Some(FluidChunkStorage::Dense(_) | FluidChunkStorage::Drained)
                        ) && !sim.fluid.dormant_store.contains_chunk(target_coord)
                        {
                            sim.solid_sources
                                .snapshot(&[target_coord], &mut sim.solid_cache);
                            let is_solid = |p: [i32; 3]| sim.solid_cache.is_solid_world(p);
                            sim.fluid.hydrate_chunk_from_generation(
                                target_coord,
                                &generated_water,
                                &is_solid,
                                &mut sim.bodies,
                            );
                        }
                        sim.fluid.add_mass(world_voxel, fluid_id, delta_mass);
                    }
                    FluidCommand::RestoreRegion(restored) => {
                        sim.settled_regions.restore_saved_region(
                            restored,
                            &mut sim.fluid,
                            &mut sim.snapshot_state,
                            &mut sim.solid_sources,
                        );
                        *bridge.read_snapshot.lock() = Arc::new(sim.snapshot_state.clone());
                        sim.has_new_saved_regions = true;
                    }
                    FluidCommand::ExtractRegion { region, reply } => {
                        let is_inside = |coord: ChunkCoordinate| region_of_chunk(coord) == region;
                        sim.equilibrium_runner.cancel_plan_touching(is_inside);
                        sim.nearby_chunks.retain(|&coord| !is_inside(coord));
                        let (extracted, removed_chunks) = sim.settled_regions.extract_saved_region(
                            region,
                            &mut sim.fluid,
                            &mut sim.snapshot_state,
                            &mut sim.solid_sources,
                        );
                        bridge.gpu_deltas.lock().extend(
                            removed_chunks
                                .into_iter()
                                .map(|coord| (coord, FluidGpuDelta::Remove { coord })),
                        );
                        *bridge.read_snapshot.lock() = Arc::new(sim.snapshot_state.clone());
                        let _ = reply.send(extracted);
                    }
                    FluidCommand::Capture { reply } => {
                        let _zone = vox_tracy::zone_span("save_capture_fluids");
                        let _ = reply.send(sim.fluid.capture_chunks(|coord, runs| {
                            sim.solid_sources.is_generated_state(coord, runs)
                        }));
                    }
                }
            }
            sim.pending_commands = Vec::new();
        }

        #[cfg(debug_assertions)]
        sim.journal_capture.capture_active(&sim.fluid);

        for coord in select_evictions(
            &sim.fluid,
            &sim.nearby_chunks,
            &sim.settled_regions,
            &sim.equilibrium_runner,
        ) {
            sim.fluid.dehydrate_chunk(coord);
            bridge
                .gpu_deltas
                .lock()
                .insert(coord, FluidGpuDelta::Remove { coord });
            sim.snapshot_state.chunks.remove(&coord);
            sim.snapshot_state.drained_or_dormant.insert(coord);
            *bridge.read_snapshot.lock() = Arc::new(sim.snapshot_state.clone());
        }

        if sim.fluid.dense_page_count() > 0 && sim.last_audit.elapsed() >= sim.audit_interval {
            sim.last_audit = Instant::now();
            let audit_coords = sim
                .fluid
                .dense_coords_for_audit(FLUID_FRONTIER_AUDIT_CHUNKS_PER_TICK);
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
                sim.solid_sources
                    .snapshot(&solid_coords, &mut sim.solid_cache);
                sim.fluid
                    .audit_sleeping_frontiers(&audit_coords, |p| sim.solid_cache.is_solid_world(p));
            }
        }

        sim.equilibrium_runner.enqueue_settled_bricks(&mut sim.fluid);
        if sim.equilibrium_runner.active_plan().is_none()
            && sim.equilibrium_runner.has_pending_seeds()
            && sim.last_equilibrium_survey.elapsed()
                >= sim.equilibrium_runner.survey_interval(sim.step_interval)
        {
            sim.last_equilibrium_survey = Instant::now();
            let survey_coords = collect_dense_and_neighbors(&sim.fluid);
            sim.solid_sources
                .snapshot(&survey_coords, &mut sim.solid_cache);
            let is_solid = |p: [i32; 3]| sim.solid_cache.is_solid_world(p);
            for coord in sim
                .equilibrium_runner
                .start_next_plan(&sim.fluid, &sim.solid_cache)
            {
                hydrate_or_reserve_chunk(
                    &mut sim.fluid,
                    &sim.settled_regions,
                    &generated_water,
                    &mut sim.bodies,
                    coord,
                    &is_solid,
                );
            }
        }

        let has_active = sim.fluid.has_active_dense_pages();
        let is_moving = has_active || sim.equilibrium_runner.active_plan().is_some();
        let due_substeps = if is_moving {
            sim.pacer.take_due_substeps(Instant::now())
        } else {
            sim.pacer.reset(Instant::now());
            0
        };
        if due_substeps > 0 && has_active {
            let active_and_neighbors = collect_active_and_neighbors(&sim.fluid);
            sim.solid_sources
                .snapshot(&active_and_neighbors, &mut sim.solid_cache);
            let is_solid = |p: [i32; 3]| sim.solid_cache.is_solid_world(p);
            for _ in 0..due_substeps {
                sim.fluid
                    .apply_boundary_conditions(sim.sea_level, &[], &sim.bodies);
                sim.fluid.step_simulation_with_seeder(is_solid, |fm, nb_coord| {
                    hydrate_or_reserve_chunk(
                        fm,
                        &sim.settled_regions,
                        &generated_water,
                        &mut sim.bodies,
                        nb_coord,
                        &is_solid,
                    );
                });
            }
            sim.bodies
                .process_topology_events(&mut sim.fluid, &is_solid);
        }
        if due_substeps > 0
            && let Some(plan) = sim.equilibrium_runner.active_plan()
        {
            sim.solid_sources
                .snapshot(plan.chunks(), &mut sim.solid_cache);
            for _ in 0..due_substeps {
                sim.equilibrium_runner
                    .step_plan(&mut sim.fluid, &sim.solid_cache);
            }
        }

        #[cfg(debug_assertions)]
        sim.journal_capture.capture_active(&sim.fluid);

        let publish_due = !is_moving
            || sim.last_publish.elapsed()
                >= publish_interval(
                    sim.pacer.substep_interval,
                    sim.step_interval,
                    sim.last_pack_duration,
                    bridge.has_pending_gpu_deltas(),
                );
        let dirty = if publish_due {
            sim.fluid.take_dirty_chunks(sim.fluid.pages.len().max(64))
        } else {
            Vec::new()
        };
        if !dirty.is_empty() {
            let _zone = vox_tracy::zone_span("fluid_pack_delta");
            sim.last_publish = Instant::now();
            let dense_entries: Vec<(ChunkCoordinate, usize)> = dirty
                .iter()
                .filter_map(|&coord| match sim.fluid.chunks.get(&coord).copied() {
                    Some(FluidChunkStorage::Dense(page_index)) => Some((coord, page_index)),
                    _ => None,
                })
                .collect();
            let mut packed_pages =
                pack_dense_fluid_pages(&sim.fluid.pages, &dense_entries, job_system).into_iter();
            let mut deltas = bridge.gpu_deltas.lock();
            for coord in dirty {
                match sim.fluid.chunks.get(&coord).copied() {
                    Some(FluidChunkStorage::Dense(page_index)) => {
                        let page = &sim.fluid.pages[page_index];
                        let (packed_coord, occupancy, cells) = packed_pages
                            .next()
                            .expect("packed dense fluid page missing");
                        debug_assert_eq!(packed_coord, coord);
                        deltas.insert(
                            coord,
                            FluidGpuDelta::Upsert {
                                coord,
                                occupancy,
                                cells,
                            },
                        );
                        sim.snapshot_state.drained_or_dormant.remove(&coord);
                        sim.snapshot_state.chunks.insert(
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
                        sim.snapshot_state.chunks.remove(&coord);
                        sim.snapshot_state.drained_or_dormant.insert(coord);
                    }
                    _ => {
                        deltas.insert(coord, FluidGpuDelta::Remove { coord });
                        sim.snapshot_state.chunks.remove(&coord);
                    }
                }
            }
            drop(deltas);
            *bridge.read_snapshot.lock() = Arc::new(sim.snapshot_state.clone());
            sim.last_pack_duration = sim.last_publish.elapsed();
        }

        if sim.has_new_saved_regions
            || !bridge.commands.lock().is_empty()
            || sim.settled_regions.has_pending_stream_revision()
        {
            Some(Duration::ZERO)
        } else if sim.fluid.has_active_dense_pages()
            || sim.equilibrium_runner.active_plan().is_some()
        {
            Some(sim.pacer.time_until_next_substep(Instant::now()))
        } else if sim.equilibrium_runner.has_pending_seeds() {
            Some(sim.equilibrium_runner.survey_interval(sim.step_interval))
        } else if sim.fluid.dense_page_count() > 0 {
            Some(sim.audit_interval)
        } else {
            None
        }
    };

    let (resubmit_now, delayed) = {
        let mut schedule = driver.schedule.lock();
        if schedule.stopping || driver.bridge.stop_requested.load(Ordering::Acquire) {
            schedule.in_flight = false;
            schedule.queued_immediate = false;
            schedule.stopping = true;
            driver.idle_condvar.notify_all();
            panic_guard.armed = false;
            (false, None)
        } else if schedule.queued_immediate || next_delay == Some(Duration::ZERO) {
            schedule.queued_immediate = false;
            schedule.timer_token = schedule.timer_token.wrapping_add(1);
            panic_guard.armed = false;
            (true, None)
        } else {
            schedule.in_flight = false;
            let delayed = next_delay.map(|delay| {
                schedule.timer_token = schedule.timer_token.wrapping_add(1);
                (delay, schedule.timer_token)
            });
            driver.idle_condvar.notify_all();
            panic_guard.armed = false;
            (false, delayed)
        }
    };

    if resubmit_now {
        let next_driver = Arc::clone(&driver);
        let submitted = driver
            .job_system
            .submit(JobPriority::Simulation, move || {
                run_fluid_job(next_driver);
            });
        if !submitted {
            let mut schedule = driver.schedule.lock();
            schedule.in_flight = false;
            driver.idle_condvar.notify_all();
        }
    } else if let Some((delay, token)) = delayed {
        schedule_fluid_delayed(&driver, delay, token);
    }
}

impl SettledRegions {
    fn new(stream: Option<Arc<HydrologyStream>>, region_gate: RegionGate) -> Self {
        Self {
            stream,
            revision: 0,
            tiles: BTreeMap::new(),
            departing: Vec::new(),
            pending_solids: HashMap::new(),
            delayed_commands: Vec::new(),
            region_gate,
        }
    }

    fn is_settled(&self, coord: ChunkCoordinate) -> bool {
        self.region_gate.is_chunk_open(coord) && self.has_water_tile(chunk_region(coord))
    }

    fn has_water_tile(&self, water_region: [i32; 2]) -> bool {
        self.stream.is_none() || self.tiles.contains_key(&water_region)
    }

    fn restore_saved_region(
        &mut self,
        restored: RestoredFluidRegion,
        fluid: &mut FluidManager,
        snapshot: &mut FluidReadSnapshot,
        solid_sources: &mut FluidSolidSources,
    ) {
        let _zone = vox_tracy::zone_span("save_region_restore");
        for (coord, runs) in restored.chunks {
            if !fluid.has_own_water_state(coord) {
                fluid.dormant_store.restore_chunk(coord, runs);
                snapshot.drained_or_dormant.insert(coord);
            }
        }
        for (coord, edits) in restored.edits {
            let solids = edits
                .iter()
                .map(|(voxel_index, block_id)| {
                    let is_solid = restored
                        .solid_table
                        .get(usize::from(block_id))
                        .copied()
                        .unwrap_or(false);
                    (voxel_index, is_solid)
                })
                .collect();
            self.pending_solids
                .entry(chunk_region(coord))
                .or_default()
                .push((coord, solids));
        }
        self.restore_solids(solid_sources);
        self.region_gate.open(restored.region);
    }

    fn extract_saved_region(
        &mut self,
        region: RegionCoordinate,
        fluid: &mut FluidManager,
        snapshot: &mut FluidReadSnapshot,
        solid_sources: &mut FluidSolidSources,
    ) -> (FluidCapture, Vec<ChunkCoordinate>) {
        let _zone = vox_tracy::zone_span("save_region_extract");
        let is_inside = |coord: ChunkCoordinate| region_of_chunk(coord) == region;
        let removed_chunks: Vec<ChunkCoordinate> = fluid
            .chunks
            .keys()
            .copied()
            .filter(|&coord| is_inside(coord))
            .collect();
        for &coord in &removed_chunks {
            fluid.dehydrate_chunk(coord);
            snapshot.chunks.remove(&coord);
        }
        let mut extracted = FluidCapture::new();
        for coord in fluid.dormant_store.chunks_in(is_inside) {
            let Some(runs) = fluid.dormant_store.take_chunk(coord) else {
                continue;
            };
            snapshot.drained_or_dormant.remove(&coord);
            if !solid_sources.is_generated_state(coord, &runs) {
                extracted.insert(coord, runs);
            }
        }
        solid_sources
            .edited_chunks
            .retain(|&coord, _| !is_inside(coord));
        self.pending_solids.retain(|_, solids| {
            solids.retain(|&(coord, _)| !is_inside(coord));
            !solids.is_empty()
        });
        self.region_gate.close(region);
        (extracted, removed_chunks)
    }

    fn has_pending_stream_revision(&self) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|stream| stream.revision() != self.revision)
    }

    fn is_departing(&self, coord: ChunkCoordinate) -> bool {
        self.departing.contains(&chunk_region(coord))
    }

    fn follow_stream(
        &mut self,
        fluid: &mut FluidManager,
        snapshot: &mut FluidReadSnapshot,
        solid_sources: &mut FluidSolidSources,
    ) -> bool {
        let Some(stream) = &self.stream else {
            return false;
        };
        let revision = stream.revision();
        if revision == self.revision && self.departing.is_empty() {
            return false;
        }
        let _zone = vox_tracy::zone_span("fluid_follow_hydrology");
        let mut has_changed = false;
        if revision != self.revision {
            let streamed_water = stream.snapshot().settled_water;
            self.revision = revision;
            self.departing = self
                .tiles
                .keys()
                .copied()
                .filter(|&region| streamed_water.tile(region).is_none())
                .collect();
            for tile in streamed_water.tiles() {
                if self
                    .tiles
                    .insert(tile.region_coord, Arc::clone(tile))
                    .is_none()
                {
                    has_changed = true;
                }
            }
        }
        let removed = self.take_departed_regions(fluid);
        for &region in &removed {
            for coord in fluid
                .dormant_store
                .chunks_in(|coord| chunk_region(coord) == region)
            {
                let is_generated = fluid
                    .dormant_store
                    .runs(coord)
                    .is_some_and(|runs| solid_sources.is_generated_state(coord, runs));
                if is_generated {
                    fluid.dormant_store.take_chunk(coord);
                    snapshot.drained_or_dormant.remove(&coord);
                }
            }
            self.tiles.remove(&region);
        }
        if !has_changed && removed.is_empty() {
            return false;
        }
        solid_sources.generated_water = GeneratedWater::from_tiles(self.tiles.values());
        snapshot.generated_water = solid_sources.generated_water.clone();
        fluid.generated_water = solid_sources.generated_water.clone();
        self.restore_solids(solid_sources);
        true
    }

    fn take_departed_regions(&mut self, fluid: &FluidManager) -> Vec<[i32; 2]> {
        if self.departing.is_empty() {
            return Vec::new();
        }
        let occupied: HashSet<[i32; 2]> = fluid
            .chunks
            .iter()
            .filter(|(_, storage)| matches!(storage, FluidChunkStorage::Dense(_)))
            .map(|(&coord, _)| chunk_region(coord))
            .collect();
        let (occupied_regions, departed_regions) = std::mem::take(&mut self.departing)
            .into_iter()
            .partition(|region| occupied.contains(region));
        self.departing = occupied_regions;
        departed_regions
    }

    fn restore_solids(&mut self, solid_sources: &mut FluidSolidSources) {
        let settled: Vec<[i32; 2]> = self
            .pending_solids
            .keys()
            .copied()
            .filter(|&region| self.has_water_tile(region))
            .collect();
        for region in settled {
            for (coord, edits) in self.pending_solids.remove(&region).unwrap_or_default() {
                solid_sources.restore_edits(coord, edits);
            }
        }
    }

    fn take_delayed_commands(&mut self) -> Vec<FluidCommand> {
        std::mem::take(&mut self.delayed_commands)
    }

    fn delay_unsettled_commands(&mut self, commands: &mut Vec<FluidCommand>) {
        if self.stream.is_none() {
            return;
        }
        for command in std::mem::take(commands) {
            let is_ready = command
                .touched_chunks()
                .iter()
                .all(|&coord| self.is_settled(coord));
            if is_ready {
                commands.push(command);
                continue;
            }
            match command {
                FluidCommand::DehydrateChunk { coord } => {
                    self.delayed_commands.retain(|delayed| {
                        !matches!(delayed, FluidCommand::RehydrateChunk { coord: delayed_coord }
                            if *delayed_coord == coord)
                    });
                    commands.push(command);
                }
                command => self.delayed_commands.push(command),
            }
        }
    }
}

impl FluidCommand {
    fn touched_chunks(&self) -> Vec<ChunkCoordinate> {
        match *self {
            Self::VoxelEdited {
                chunk, world_voxel, ..
            }
            | Self::VegetationPlaced {
                chunk, world_voxel, ..
            } => candidate_chunks_for_edit(chunk, world_voxel),
            Self::DehydrateChunk { coord } | Self::RehydrateChunk { coord } => vec![coord],
            Self::AddMass { world_voxel, .. } => vec![fluid_chunk_and_local(world_voxel).0],
            Self::RestoreRegion(_) | Self::ExtractRegion { .. } | Self::Capture { .. } => {
                Vec::new()
            }
        }
    }
}

impl FluidSolidSources {
    fn restore_edits(&mut self, coord: ChunkCoordinate, edits: Vec<(u16, bool)>) {
        let Some(mut solid_bits) = self
            .edited_chunks
            .get(&coord)
            .copied()
            .or_else(|| self.generated_water.terrain_solid_bits(coord))
        else {
            return;
        };
        for (voxel_index, is_solid) in edits {
            let voxel_index = usize::from(voxel_index);
            let (local_x, local_z, local_y) =
                (voxel_index & 31, (voxel_index >> 5) & 31, voxel_index >> 10);
            let word = &mut solid_bits[local_z | (local_x << 5)];
            *word = (*word & !(1 << local_y)) | (u32::from(is_solid) << local_y);
        }
        self.edited_chunks.insert(coord, solid_bits);
    }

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
            || runs
                .iter()
                .any(|run| run.fluid_id != GENERATED_WATER_FLUID_ID)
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
            max_substeps: FLUID_SUBSTEPS_PER_TICK,
            next_substep: now,
        }
    }

    fn reconfigure(&mut self, step_interval: Duration, max_substeps: usize) {
        let clamped_substeps = max_substeps.max(1);
        self.max_substeps = clamped_substeps;
        self.substep_interval = step_interval / clamped_substeps as u32;
    }

    fn reset(&mut self, now: Instant) {
        self.next_substep = now;
    }

    fn take_due_substeps(&mut self, now: Instant) -> usize {
        let mut due_substeps = 0;
        while self.next_substep <= now {
            if due_substeps == self.max_substeps {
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

fn pack_dense_fluid_pages(
    pages: &[FluidDensePage],
    dense_entries: &[(ChunkCoordinate, usize)],
    job_system: &JobSystem,
) -> Vec<PackedFluidDelta> {
    if dense_entries.len() < PACK_PARALLEL_THRESHOLD {
        return dense_entries
            .iter()
            .map(|&(coord, page_index)| pack_single_fluid_page(coord, &pages[page_index]))
            .collect();
    }
    job_system.parallel_map(
        JobPriority::Simulation,
        dense_entries,
        PACK_PARALLEL_MIN_BATCH,
        |&(coord, page_index)| pack_single_fluid_page(coord, &pages[page_index]),
    )
}

fn pack_single_fluid_page(coord: ChunkCoordinate, page: &FluidDensePage) -> PackedFluidDelta {
    let _zone = vox_tracy::zone_span("job_pack_fluid_page");
    let mut occupancy = Box::new([0u32; FLUID_OCCUPANCY_WORDS_PER_SLOT]);
    let mut cells = Box::new([0u32; CHUNK_VOXEL_COUNT]);
    pack_fluid_page_y_to_x(page, &mut occupancy, &mut cells);
    (coord, occupancy, cells)
}

fn chunk_region(coord: ChunkCoordinate) -> [i32; 2] {
    hydrology_region_coord(coord[0] * CHUNK_SIZE, coord[2] * CHUNK_SIZE)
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
    settled_regions: &SettledRegions,
    generated_water: &GeneratedWater,
    bodies: &mut WaterBodyRegistry,
    coord: ChunkCoordinate,
    is_solid: &F,
) where
    F: Fn([i32; 3]) -> bool,
{
    if !settled_regions.is_settled(coord) {
        return;
    }
    if fluid.hydrate_chunk_from_generation(coord, generated_water, is_solid, bodies) {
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
    nearby_chunks: &HashSet<ChunkCoordinate>,
    settled_regions: &SettledRegions,
    equilibrium_runner: &EquilibriumPlanRunner,
) -> Vec<ChunkCoordinate> {
    let reserved_pages = fluid.pages.len() / FLUID_RESERVED_PAGE_DIVISOR;
    let missing_pages = reserved_pages.saturating_sub(fluid.free_page_count());
    if missing_pages == 0 && settled_regions.departing.is_empty() {
        return Vec::new();
    }
    let _zone = vox_tracy::zone_span("fluid_select_evictions");
    let moving_chunks: HashSet<ChunkCoordinate> =
        collect_active_and_neighbors(fluid).into_iter().collect();
    let planned_chunks = equilibrium_runner
        .active_plan()
        .map_or(&[][..], |plan| plan.chunks());
    let (leaving_chunks, distant_chunks): (Vec<ChunkCoordinate>, Vec<ChunkCoordinate>) = fluid
        .chunks
        .iter()
        .filter(|(_, storage)| matches!(storage, FluidChunkStorage::Dense(_)))
        .map(|(&coord, _)| coord)
        .filter(|coord| {
            !nearby_chunks.contains(coord)
                && !moving_chunks.contains(coord)
                && !planned_chunks.contains(coord)
        })
        .partition(|&coord| settled_regions.is_departing(coord));
    let evicted_distant = missing_pages.saturating_sub(leaving_chunks.len());
    leaving_chunks
        .into_iter()
        .chain(distant_chunks.into_iter().take(evicted_distant))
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
        assert_eq!(
            pacer.take_due_substeps(after_stall),
            FLUID_SUBSTEPS_PER_TICK
        );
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

    struct StreamedFluid {
        stream: Arc<HydrologyStream>,
        regions: SettledRegions,
        fluid: FluidManager,
        snapshot: FluidReadSnapshot,
        solid_sources: FluidSolidSources,
    }

    impl StreamedFluid {
        fn new(region_gate: RegionGate) -> Self {
            let stream = Arc::new(HydrologyStream::new());
            Self {
                regions: SettledRegions::new(Some(Arc::clone(&stream)), region_gate),
                stream,
                fluid: FluidManager::new(8, 64),
                snapshot: FluidReadSnapshot::default(),
                solid_sources: FluidSolidSources {
                    mirror: Arc::new(RwLock::new(MirrorManager::new(4, 2))),
                    generated_water: GeneratedWater::default(),
                    edited_chunks: HashMap::new(),
                },
            }
        }

        fn follow(&mut self) -> bool {
            self.regions
                .follow_stream(&mut self.fluid, &mut self.snapshot, &mut self.solid_sources)
        }

        fn restore(
            &mut self,
            region: RegionCoordinate,
            chunks: FluidCapture,
            edits: HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
        ) {
            self.regions.restore_saved_region(
                RestoredFluidRegion {
                    region,
                    chunks,
                    edits,
                    solid_table: Arc::new(vec![false, true]),
                },
                &mut self.fluid,
                &mut self.snapshot,
                &mut self.solid_sources,
            );
        }

        fn extract(&mut self, region: RegionCoordinate) -> FluidCapture {
            self.regions
                .extract_saved_region(
                    region,
                    &mut self.fluid,
                    &mut self.snapshot,
                    &mut self.solid_sources,
                )
                .0
        }

        fn hydrate_generated(&mut self, coord: ChunkCoordinate) {
            let mut solid_cache = FluidSolidChunkCache::new();
            self.solid_sources.snapshot(&[coord], &mut solid_cache);
            assert!(self.fluid.hydrate_chunk_from_generation(
                coord,
                &self.solid_sources.generated_water,
                &|voxel| solid_cache.is_solid_world(voxel),
                &mut WaterBodyRegistry::new(),
            ));
        }
    }

    #[test]
    fn fluid_commands_wait_until_their_region_is_settled() {
        let far_chunk = [160, 1, 0];
        let mut streamed = StreamedFluid::new(RegionGate::for_saved_world(true));
        streamed.restore([0, 0, 0], FluidCapture::new(), HashMap::new());
        let mut edits = ChunkEdits::default();
        edits.set(0, 0);
        streamed.restore(
            region_of_chunk(far_chunk),
            FluidCapture::new(),
            HashMap::from([(far_chunk, Arc::new(edits))]),
        );
        streamed
            .stream
            .publish_settled(GeneratedWater::uniform([0, 0], 10, 20));
        assert!(streamed.follow());
        let mut commands = vec![
            FluidCommand::RehydrateChunk { coord: far_chunk },
            FluidCommand::RehydrateChunk { coord: [161, 1, 0] },
            FluidCommand::RehydrateChunk { coord: [1, 0, 1] },
            FluidCommand::DehydrateChunk { coord: [161, 1, 0] },
        ];
        streamed.regions.delay_unsettled_commands(&mut commands);
        assert!(matches!(
            commands[..],
            [
                FluidCommand::RehydrateChunk { coord: [1, 0, 1] },
                FluidCommand::DehydrateChunk { coord: [161, 1, 0] },
            ]
        ));
        assert!(streamed.solid_sources.edited_chunks.is_empty());

        streamed
            .stream
            .publish_settled(GeneratedWater::uniform([10, 0], 40, 50));
        assert!(streamed.follow());
        let mut delayed = streamed.regions.take_delayed_commands();
        streamed.regions.delay_unsettled_commands(&mut delayed);
        assert!(matches!(
            delayed[..],
            [FluidCommand::RehydrateChunk { coord }] if coord == far_chunk
        ));
        let solid_bits = streamed.solid_sources.edited_chunks[&far_chunk];
        assert_eq!(solid_bits[0] & 0x3FF, 0x1FE);
    }

    #[test]
    fn saved_region_leaves_and_returns_with_its_changed_water() {
        let mut streamed = StreamedFluid::new(RegionGate::for_saved_world(true));
        streamed
            .stream
            .publish_settled(GeneratedWater::uniform([0, 0], 10, 20));
        streamed.follow();
        let (untouched, changed, neighbor) = ([1, 0, 1], [3, 0, 3], [3, -1, 3]);
        assert!(!streamed.regions.is_settled(changed));
        for region in [[0, 0, 0], [0, -1, 0]] {
            streamed.restore(region, FluidCapture::new(), HashMap::new());
        }
        assert!(streamed.regions.is_settled(changed));
        streamed.hydrate_generated(untouched);
        streamed.hydrate_generated(changed);
        streamed.fluid.add_mass([100, 15, 100], 1, -200);
        streamed.fluid.dormant_store.store_drained(neighbor);

        let extracted = streamed.extract([0, 0, 0]);
        assert_eq!(extracted.keys().collect::<Vec<_>>(), vec![&changed]);
        assert!(!streamed.regions.is_settled(changed));
        assert_eq!(streamed.fluid.dense_page_count(), 0);
        assert!(streamed.fluid.dormant_store.contains_chunk(neighbor));

        streamed.restore([0, 0, 0], extracted.clone(), HashMap::new());
        assert!(streamed.fluid.hydrate_chunk(changed));
        assert_eq!(streamed.extract([0, 0, 0]), extracted);
    }

    #[test]
    fn departed_regions_forget_only_water_that_can_be_generated_again() {
        let mut streamed = StreamedFluid::new(RegionGate::default());
        streamed
            .stream
            .publish_settled(GeneratedWater::uniform([0, 0], 10, 20));
        streamed.follow();
        let (untouched, changed) = ([1, 0, 1], [3, 0, 3]);
        streamed.hydrate_generated(untouched);
        streamed.hydrate_generated(changed);
        streamed.fluid.add_mass([100, 15, 100], 1, -200);
        streamed.stream.publish_settled(GeneratedWater::default());

        assert!(!streamed.follow());
        assert!(streamed.regions.is_settled(untouched) && streamed.regions.is_departing(untouched));
        streamed.fluid.dehydrate_chunk(untouched);
        assert!(!streamed.follow());
        streamed.fluid.dehydrate_chunk(changed);
        assert!(streamed.follow());
        assert!(!streamed.regions.is_settled(untouched));
        assert!(!streamed.fluid.dormant_store.contains_chunk(untouched));
        assert!(streamed.fluid.dormant_store.contains_chunk(changed));
        assert!(!streamed.follow());
    }

    #[test]
    fn distant_resting_water_gives_its_pages_back() {
        let mut streamed = StreamedFluid::new(RegionGate::default());
        streamed
            .stream
            .publish_settled(GeneratedWater::uniform([0, 0], 10, 20));
        streamed.follow();
        let resting: Vec<ChunkCoordinate> = (0..7).map(|chunk_x| [chunk_x, 0, 0]).collect();
        for &coord in &resting {
            streamed.hydrate_generated(coord);
        }
        streamed.fluid.wake_region([112, 15, 16], 0);
        let nearby_chunks = HashSet::from([resting[0]]);
        let runner = EquilibriumPlanRunner::default();
        let evictions =
            select_evictions(&streamed.fluid, &nearby_chunks, &streamed.regions, &runner);
        assert_eq!(evictions.len(), 1);
        assert!([[1, 0, 0], [5, 0, 0], [6, 0, 0]].contains(&evictions[0]));
        streamed.stream.publish_settled(GeneratedWater::default());
        streamed.follow();
        let mut evictions =
            select_evictions(&streamed.fluid, &nearby_chunks, &streamed.regions, &runner);
        evictions.sort_unstable();
        assert_eq!(evictions, [[1, 0, 0], [5, 0, 0], [6, 0, 0]]);
    }

    #[test]
    fn vegetation_does_not_take_pages_from_resting_water() {
        let stream = Arc::new(HydrologyStream::new());
        stream.publish_settled(GeneratedWater::uniform([0, 0], 10, 20));
        let bridge = Arc::new(FluidBridge::new());
        let job_system = Arc::new(JobSystem::new(2));
        let worker = start_fluid_simulation(
            Arc::clone(&bridge),
            Arc::new(RwLock::new(MirrorManager::new(4, 2))),
            0,
            Some(stream),
            16,
            64,
            20,
            RegionGate::default(),
            Arc::clone(&job_system),
        );
        let captured_chunks = || {
            let capture = bridge.request_capture();
            capture.recv_timeout(Duration::from_secs(10)).unwrap()
        };
        bridge.enqueue_vegetation([1, 0, 1], [40, 12, 40], true);
        assert!(captured_chunks().is_empty());
        bridge.enqueue_voxel_edit([1, 0, 1], [41, 12, 40], true);
        assert!(captured_chunks().contains_key(&[1, 0, 1]));
        worker.stop_and_wait();
        job_system.shutdown();
    }

    #[test]
    fn parallel_fluid_page_packing_matches_sequential_output() {
        let mut fluid = FluidManager::new(8, 64);
        let coords: Vec<ChunkCoordinate> = (0..6).map(|index| [index, 0, index * 2]).collect();
        let mut dense_entries = Vec::with_capacity(coords.len());
        for (page_order, &coord) in coords.iter().enumerate() {
            let page_index = fluid.ensure_dense_page(coord).expect("pagina densa");
            let page = &mut fluid.pages[page_index];
            for local_x in (0..CHUNK_SIZE as usize).step_by(4) {
                for local_z in (0..CHUNK_SIZE as usize).step_by(4) {
                    let local_y = (local_x + local_z + page_order) % CHUNK_SIZE as usize;
                    let voxel_index = fluid_local_index(local_x, local_y, local_z);
                    let mass = ((page_order * 137 + voxel_index) % (FLUID_MASS_UNIT as usize + 1))
                        as u16;
                    page.fluid_id[voxel_index] = ((page_order % 2) + 1) as u8;
                    page.mass[voxel_index] = mass;
                    page.flow_xz[voxel_index] = [
                        ((voxel_index % 127) as i8).wrapping_sub(63),
                        ((page_order * 17 + local_z) as i8).wrapping_sub(40),
                    ];
                }
            }
            dense_entries.push((coord, page_index));
        }

        let job_system = JobSystem::new(4);
        for count in [0usize, 2, 3, 6] {
            let subset = &dense_entries[..count];
            let expected: Vec<PackedFluidDelta> = subset
                .iter()
                .map(|&(coord, page_index)| {
                    let mut occupancy = Box::new([0u32; FLUID_OCCUPANCY_WORDS_PER_SLOT]);
                    let mut cells = Box::new([0u32; CHUNK_VOXEL_COUNT]);
                    pack_fluid_page_y_to_x(&fluid.pages[page_index], &mut occupancy, &mut cells);
                    (coord, occupancy, cells)
                })
                .collect();
            let actual = pack_dense_fluid_pages(&fluid.pages, subset, &job_system);
            assert_eq!(actual.len(), expected.len());
            for (actual_item, expected_item) in actual.iter().zip(expected.iter()) {
                assert_eq!(actual_item.0, expected_item.0);
                assert_eq!(actual_item.1, expected_item.1);
                assert_eq!(actual_item.2, expected_item.2);
            }
        }
        job_system.shutdown();
    }
}
