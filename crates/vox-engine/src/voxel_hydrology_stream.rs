use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use parking_lot::{Condvar, Mutex};
use tracing::info;

use crate::voxel_hydrology::{HYDRO_REGION_SIZE, HydroTile, build_hydro_tile_with_sampler};
use crate::voxel_river_terraces::terrace_river_beds;
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};
use crate::voxel_water_settlement::{GeneratedWater, SettledWaterTile, settle_generated_water};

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

pub(crate) struct HydrologyStream {
    camera_columns: Mutex<Option<[i32; 2]>>,
    wake_condvar: Condvar,
    snapshot: Mutex<HydrologySnapshot>,
    revision: AtomicU64,
    stop_requested: AtomicBool,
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
            wake_condvar: Condvar::new(),
            snapshot: Mutex::new(HydrologySnapshot::default()),
            revision: AtomicU64::new(0),
            stop_requested: AtomicBool::new(false),
        }
    }

    pub(crate) fn follow_camera(&self, camera_chunk: ChunkCoordinate) {
        *self.camera_columns.lock() =
            Some([camera_chunk[0] * CHUNK_SIZE, camera_chunk[2] * CHUNK_SIZE]);
        self.wake_condvar.notify_one();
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
        let _guard = self.camera_columns.lock();
        self.wake_condvar.notify_all();
    }

    #[cfg(test)]
    pub(crate) fn publish_settled(&self, settled_water: GeneratedWater) {
        self.snapshot.lock().settled_water = settled_water;
        self.revision.fetch_add(1, Ordering::AcqRel);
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
    }
}

pub(crate) fn spawn_hydrology_stream(
    stream: Arc<HydrologyStream>,
    terrain: GeneratedTerrain,
    window_reach: i32,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("vox-hydrology".to_owned())
        .spawn(move || {
            lower_background_thread_priority();
            vox_tracy::set_thread_name("vox-hydrology");
            run_hydrology_stream(&stream, &terrain, window_reach);
        })
        .expect("Failed to spawn vox-hydrology thread")
}

pub(crate) fn build_carved_tiles(
    regions: &[[i32; 2]],
    terrain: &GeneratedTerrain,
) -> Vec<Arc<HydroTile>> {
    let _zone = vox_tracy::zone_span("hydrology_carve_block");
    let raw_tiles: Vec<Arc<HydroTile>> = thread::scope(|scope| {
        let builders: Vec<_> = regions
            .chunks(BLOCK_REGIONS as usize)
            .map(|row| {
                scope.spawn(move || {
                    lower_background_thread_priority();
                    row.iter()
                        .map(|&region| {
                            Arc::new(build_hydro_tile_with_sampler(
                                region,
                                terrain.sea_level,
                                GENERATED_WATER_ID,
                                TILE_REVISION,
                                &terrain.sample_height,
                            ))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        builders
            .into_iter()
            .flat_map(|builder| builder.join().expect("hydrology tile builder panicked"))
            .collect()
    });
    terrace_river_beds(&raw_tiles, terrain.sea_level, &terrain.sample_height)
}

pub(crate) fn settle_carved_tiles(
    tiles: &[Arc<HydroTile>],
    terrain: &GeneratedTerrain,
) -> Vec<Arc<SettledWaterTile>> {
    let _zone = vox_tracy::zone_span("water_settlement");
    settle_generated_water(tiles, terrain.sea_level, &terrain.sample_height)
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

fn run_hydrology_stream(stream: &HydrologyStream, terrain: &GeneratedTerrain, window_reach: i32) {
    let load_reach = window_reach + PREFETCH_COLUMNS;
    let retain_reach = window_reach + RETAIN_COLUMNS;
    let mut blocks: HashMap<Block, BlockWater> = HashMap::new();
    while let Some((camera, step)) = wait_for_step(stream, &blocks, load_reach) {
        blocks.retain(|&block, _| block_distance(block, camera) <= retain_reach);
        let start = Instant::now();
        let (block, stage) = match step {
            BlockStep::Carve(block) => {
                let hydro_tiles = build_carved_tiles(&block_regions(block), terrain);
                blocks.insert(
                    block,
                    BlockWater {
                        hydro_tiles,
                        settled_tiles: None,
                    },
                );
                (block, "terreno")
            }
            BlockStep::Settle(block) => {
                if let Some(water) = blocks.get_mut(&block) {
                    water.settled_tiles = Some(settle_carved_tiles(&water.hydro_tiles, terrain));
                }
                (block, "agua")
            }
        };
        if stream.stop_requested.load(Ordering::Acquire) {
            break;
        }
        stream.publish(&blocks);
        info!(
            "Hidrologia: {} do bloco {:?} em {} ms ({} blocos na memoria)",
            stage,
            block,
            start.elapsed().as_millis(),
            blocks.len()
        );
    }
}

fn wait_for_step(
    stream: &HydrologyStream,
    blocks: &HashMap<Block, BlockWater>,
    load_reach: i32,
) -> Option<([i32; 2], BlockStep)> {
    let mut camera_guard = stream.camera_columns.lock();
    loop {
        if stream.stop_requested.load(Ordering::Acquire) {
            return None;
        }
        if let Some(camera) = *camera_guard
            && let Some(step) = next_step(blocks, camera, load_reach)
        {
            return Some((camera, step));
        }
        stream.wake_condvar.wait(&mut camera_guard);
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
        let worker = spawn_hydrology_stream(Arc::clone(&stream), flat_terrain, 0);
        stream.follow_camera([0, 0, 0]);
        let near = wait_for_revision(&stream, 2);
        assert!(near.hydro_tiles.contains_key(&[0, 0]));
        assert!(near.settled_water.tile([-2, 1]).is_some());
        stream.follow_camera([4096, 0, -4096]);
        let far = wait_for_revision(&stream, 4);
        stream.request_stop();
        worker.join().unwrap();
        assert!(!far.hydro_tiles.contains_key(&[0, 0]));
        assert!(far.settled_water.tile([256, -256]).is_some());
    }
}
