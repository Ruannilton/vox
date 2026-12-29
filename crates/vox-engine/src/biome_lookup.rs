use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use bevy_ecs::prelude::Resource;
use parking_lot::Mutex;
use vox_vpack::underground::{CompiledUndergroundBiomes, evaluate_underground_biome_cpu};
use vox_vpack::{BIOME_FLAG_UNDERGROUND, BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, CompiledNoiseGraphs, worldgen_column_topographic_cpu};

use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::floor_div_i32;

pub const BIOME_TILE_SIZE: i32 = 32;
pub const BIOME_SAMPLE_STRIDE: i32 = 4;

const LATTICE_SIDE: usize = (BIOME_TILE_SIZE / BIOME_SAMPLE_STRIDE) as usize + 1;
const LATTICE_COUNT: usize = LATTICE_SIDE * LATTICE_SIDE;
const GPU_TILE_SIDE: usize = (BIOME_TILE_SIZE / BIOME_SAMPLE_STRIDE) as usize;
const GPU_TILE_COUNT: usize = GPU_TILE_SIDE * GPU_TILE_SIDE;
const MAX_CACHED_TILES: usize = 512;
const SEA_LEVEL_REFINE_MARGIN: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BiomeColumnSample {
    pub height: u32,
    pub biome_index: u32,
}

struct BiomeWorldgenData {
    globals: BiomeGlobals,
    biomes: Vec<BiomeDefinition>,
    layers: Vec<BiomeNoiseLayer>,
    compiled_graphs: CompiledNoiseGraphs,
    underground_biomes: Arc<CompiledUndergroundBiomes>,
    biome_names: Vec<String>,
    can_use_cpu_worldgen_parity: bool,
}

struct CachedCpuTile {
    lattice: Box<[(u32, u32, f32); LATTICE_COUNT]>,
    border_exact: HashMap<u16, BiomeColumnSample>,
    last_access: u64,
}

struct CachedGpuTile {
    samples: Box<[BiomeColumnSample; GPU_TILE_COUNT]>,
    last_access: u64,
}

pub struct BiomeProbeBridge {
    pending_tiles: Mutex<VecDeque<[i32; 2]>>,
    queued_set: Mutex<HashSet<[i32; 2]>>,
    completed_tiles: Mutex<Vec<([i32; 2], Box<[BiomeColumnSample; GPU_TILE_COUNT]>)>>,
    wake_worker: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl Default for BiomeProbeBridge {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Resource, Default)]
pub struct BiomeLookup {
    worldgen: Option<Arc<BiomeWorldgenData>>,
    probe_bridge: Option<Arc<BiomeProbeBridge>>,
    cpu_tiles: HashMap<[i32; 2], CachedCpuTile>,
    gpu_tiles: HashMap<[i32; 2], CachedGpuTile>,
    access_counter: u64,
}

impl BiomeProbeBridge {
    pub fn new() -> Self {
        Self {
            pending_tiles: Mutex::new(VecDeque::new()),
            queued_set: Mutex::new(HashSet::new()),
            completed_tiles: Mutex::new(Vec::new()),
            wake_worker: Mutex::new(None),
        }
    }

    pub(crate) fn set_wake_callback(&self, callback: Box<dyn Fn() + Send + Sync>) {
        *self.wake_worker.lock() = Some(callback);
    }

    pub(crate) fn request_tile(&self, tile: [i32; 2]) {
        let mut queued = self.queued_set.lock();
        if !queued.insert(tile) {
            return;
        }
        drop(queued);
        self.pending_tiles.lock().push_back(tile);
        if let Some(wake) = self.wake_worker.lock().as_ref() {
            wake();
        }
    }

    pub(crate) fn take_pending(&self, max_tiles: usize) -> Vec<[i32; 2]> {
        let mut pending = self.pending_tiles.lock();
        let count = pending.len().min(max_tiles);
        pending.drain(..count).collect()
    }

    pub(crate) fn publish_result(
        &self,
        tile: [i32; 2],
        samples: Box<[BiomeColumnSample; GPU_TILE_COUNT]>,
    ) {
        self.queued_set.lock().remove(&tile);
        self.completed_tiles.lock().push((tile, samples));
    }

    pub(crate) fn drain_results(&self) -> Vec<([i32; 2], Box<[BiomeColumnSample; GPU_TILE_COUNT]>)> {
        let mut completed = self.completed_tiles.lock();
        std::mem::take(&mut *completed)
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending_tiles.lock().is_empty()
    }
}

impl BiomeLookup {
    pub fn from_assets(
        assets: &VoxelAssets,
        probe_bridge: Option<Arc<BiomeProbeBridge>>,
    ) -> Self {
        let worldgen = Arc::new(BiomeWorldgenData {
            globals: assets.biomes.globals,
            biomes: assets.biomes.biomes.clone(),
            layers: assets.biomes.layers.clone(),
            compiled_graphs: assets.compiled_noise_graphs.clone(),
            underground_biomes: Arc::clone(&assets.underground_biomes),
            biome_names: assets.biomes.names.clone(),
            can_use_cpu_worldgen_parity: assets.can_use_cpu_worldgen_parity,
        });
        Self {
            worldgen: Some(worldgen),
            probe_bridge,
            cpu_tiles: HashMap::new(),
            gpu_tiles: HashMap::new(),
            access_counter: 0,
        }
    }

    pub fn update_probe_bridge(&mut self, probe_bridge: Option<Arc<BiomeProbeBridge>>) {
        self.probe_bridge = probe_bridge;
    }

    pub fn biome_name(&self, biome_index: u32) -> Option<&str> {
        self.worldgen
            .as_ref()?
            .biome_names
            .get(biome_index as usize)
            .map(String::as_str)
    }

    pub fn biome_at(&mut self, world_x: i32, world_z: i32) -> Option<u32> {
        self.column_info(world_x, world_z)
            .map(|sample| sample.biome_index)
    }

    pub fn column_info(&mut self, world_x: i32, world_z: i32) -> Option<BiomeColumnSample> {
        let worldgen = self.worldgen.as_ref()?.clone();
        if worldgen.biomes.is_empty() {
            return None;
        }
        let tile = [
            floor_div_i32(world_x, BIOME_TILE_SIZE),
            floor_div_i32(world_z, BIOME_TILE_SIZE),
        ];
        let local_x = (world_x - tile[0] * BIOME_TILE_SIZE) as usize;
        let local_z = (world_z - tile[1] * BIOME_TILE_SIZE) as usize;

        if worldgen.can_use_cpu_worldgen_parity {
            return Some(self.sample_cpu_tile(&worldgen, tile, local_x, local_z, world_x, world_z));
        }

        self.drain_gpu_results();
        self.sample_gpu_tile(tile, local_x, local_z)
    }

    pub(crate) fn has_cpu_worldgen(&self) -> bool {
        self.worldgen
            .as_ref()
            .is_some_and(|worldgen| worldgen.can_use_cpu_worldgen_parity)
    }

    pub(crate) fn cave_biome_at(
        &mut self,
        world_x: i32,
        world_y: i32,
        world_z: i32,
    ) -> Option<u32> {
        let column = self.column_info(world_x, world_z)?;
        self.cave_biome_at_column(column, [world_x, world_y, world_z])
    }

    pub(crate) fn cave_biome_at_column(
        &self,
        column: BiomeColumnSample,
        world_position: [i32; 3],
    ) -> Option<u32> {
        let worldgen = self.worldgen.as_ref()?;
        if !worldgen.underground_biomes.biomes.is_empty() {
            return evaluate_underground_biome_cpu(
                &worldgen.underground_biomes,
                &worldgen.compiled_graphs,
                worldgen.globals.semente,
                column.biome_index,
                column.height as i32,
                world_position,
            );
        }
        self.cave_biome_for_depth(column.biome_index, column.height as i32 - world_position[1])
    }

    fn cave_biome_for_depth(&self, surface_biome_index: u32, depth: i32) -> Option<u32> {
        let worldgen = self.worldgen.as_ref()?;
        let surface_climate = worldgen
            .biomes
            .get(surface_biome_index as usize)?
            .centro_climatico;
        worldgen
            .biomes
            .iter()
            .enumerate()
            .skip(worldgen.globals.num_biomas as usize)
            .filter(|(_, biome)| {
                biome.flags & BIOME_FLAG_UNDERGROUND != 0
                    && depth >= biome.cave_depth_range[0] as i32
                    && depth <= biome.cave_depth_range[1] as i32
            })
            .map(|(index, biome)| {
                let temperature_delta = biome.centro_climatico[0] - surface_climate[0];
                let humidity_delta = biome.centro_climatico[1] - surface_climate[1];
                (
                    index as u32,
                    temperature_delta * temperature_delta + humidity_delta * humidity_delta,
                )
            })
            .min_by(|left, right| left.1.total_cmp(&right.1))
            .map(|(index, _)| index)
    }

    pub fn cached_tile_count(&self) -> usize {
        self.cpu_tiles.len() + self.gpu_tiles.len()
    }

    pub fn drain_gpu_results(&mut self) {
        let Some(bridge) = self.probe_bridge.as_ref() else {
            return;
        };
        let results = bridge.drain_results();
        if results.is_empty() {
            return;
        }
        for (tile, samples) in results {
            self.access_counter = self.access_counter.wrapping_add(1);
            let stamp = self.access_counter;
            self.gpu_tiles.insert(
                tile,
                CachedGpuTile {
                    samples,
                    last_access: stamp,
                },
            );
            evict_oldest_gpu_tile(&mut self.gpu_tiles);
        }
    }

    fn sample_cpu_tile(
        &mut self,
        worldgen: &BiomeWorldgenData,
        tile: [i32; 2],
        local_x: usize,
        local_z: usize,
        world_x: i32,
        world_z: i32,
    ) -> BiomeColumnSample {
        self.access_counter = self.access_counter.wrapping_add(1);
        let stamp = self.access_counter;

        if !self.cpu_tiles.contains_key(&tile) {
            let built = build_cpu_tile(worldgen, tile, stamp);
            self.cpu_tiles.insert(tile, built);
            evict_oldest_cpu_tile(&mut self.cpu_tiles);
        }

        let entry = self.cpu_tiles.get_mut(&tile).expect("tile inserido");
        entry.last_access = stamp;

        let stride = BIOME_SAMPLE_STRIDE as usize;
        if local_x % stride == 0 && local_z % stride == 0 {
            let (height, biome_index, _) =
                entry.lattice[(local_x / stride) + (local_z / stride) * LATTICE_SIDE];
            return BiomeColumnSample {
                height,
                biome_index,
            };
        }

        let cell_x = local_x / stride;
        let cell_z = local_z / stride;
        let corner_00 = entry.lattice[cell_x + cell_z * LATTICE_SIDE];
        let corner_10 = entry.lattice[(cell_x + 1) + cell_z * LATTICE_SIDE];
        let corner_01 = entry.lattice[cell_x + (cell_z + 1) * LATTICE_SIDE];
        let corner_11 = entry.lattice[(cell_x + 1) + (cell_z + 1) * LATTICE_SIDE];

        let same_biome = corner_00.1 == corner_10.1
            && corner_00.1 == corner_01.1
            && corner_00.1 == corner_11.1;
        let min_raw = corner_00.2.min(corner_10.2).min(corner_01.2).min(corner_11.2);
        let max_raw = corner_00.2.max(corner_10.2).max(corner_01.2).max(corner_11.2);
        let sea_level = worldgen.globals.sea_level;
        let clear_of_sea = min_raw > sea_level + SEA_LEVEL_REFINE_MARGIN
            || max_raw < sea_level - SEA_LEVEL_REFINE_MARGIN;

        if same_biome && clear_of_sea {
            return BiomeColumnSample {
                height: corner_00.0,
                biome_index: corner_00.1,
            };
        }

        let key = (local_x | (local_z << 5)) as u16;
        if let Some(&cached) = entry.border_exact.get(&key) {
            return cached;
        }
        let (height, biome_index, _) = worldgen_column_topographic_cpu(
            worldgen.globals,
            &worldgen.biomes,
            &worldgen.layers,
            &worldgen.compiled_graphs,
            world_x,
            world_z,
        );
        let exact = BiomeColumnSample {
            height,
            biome_index,
        };
        entry.border_exact.insert(key, exact);
        exact
    }

    fn sample_gpu_tile(
        &mut self,
        tile: [i32; 2],
        local_x: usize,
        local_z: usize,
    ) -> Option<BiomeColumnSample> {
        self.access_counter = self.access_counter.wrapping_add(1);
        let stamp = self.access_counter;
        if let Some(entry) = self.gpu_tiles.get_mut(&tile) {
            entry.last_access = stamp;
            let gx = local_x / BIOME_SAMPLE_STRIDE as usize;
            let gz = local_z / BIOME_SAMPLE_STRIDE as usize;
            return Some(entry.samples[gx + gz * GPU_TILE_SIDE]);
        }
        if let Some(bridge) = self.probe_bridge.as_ref() {
            bridge.request_tile(tile);
        }
        None
    }
}

fn build_cpu_tile(worldgen: &BiomeWorldgenData, tile: [i32; 2], stamp: u64) -> CachedCpuTile {
    let _zone = vox_tracy::zone_span("biome_lookup_tile");
    let origin_x = tile[0] * BIOME_TILE_SIZE;
    let origin_z = tile[1] * BIOME_TILE_SIZE;
    let mut lattice = Box::new([(0u32, 0u32, 0.0f32); LATTICE_COUNT]);
    for lz in 0..LATTICE_SIDE {
        let world_z = origin_z + (lz as i32) * BIOME_SAMPLE_STRIDE;
        for lx in 0..LATTICE_SIDE {
            let world_x = origin_x + (lx as i32) * BIOME_SAMPLE_STRIDE;
            lattice[lx + lz * LATTICE_SIDE] = worldgen_column_topographic_cpu(
                worldgen.globals,
                &worldgen.biomes,
                &worldgen.layers,
                &worldgen.compiled_graphs,
                world_x,
                world_z,
            );
        }
    }
    CachedCpuTile {
        lattice,
        border_exact: HashMap::new(),
        last_access: stamp,
    }
}

fn evict_oldest_cpu_tile(tiles: &mut HashMap<[i32; 2], CachedCpuTile>) {
    if tiles.len() <= MAX_CACHED_TILES {
        return;
    }
    if let Some((&oldest_key, _)) = tiles.iter().min_by_key(|(_, entry)| entry.last_access) {
        tiles.remove(&oldest_key);
    }
}

fn evict_oldest_gpu_tile(tiles: &mut HashMap<[i32; 2], CachedGpuTile>) {
    if tiles.len() <= MAX_CACHED_TILES {
        return;
    }
    if let Some((&oldest_key, _)) = tiles.iter().min_by_key(|(_, entry)| entry.last_access) {
        tiles.remove(&oldest_key);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn biome_lookup_matches_worldgen_across_10000_columns() {
        let pack_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        let assets = VoxelAssets::load(&pack_path).expect("game.vpack deve carregar");
        let mut lookup = BiomeLookup::from_assets(&assets, None);

        let mut mismatches = 0usize;
        for z in -50..50 {
            for x in -50..50 {
                let expected = worldgen_column_topographic_cpu(
                    assets.biomes.globals,
                    &assets.biomes.biomes,
                    &assets.biomes.layers,
                    &assets.compiled_noise_graphs,
                    x,
                    z,
                )
                .1;
                let actual = lookup.biome_at(x, z).expect("bioma CPU conhecido");
                if actual != expected {
                    mismatches += 1;
                }
            }
        }
        assert_eq!(mismatches, 0);
    }

    #[test]
    fn biome_lookup_custom_pipeline_returns_unknown_until_async_probe_arrives() {
        let mut assets = VoxelAssets::default();
        assets.can_use_cpu_worldgen_parity = false;
        assets.biomes.biomes.push(BiomeDefinition::default());
        let bridge = Arc::new(BiomeProbeBridge::new());
        let mut lookup = BiomeLookup::from_assets(&assets, Some(Arc::clone(&bridge)));

        assert_eq!(lookup.biome_at(10, 20), None);
        let pending = bridge.take_pending(4);
        assert_eq!(pending, vec![[0, 0]]);

        let samples = Box::new(
            [BiomeColumnSample {
                height: 42,
                biome_index: 3,
            }; GPU_TILE_COUNT],
        );
        bridge.publish_result([0, 0], samples);
        assert_eq!(lookup.biome_at(10, 20), Some(3));
    }

    #[test]
    fn biome_lookup_cache_eviction_respects_limit() {
        let pack_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        let assets = VoxelAssets::load(&pack_path).expect("game.vpack deve carregar");
        let mut lookup = BiomeLookup::from_assets(&assets, None);

        for tile_x in 0..(MAX_CACHED_TILES as i32 + 12) {
            let _ = lookup.biome_at(tile_x * BIOME_TILE_SIZE, 0);
        }
        assert!(lookup.cached_tile_count() <= MAX_CACHED_TILES);
    }
}
