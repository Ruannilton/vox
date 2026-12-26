use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
pub use vox_vpack::hydrology::*;
use vox_vpack::{
    BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, CompiledNoiseGraphs,
    worldgen_column_topographic_cpu,
};

pub const HYDRO_CACHE_DEFAULT_CAPACITY: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct HydrologyTableSlot {
    pub region_x: i32,
    pub region_z: i32,
    pub tile_index: u32,
    pub reserved: u32,
}

const _: () = assert!(std::mem::size_of::<HydrologyTableSlot>() == 16);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct HydrologyTableHeader {
    pub slots_address: u64,
    pub tiles_address: u64,
    pub slot_mask: u32,
    pub tile_capacity: u32,
    pub region_size: u32,
    pub tile_res: u32,
}

const _: () = assert!(std::mem::size_of::<HydrologyTableHeader>() == 32);

pub struct HydrologyCache {
    capacity: usize,
    entries: HashMap<[i32; 2], Arc<HydroTile>>,
    lru_order: VecDeque<[i32; 2]>,
    next_revision: u64,
}

impl HydrologyCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: HashMap::new(),
            lru_order: VecDeque::new(),
            next_revision: 1,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&mut self, region_coord: [i32; 2]) -> Option<Arc<HydroTile>> {
        let tile = self.entries.get(&region_coord)?.clone();
        self.touch(region_coord);
        Some(tile)
    }

    pub fn get_or_build_with<F>(
        &mut self,
        region_coord: [i32; 2],
        sea_level: i32,
        water_fluid_id: u8,
        sampler: F,
    ) -> Arc<HydroTile>
    where
        F: Fn(i32, i32) -> i32,
    {
        if let Some(existing) = self.get(region_coord) {
            return existing;
        }
        let _zone = vox_tracy::zone_span("hydrology_build");
        let revision = self.next_revision;
        self.next_revision = self.next_revision.wrapping_add(1);
        let tile = Arc::new(build_hydro_tile_with_sampler(
            region_coord,
            sea_level,
            water_fluid_id,
            revision,
            sampler,
        ));
        self.insert(region_coord, tile.clone());
        tile
    }

    pub fn get_or_build_topographic(
        &mut self,
        region_coord: [i32; 2],
        globals: BiomeGlobals,
        biomes: &[BiomeDefinition],
        layers: &[BiomeNoiseLayer],
        compiled_graphs: &CompiledNoiseGraphs,
        water_fluid_id: u8,
    ) -> Arc<HydroTile> {
        let sea_level = globals.sea_level.round() as i32;
        self.get_or_build_with(region_coord, sea_level, water_fluid_id, |world_x, world_z| {
            let (height, _, _) = worldgen_column_topographic_cpu(
                globals,
                biomes,
                layers,
                compiled_graphs,
                world_x,
                world_z,
            );
            height as i32
        })
    }

    pub fn sample_world(&mut self, world_x: i32, world_z: i32) -> Option<HydroTileSample> {
        let region_coord = hydrology_region_coord(world_x, world_z);
        self.get(region_coord)
            .map(|tile| tile.sample_at(world_x, world_z))
    }

    pub fn insert_prewarmed(&mut self, tile: Arc<HydroTile>) {
        self.insert(tile.region_coord, tile);
    }

    fn insert(&mut self, region_coord: [i32; 2], tile: Arc<HydroTile>) {
        if self.entries.contains_key(&region_coord) {
            self.entries.insert(region_coord, tile);
            self.touch(region_coord);
            return;
        }
        while self.entries.len() >= self.capacity {
            if let Some(evicted) = self.lru_order.pop_front() {
                self.entries.remove(&evicted);
            } else {
                break;
            }
        }
        self.entries.insert(region_coord, tile);
        self.lru_order.push_back(region_coord);
    }

    fn touch(&mut self, region_coord: [i32; 2]) {
        if let Some(position) = self.lru_order.iter().position(|item| *item == region_coord) {
            self.lru_order.remove(position);
        }
        self.lru_order.push_back(region_coord);
    }
}

pub fn hydrology_slot_hash(region_x: i32, region_z: i32, slot_mask: u32) -> usize {
    let hx = (region_x as u32).wrapping_mul(0x9E37_79B9);
    let hz = (region_z as u32).wrapping_mul(0x85EB_CA6B);
    ((hx ^ hz) & slot_mask) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_terrain(world_x: i32, world_z: i32) -> i32 {
        let wx = world_x as f32;
        let wz = world_z as f32;
        let ridge = 30.0 * (wx * 0.008).sin() * (wz * 0.007).cos();
        let slope = (wx - 256.0) * -0.06;
        let mut height = 58.0 + ridge + slope;
        let dist_lake = ((wx - 180.0).powi(2) + (wz - 220.0).powi(2)).sqrt();
        if dist_lake < 75.0 {
            height -= (1.0 - dist_lake / 75.0) * 24.0;
        }
        let dist_ocean = wx - 420.0;
        if dist_ocean > 0.0 {
            height -= dist_ocean * 0.65;
        }
        height.max(2.0).round() as i32
    }

    #[test]
    fn hydrology_cache_evicts_lru_and_handles_region_boundaries() {
        let mut cache = HydrologyCache::new(2);
        let _ = cache.get_or_build_with([0, 0], 28, 1, synthetic_terrain);
        let _ = cache.get_or_build_with([1, 0], 28, 1, synthetic_terrain);
        assert_eq!(cache.len(), 2);
        let _ = cache.get([0, 0]);
        let _ = cache.get_or_build_with([2, 0], 28, 1, synthetic_terrain);
        assert_eq!(cache.len(), 2);
        assert!(cache.get([0, 0]).is_some());
        assert!(cache.get([1, 0]).is_none());
        assert_eq!(hydrology_region_coord(-1, 512), [-1, 1]);
    }
}
