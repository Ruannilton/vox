use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex, RwLock};

use crate::voxel_fluid::{
    FLUID_MASS_UNIT, FluidChunkStorage, FluidManager, FluidSample, FluidSolidChunkCache,
    fluid_chunk_and_local, fluid_local_index,
};
use crate::voxel_fluid_bodies::WaterBodyRegistry;
use crate::voxel_fluid_equilibrium::EquilibriumPlanRunner;
use crate::voxel_fluid_gpu::{FLUID_OCCUPANCY_WORDS_PER_SLOT, pack_fluid_page_y_to_x};
use crate::voxel_hydrology::{
    HYDRO_CACHE_DEFAULT_CAPACITY, HYDRO_WATER_KIND_DRY, HydroTile, HydroTileSample,
    HydrologyCache, HydrologyTableSlot, hydrology_region_coord, hydrology_slot_hash,
};
use crate::voxel_mirror::{MirrorManager, MirrorPageState};
use crate::voxel_types::{CHUNK_SIZE, CHUNK_VOXEL_COUNT, ChunkCoordinate};

const FLUID_FRONTIER_AUDIT_INTERVAL_MS: u64 = 250;
const FLUID_FRONTIER_AUDIT_CHUNKS_PER_TICK: usize = 2;
const FLUID_SUBSTEPS_PER_TICK: usize = 4;

const FLUID_PACK_TIME_SHARE_DIVISOR: u32 = 4;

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
    UpdateCameraRegion {
        world_pos: [i32; 3],
    },
}

#[derive(Clone, Debug)]
pub struct HydrologyGpuSnapshot {
    pub slots: Vec<HydrologyTableSlot>,
    pub tiles: Vec<HydroTileSample>,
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
    hydrology_tiles: HashMap<[i32; 2], Arc<HydroTile>>,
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
        let region_coord = hydrology_region_coord(world_voxel[0], world_voxel[2]);
        if let Some(tile) = self.hydrology_tiles.get(&region_coord) {
            let sample = tile.sample_at(world_voxel[0], world_voxel[2]);
            if sample.water_kind() != HYDRO_WATER_KIND_DRY
                && world_voxel[1] < sample.water_surface_y as i32
                && world_voxel[1] >= sample.river_bed_y as i32
            {
                return FluidSample {
                    fluid_id: sample.fluid_id.max(1),
                    mass: FLUID_MASS_UNIT,
                    fill_fraction: 1.0,
                    flow_xz: [
                        sample.flow_dir_x as f32 / 100.0,
                        sample.flow_dir_z as f32 / 100.0,
                    ],
                    body_id: 0,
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
    pending_hydro_gpu: Mutex<Option<HydrologyGpuSnapshot>>,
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
            pending_hydro_gpu: Mutex::new(None),
            read_snapshot: Mutex::new(Arc::new(FluidReadSnapshot::default())),
            stop_requested: AtomicBool::new(false),
        }
    }

    pub fn enqueue_camera_region(&self, world_pos: [i32; 3]) {
        self.commands
            .lock()
            .push_back(FluidCommand::UpdateCameraRegion { world_pos });
        self.wake_condvar.notify_one();
    }

    pub fn take_hydrology_gpu_snapshot(&self) -> Option<HydrologyGpuSnapshot> {
        self.pending_hydro_gpu.try_lock()?.take()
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
    prewarmed_tiles: Vec<Arc<HydroTile>>,
    max_dense_pages: usize,
    active_brick_budget: u32,
    sim_hz: u32,
    sea_level: i32,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("vox-fluid-sim".to_owned())
        .spawn(move || {
            let mut fluid = FluidManager::new(max_dense_pages, active_brick_budget);
            let mut bodies = WaterBodyRegistry::new();
            let mut equilibrium_runner = EquilibriumPlanRunner::new();
            let mut hydrology = HydrologyCache::new(HYDRO_CACHE_DEFAULT_CAPACITY);
            let mut snapshot_state = FluidReadSnapshot::default();
            for tile in prewarmed_tiles {
                snapshot_state.hydrology_tiles.insert(tile.region_coord, Arc::clone(&tile));
                hydrology.insert_prewarmed(tile);
            }
            *bridge.read_snapshot.lock() = Arc::new(snapshot_state.clone());
            let mut solid_cache = FluidSolidChunkCache::new();
            let step_interval = Duration::from_secs(1) / sim_hz.max(1);
            let mut pacer = FluidStepPacer::new(step_interval, Instant::now());
            let mut last_publish = Instant::now();
            let mut last_pack_duration = Duration::ZERO;
            let audit_interval = Duration::from_millis(FLUID_FRONTIER_AUDIT_INTERVAL_MS);
            let mut last_equilibrium_step = Instant::now();
            let mut last_audit = Instant::now();
            let mut pending_commands = Vec::new();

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
                                snapshot_solid_bits(&mirror, &candidates, &mut solid_cache);
                                let mut near_water = fluid.fluid_sample_at(world_voxel).mass > 0;
                                if !near_water {
                                    'scan: for dx in -2..=2 {
                                        for dz in -2..=2 {
                                            let wx = world_voxel[0] + dx;
                                            let wz = world_voxel[2] + dz;
                                            if let Some((surface_y, _, _, _, _)) =
                                                hydrology.sample_water_for_hydration(wx, wz)
                                                && surface_y >= world_voxel[1] - 2
                                            {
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
                                        if fluid.hydrate_chunk_from_hydrology(
                                            cand,
                                            &mut |x, z| hydrology.sample_water_for_hydration(x, z),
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
                                fluid.dehydrate_chunk(coord);
                                bridge
                                    .gpu_deltas
                                    .lock()
                                    .insert(coord, FluidGpuDelta::Remove { coord });
                                snapshot_state.chunks.remove(&coord);
                                snapshot_state.drained_or_dormant.insert(coord);
                                *bridge.read_snapshot.lock() = Arc::new(snapshot_state.clone());
                            }
                            FluidCommand::RehydrateChunk { coord } => {
                                if fluid.hydrate_chunk(coord) {
                                    snapshot_state.drained_or_dormant.remove(&coord);
                                }
                            }
                            FluidCommand::UpdateCameraRegion { world_pos } => {
                                let center = hydrology_region_coord(world_pos[0], world_pos[2]);
                                let slot_count = 32usize;
                                let slot_mask = (slot_count - 1) as u32;
                                let mut slots = vec![
                                    HydrologyTableSlot {
                                        region_x: 0,
                                        region_z: 0,
                                        tile_index: u32::MAX,
                                        reserved: 0,
                                    };
                                    slot_count
                                ];
                                let mut tiles = Vec::new();
                                let mut tile_index = 0u32;
                                for rz in (center[1] - 2)..=(center[1] + 1) {
                                    for rx in (center[0] - 2)..=(center[0] + 1) {
                                        let Some(tile) = snapshot_state.hydrology_tiles.get(&[rx, rz]) else {
                                            continue;
                                        };
                                        if tile_index >= 16 {
                                            break;
                                        }
                                        let start = hydrology_slot_hash(rx, rz, slot_mask);
                                        for probe in 0..slot_count {
                                            let idx = (start + probe) & (slot_count - 1);
                                            if slots[idx].tile_index == u32::MAX {
                                                slots[idx] = HydrologyTableSlot {
                                                    region_x: rx,
                                                    region_z: rz,
                                                    tile_index,
                                                    reserved: 0,
                                                };
                                                tiles.extend_from_slice(tile.samples.as_slice());
                                                tile_index += 1;
                                                break;
                                            }
                                        }
                                    }
                                }
                                *bridge.pending_hydro_gpu.lock() =
                                    Some(HydrologyGpuSnapshot { slots, tiles });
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
                                    snapshot_solid_bits(&mirror, &[target_coord], &mut solid_cache);
                                    let is_solid = |p: [i32; 3]| solid_cache.is_solid_world(p);
                                    fluid.hydrate_chunk_from_hydrology(
                                        target_coord,
                                        &mut |x, z| hydrology.sample_water_for_hydration(x, z),
                                        &is_solid,
                                        &mut bodies,
                                    );
                                }
                                fluid.add_mass(world_voxel, fluid_id, delta_mass);
                            }
                        }
                    }
                    pending_commands = Vec::new();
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
                        snapshot_solid_bits(&mirror, &solid_coords, &mut solid_cache);
                        fluid.audit_sleeping_frontiers(&audit_coords, |p| {
                            solid_cache.is_solid_world(p)
                        });
                    }
                }

                let due_substeps = if fluid.has_active_dense_pages() {
                    pacer.take_due_substeps(Instant::now())
                } else {
                    pacer.reset(Instant::now());
                    0
                };
                if due_substeps > 0 {
                    let active_and_neighbors = collect_active_and_neighbors(&fluid);
                    snapshot_solid_bits(&mirror, &active_and_neighbors, &mut solid_cache);
                    let is_solid = |p: [i32; 3]| solid_cache.is_solid_world(p);
                    let active_springs: Vec<crate::voxel_hydrology::SpringSource> = snapshot_state
                        .hydrology_tiles
                        .values()
                        .flat_map(|tile| tile.springs.iter().copied())
                        .filter(|spring| {
                            let (sc, _) =
                                fluid_chunk_and_local([spring.world_x, spring.head_y - 1, spring.world_z]);
                            matches!(fluid.chunks.get(&sc), Some(FluidChunkStorage::Dense(_)))
                        })
                        .collect();
                    for _ in 0..due_substeps {
                        fluid.apply_boundary_conditions(sea_level, &active_springs, &bodies);
                        fluid.step_simulation_with_seeder(is_solid, |fm, nb_coord| {
                            if fm.hydrate_chunk_from_hydrology(
                                nb_coord,
                                &mut |x, z| hydrology.sample_water_for_hydration(x, z),
                                &is_solid,
                                &mut bodies,
                            ) {
                                bodies.label_chunk_and_merge(fm, nb_coord);
                            } else {
                                let _ = fm.ensure_dense_page(nb_coord);
                            }
                        });
                    }
                    bodies.process_topology_events(&mut fluid, &is_solid);
                } else if equilibrium_runner.is_busy()
                    && !fluid.has_active_dense_pages()
                    && last_equilibrium_step.elapsed() >= step_interval
                {
                    last_equilibrium_step = Instant::now();
                    let dense_coords: Vec<ChunkCoordinate> = fluid
                        .chunks
                        .iter()
                        .filter_map(|(&coord, storage)| match storage {
                            FluidChunkStorage::Dense(_) => Some(coord),
                            _ => None,
                        })
                        .collect();
                    snapshot_solid_bits(&mirror, &dense_coords, &mut solid_cache);
                    let is_solid = |p: [i32; 3]| solid_cache.is_solid_world(p);
                    equilibrium_runner.step(&mut fluid, sea_level, &is_solid);
                }

                let publish_due = !fluid.has_active_dense_pages()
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

                let wait_dur = if fluid.has_active_dense_pages() {
                    pacer.time_until_next_substep(Instant::now())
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
        })
        .expect("Failed to spawn vox-fluid-sim thread")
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

fn collect_active_and_neighbors(fluid: &FluidManager) -> Vec<ChunkCoordinate> {
    let mut coords = HashSet::new();
    for (&coord, storage) in &fluid.chunks {
        if let FluidChunkStorage::Dense(idx) = *storage
            && fluid.pages[idx].active_bricks.iter().any(|&w| w != 0)
        {
            for c in [
                coord,
                [coord[0] + 1, coord[1], coord[2]],
                [coord[0] - 1, coord[1], coord[2]],
                [coord[0], coord[1] + 1, coord[2]],
                [coord[0], coord[1] - 1, coord[2]],
                [coord[0], coord[1], coord[2] + 1],
                [coord[0], coord[1], coord[2] - 1],
            ] {
                coords.insert(c);
            }
        }
    }
    coords.into_iter().collect()
}

fn snapshot_solid_bits(
    mirror: &Arc<RwLock<MirrorManager>>,
    coords: &[ChunkCoordinate],
    solid_cache: &mut FluidSolidChunkCache,
) {
    solid_cache.clear();
    let guard = mirror.read();
    for &coord in coords {
        if let Some(&page_idx) = guard.pages.get(&coord) {
            let page = &guard.pool[page_idx];
            if page.state == MirrorPageState::Materialized {
                solid_cache.insert_chunk(coord, *page.solid);
            }
        }
    }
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
}
