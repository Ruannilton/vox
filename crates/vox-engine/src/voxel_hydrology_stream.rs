use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use tracing::info;

use crate::job_system::{JobPriority, JobSystem};
use crate::voxel_hydrology::{HYDRO_REGION_SIZE, HydroTile, build_hydro_tile_with_sampler};
use crate::voxel_river_terraces::terrace_river_beds_with_jobs;
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};
use crate::voxel_water_settlement::{
    GeneratedWater, SettledWaterTile, settle_generated_water_with_jobs,
};

const BLOCK_REGIONS: i32 = 4;
const BLOCK_FIRST_REGION: i32 = -2;
const BLOCK_COLUMNS: i32 = BLOCK_REGIONS * HYDRO_REGION_SIZE;
const PREFETCH_COLUMNS: i32 = 256;
const RETAIN_COLUMNS: i32 = 768;
const SETTLE_DELAY_COLUMNS: i32 = 256;
const GENERATED_WATER_ID: u8 = 1;
const TILE_REVISION: u64 = 1;

pub(crate) type HydroTileMap = HashMap<[i32; 2], Arc<HydroTile>>;
type Block = [i32; 2];

pub(crate) struct GeneratedTerrain {
    pub(crate) sea_level: i32,
    pub(crate) sample_height: Box<dyn Fn(i32, i32) -> i32 + Send + Sync>,
}

#[derive(Clone, Default)]
pub(crate) struct HydrologySnapshot {
    pub(crate) hydro_tiles: Arc<HydroTileMap>,
    pub(crate) settled_water: GeneratedWater,
}

type HydrologyListener = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct HydrologyStream {
    camera_columns: Mutex<Option<[i32; 2]>>,
    on_camera_moved: Mutex<Option<HydrologyListener>>,
    on_publish: Mutex<Vec<HydrologyListener>>,
    snapshot: Mutex<HydrologySnapshot>,
    revision: AtomicU64,
    stop_requested: AtomicBool,
}

pub(crate) struct HydrologyJobHandle {
    driver: Arc<HydrologyDriver>,
}

struct HydrologyDriver {
    stream: Arc<HydrologyStream>,
    terrain: Arc<GeneratedTerrain>,
    job_system: Arc<JobSystem>,
    load_reach: i32,
    retain_reach: i32,
    blocks: Mutex<HashMap<Block, BlockWater>>,
    schedule: Mutex<HydrologyScheduleState>,
    idle_condvar: Condvar,
    step_delay_ms: AtomicU64,
    settlement_rows_per_band: AtomicUsize,
}

struct HydrologyScheduleState {
    in_flight: bool,
    stopping: bool,
}

struct HydrologyJobPanicGuard {
    driver: Arc<HydrologyDriver>,
    armed: bool,
}

struct BlockWater {
    hydro_tiles: Vec<Arc<HydroTile>>,
    settled_tiles: Option<Vec<Arc<SettledWaterTile>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockStep {
    Carve(Block),
    Settle(Block),
}

impl HydrologyStream {
    pub(crate) fn new() -> Self {
        Self {
            camera_columns: Mutex::new(None),
            on_camera_moved: Mutex::new(None),
            on_publish: Mutex::new(Vec::new()),
            snapshot: Mutex::new(HydrologySnapshot::default()),
            revision: AtomicU64::new(0),
            stop_requested: AtomicBool::new(false),
        }
    }

    pub(crate) fn add_publish_listener(&self, listener: HydrologyListener) {
        self.on_publish.lock().push(listener);
    }

    pub(crate) fn follow_camera(&self, camera_chunk: ChunkCoordinate) {
        *self.camera_columns.lock() =
            Some([camera_chunk[0] * CHUNK_SIZE, camera_chunk[2] * CHUNK_SIZE]);
        let callback = self.on_camera_moved.lock().clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub(crate) fn snapshot(&self) -> HydrologySnapshot {
        self.snapshot.lock().clone()
    }

    pub(crate) fn is_stopping(&self) -> bool {
        self.stop_requested.load(Ordering::Relaxed)
    }

    pub(crate) fn request_stop(&self) {
        self.stop_requested.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn publish_settled(&self, settled_water: GeneratedWater) {
        self.snapshot.lock().settled_water = settled_water;
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.notify_publish_listeners();
    }

    fn set_camera_listener(&self, listener: Option<HydrologyListener>) {
        *self.on_camera_moved.lock() = listener;
    }

    fn notify_publish_listeners(&self) {
        let listeners = self.on_publish.lock().clone();
        for listener in listeners {
            listener();
        }
    }

    fn publish(&self, blocks: &HashMap<Block, BlockWater>) {
        let hydro_tiles = blocks
            .values()
            .flat_map(|block| &block.hydro_tiles)
            .map(|tile| (tile.region_coord, Arc::clone(tile)))
            .collect();
        let settled_water = GeneratedWater::from_tiles(
            blocks
                .values()
                .filter_map(|block| block.settled_tiles.as_ref())
                .flatten(),
        );
        *self.snapshot.lock() = HydrologySnapshot {
            hydro_tiles: Arc::new(hydro_tiles),
            settled_water,
        };
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.notify_publish_listeners();
    }
}

impl HydrologyJobHandle {
    pub(crate) fn apply_scheduler_config(
        &self,
        config: &vox_config::SimulationSchedulerConfig,
    ) {
        let delay_ms = u64::from(config.hydrology_interval_ticks.saturating_sub(1)) * 1000 / 60;
        self.driver
            .step_delay_ms
            .store(delay_ms, Ordering::Relaxed);
        self.driver.settlement_rows_per_band.store(
            config.hydrology_settlement_rows_per_band.max(4) as usize,
            Ordering::Relaxed,
        );
    }

    pub(crate) fn stop_and_wait(&self) {
        self.driver.stream.request_stop();
        self.driver.stream.set_camera_listener(None);
        let mut schedule = self.driver.schedule.lock();
        schedule.stopping = true;
        while schedule.in_flight {
            self.driver.idle_condvar.wait(&mut schedule);
        }
    }
}

impl Drop for HydrologyJobHandle {
    fn drop(&mut self) {
        self.stop_and_wait();
    }
}

impl Drop for HydrologyJobPanicGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut schedule = self.driver.schedule.lock();
        schedule.in_flight = false;
        self.driver.idle_condvar.notify_all();
    }
}

pub(crate) fn start_hydrology_stream(
    stream: Arc<HydrologyStream>,
    terrain: GeneratedTerrain,
    window_reach: i32,
    job_system: Arc<JobSystem>,
) -> HydrologyJobHandle {
    let driver = Arc::new(HydrologyDriver {
        stream: Arc::clone(&stream),
        terrain: Arc::new(terrain),
        job_system,
        load_reach: window_reach + PREFETCH_COLUMNS,
        retain_reach: window_reach + RETAIN_COLUMNS,
        blocks: Mutex::new(HashMap::new()),
        schedule: Mutex::new(HydrologyScheduleState {
            in_flight: false,
            stopping: false,
        }),
        idle_condvar: Condvar::new(),
        step_delay_ms: AtomicU64::new(0),
        settlement_rows_per_band: AtomicUsize::new(8),
    });
    let camera_driver: Weak<HydrologyDriver> = Arc::downgrade(&driver);
    stream.set_camera_listener(Some(Arc::new(move || {
        if let Some(driver) = camera_driver.upgrade() {
            try_schedule_hydrology(&driver);
        }
    })));
    try_schedule_hydrology(&driver);
    HydrologyJobHandle { driver }
}

#[cfg(test)]
pub(crate) fn build_carved_tiles(
    regions: &[[i32; 2]],
    terrain: &GeneratedTerrain,
) -> Vec<Arc<HydroTile>> {
    build_carved_tiles_with_jobs(regions, terrain, None)
}

pub(crate) fn build_carved_tiles_with_jobs(
    regions: &[[i32; 2]],
    terrain: &GeneratedTerrain,
    job_system: Option<&JobSystem>,
) -> Vec<Arc<HydroTile>> {
    let _zone = vox_tracy::zone_span("hydrology_carve_block");
    let raw_tiles: Vec<Arc<HydroTile>> = if let Some(job_system) = job_system {
        job_system.parallel_map(JobPriority::Background, regions, 1, |&region| {
            Arc::new(build_hydro_tile_with_sampler(
                region,
                terrain.sea_level,
                GENERATED_WATER_ID,
                TILE_REVISION,
                &terrain.sample_height,
            ))
        })
    } else {
        regions
            .iter()
            .map(|&region| {
                Arc::new(build_hydro_tile_with_sampler(
                    region,
                    terrain.sea_level,
                    GENERATED_WATER_ID,
                    TILE_REVISION,
                    &terrain.sample_height,
                ))
            })
            .collect()
    };
    terrace_river_beds_with_jobs(
        &raw_tiles,
        terrain.sea_level,
        &terrain.sample_height,
        job_system,
    )
}

#[cfg(test)]
pub(crate) fn settle_carved_tiles(
    tiles: &[Arc<HydroTile>],
    terrain: &GeneratedTerrain,
) -> Vec<Arc<SettledWaterTile>> {
    settle_carved_tiles_with_jobs(tiles, terrain, None, 8)
}

pub(crate) fn settle_carved_tiles_with_jobs(
    tiles: &[Arc<HydroTile>],
    terrain: &GeneratedTerrain,
    job_system: Option<&JobSystem>,
    rows_per_band: usize,
) -> Vec<Arc<SettledWaterTile>> {
    let _zone = vox_tracy::zone_span("water_settlement");
    settle_generated_water_with_jobs(
        tiles,
        terrain.sea_level,
        &terrain.sample_height,
        job_system,
        rows_per_band,
    )
}

pub(crate) fn lower_background_thread_priority() {
    #[cfg(windows)]
    unsafe {
        let thread = windows_sys::Win32::System::Threading::GetCurrentThread();
        let _ = windows_sys::Win32::System::Threading::SetThreadPriority(
            thread,
            windows_sys::Win32::System::Threading::THREAD_PRIORITY_BELOW_NORMAL,
        );
    }
    #[cfg(target_os = "linux")]
    unsafe {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, priority: i32) -> i32;
        }
        const PRIO_PROCESS: i32 = 0;
        let _ = setpriority(PRIO_PROCESS, 0, 10);
    }
}

fn try_schedule_hydrology(driver: &Arc<HydrologyDriver>) {
    let next = {
        let mut schedule = driver.schedule.lock();
        if schedule.stopping || schedule.in_flight || driver.stream.is_stopping() {
            None
        } else if let Some(camera) = *driver.stream.camera_columns.lock() {
            let step = next_step(&driver.blocks.lock(), camera, driver.load_reach);
            if let Some(step) = step {
                schedule.in_flight = true;
                Some((camera, step))
            } else {
                None
            }
        } else {
            None
        }
    };
    let Some((camera, step)) = next else {
        return;
    };
    let worker_driver = Arc::clone(driver);
    let submitted = driver
        .job_system
        .submit(JobPriority::Background, move || {
            run_hydrology_step(worker_driver, camera, step);
        });
    if !submitted {
        let mut schedule = driver.schedule.lock();
        schedule.in_flight = false;
        driver.idle_condvar.notify_all();
    }
}

fn run_hydrology_step(driver: Arc<HydrologyDriver>, camera: [i32; 2], step: BlockStep) {
    let _zone = vox_tracy::zone_span("job_hydrology_step");
    let mut panic_guard = HydrologyJobPanicGuard {
        driver: Arc::clone(&driver),
        armed: true,
    };
    if !driver.stream.is_stopping() {
        let start = Instant::now();
        let (block, stage, block_count) = match step {
            BlockStep::Carve(block) => {
                let hydro_tiles = build_carved_tiles_with_jobs(
                    &block_regions(block),
                    &driver.terrain,
                    Some(&driver.job_system),
                );
                let mut blocks = driver.blocks.lock();
                blocks.retain(|&known, _| block_distance(known, camera) <= driver.retain_reach);
                blocks.insert(
                    block,
                    BlockWater {
                        hydro_tiles,
                        settled_tiles: None,
                    },
                );
                if !driver.stream.is_stopping() {
                    driver.stream.publish(&blocks);
                }
                (block, "terreno", blocks.len())
            }
            BlockStep::Settle(block) => {
                let hydro_tiles = driver
                    .blocks
                    .lock()
                    .get(&block)
                    .map(|water| water.hydro_tiles.clone());
                let rows_per_band = driver.settlement_rows_per_band.load(Ordering::Relaxed);
                let settled_tiles = hydro_tiles.map(|tiles| {
                    settle_carved_tiles_with_jobs(
                        &tiles,
                        &driver.terrain,
                        Some(&driver.job_system),
                        rows_per_band,
                    )
                });
                let mut blocks = driver.blocks.lock();
                blocks.retain(|&known, _| block_distance(known, camera) <= driver.retain_reach);
                if let (Some(water), Some(settled_tiles)) = (blocks.get_mut(&block), settled_tiles) {
                    water.settled_tiles = Some(settled_tiles);
                }
                if !driver.stream.is_stopping() {
                    driver.stream.publish(&blocks);
                }
                (block, "agua", blocks.len())
            }
        };
        if !driver.stream.is_stopping() {
            info!(
                "Hidrologia: {} do bloco {:?} em {} ms ({} blocos na memoria)",
                stage,
                block,
                start.elapsed().as_millis(),
                block_count
            );
        }
    }
    let follow_up = {
        let mut schedule = driver.schedule.lock();
        if schedule.stopping || driver.stream.is_stopping() {
            schedule.in_flight = false;
            driver.idle_condvar.notify_all();
            panic_guard.armed = false;
            None
        } else if let Some(next_camera) = *driver.stream.camera_columns.lock() {
            if let Some(next_step) =
                next_step(&driver.blocks.lock(), next_camera, driver.load_reach)
            {
                panic_guard.armed = false;
                Some((next_camera, next_step))
            } else {
                schedule.in_flight = false;
                driver.idle_condvar.notify_all();
                panic_guard.armed = false;
                None
            }
        } else {
            schedule.in_flight = false;
            driver.idle_condvar.notify_all();
            panic_guard.armed = false;
            None
        }
    };
    if let Some((next_camera, next_step)) = follow_up {
        let next_driver = Arc::clone(&driver);
        let delay_ms = driver.step_delay_ms.load(Ordering::Relaxed);
        let submitted = if delay_ms > 0 {
            driver.job_system.submit_after(
                Duration::from_millis(delay_ms),
                JobPriority::Background,
                move || {
                    run_hydrology_step(next_driver, next_camera, next_step);
                },
            )
        } else {
            driver
                .job_system
                .submit(JobPriority::Background, move || {
                    run_hydrology_step(next_driver, next_camera, next_step);
                })
        };
        if !submitted {
            let mut schedule = driver.schedule.lock();
            schedule.in_flight = false;
            driver.idle_condvar.notify_all();
        }
    }
}

fn next_step(
    blocks: &HashMap<Block, BlockWater>,
    camera: [i32; 2],
    load_reach: i32,
) -> Option<BlockStep> {
    let first = camera.map(|axis| block_axis(axis - load_reach));
    let last = camera.map(|axis| block_axis(axis + load_reach));
    (first[0]..=last[0])
        .flat_map(|block_x| (first[1]..=last[1]).map(move |block_z| [block_x, block_z]))
        .filter_map(|block| {
            let distance = block_distance(block, camera);
            match blocks.get(&block) {
                None => Some((distance, block, BlockStep::Carve(block))),
                Some(water) if water.settled_tiles.is_none() => Some((
                    distance + SETTLE_DELAY_COLUMNS,
                    block,
                    BlockStep::Settle(block),
                )),
                Some(_) => None,
            }
        })
        .min_by_key(|&(priority, block, _)| (priority, block))
        .map(|(_, _, step)| step)
}

fn block_axis(world_axis: i32) -> i32 {
    (world_axis - BLOCK_FIRST_REGION * HYDRO_REGION_SIZE).div_euclid(BLOCK_COLUMNS)
}

fn block_origin(block: Block) -> [i32; 2] {
    block.map(|axis| axis * BLOCK_COLUMNS + BLOCK_FIRST_REGION * HYDRO_REGION_SIZE)
}

fn block_distance(block: Block, camera: [i32; 2]) -> i32 {
    let origin = block_origin(block);
    (0..2)
        .map(|axis| {
            (origin[axis] - camera[axis])
                .max(camera[axis] - (origin[axis] + BLOCK_COLUMNS - 1))
                .max(0)
        })
        .max()
        .unwrap_or(0)
}

fn block_regions(block: Block) -> Vec<[i32; 2]> {
    let first = block.map(|axis| axis * BLOCK_REGIONS + BLOCK_FIRST_REGION);
    (0..BLOCK_REGIONS)
        .flat_map(|offset_x| {
            (0..BLOCK_REGIONS).map(move |offset_z| [first[0] + offset_x, first[1] + offset_z])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::voxel_hydrology::{
        HYDRO_TILE_RES, HYDRO_WATER_KIND_OCEAN, HydroTileSample, carve_generated_height,
        hydrology_region_coord,
    };
    use crate::voxel_water_settlement::SETTLED_LEVELS_PER_VOXEL;

    const SEA_LEVEL: i32 = 32;

    fn rolling_hills(world_x: i32, world_z: i32) -> i32 {
        let wave = |axis: i32, scale: f32| (axis as f32 * scale).sin();
        let height = wave(world_x, 0.011) * 9.0
            + wave(world_z, 0.013) * 9.0
            + wave(world_x + world_z, 0.031) * 3.0;
        SEA_LEVEL + 6 + height as i32
    }

    fn hills_terrain() -> GeneratedTerrain {
        GeneratedTerrain {
            sea_level: SEA_LEVEL,
            sample_height: Box::new(rolling_hills),
        }
    }

    fn sample(
        tiles: &HydroTileMap,
    ) -> impl Fn(i32, i32) -> Option<HydroTileSample> + Copy + use<'_> {
        |world_x, world_z| {
            tiles
                .get(&hydrology_region_coord(world_x, world_z))
                .map(|tile| tile.sample_at(world_x, world_z))
        }
    }

    fn by_region(tiles: &[Arc<HydroTile>]) -> HydroTileMap {
        tiles
            .iter()
            .map(|tile| (tile.region_coord, Arc::clone(tile)))
            .collect()
    }

    fn wait_for_revision(stream: &HydrologyStream, revision: u64) -> HydrologySnapshot {
        let start = Instant::now();
        while stream.revision() < revision {
            assert!(start.elapsed() < Duration::from_secs(60));
            thread::sleep(Duration::from_millis(5));
        }
        stream.snapshot()
    }

    #[test]
    fn hydrology_block_at_the_origin_covers_the_previous_fixed_world() {
        let regions = block_regions([0, 0]);
        assert_eq!(regions.len(), 16);
        assert!(regions.contains(&[-2, -2]) && regions.contains(&[1, 1]));
        assert_eq!(block_origin([0, 0]), [-1024, -1024]);
        assert_eq!([-1025, -1024, 1023, 1024].map(block_axis), [-1, 0, 0, 1]);
        assert_eq!(block_distance([1, 0], [0, 0]), 1024);
        assert_eq!(block_distance([-1, 0], [0, 0]), 1025);
    }

    #[test]
    fn hydrology_stream_serves_the_nearest_block_first() {
        let mut blocks = HashMap::new();
        let camera = [900, 0];
        let load_reach = 512;
        let mut steps = Vec::new();
        while let Some(step) = next_step(&blocks, camera, load_reach) {
            steps.push(step);
            match step {
                BlockStep::Carve(block) => {
                    blocks.insert(
                        block,
                        BlockWater {
                            hydro_tiles: Vec::new(),
                            settled_tiles: None,
                        },
                    );
                }
                BlockStep::Settle(block) => {
                    blocks.get_mut(&block).unwrap().settled_tiles = Some(Vec::new());
                }
            }
        }
        assert_eq!(
            steps,
            [
                BlockStep::Carve([0, 0]),
                BlockStep::Carve([1, 0]),
                BlockStep::Settle([0, 0]),
                BlockStep::Settle([1, 0]),
            ]
        );
    }

    #[test]
    fn hydrology_seams_carve_the_same_terrain_with_or_without_the_neighbor() {
        let terrain = hills_terrain();
        let left = by_region(&build_carved_tiles(&[[1, 0]], &terrain));
        let right = by_region(&build_carved_tiles(&[[2, 0]], &terrain));
        let mut both = left.clone();
        both.extend(right.clone());
        for world_z in 0..HYDRO_REGION_SIZE {
            for world_x in 2 * HYDRO_REGION_SIZE - 8..2 * HYDRO_REGION_SIZE + 8 {
                let own = if world_x < 2 * HYDRO_REGION_SIZE {
                    &left
                } else {
                    &right
                };
                let height = rolling_hills(world_x, world_z);
                assert_eq!(
                    carve_generated_height(world_x, world_z, height, sample(own)),
                    carve_generated_height(world_x, world_z, height, sample(&both)),
                );
            }
        }
    }

    #[test]
    fn hydrology_seams_never_leave_water_hanging() {
        let terrain = hills_terrain();
        let settle = |region: [i32; 2]| {
            GeneratedWater::from_tiles(&settle_carved_tiles(
                &build_carved_tiles(&[region], &terrain),
                &terrain,
            ))
        };
        let (left, right) = thread::scope(|scope| {
            let left = scope.spawn(|| settle([1, 0]));
            let right = scope.spawn(|| settle([2, 0]));
            (left.join().unwrap(), right.join().unwrap())
        });
        let seam_x = 2 * HYDRO_REGION_SIZE;
        let mut wet_columns = 0;
        for world_z in 0..HYDRO_REGION_SIZE {
            let left_column = left.column_at(seam_x - 1, world_z).unwrap();
            let right_column = right.column_at(seam_x, world_z).unwrap();
            for (wet, other) in [(left_column, right_column), (right_column, left_column)] {
                wet_columns += i32::from(wet.surface_level > 0);
                let other_level = other
                    .surface_level
                    .max((other.terrain_top + 1) * SETTLED_LEVELS_PER_VOXEL);
                assert!(
                    wet.surface_level <= other_level,
                    "{world_z}: {wet:?} {other:?}"
                );
            }
        }
        assert!(wet_columns > 0);
    }

    #[test]
    fn hydrology_block_border_has_no_carved_texel() {
        let tiles = build_carved_tiles(&[[1, 0], [2, 0]], &hills_terrain());
        for tile in &tiles {
            for texel in 0..HYDRO_TILE_RES {
                for index in [texel, texel + (HYDRO_TILE_RES - 1) * HYDRO_TILE_RES] {
                    assert!(tile.samples[index].water_kind() <= HYDRO_WATER_KIND_OCEAN);
                }
            }
        }
        assert!(tiles.iter().any(|tile| {
            tile.samples
                .iter()
                .any(|sample| sample.water_kind() >= HYDRO_WATER_KIND_OCEAN)
        }));
    }

    #[test]
    fn hydrology_stream_follows_the_camera_and_forgets_far_blocks() {
        let stream = Arc::new(HydrologyStream::new());
        let flat_terrain = GeneratedTerrain {
            sea_level: SEA_LEVEL,
            sample_height: Box::new(|_, _| SEA_LEVEL + 1),
        };
        let job_system = Arc::new(JobSystem::new(2));
        let worker = start_hydrology_stream(
            Arc::clone(&stream),
            flat_terrain,
            0,
            Arc::clone(&job_system),
        );
        stream.follow_camera([0, 0, 0]);
        let near = wait_for_revision(&stream, 2);
        assert!(near.hydro_tiles.contains_key(&[0, 0]));
        assert!(near.settled_water.tile([-2, 1]).is_some());
        stream.follow_camera([4096, 0, -4096]);
        let far = wait_for_revision(&stream, 4);
        worker.stop_and_wait();
        job_system.shutdown();
        assert!(!far.hydro_tiles.contains_key(&[0, 0]));
        assert!(far.settled_water.tile([256, -256]).is_some());
    }
}
