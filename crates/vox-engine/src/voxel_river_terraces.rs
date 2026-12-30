use std::sync::Arc;

use crate::job_system::{JobPriority, JobSystem};
use crate::voxel_hydrology::{
    HYDRO_REGION_SIZE, HYDRO_TILE_RES, HYDRO_TILE_TEXELS, HYDRO_WATER_KIND_LAKE,
    HYDRO_WATER_KIND_OCEAN, HYDRO_WATER_KIND_RIVER, HydroTile, HydroTileSample,
};

const TEXEL_COLUMNS: i32 = HYDRO_REGION_SIZE / HYDRO_TILE_RES as i32;
const MIN_POOL_REACH: u32 = 2;
const MAX_POOL_REACH: u32 = 12;
const MAX_POOL_CUT: i32 = 2;
const MIN_POOL_TEXELS: usize = 10;
const MAX_POOL_DEPTH: i32 = 3;
const NO_POOL: u32 = u32::MAX;

struct RiverGrid {
    origin: [i32; 2],
    width: usize,
    depth: usize,
    samples: Vec<HydroTileSample>,
}

struct RiverPool {
    texels: Vec<u32>,
    level: i32,
}

#[cfg(test)]
pub(crate) fn terrace_river_beds(
    tiles: &[Arc<HydroTile>],
    sea_level: i32,
    sample_height: impl Fn(i32, i32) -> i32 + Sync,
) -> Vec<Arc<HydroTile>> {
    terrace_river_beds_with_jobs(tiles, sea_level, sample_height, None)
}

pub(crate) fn terrace_river_beds_with_jobs(
    tiles: &[Arc<HydroTile>],
    sea_level: i32,
    sample_height: impl Fn(i32, i32) -> i32 + Sync,
    job_system: Option<&JobSystem>,
) -> Vec<Arc<HydroTile>> {
    let _zone = vox_tracy::zone_span("river_terraces");
    let Some(mut grid) = RiverGrid::from_tiles(tiles) else {
        return Vec::new();
    };
    grid.dry_border();
    let containment_levels = grid.containment_levels(sea_level, &sample_height, job_system);
    let pools = grid.split_into_pools(&containment_levels);
    grid.carve_pools(&pools, sea_level);
    tiles
        .iter()
        .map(|tile| Arc::new(grid.extract_tile(tile)))
        .collect()
}

impl RiverGrid {
    fn from_tiles(tiles: &[Arc<HydroTile>]) -> Option<Self> {
        let axis_bounds = |axis: usize| {
            let coords = tiles.iter().map(|tile| tile.region_coord[axis]);
            Some((coords.clone().min()?, coords.max()? + 1))
        };
        let (min_x, max_x) = axis_bounds(0)?;
        let (min_z, max_z) = axis_bounds(1)?;
        let width = (max_x - min_x) as usize * HYDRO_TILE_RES;
        let depth = (max_z - min_z) as usize * HYDRO_TILE_RES;
        let mut grid = Self {
            origin: [min_x, min_z],
            width,
            depth,
            samples: vec![HydroTileSample::default(); width * depth],
        };
        for tile in tiles {
            let start = grid.tile_start(tile.region_coord);
            for row in 0..HYDRO_TILE_RES {
                let target = start + row * width;
                let source = row * HYDRO_TILE_RES;
                grid.samples[target..target + HYDRO_TILE_RES]
                    .copy_from_slice(&tile.samples[source..source + HYDRO_TILE_RES]);
            }
        }
        Some(grid)
    }

    fn tile_start(&self, region_coord: [i32; 2]) -> usize {
        let start_x = (region_coord[0] - self.origin[0]) as usize * HYDRO_TILE_RES;
        let start_z = (region_coord[1] - self.origin[1]) as usize * HYDRO_TILE_RES;
        start_x + start_z * self.width
    }

    fn extract_tile(&self, tile: &HydroTile) -> HydroTile {
        let start = self.tile_start(tile.region_coord);
        let mut samples = Box::new([HydroTileSample::default(); HYDRO_TILE_TEXELS]);
        for row in 0..HYDRO_TILE_RES {
            let source = start + row * self.width;
            let target = row * HYDRO_TILE_RES;
            samples[target..target + HYDRO_TILE_RES]
                .copy_from_slice(&self.samples[source..source + HYDRO_TILE_RES]);
        }
        HydroTile {
            region_coord: tile.region_coord,
            samples,
            springs: tile.springs.clone(),
            revision: tile.revision,
        }
    }

    fn dry_border(&mut self) {
        for index in 0..self.samples.len() {
            let texel_x = index % self.width;
            let texel_z = index / self.width;
            let is_border = texel_x == 0
                || texel_z == 0
                || texel_x + 1 == self.width
                || texel_z + 1 == self.depth;
            if is_border && self.samples[index].water_kind() != HYDRO_WATER_KIND_OCEAN {
                self.samples[index] = HydroTileSample {
                    river_bed_y: self.samples[index].river_bed_y,
                    ..HydroTileSample::default()
                };
            }
        }
    }

    fn is_river(&self, index: usize) -> bool {
        self.samples[index].water_kind() == HYDRO_WATER_KIND_RIVER
    }

    fn surrounding(&self, index: usize) -> impl Iterator<Item = usize> + use<> {
        let texel_x = (index % self.width) as i32;
        let texel_z = (index / self.width) as i32;
        let (width, depth) = (self.width as i32, self.depth as i32);
        (-1..=1).flat_map(move |offset_z| {
            (-1..=1).filter_map(move |offset_x| {
                let neighbor_x = texel_x + offset_x;
                let neighbor_z = texel_z + offset_z;
                let is_inside =
                    (0..width).contains(&neighbor_x) && (0..depth).contains(&neighbor_z);
                (is_inside && (offset_x, offset_z) != (0, 0))
                    .then(|| (neighbor_x + neighbor_z * width) as usize)
            })
        })
    }

    fn containment_levels(
        &self,
        sea_level: i32,
        sample_height: &(impl Fn(i32, i32) -> i32 + Sync),
        job_system: Option<&JobSystem>,
    ) -> Vec<i32> {
        let mut is_needed = vec![false; self.samples.len()];
        for index in (0..self.samples.len()).filter(|&index| self.is_river(index)) {
            is_needed[index] = true;
            for neighbor in self.surrounding(index) {
                is_needed[neighbor] = true;
            }
        }
        let needed: Vec<usize> = (0..is_needed.len())
            .filter(|&index| is_needed[index])
            .collect();
        let mut lowest_ground = vec![i32::MAX; self.samples.len()];
        if let Some(job_system) = job_system {
            let batch_size = needed
                .len()
                .div_ceil(job_system.worker_count() * 2)
                .max(1);
            let measured = job_system.parallel_map(
                JobPriority::Background,
                &needed,
                batch_size,
                |&index| (index, self.lowest_ground(index, sample_height)),
            );
            for (index, ground) in measured {
                lowest_ground[index] = ground;
            }
        } else {
            for &index in &needed {
                lowest_ground[index] = self.lowest_ground(index, sample_height);
            }
        }
        (0..self.samples.len())
            .map(|index| {
                if !self.is_river(index) {
                    return i32::MAX;
                }
                self.surrounding(index)
                    .filter(|&neighbor| {
                        self.samples[neighbor].water_kind() != HYDRO_WATER_KIND_OCEAN
                    })
                    .map(|neighbor| lowest_ground[neighbor])
                    .fold(lowest_ground[index], i32::min)
                    .max(sea_level)
            })
            .collect()
    }

    fn lowest_ground(&self, index: usize, sample_height: &impl Fn(i32, i32) -> i32) -> i32 {
        let start_x =
            self.origin[0] * HYDRO_REGION_SIZE + (index % self.width) as i32 * TEXEL_COLUMNS;
        let start_z =
            self.origin[1] * HYDRO_REGION_SIZE + (index / self.width) as i32 * TEXEL_COLUMNS;
        (0..TEXEL_COLUMNS * TEXEL_COLUMNS)
            .map(|column| {
                sample_height(
                    start_x + column % TEXEL_COLUMNS,
                    start_z + column / TEXEL_COLUMNS,
                )
            })
            .min()
            .unwrap_or(i32::MAX)
    }

    fn split_into_pools(&self, containment_levels: &[i32]) -> Vec<RiverPool> {
        let mut seeds: Vec<u32> = (0..self.samples.len() as u32)
            .filter(|&index| self.is_river(index as usize))
            .collect();
        seeds.sort_by_key(|&index| (-containment_levels[index as usize], index));
        let mut pool_of = vec![NO_POOL; self.samples.len()];
        let mut pools: Vec<RiverPool> = Vec::new();
        for seed in seeds {
            if pool_of[seed as usize] != NO_POOL {
                continue;
            }
            let pool = self.grow_pool(seed, pools.len() as u32, containment_levels, &mut pool_of);
            pools.push(pool);
        }
        self.merge_small_pools(&mut pools, &mut pool_of);
        pools
    }

    fn grow_pool(
        &self,
        seed: u32,
        pool_index: u32,
        containment_levels: &[i32],
        pool_of: &mut [u32],
    ) -> RiverPool {
        let seed_level = containment_levels[seed as usize];
        let mut level = seed_level;
        let mut texels = vec![seed];
        let mut reaches = vec![0u32];
        pool_of[seed as usize] = pool_index;
        let mut cursor = 0;
        while cursor < texels.len() {
            let index = texels[cursor] as usize;
            let reach = reaches[cursor] + 1;
            cursor += 1;
            for neighbor in self.surrounding(index) {
                let neighbor_level = containment_levels[neighbor];
                let is_within_pool = reach <= MIN_POOL_REACH
                    || (reach <= MAX_POOL_REACH && seed_level - neighbor_level <= MAX_POOL_CUT);
                if self.is_river(neighbor) && pool_of[neighbor] == NO_POOL && is_within_pool {
                    pool_of[neighbor] = pool_index;
                    level = level.min(neighbor_level);
                    texels.push(neighbor as u32);
                    reaches.push(reach);
                }
            }
        }
        RiverPool { texels, level }
    }

    fn merge_small_pools(&self, pools: &mut [RiverPool], pool_of: &mut [u32]) {
        for pool_index in 0..pools.len() {
            if pools[pool_index].texels.len() >= MIN_POOL_TEXELS {
                continue;
            }
            let level = pools[pool_index].level;
            let closest = pools[pool_index]
                .texels
                .iter()
                .flat_map(|&texel| self.surrounding(texel as usize))
                .map(|neighbor| pool_of[neighbor])
                .filter(|&other| other != NO_POOL && other != pool_index as u32)
                .min_by_key(|&other| ((pools[other as usize].level - level).abs(), other));
            let Some(target) = closest else {
                continue;
            };
            let texels = std::mem::take(&mut pools[pool_index].texels);
            for &texel in &texels {
                pool_of[texel as usize] = target;
            }
            let target_pool = &mut pools[target as usize];
            target_pool.level = target_pool.level.min(level);
            target_pool.texels.extend(texels);
        }
    }

    fn carve_pools(&mut self, pools: &[RiverPool], sea_level: i32) {
        let mut water_levels: Vec<i32> = self
            .samples
            .iter()
            .map(|sample| match sample.water_kind() {
                HYDRO_WATER_KIND_OCEAN => sea_level,
                HYDRO_WATER_KIND_LAKE => sample.water_surface_y as i32,
                _ => i32::MAX,
            })
            .collect();
        for pool in pools {
            for &texel in &pool.texels {
                water_levels[texel as usize] = pool.level;
            }
        }
        let lake_barriers: Vec<(usize, i32)> = (0..self.samples.len())
            .filter(|&index| self.is_river(index))
            .filter_map(|index| {
                self.surrounding(index)
                    .filter(|&neighbor| {
                        self.samples[neighbor].water_kind() == HYDRO_WATER_KIND_LAKE
                    })
                    .map(|neighbor| water_levels[neighbor])
                    .max()
                    .filter(|&lake_level| lake_level > water_levels[index])
                    .map(|lake_level| (index, lake_level))
            })
            .collect();
        for (index, lake_level) in lake_barriers {
            water_levels[index] = lake_level;
        }
        let is_sill: Vec<bool> = (0..self.samples.len())
            .map(|index| {
                water_levels[index] != i32::MAX
                    && self
                        .surrounding(index)
                        .any(|neighbor| water_levels[neighbor] < water_levels[index])
            })
            .collect();
        for (index, sample) in self.samples.iter_mut().enumerate() {
            let level = water_levels[index];
            match sample.water_kind() {
                HYDRO_WATER_KIND_RIVER => {
                    let water_depth = (sample.water_surface_y - sample.river_bed_y) as i32;
                    let depth = if is_sill[index] {
                        0
                    } else {
                        water_depth.clamp(1, MAX_POOL_DEPTH)
                    };
                    sample.river_bed_y = (level - 1 - depth).max(1) as i16;
                    sample.water_surface_y = (level + 1) as i16;
                }
                HYDRO_WATER_KIND_LAKE if is_sill[index] => {
                    sample.river_bed_y = (level - 1).max(1) as i16;
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_hydrology::build_hydro_tile_with_sampler;
    use crate::voxel_water_settlement::{GeneratedWater, settle_generated_water};

    const SEA_LEVEL: i32 = 32;

    fn sloped_valley(world_x: i32, world_z: i32) -> i32 {
        let valley = ((world_z as f32 * 0.02).sin().abs() * 10.0) as i32;
        (SEA_LEVEL + 38 - (world_x + 64) / 16 + valley).max(SEA_LEVEL - 12)
    }

    fn sloped_tiles() -> Vec<Arc<HydroTile>> {
        (0..2)
            .map(|region_x| {
                Arc::new(build_hydro_tile_with_sampler(
                    [region_x, 0],
                    SEA_LEVEL,
                    1,
                    1,
                    sloped_valley,
                ))
            })
            .collect()
    }

    fn wet_river_share(river_tiles: &[Arc<HydroTile>], water_tiles: &[Arc<HydroTile>]) -> f32 {
        let settled = settle_generated_water(water_tiles, SEA_LEVEL, sloped_valley);
        let water = GeneratedWater::from_tiles(&settled);
        let mut river_columns = 0;
        let mut wet_columns = 0;
        for tile in river_tiles {
            for column in 0..HYDRO_REGION_SIZE * HYDRO_REGION_SIZE {
                let world_x = tile.region_coord[0] * HYDRO_REGION_SIZE + column % HYDRO_REGION_SIZE;
                let world_z = tile.region_coord[1] * HYDRO_REGION_SIZE + column / HYDRO_REGION_SIZE;
                if tile.sample_at(world_x, world_z).water_kind() == HYDRO_WATER_KIND_RIVER {
                    river_columns += 1;
                    let settled_column = water.column_at(world_x, world_z).unwrap();
                    wet_columns += i32::from(settled_column.surface_level > 0);
                }
            }
        }
        assert!(river_columns > 1000);
        wet_columns as f32 / river_columns as f32
    }

    #[test]
    fn terraced_rivers_hold_water_on_slopes() {
        let tiles = sloped_tiles();
        let terraced = terrace_river_beds(&tiles, SEA_LEVEL, sloped_valley);
        let share_before = wet_river_share(&tiles, &tiles);
        let share_after = wet_river_share(&tiles, &terraced);
        assert!(
            share_after > 0.6 && share_after > share_before * 2.0,
            "{share_before} -> {share_after}"
        );
    }

    #[test]
    fn deep_river_texels_never_touch_a_lower_pool() {
        let terraced = terrace_river_beds(&sloped_tiles(), SEA_LEVEL, sloped_valley);
        let grid = RiverGrid::from_tiles(&terraced).unwrap();
        let level_of = |index: usize| match grid.samples[index].water_kind() {
            HYDRO_WATER_KIND_RIVER => Some(grid.samples[index].water_surface_y as i32 - 1),
            HYDRO_WATER_KIND_OCEAN => Some(SEA_LEVEL),
            _ => None,
        };
        let mut sill_texels = 0;
        for index in (0..grid.samples.len()).filter(|&index| grid.is_river(index)) {
            let level = level_of(index).unwrap();
            if grid.samples[index].river_bed_y as i32 == level - 1 {
                sill_texels += 1;
                continue;
            }
            assert!(
                grid.surrounding(index)
                    .filter_map(level_of)
                    .all(|neighbor_level| neighbor_level >= level)
            );
        }
        assert!(sill_texels > 0);
    }

    #[test]
    fn terraces_only_change_rivers_and_lake_rims() {
        let tiles = sloped_tiles();
        let terraced = terrace_river_beds(&tiles, SEA_LEVEL, sloped_valley);
        for (before, after) in tiles.iter().zip(&terraced) {
            assert_eq!(before.region_coord, after.region_coord);
            for (index, (old_sample, new_sample)) in
                before.samples.iter().zip(after.samples.iter()).enumerate()
            {
                let texel_x =
                    before.region_coord[0] as usize * HYDRO_TILE_RES + index % HYDRO_TILE_RES;
                let texel_z = index / HYDRO_TILE_RES;
                let is_border = texel_x == 0
                    || texel_x + 1 == 2 * HYDRO_TILE_RES
                    || texel_z == 0
                    || texel_z + 1 == HYDRO_TILE_RES;
                if is_border {
                    assert!(new_sample.water_kind() <= HYDRO_WATER_KIND_OCEAN);
                    continue;
                }
                assert_eq!(old_sample.water_kind(), new_sample.water_kind());
                match old_sample.water_kind() {
                    HYDRO_WATER_KIND_RIVER => {}
                    HYDRO_WATER_KIND_LAKE => {
                        assert_eq!(old_sample.water_surface_y, new_sample.water_surface_y);
                    }
                    _ => assert_eq!(old_sample, new_sample),
                }
            }
        }
    }
}
