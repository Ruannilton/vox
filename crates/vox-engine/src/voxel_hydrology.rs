use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use vox_vpack::{
    BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, CompiledNoiseGraphs,
    worldgen_column_topographic_cpu,
};

use crate::voxel_engine::floor_div_i32;

pub const HYDRO_REGION_SIZE: i32 = 512;
pub const HYDRO_MACRO_STEP: i32 = 8;
pub const HYDRO_INTERIOR_CELLS: usize = 65;
pub const HYDRO_HALO_CELLS: usize = 16;
pub const HYDRO_GRID_DIM: usize = HYDRO_INTERIOR_CELLS + 2 * HYDRO_HALO_CELLS;
pub const HYDRO_TILE_RES: usize = 128;
pub const HYDRO_TILE_TEXELS: usize = HYDRO_TILE_RES * HYDRO_TILE_RES;
pub const HYDRO_CACHE_DEFAULT_CAPACITY: usize = 16;
pub const HYDRO_MIN_LAKE_CELLS: usize = 3;
pub const HYDRO_SPRING_AREA_THRESHOLD: u32 = 28;
pub const HYDRO_DEFAULT_SPRING_DISCHARGE: u16 = 256;

pub const HYDRO_WATER_KIND_DRY: u8 = 0;
pub const HYDRO_WATER_KIND_OCEAN: u8 = 1;
pub const HYDRO_WATER_KIND_LAKE: u8 = 2;
pub const HYDRO_WATER_KIND_RIVER: u8 = 3;

const D8_OFFSETS: [(isize, isize); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

const CARDINAL_OFFSETS: [(isize, isize); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct HydroTileSample {
    pub river_bed_y: i16,
    pub water_surface_y: i16,
    pub flow_dir_x: i8,
    pub flow_dir_z: i8,
    // bits 0..2 = water_kind | bits 2..8 = bank_factor
    pub water_kind_and_bank: u8,
    pub fluid_id: u8,
}

const _: () = assert!(std::mem::size_of::<HydroTileSample>() == 8);

impl HydroTileSample {
    pub fn water_kind(self) -> u8 {
        self.water_kind_and_bank & 0x03
    }

    pub fn bank_factor(self) -> u8 {
        (self.water_kind_and_bank >> 2) & 0x3F
    }
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpringSource {
    pub world_x: i32,
    pub world_z: i32,
    pub head_y: i32,
    pub discharge_per_tick: u16,
    pub fluid_id: u8,
}

#[derive(Clone, Debug)]
pub struct HydroTile {
    pub region_coord: [i32; 2],
    pub samples: Box<[HydroTileSample; HYDRO_TILE_TEXELS]>,
    pub springs: Vec<SpringSource>,
    pub revision: u64,
}

impl HydroTile {
    pub fn sample_at(&self, world_x: i32, world_z: i32) -> HydroTileSample {
        let local_x = (world_x - self.region_coord[0] * HYDRO_REGION_SIZE)
            .clamp(0, HYDRO_REGION_SIZE - 1) as usize;
        let local_z = (world_z - self.region_coord[1] * HYDRO_REGION_SIZE)
            .clamp(0, HYDRO_REGION_SIZE - 1) as usize;
        let texel_x = (local_x * HYDRO_TILE_RES) / (HYDRO_REGION_SIZE as usize);
        let texel_z = (local_z * HYDRO_TILE_RES) / (HYDRO_REGION_SIZE as usize);
        self.samples[texel_x + texel_z * HYDRO_TILE_RES]
    }
}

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

pub(crate) fn sample_generated_water(
    world_x: i32,
    world_z: i32,
    mut sample_tile: impl FnMut(i32, i32) -> Option<HydroTileSample>,
) -> Option<(i32, i32, u8, u8, bool)> {
    if let Some(exact) = sample_tile(world_x, world_z) {
        let kind = exact.water_kind();
        if kind != HYDRO_WATER_KIND_DRY {
            return Some((
                exact.water_surface_y as i32,
                exact.river_bed_y as i32,
                kind,
                exact.fluid_id.max(1),
                true,
            ));
        }
    }
    let mut wet_weight = 0.0f32;
    let mut best_weight = 0.0f32;
    let mut best_sample = None;
    for (sample_x, sample_z, weight) in bilinear_tile_samples(world_x, world_z) {
        let Some(sample) = sample_tile(sample_x, sample_z) else {
            continue;
        };
        let kind = sample.water_kind();
        if kind == HYDRO_WATER_KIND_DRY {
            continue;
        }
        wet_weight += weight;
        if weight > best_weight {
            best_weight = weight;
            best_sample = Some((
                sample.water_surface_y as i32,
                sample.river_bed_y as i32,
                kind,
                sample.fluid_id.max(1),
                false,
            ));
        }
    }
    if wet_weight >= 0.55 {
        best_sample
    } else {
        None
    }
}

pub(crate) fn carve_generated_height(
    world_x: i32,
    world_z: i32,
    column_height: i32,
    mut sample_tile: impl FnMut(i32, i32) -> Option<HydroTileSample>,
) -> i32 {
    let mut carve_weight = 0.0f32;
    let mut weighted_bed = 0.0f32;
    for (sample_x, sample_z, weight) in bilinear_tile_samples(world_x, world_z) {
        if let Some(sample) = sample_tile(sample_x, sample_z)
            && matches!(
                sample.water_kind(),
                HYDRO_WATER_KIND_LAKE | HYDRO_WATER_KIND_RIVER
            )
        {
            carve_weight += weight;
            weighted_bed += weight * sample.river_bed_y as f32;
        }
    }
    if carve_weight <= 0.05 {
        return column_height;
    }
    let average_bed = weighted_bed / carve_weight;
    let ramp = ((carve_weight - 0.05) / 0.75).clamp(0.0, 1.0);
    let blend = ramp * ramp * (3.0 - 2.0 * ramp);
    let original = column_height as f32;
    let carved = original + (original.min(average_bed) - original) * blend;
    (carved.round_ties_even() as i32).max(1)
}

pub fn hydrology_region_coord(world_x: i32, world_z: i32) -> [i32; 2] {
    [
        floor_div_i32(world_x, HYDRO_REGION_SIZE),
        floor_div_i32(world_z, HYDRO_REGION_SIZE),
    ]
}

pub fn hydrology_slot_hash(region_x: i32, region_z: i32, slot_mask: u32) -> usize {
    let hx = (region_x as u32).wrapping_mul(0x9E37_79B9);
    let hz = (region_z as u32).wrapping_mul(0x85EB_CA6B);
    ((hx ^ hz) & slot_mask) as usize
}

pub fn build_hydro_tile_with_sampler<F>(
    region_coord: [i32; 2],
    sea_level: i32,
    water_fluid_id: u8,
    revision: u64,
    sampler: F,
) -> HydroTile
where
    F: Fn(i32, i32) -> i32,
{
    let origin_x = region_coord[0] * HYDRO_REGION_SIZE;
    let origin_z = region_coord[1] * HYDRO_REGION_SIZE;

    let cell_count = HYDRO_GRID_DIM * HYDRO_GRID_DIM;
    let mut heights = vec![0i32; cell_count];
    for gx in 0..HYDRO_GRID_DIM {
        let world_x = origin_x + (gx as i32 - HYDRO_HALO_CELLS as i32) * HYDRO_MACRO_STEP;
        for gz in 0..HYDRO_GRID_DIM {
            let world_z = origin_z + (gz as i32 - HYDRO_HALO_CELLS as i32) * HYDRO_MACRO_STEP;
            heights[grid_index(gx, gz)] = sampler(world_x, world_z);
        }
    }

    seed_inland_lake_bowls(region_coord, &mut heights, sea_level);

    let (filled, drain_parent, visit_order) = priority_flood(&heights, sea_level);
    let lake_water_y = classify_lakes(&filled, &heights, sea_level);
    let (flow_dir, accumulation) =
        compute_d8_and_accumulation(&filled, &drain_parent, &visit_order, sea_level);

    let mut is_river = vec![false; cell_count];
    let mut inflow_count = vec![0u32; cell_count];
    for gx in HYDRO_HALO_CELLS..(HYDRO_HALO_CELLS + HYDRO_INTERIOR_CELLS) {
        for gz in HYDRO_HALO_CELLS..(HYDRO_HALO_CELLS + HYDRO_INTERIOR_CELLS) {
            let idx = grid_index(gx, gz);
            if filled[idx] >= sea_level
                && filled[idx] < sea_level + 42
                && accumulation[idx] >= HYDRO_SPRING_AREA_THRESHOLD
                && lake_water_y[idx] == i32::MIN
            {
                is_river[idx] = true;
            }
        }
    }
    for idx in 0..cell_count {
        if !is_river[idx] {
            continue;
        }
        if let Some(target_idx) = flow_dir[idx]
            && is_river[target_idx]
        {
            inflow_count[target_idx] += 1;
        }
    }

    let mut springs = Vec::new();
    for gx in HYDRO_HALO_CELLS..(HYDRO_HALO_CELLS + HYDRO_INTERIOR_CELLS) {
        for gz in HYDRO_HALO_CELLS..(HYDRO_HALO_CELLS + HYDRO_INTERIOR_CELLS) {
            let idx = grid_index(gx, gz);
            if is_river[idx] && inflow_count[idx] == 0 {
                let world_x = origin_x + (gx as i32 - HYDRO_HALO_CELLS as i32) * HYDRO_MACRO_STEP;
                let world_z = origin_z + (gz as i32 - HYDRO_HALO_CELLS as i32) * HYDRO_MACRO_STEP;
                springs.push(SpringSource {
                    world_x,
                    world_z,
                    head_y: filled[idx],
                    discharge_per_tick: HYDRO_DEFAULT_SPRING_DISCHARGE,
                    fluid_id: water_fluid_id,
                });
            }
        }
    }

    let mut samples = Box::new([HydroTileSample::default(); HYDRO_TILE_TEXELS]);
    for tz in 0..HYDRO_TILE_RES {
        let gz = HYDRO_HALO_CELLS + (tz * (HYDRO_INTERIOR_CELLS - 1)) / (HYDRO_TILE_RES - 1);
        for tx in 0..HYDRO_TILE_RES {
            let gx = HYDRO_HALO_CELLS + (tx * (HYDRO_INTERIOR_CELLS - 1)) / (HYDRO_TILE_RES - 1);
            let idx = grid_index(gx, gz);
            let height = heights[idx];
            let filled_height = filled[idx];
            let sample = if height < sea_level {
                HydroTileSample {
                    river_bed_y: height.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    water_surface_y: sea_level.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    flow_dir_x: 0,
                    flow_dir_z: 0,
                    water_kind_and_bank: HYDRO_WATER_KIND_OCEAN,
                    fluid_id: water_fluid_id,
                }
            } else if lake_water_y[idx] != i32::MIN {
                let carved_bed_y = height.min(lake_water_y[idx] - 3).max(1);
                HydroTileSample {
                    river_bed_y: carved_bed_y.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    water_surface_y: lake_water_y[idx].clamp(i16::MIN as i32, i16::MAX as i32)
                        as i16,
                    flow_dir_x: 0,
                    flow_dir_z: 0,
                    water_kind_and_bank: HYDRO_WATER_KIND_LAKE,
                    fluid_id: water_fluid_id,
                }
            } else if is_river[idx] {
                let (_width, depth) = leopold_maddock_width_depth(accumulation[idx]);
                let bed_y = (filled_height - depth).max(1);
                let (fdx, fdz) = if let Some(target_idx) = flow_dir[idx] {
                    let tx_g = (target_idx / HYDRO_GRID_DIM) as i32;
                    let tz_g = (target_idx % HYDRO_GRID_DIM) as i32;
                    (
                        ((tx_g - gx as i32) * 100).clamp(-127, 127) as i8,
                        ((tz_g - gz as i32) * 100).clamp(-127, 127) as i8,
                    )
                } else {
                    (0, 0)
                };
                HydroTileSample {
                    river_bed_y: bed_y.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    water_surface_y: filled_height.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    flow_dir_x: fdx,
                    flow_dir_z: fdz,
                    water_kind_and_bank: HYDRO_WATER_KIND_RIVER,
                    fluid_id: water_fluid_id,
                }
            } else {
                HydroTileSample {
                    river_bed_y: height.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    water_surface_y: 0,
                    flow_dir_x: 0,
                    flow_dir_z: 0,
                    water_kind_and_bank: HYDRO_WATER_KIND_DRY,
                    fluid_id: 0,
                }
            };
            samples[tx + tz * HYDRO_TILE_RES] = sample;
        }
    }

    stamp_river_segments(
        &filled,
        &flow_dir,
        &accumulation,
        &is_river,
        water_fluid_id,
        &mut samples,
    );

    HydroTile {
        region_coord,
        samples,
        springs,
        revision,
    }
}

fn bilinear_tile_samples(world_x: i32, world_z: i32) -> [(i32, i32, f32); 4] {
    let tile_x = (world_x as f32 + 0.5) * 0.25 - 0.5;
    let tile_z = (world_z as f32 + 0.5) * 0.25 - 0.5;
    let base_x = tile_x.floor();
    let base_z = tile_z.floor();
    let blend_x = tile_x - base_x;
    let blend_z = tile_z - base_z;
    let sample_x = base_x as i32 * 4 + 2;
    let sample_z = base_z as i32 * 4 + 2;
    [
        (sample_x, sample_z, (1.0 - blend_x) * (1.0 - blend_z)),
        (sample_x + 4, sample_z, blend_x * (1.0 - blend_z)),
        (sample_x, sample_z + 4, (1.0 - blend_x) * blend_z),
        (sample_x + 4, sample_z + 4, blend_x * blend_z),
    ]
}

fn seed_inland_lake_bowls(region_coord: [i32; 2], heights: &mut [i32], sea_level: i32) {
    let block_size = 20usize;
    let margin = 2usize;
    let interior_end = HYDRO_HALO_CELLS + HYDRO_INTERIOR_CELLS;
    let region_hash_base = (region_coord[0] as u32)
        .wrapping_mul(0x9E37_79B9)
        ^ (region_coord[1] as u32).wrapping_mul(0x85EB_CA6B);

    let mut block_x = HYDRO_HALO_CELLS + margin;
    while block_x + margin < interior_end {
        let mut block_z = HYDRO_HALO_CELLS + margin;
        while block_z + margin < interior_end {
            let mut block_hash = region_hash_base
                ^ (block_x as u32).wrapping_mul(0xC2B2_AE35)
                ^ (block_z as u32).wrapping_mul(0x27D4_EB2F);
            block_hash ^= block_hash >> 15;
            block_hash = block_hash.wrapping_mul(0x2C1B_3C6D);
            block_hash ^= block_hash >> 12;

            let center_x = (block_x + (block_hash as usize % (block_size.saturating_sub(4).max(1))))
                .min(interior_end - margin - 1);
            let center_z = (block_z
                + ((block_hash >> 8) as usize % (block_size.saturating_sub(4).max(1))))
                .min(interior_end - margin - 1);
            let center_height = heights[grid_index(center_x, center_z)];
            let max_neighbor_diff = CARDINAL_OFFSETS
                .iter()
                .map(|&(dx, dz)| {
                    let nx = (center_x as isize + dx) as usize;
                    let nz = (center_z as isize + dz) as usize;
                    (heights[grid_index(nx, nz)] - center_height).abs()
                })
                .max()
                .unwrap_or(0);

            if center_height > sea_level + 3
                && center_height < sea_level + 34
                && max_neighbor_diff <= 2
            {
                let radius = 1isize + ((block_hash >> 16) & 1) as isize;
                let max_depth = 3 + ((block_hash >> 17) % 3) as i32;
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        let distance_squared = dx * dx + dz * dz;
                        if distance_squared > radius * radius + 1 {
                            continue;
                        }
                        let gx = center_x as isize + dx;
                        let gz = center_z as isize + dz;
                        if gx < 1
                            || gz < 1
                            || gx >= (HYDRO_GRID_DIM - 1) as isize
                            || gz >= (HYDRO_GRID_DIM - 1) as isize
                        {
                            continue;
                        }
                        let idx = grid_index(gx as usize, gz as usize);
                        let depth = if distance_squared == 0 {
                            max_depth
                        } else {
                            (max_depth - 2).max(2)
                        };
                        heights[idx] = (heights[idx] - depth).max(sea_level + 1);
                    }
                }
            }

            block_z += block_size;
        }
        block_x += block_size;
    }
}

fn stamp_river_segments(
    filled: &[i32],
    flow_dir: &[Option<usize>],
    accumulation: &[u32],
    is_river: &[bool],
    water_fluid_id: u8,
    samples: &mut [HydroTileSample; HYDRO_TILE_TEXELS],
) {
    let interior_span = (HYDRO_INTERIOR_CELLS - 1) as f32;
    let tile_span = (HYDRO_TILE_RES - 1) as f32;
    for gx in HYDRO_HALO_CELLS..(HYDRO_HALO_CELLS + HYDRO_INTERIOR_CELLS) {
        for gz in HYDRO_HALO_CELLS..(HYDRO_HALO_CELLS + HYDRO_INTERIOR_CELLS) {
            let idx = grid_index(gx, gz);
            if !is_river[idx] {
                continue;
            }
            let Some(target_idx) = flow_dir[idx] else {
                continue;
            };
            let target_gx = target_idx / HYDRO_GRID_DIM;
            let target_gz = target_idx % HYDRO_GRID_DIM;
            let start_tx = ((gx - HYDRO_HALO_CELLS) as f32 * tile_span) / interior_span;
            let start_tz = ((gz - HYDRO_HALO_CELLS) as f32 * tile_span) / interior_span;
            let end_tx = ((target_gx as isize - HYDRO_HALO_CELLS as isize) as f32 * tile_span)
                / interior_span;
            let end_tz = ((target_gz as isize - HYDRO_HALO_CELLS as isize) as f32 * tile_span)
                / interior_span;

            let delta_tx = end_tx - start_tx;
            let delta_tz = end_tz - start_tz;
            let length = (delta_tx * delta_tx + delta_tz * delta_tz).sqrt().max(1.0);
            let dir_x = ((delta_tx / length) * 100.0).clamp(-127.0, 127.0) as i8;
            let dir_z = ((delta_tz / length) * 100.0).clamp(-127.0, 127.0) as i8;

            let (_width, base_depth) = leopold_maddock_width_depth(accumulation[idx]);
            let radius = if accumulation[idx] >= 90 { 2 } else { 1 };
            let carved_depth = base_depth.clamp(2, 4);
            let start_surface_y = filled[idx];
            let end_surface_y = filled[target_idx].min(start_surface_y);
            let steps = (length.ceil() as usize).max(1);

            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                let center_x = (start_tx + delta_tx * t).round() as isize;
                let center_z = (start_tz + delta_tz * t).round() as isize;
                let surface_y = (start_surface_y as f32
                    + (end_surface_y - start_surface_y) as f32 * t)
                    .round() as i32;
                for ox in -radius..=radius {
                    for oz in -radius..=radius {
                        let tx = center_x + ox as isize;
                        let tz = center_z + oz as isize;
                        if tx < 0
                            || tz < 0
                            || tx >= HYDRO_TILE_RES as isize
                            || tz >= HYDRO_TILE_RES as isize
                        {
                            continue;
                        }
                        let dist_sq = (ox * ox + oz * oz) as f32;
                        let max_dist_sq = (radius * radius) as f32 + 0.5;
                        if dist_sq > max_dist_sq {
                            continue;
                        }
                        let profile = 1.0 - (dist_sq / max_dist_sq);
                        let local_depth = ((carved_depth as f32) * profile).round().max(1.0) as i32;
                        let bed_y = (surface_y - local_depth).max(1);
                        let sample_index = tx as usize + tz as usize * HYDRO_TILE_RES;
                        let existing = samples[sample_index];
                        if existing.water_kind() == HYDRO_WATER_KIND_OCEAN {
                            continue;
                        }
                        let bank_factor = (((1.0 - profile) * 63.0).round() as u8).min(63);
                        samples[sample_index] = HydroTileSample {
                            river_bed_y: bed_y.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                            water_surface_y: surface_y.clamp(i16::MIN as i32, i16::MAX as i32)
                                as i16,
                            flow_dir_x: dir_x,
                            flow_dir_z: dir_z,
                            water_kind_and_bank: HYDRO_WATER_KIND_RIVER | (bank_factor << 2),
                            fluid_id: water_fluid_id,
                        };
                    }
                }
            }
        }
    }
}

fn grid_index(gx: usize, gz: usize) -> usize {
    gx * HYDRO_GRID_DIM + gz
}

fn priority_flood(heights: &[i32], sea_level: i32) -> (Vec<i32>, Vec<Option<usize>>, Vec<u32>) {
    let cell_count = HYDRO_GRID_DIM * HYDRO_GRID_DIM;
    let mut filled = heights.to_vec();
    let mut visited = vec![false; cell_count];
    let mut drain_parent = vec![None; cell_count];
    let mut visit_order = vec![0u32; cell_count];
    let mut order_counter = 0u32;
    let mut heap = BinaryHeap::new();

    for gx in 0..HYDRO_GRID_DIM {
        for gz in 0..HYDRO_GRID_DIM {
            let is_edge = gx == 0 || gz == 0 || gx == HYDRO_GRID_DIM - 1 || gz == HYDRO_GRID_DIM - 1;
            let idx = grid_index(gx, gz);
            if is_edge || heights[idx] < sea_level {
                visited[idx] = true;
                heap.push(Reverse((heights[idx], gx, gz)));
            }
        }
    }

    while let Some(Reverse((current_height, gx, gz))) = heap.pop() {
        let cidx = grid_index(gx, gz);
        visit_order[cidx] = order_counter;
        order_counter += 1;
        for (dx, dz) in D8_OFFSETS {
            let nx = gx as isize + dx;
            let nz = gz as isize + dz;
            if nx < 0 || nz < 0 || nx >= HYDRO_GRID_DIM as isize || nz >= HYDRO_GRID_DIM as isize {
                continue;
            }
            let nux = nx as usize;
            let nuz = nz as usize;
            let nidx = grid_index(nux, nuz);
            if visited[nidx] {
                continue;
            }
            visited[nidx] = true;
            drain_parent[nidx] = Some(cidx);
            let neighbor_height = heights[nidx];
            filled[nidx] = neighbor_height.max(current_height);
            heap.push(Reverse((filled[nidx], nux, nuz)));
        }
    }
    (filled, drain_parent, visit_order)
}

fn classify_lakes(filled: &[i32], heights: &[i32], sea_level: i32) -> Vec<i32> {
    let cell_count = HYDRO_GRID_DIM * HYDRO_GRID_DIM;
    let mut lake_water_y = vec![i32::MIN; cell_count];
    let mut visited = vec![false; cell_count];
    let mut stack = Vec::new();
    let mut component = Vec::new();

    for gx in 1..(HYDRO_GRID_DIM - 1) {
        for gz in 1..(HYDRO_GRID_DIM - 1) {
            let start = grid_index(gx, gz);
            if visited[start] || filled[start] <= heights[start] || filled[start] < sea_level {
                continue;
            }
            let target_y = filled[start];
            visited[start] = true;
            stack.push((gx, gz));
            component.clear();

            while let Some((cx, cz)) = stack.pop() {
                let cidx = grid_index(cx, cz);
                component.push(cidx);
                for (dx, dz) in D8_OFFSETS {
                    let nx = cx as isize + dx;
                    let nz = cz as isize + dz;
                    if nx < 0
                        || nz < 0
                        || nx >= HYDRO_GRID_DIM as isize
                        || nz >= HYDRO_GRID_DIM as isize
                    {
                        continue;
                    }
                    let nux = nx as usize;
                    let nuz = nz as usize;
                    let nidx = grid_index(nux, nuz);
                    if visited[nidx] || filled[nidx] != target_y || filled[nidx] <= heights[nidx] {
                        continue;
                    }
                    visited[nidx] = true;
                    stack.push((nux, nuz));
                }
            }

            if component.len() >= HYDRO_MIN_LAKE_CELLS {
                for &idx in &component {
                    lake_water_y[idx] = target_y;
                }
            }
        }
    }
    lake_water_y
}

fn compute_d8_and_accumulation(
    filled: &[i32],
    drain_parent: &[Option<usize>],
    visit_order: &[u32],
    sea_level: i32,
) -> (Vec<Option<usize>>, Vec<u32>) {
    let cell_count = HYDRO_GRID_DIM * HYDRO_GRID_DIM;
    let mut flow_dir = vec![None; cell_count];
    let mut order = Vec::with_capacity(cell_count);

    for gx in 0..HYDRO_GRID_DIM {
        for gz in 0..HYDRO_GRID_DIM {
            let idx = grid_index(gx, gz);
            order.push((filled[idx], idx));
            let is_edge = gx == 0 || gz == 0 || gx == HYDRO_GRID_DIM - 1 || gz == HYDRO_GRID_DIM - 1;
            if is_edge || filled[idx] < sea_level {
                continue;
            }
            let mut best_drop = 0;
            let mut best_target = drain_parent[idx];
            for (dx, dz) in D8_OFFSETS {
                let nx = (gx as isize + dx) as usize;
                let nz = (gz as isize + dz) as usize;
                let nidx = grid_index(nx, nz);
                let distance_weight = if dx == 0 || dz == 0 { 10 } else { 7 };
                let drop = (filled[idx] - filled[nidx]) * distance_weight;
                if drop > best_drop {
                    best_drop = drop;
                    best_target = Some(nidx);
                }
            }
            flow_dir[idx] = best_target;
        }
    }

    order.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| visit_order[b.1].cmp(&visit_order[a.1])));
    let mut accumulation = vec![1u32; cell_count];
    for (_, idx) in order {
        if let Some(target_idx) = flow_dir[idx] {
            accumulation[target_idx] = accumulation[target_idx].saturating_add(accumulation[idx]);
        }
    }
    (flow_dir, accumulation)
}

fn leopold_maddock_width_depth(area: u32) -> (i32, i32) {
    let area_f = area as f32;
    let width = (3.0 + 0.55 * area_f.powf(0.4)).round().clamp(3.0, 18.0) as i32;
    let depth = (2.0 + 0.25 * area_f.powf(0.3)).round().clamp(2.0, 7.0) as i32;
    (width, depth)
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
    fn hydro_tile_is_deterministic_and_has_flat_lakes_and_ocean() {
        let tile_a = build_hydro_tile_with_sampler([0, 0], 28, 1, 1, synthetic_terrain);
        let tile_b = build_hydro_tile_with_sampler([0, 0], 28, 1, 1, synthetic_terrain);
        assert_eq!(tile_a.samples.as_ref(), tile_b.samples.as_ref());
        assert!(!tile_a.springs.is_empty());

        let lake_count = tile_a
            .samples
            .iter()
            .filter(|s| s.water_kind() == HYDRO_WATER_KIND_LAKE)
            .count();
        let ocean_count = tile_a
            .samples
            .iter()
            .filter(|s| s.water_kind() == HYDRO_WATER_KIND_OCEAN)
            .count();
        let river_count = tile_a
            .samples
            .iter()
            .filter(|s| s.water_kind() == HYDRO_WATER_KIND_RIVER)
            .count();
        assert!(lake_count > 0);
        assert!(ocean_count > 0);
        assert!(river_count > 0);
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

    #[test]
    fn d8_has_zero_cycles_across_all_four_mirrored_orientations() {
        let cell_count = HYDRO_GRID_DIM * HYDRO_GRID_DIM;
        for (sx, sz) in [(1, 1), (-1, 1), (1, -1), (-1, -1)] {
            let mut heights = vec![0i32; cell_count];
            for gx in 0..HYDRO_GRID_DIM {
                let wx = (gx as i32 - HYDRO_HALO_CELLS as i32) * HYDRO_MACRO_STEP * sx;
                for gz in 0..HYDRO_GRID_DIM {
                    let wz = (gz as i32 - HYDRO_HALO_CELLS as i32) * HYDRO_MACRO_STEP * sz;
                    heights[grid_index(gx, gz)] = synthetic_terrain(wx, wz);
                }
            }
            let (filled, drain_parent, visit_order) = priority_flood(&heights, 28);
            let (flow_dir, _) =
                compute_d8_and_accumulation(&filled, &drain_parent, &visit_order, 28);
            let mut state = vec![0u8; cell_count];
            for start in 0..cell_count {
                let mut cur = start;
                let mut path = Vec::new();
                while state[cur] == 0 {
                    state[cur] = 1;
                    path.push(cur);
                    if let Some(next) = flow_dir[cur] {
                        assert_ne!(state[next], 1);
                        cur = next;
                    } else {
                        break;
                    }
                }
                for node in path {
                    state[node] = 2;
                }
            }
        }
    }
}
