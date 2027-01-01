use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::sync::Arc;

use crate::voxel_fluid::{FLUID_MASS_UNIT, hydrostatic_mass};
use crate::job_system::{JobPriority, JobSystem};
use crate::voxel_hydrology::{
    HYDRO_REGION_SIZE, HYDRO_WATER_KIND_OCEAN, HydroTile, HydroTileSample, carve_generated_height,
    hydrology_region_coord, sample_generated_water,
};
use crate::voxel_river_falls::{
    FlowField, RIVER_FALL_FILM_LEVELS, RiverFall, Spillway, find_river_falls, has_film_at,
};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};

pub(crate) const SETTLED_LEVELS_PER_VOXEL: i32 = 64;
const REGION_COLUMNS: usize = (HYDRO_REGION_SIZE * HYDRO_REGION_SIZE) as usize;
const SETTLEMENT_ROWS_PER_BAND: usize = 8;
const MIN_POOL_VOLUME: i64 = 2 * SETTLED_LEVELS_PER_VOXEL as i64;
const MIN_FILM_LEVELS: i32 = SETTLED_LEVELS_PER_VOXEL / 16;
const NO_COLUMN: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SettledColumn {
    pub(crate) terrain_top: i32,
    pub(crate) surface_level: i32,
    pub(crate) is_ocean: bool,
}

pub(crate) struct SettledWaterTile {
    pub(crate) region_coord: [i32; 2],
    pub(crate) terrain_tops: Box<[i16]>,
    // bits 0..14 = nível da superfície em 1/64 de voxel (0 = seco) | bit 15 = oceano
    pub(crate) surfaces: Box<[u16]>,
    pub(crate) river_falls: Box<[RiverFall]>,
}

#[derive(Clone, Default)]
pub(crate) struct GeneratedWater {
    tiles: Arc<HashMap<[i32; 2], Arc<SettledWaterTile>>>,
}

struct SettlementDomain {
    origin: [i32; 2],
    width: usize,
    depth: usize,
    terrain_tops: Vec<i32>,
    generated_volumes: Vec<i64>,
    surface_levels: Vec<i32>,
    is_ocean: Vec<bool>,
    is_channel: Vec<bool>,
    basin_of: Vec<u32>,
}

struct SettlementBand<'band> {
    start_row: usize,
    tops: &'band mut [i32],
    volumes: &'band mut [i64],
    oceans: &'band mut [bool],
    channels: &'band mut [bool],
}

struct DrainageMap {
    visit_order: Vec<u32>,
    downstream: Vec<u32>,
    spill_tops: Vec<i32>,
}

impl SettledWaterTile {
    pub(crate) fn column_at(&self, world_x: i32, world_z: i32) -> SettledColumn {
        let local_x = (world_x - self.region_coord[0] * HYDRO_REGION_SIZE) as usize;
        let local_z = (world_z - self.region_coord[1] * HYDRO_REGION_SIZE) as usize;
        let index = local_x + local_z * HYDRO_REGION_SIZE as usize;
        SettledColumn {
            terrain_top: self.terrain_tops[index] as i32,
            surface_level: (self.surfaces[index] & 0x7FFF) as i32,
            is_ocean: self.surfaces[index] & 0x8000 != 0,
        }
    }

    pub(crate) fn falling_water_depth(&self, world_x: i32, world_z: i32) -> f32 {
        if has_film_at(&self.river_falls, world_x, world_z) {
            RIVER_FALL_FILM_LEVELS as f32 / SETTLED_LEVELS_PER_VOXEL as f32
        } else {
            0.0
        }
    }
}

impl GeneratedWater {
    pub(crate) fn from_tiles<'tiles>(
        tiles: impl IntoIterator<Item = &'tiles Arc<SettledWaterTile>>,
    ) -> Self {
        Self {
            tiles: Arc::new(
                tiles
                    .into_iter()
                    .map(|tile| (tile.region_coord, Arc::clone(tile)))
                    .collect(),
            ),
        }
    }

    pub(crate) fn is_same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.tiles, &other.tiles)
    }

    pub(crate) fn tiles(&self) -> impl Iterator<Item = &Arc<SettledWaterTile>> {
        self.tiles.values()
    }

    pub(crate) fn tile(&self, region_coord: [i32; 2]) -> Option<&Arc<SettledWaterTile>> {
        self.tiles.get(&region_coord)
    }

    #[cfg(test)]
    pub(crate) fn uniform(region_coord: [i32; 2], terrain_top: i16, surface_y: u16) -> Self {
        let surface = surface_y * SETTLED_LEVELS_PER_VOXEL as u16;
        Self::from_tiles(&[Arc::new(SettledWaterTile {
            region_coord,
            terrain_tops: vec![terrain_top; REGION_COLUMNS].into_boxed_slice(),
            surfaces: vec![surface; REGION_COLUMNS].into_boxed_slice(),
            river_falls: Box::default(),
        })])
    }

    #[cfg(test)]
    pub(crate) fn with_river_falls(region_coord: [i32; 2], river_falls: Vec<RiverFall>) -> Self {
        Self::from_tiles(&[Arc::new(SettledWaterTile {
            region_coord,
            terrain_tops: vec![0; REGION_COLUMNS].into_boxed_slice(),
            surfaces: vec![0; REGION_COLUMNS].into_boxed_slice(),
            river_falls: river_falls.into_boxed_slice(),
        })])
    }

    pub(crate) fn column_at(&self, world_x: i32, world_z: i32) -> Option<SettledColumn> {
        self.region_tile(world_x, world_z)
            .map(|tile| tile.column_at(world_x, world_z))
    }

    pub(crate) fn region_tile(&self, world_x: i32, world_z: i32) -> Option<&SettledWaterTile> {
        self.tiles
            .get(&hydrology_region_coord(world_x, world_z))
            .map(Arc::as_ref)
    }

    pub(crate) fn terrain_solid_bits(&self, coord: ChunkCoordinate) -> Option<[u32; 1024]> {
        let origin = coord.map(|axis| axis * CHUNK_SIZE);
        let tile = self.region_tile(origin[0], origin[2])?;
        let mut solid_bits = [0u32; 1024];
        for local_x in 0..CHUNK_SIZE {
            for local_z in 0..CHUNK_SIZE {
                let column = tile.column_at(origin[0] + local_x, origin[2] + local_z);
                let solid_count = (column.terrain_top + 1 - origin[1]).clamp(0, CHUNK_SIZE) as u32;
                solid_bits[(local_z | (local_x << 5)) as usize] =
                    u32::MAX.checked_shr(32 - solid_count).unwrap_or(0);
            }
        }
        Some(solid_bits)
    }
}

impl SettledColumn {
    pub(crate) fn water_depth(&self, ground_y: i32) -> f32 {
        let floor_level = (ground_y + 1) * SETTLED_LEVELS_PER_VOXEL;
        (self.surface_level - floor_level).max(0) as f32 / SETTLED_LEVELS_PER_VOXEL as f32
    }

    pub(crate) fn mass_at(&self, world_y: i32) -> u16 {
        if world_y <= self.terrain_top {
            return 0;
        }
        let mass_above_floor = (self.surface_level - world_y * SETTLED_LEVELS_PER_VOXEL)
            * (FLUID_MASS_UNIT as i32 / SETTLED_LEVELS_PER_VOXEL);
        if mass_above_floor < FLUID_MASS_UNIT as i32 {
            mass_above_floor.max(0) as u16
        } else {
            hydrostatic_mass(mass_above_floor - FLUID_MASS_UNIT as i32) as u16
        }
    }
}

#[cfg(test)]
pub(crate) fn settle_generated_water(
    tiles: &[Arc<HydroTile>],
    sea_level: i32,
    sample_height: impl Fn(i32, i32) -> i32 + Sync,
) -> Vec<Arc<SettledWaterTile>> {
    settle_generated_water_with_jobs(
        tiles,
        sea_level,
        sample_height,
        None,
        SETTLEMENT_ROWS_PER_BAND,
    )
}

pub(crate) fn settle_generated_water_with_jobs(
    tiles: &[Arc<HydroTile>],
    sea_level: i32,
    sample_height: impl Fn(i32, i32) -> i32 + Sync,
    job_system: Option<&JobSystem>,
    rows_per_band: usize,
) -> Vec<Arc<SettledWaterTile>> {
    let Some(mut domain) =
        SettlementDomain::from_tiles(tiles, sea_level, sample_height, job_system, rows_per_band)
    else {
        return Vec::new();
    };
    domain.flood_ocean(sea_level);
    let drainage = domain.map_drainage();
    let spillways = domain.settle_land_water(&drainage);
    let mut river_falls = domain.river_falls_by_region(&spillways);
    tiles
        .iter()
        .map(|tile| {
            let region_falls = river_falls.remove(&tile.region_coord).unwrap_or_default();
            Arc::new(domain.extract_tile(tile.region_coord, region_falls))
        })
        .collect()
}

impl SettlementDomain {
    fn from_tiles(
        tiles: &[Arc<HydroTile>],
        sea_level: i32,
        sample_height: impl Fn(i32, i32) -> i32 + Sync,
        job_system: Option<&JobSystem>,
        rows_per_band: usize,
    ) -> Option<Self> {
        let _zone = vox_tracy::zone_span("water_settlement_terrain");
        let axis_bounds = |axis: usize| {
            let coords = tiles.iter().map(|tile| tile.region_coord[axis]);
            Some((coords.clone().min()?, coords.max()? + 1))
        };
        let (min_x, max_x) = axis_bounds(0)?;
        let (min_z, max_z) = axis_bounds(1)?;
        let origin = [min_x * HYDRO_REGION_SIZE, min_z * HYDRO_REGION_SIZE];
        let width = ((max_x - min_x) * HYDRO_REGION_SIZE) as usize;
        let depth = ((max_z - min_z) * HYDRO_REGION_SIZE) as usize;
        let tiles_by_region: HashMap<[i32; 2], &HydroTile> = tiles
            .iter()
            .map(|tile| (tile.region_coord, tile.as_ref()))
            .collect();
        let sample_tile = |world_x: i32, world_z: i32| -> Option<HydroTileSample> {
            tiles_by_region
                .get(&hydrology_region_coord(world_x, world_z))
                .map(|tile| tile.sample_at(world_x, world_z))
        };

        let column_count = width * depth;
        let mut terrain_tops = vec![0i32; column_count];
        let mut generated_volumes = vec![0i64; column_count];
        let mut is_ocean = vec![false; column_count];
        let mut is_channel = vec![false; column_count];
        let rows_per_band = if job_system.is_some() {
            let effective_rows = if rows_per_band == 0 {
                SETTLEMENT_ROWS_PER_BAND
            } else {
                rows_per_band
            };
            effective_rows.clamp(1, depth.max(1))
        } else {
            depth.max(1)
        };
        let columns_per_band = rows_per_band * width;
        let mut row_bands: Vec<SettlementBand> = terrain_tops
            .chunks_mut(columns_per_band)
            .zip(generated_volumes.chunks_mut(columns_per_band))
            .zip(is_ocean.chunks_mut(columns_per_band))
            .zip(is_channel.chunks_mut(columns_per_band))
            .enumerate()
            .map(
                |(band_index, (((tops, volumes), oceans), channels))| SettlementBand {
                    start_row: band_index * rows_per_band,
                    tops,
                    volumes,
                    oceans,
                    channels,
                },
            )
            .collect();
        let fill_band = |band: &mut SettlementBand| {
            for offset in 0..band.tops.len() {
                let column_x = offset % width;
                let column_z = band.start_row + offset / width;
                let world_x = origin[0] + column_x as i32;
                let world_z = origin[1] + column_z as i32;
                let height = sample_height(world_x, world_z);
                let top = carve_generated_height(world_x, world_z, height, &sample_tile);
                band.tops[offset] = top;
                let is_edge = column_x == 0
                    || column_z == 0
                    || column_x + 1 == width
                    || column_z + 1 == depth;
                if is_edge {
                    band.oceans[offset] = top < sea_level - 1;
                    continue;
                }
                if let Some((surface_y, _, kind, _, _)) =
                    sample_generated_water(world_x, world_z, &sample_tile)
                {
                    if kind == HYDRO_WATER_KIND_OCEAN {
                        band.oceans[offset] = top < sea_level - 1;
                    } else {
                        band.channels[offset] = true;
                        band.volumes[offset] =
                            (surface_y - 1 - top).max(0) as i64 * SETTLED_LEVELS_PER_VOXEL as i64;
                    }
                }
            }
        };
        if let Some(job_system) = job_system {
            job_system.parallel_for_each_mut(
                JobPriority::Background,
                &mut row_bands,
                1,
                fill_band,
            );
        } else {
            for band in &mut row_bands {
                fill_band(band);
            }
        }
        Some(Self {
            origin,
            width,
            depth,
            terrain_tops,
            generated_volumes,
            surface_levels: vec![0; column_count],
            is_ocean,
            is_channel,
            basin_of: Vec::new(),
        })
    }

    fn neighbors(&self, index: usize) -> impl Iterator<Item = usize> + use<> {
        let column_x = index % self.width;
        let column_z = index / self.width;
        [
            (column_x > 0).then(|| index - 1),
            (column_x + 1 < self.width).then(|| index + 1),
            (column_z > 0).then(|| index - self.width),
            (column_z + 1 < self.depth).then(|| index + self.width),
        ]
        .into_iter()
        .flatten()
    }

    fn is_domain_edge(&self, index: usize) -> bool {
        let column_x = index % self.width;
        let column_z = index / self.width;
        column_x == 0 || column_z == 0 || column_x + 1 == self.width || column_z + 1 == self.depth
    }

    fn flood_ocean(&mut self, sea_level: i32) {
        let _zone = vox_tracy::zone_span("water_settlement_ocean");
        let ocean_surface = sea_level * SETTLED_LEVELS_PER_VOXEL;
        let mut pending: Vec<usize> = (0..self.is_ocean.len())
            .filter(|&index| self.is_ocean[index])
            .collect();
        while let Some(index) = pending.pop() {
            self.surface_levels[index] = ocean_surface;
            for neighbor in self.neighbors(index) {
                if !self.is_ocean[neighbor] && self.terrain_tops[neighbor] < sea_level - 1 {
                    self.is_ocean[neighbor] = true;
                    pending.push(neighbor);
                }
            }
        }
    }

    fn map_drainage(&self) -> DrainageMap {
        let _zone = vox_tracy::zone_span("water_settlement_drainage");
        let column_count = self.terrain_tops.len();
        let mut spill_tops = self.terrain_tops.clone();
        let mut downstream = vec![NO_COLUMN; column_count];
        let mut visited = vec![false; column_count];
        let mut visit_order = Vec::with_capacity(column_count);
        let mut frontier = BinaryHeap::new();
        for index in 0..column_count {
            if self.is_ocean[index] {
                visited[index] = true;
                if self.neighbors(index).any(|neighbor| !self.is_ocean[neighbor]) {
                    frontier.push(Reverse((self.terrain_tops[index], index as u32)));
                }
            } else if self.is_domain_edge(index) {
                visited[index] = true;
                frontier.push(Reverse((self.terrain_tops[index], index as u32)));
            }
        }
        while let Some(Reverse((spill_top, column))) = frontier.pop() {
            let index = column as usize;
            if !self.is_ocean[index] {
                visit_order.push(column);
            }
            for neighbor in self.neighbors(index) {
                if visited[neighbor] {
                    continue;
                }
                visited[neighbor] = true;
                downstream[neighbor] = column;
                spill_tops[neighbor] = self.terrain_tops[neighbor].max(spill_top);
                frontier.push(Reverse((spill_tops[neighbor], neighbor as u32)));
            }
        }
        DrainageMap {
            visit_order,
            downstream,
            spill_tops,
        }
    }

    fn settle_land_water(&mut self, drainage: &DrainageMap) -> Vec<Spillway> {
        let _zone = vox_tracy::zone_span("water_settlement_land");
        let basins = self.collect_basins(drainage);
        let mut basin_of = vec![NO_COLUMN; self.terrain_tops.len()];
        for (basin_index, columns) in basins.iter().enumerate() {
            for &column in columns {
                basin_of[column as usize] = basin_index as u32;
            }
        }
        let mut remaining_columns: Vec<usize> = basins.iter().map(Vec::len).collect();
        let mut basin_volumes = vec![0i64; basins.len()];
        let mut overflowing_basins = Vec::new();
        let mut volumes = std::mem::take(&mut self.generated_volumes);
        for &column in drainage.visit_order.iter().rev() {
            let index = column as usize;
            let basin_index = basin_of[index];
            let mut outgoing = std::mem::take(&mut volumes[index]);
            if basin_index != NO_COLUMN {
                let basin_index = basin_index as usize;
                basin_volumes[basin_index] += outgoing;
                remaining_columns[basin_index] -= 1;
                if remaining_columns[basin_index] > 0 {
                    continue;
                }
                outgoing = self.fill_basin(
                    &basins[basin_index],
                    drainage.spill_tops[index],
                    basin_volumes[basin_index],
                );
                if outgoing > 0 {
                    overflowing_basins.push(basin_index as u32);
                }
            }
            let target = drainage.downstream[index];
            if target != NO_COLUMN && !self.is_ocean[target as usize] {
                volumes[target as usize] += outgoing;
            }
        }
        self.basin_of = basin_of;
        overflowing_basins
            .into_iter()
            .flat_map(|basin| {
                self.basin_spillways(basin, &basins[basin as usize], &drainage.spill_tops)
            })
            .collect()
    }

    fn flow_field(&self) -> FlowField<'_> {
        FlowField {
            origin: self.origin,
            width: self.width,
            terrain_tops: &self.terrain_tops,
            surface_levels: &self.surface_levels,
            is_channel: &self.is_channel,
            basin_of: &self.basin_of,
        }
    }

    fn basin_spillways(
        &self,
        basin: u32,
        columns: &[u32],
        spill_tops: &[i32],
    ) -> Vec<Spillway> {
        columns
            .iter()
            .filter(|&&source| self.surface_levels[source as usize] > 0)
            .flat_map(|&source| {
                self.neighbors(source as usize)
                    .filter(move |&column| {
                        self.terrain_tops[column] == spill_tops[source as usize]
                    })
                    .map(move |column| Spillway {
                        column: column as u32,
                        source,
                        basin,
                    })
            })
            .collect()
    }

    fn river_falls_by_region(&self, spillways: &[Spillway]) -> HashMap<[i32; 2], Vec<RiverFall>> {
        let mut by_region: HashMap<[i32; 2], Vec<RiverFall>> = HashMap::new();
        for fall in find_river_falls(&self.flow_field(), spillways) {
            by_region
                .entry(hydrology_region_coord(
                    fall.block.world_x,
                    fall.block.world_z,
                ))
                .or_default()
                .push(fall);
        }
        by_region
    }

    fn collect_basins(&self, drainage: &DrainageMap) -> Vec<Vec<u32>> {
        let is_basin_column =
            |index: usize| !self.is_ocean[index] && drainage.spill_tops[index] > self.terrain_tops[index];
        let mut visited = vec![false; self.terrain_tops.len()];
        let mut basins = Vec::new();
        for &column in &drainage.visit_order {
            if visited[column as usize] || !is_basin_column(column as usize) {
                continue;
            }
            visited[column as usize] = true;
            let mut columns = vec![column];
            let mut cursor = 0;
            while cursor < columns.len() {
                let index = columns[cursor] as usize;
                cursor += 1;
                for neighbor in self.neighbors(index) {
                    if !visited[neighbor]
                        && is_basin_column(neighbor)
                        && drainage.spill_tops[neighbor] == drainage.spill_tops[index]
                    {
                        visited[neighbor] = true;
                        columns.push(neighbor as u32);
                    }
                }
            }
            basins.push(columns);
        }
        basins
    }

    fn fill_basin(&mut self, columns: &[u32], spill_top: i32, volume: i64) -> i64 {
        if volume < MIN_POOL_VOLUME {
            return 0;
        }
        let mut columns_by_top: BTreeMap<i32, i64> = BTreeMap::new();
        for &column in columns {
            *columns_by_top
                .entry(self.terrain_tops[column as usize])
                .or_default() += 1;
        }
        let spill_level = (spill_top + 1) * SETTLED_LEVELS_PER_VOXEL;
        let mut level = 0;
        let mut open_columns = 0i64;
        let mut remaining_volume = volume;
        for (&top, &count) in &columns_by_top {
            let floor_level = (top + 1) * SETTLED_LEVELS_PER_VOXEL;
            let volume_to_floor = open_columns * (floor_level - level) as i64;
            if volume_to_floor > remaining_volume {
                break;
            }
            remaining_volume -= volume_to_floor;
            level = floor_level;
            open_columns += count;
        }
        let rise = (remaining_volume / open_columns).min((spill_level - level) as i64) as i32;
        remaining_volume -= rise as i64 * open_columns;
        level += rise;
        for &column in columns {
            let index = column as usize;
            let floor_level = (self.terrain_tops[index] + 1) * SETTLED_LEVELS_PER_VOXEL;
            if level >= floor_level + MIN_FILM_LEVELS {
                self.surface_levels[index] = level;
            }
        }
        if level == spill_level {
            remaining_volume
        } else {
            0
        }
    }

    fn extract_tile(
        &self,
        region_coord: [i32; 2],
        river_falls: Vec<RiverFall>,
    ) -> SettledWaterTile {
        let start_x = (region_coord[0] * HYDRO_REGION_SIZE - self.origin[0]) as usize;
        let start_z = (region_coord[1] * HYDRO_REGION_SIZE - self.origin[1]) as usize;
        let mut terrain_tops = Vec::with_capacity(REGION_COLUMNS);
        let mut surfaces = Vec::with_capacity(REGION_COLUMNS);
        for row in 0..HYDRO_REGION_SIZE as usize {
            let start = start_x + (start_z + row) * self.width;
            for index in start..start + HYDRO_REGION_SIZE as usize {
                terrain_tops.push(self.terrain_tops[index] as i16);
                surfaces.push(
                    self.surface_levels[index].min(0x7FFF) as u16
                        | (u16::from(self.is_ocean[index]) << 15),
                );
            }
        }
        SettledWaterTile {
            region_coord,
            terrain_tops: terrain_tops.into_boxed_slice(),
            surfaces: surfaces.into_boxed_slice(),
            river_falls: river_falls.into_boxed_slice(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_fluid::{FluidManager, fluid_chunk_and_local};
    use crate::voxel_fluid_bodies::WaterBodyRegistry;
    use crate::voxel_hydrology::build_hydro_tile_with_sampler;

    const SEA_LEVEL: i32 = 32;

    fn rolling_terrain(world_x: i32, world_z: i32) -> i32 {
        let wave_x = (world_x as f32 * 0.021).sin() * 9.0 + (world_x as f32 * 0.13).sin() * 2.0;
        let wave_z = (world_z as f32 * 0.017).cos() * 8.0 + (world_z as f32 * 0.11).sin() * 2.0;
        SEA_LEVEL + 6 + (wave_x + wave_z) as i32
    }

    fn settled_regions(region_count: i32) -> (Vec<Arc<HydroTile>>, GeneratedWater) {
        let tiles: Vec<Arc<HydroTile>> = (0..region_count)
            .map(|region_x| {
                Arc::new(build_hydro_tile_with_sampler(
                    [region_x, 0],
                    SEA_LEVEL,
                    1,
                    1,
                    rolling_terrain,
                ))
            })
            .collect();
        let settled = settle_generated_water(&tiles, SEA_LEVEL, rolling_terrain);
        (tiles, GeneratedWater::from_tiles(&settled))
    }

    fn occupied_level(column: SettledColumn) -> i32 {
        column
            .surface_level
            .max((column.terrain_top + 1) * SETTLED_LEVELS_PER_VOXEL)
    }

    #[test]
    fn settled_water_never_stands_above_a_lower_neighbor() {
        let (_, water) = settled_regions(2);
        let mut wet_columns = 0;
        for world_x in 1..HYDRO_REGION_SIZE * 2 - 1 {
            for world_z in 1..HYDRO_REGION_SIZE - 1 {
                let column = water.column_at(world_x, world_z).unwrap();
                if column.surface_level == 0 {
                    assert!(column.terrain_top >= 0);
                    continue;
                }
                wet_columns += 1;
                for (offset_x, offset_z) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let neighbor = water
                        .column_at(world_x + offset_x, world_z + offset_z)
                        .unwrap();
                    assert!(
                        column.surface_level - occupied_level(neighbor) < MIN_FILM_LEVELS,
                        "{world_x} {world_z} {column:?} {neighbor:?}"
                    );
                }
            }
        }
        assert!(wet_columns > 1000);
    }

    #[test]
    fn ocean_reaches_every_connected_column_below_sea_level() {
        let (_, water) = settled_regions(1);
        let mut ocean_columns = 0;
        for world_x in 1..HYDRO_REGION_SIZE - 1 {
            for world_z in 1..HYDRO_REGION_SIZE - 1 {
                let column = water.column_at(world_x, world_z).unwrap();
                if !column.is_ocean {
                    continue;
                }
                ocean_columns += 1;
                assert_eq!(column.surface_level, SEA_LEVEL * SETTLED_LEVELS_PER_VOXEL);
                for (offset_x, offset_z) in [(1, 0), (0, 1)] {
                    let neighbor = water
                        .column_at(world_x + offset_x, world_z + offset_z)
                        .unwrap();
                    assert!(neighbor.is_ocean || neighbor.terrain_top >= SEA_LEVEL - 1);
                }
            }
        }
        assert!(ocean_columns > 0);
    }

    #[test]
    fn overflowing_basin_feeds_a_fall_into_the_next_one() {
        let profile = [30, 15, 15, 18, 12, 9, 9, 14, 30];
        let width = profile.len();
        let column_count = width * 3;
        let mut domain = SettlementDomain {
            origin: [0, 0],
            width,
            depth: 3,
            terrain_tops: [vec![30; width], profile.to_vec(), vec![30; width]].concat(),
            generated_volumes: vec![0; column_count],
            surface_levels: vec![0; column_count],
            is_ocean: vec![false; column_count],
            is_channel: (0..column_count).map(|index| index / width == 1).collect(),
            basin_of: Vec::new(),
        };
        domain.terrain_tops[width - 1 + width] = 14;
        let upper_pool = width + 1;
        let lower_pool = width + 5;
        domain.generated_volumes[upper_pool] = 20 * SETTLED_LEVELS_PER_VOXEL as i64;
        let drainage = domain.map_drainage();
        let spillways = domain.settle_land_water(&drainage);
        assert_eq!(
            domain.surface_levels[upper_pool],
            19 * SETTLED_LEVELS_PER_VOXEL
        );
        assert!(domain.surface_levels[lower_pool] > 10 * SETTLED_LEVELS_PER_VOXEL);
        let falls = domain.river_falls_by_region(&spillways);
        let water = GeneratedWater::with_river_falls([0, 0], falls[&[0, 0]].clone());
        let tile = water.region_tile(0, 0).unwrap();
        assert!(tile.falling_water_depth(3, 1) > 0.0);
        assert_eq!(tile.falling_water_depth(1, 1), 0.0);
        assert_eq!(tile.falling_water_depth(3, 2), 0.0);
    }

    #[test]
    fn partially_filled_basin_keeps_its_volume() {
        let mut domain = SettlementDomain {
            origin: [0, 0],
            width: 7,
            depth: 3,
            terrain_tops: [vec![9; 7], vec![9, 4, 4, 6, 4, 4, 9], vec![9; 7]].concat(),
            generated_volumes: vec![0; 21],
            surface_levels: vec![0; 21],
            is_ocean: vec![false; 21],
            is_channel: vec![false; 21],
            basin_of: Vec::new(),
        };
        let volume = 10 * SETTLED_LEVELS_PER_VOXEL as i64;
        domain.generated_volumes[8] = volume;
        let drainage = domain.map_drainage();
        domain.settle_land_water(&drainage);
        let level = domain.surface_levels[8];
        assert!((8..=12).all(|index| domain.surface_levels[index] == level));
        let stored: i64 = (8..=12)
            .map(|index| (level - (domain.terrain_tops[index] + 1) * SETTLED_LEVELS_PER_VOXEL) as i64)
            .sum();
        assert!((volume - stored).abs() < 5);
    }

    #[test]
    fn hydrated_generated_water_stays_at_rest_when_woken() {
        let (_, water) = settled_regions(1);
        let is_solid = |world: [i32; 3]| {
            water
                .column_at(world[0], world[2])
                .is_none_or(|column| world[1] <= column.terrain_top)
        };
        let lake = (32..HYDRO_REGION_SIZE - 32)
            .flat_map(|world_x| (32..HYDRO_REGION_SIZE - 32).map(move |world_z| (world_x, world_z)))
            .find(|&(world_x, world_z)| {
                let column = water.column_at(world_x, world_z).unwrap();
                !column.is_ocean
                    && column.surface_level
                        > (column.terrain_top + 2) * SETTLED_LEVELS_PER_VOXEL
            })
            .expect("terreno de teste sem lago");
        let surface = water.column_at(lake.0, lake.1).unwrap().surface_level;
        let center = [lake.0, (surface - 1) / SETTLED_LEVELS_PER_VOXEL, lake.1];
        let (coord, _) = fluid_chunk_and_local(center);
        let mut manager = FluidManager::new(64, 65536);
        let mut bodies = WaterBodyRegistry::new();
        for offset_x in -1..=1 {
            for offset_y in -1..=1 {
                for offset_z in -1..=1 {
                    manager.hydrate_chunk_from_generation(
                        [coord[0] + offset_x, coord[1] + offset_y, coord[2] + offset_z],
                        &water,
                        &is_solid,
                        &mut bodies,
                    );
                }
            }
        }
        let initial = manager.total_dense_mass();
        let before = manager.fluid_sample_at(center).mass as i32;
        manager.wake_region(center, 6);
        for _ in 0..200 {
            manager.step_simulation(is_solid);
        }
        assert!(!manager.has_active_dense_pages());
        assert_eq!(manager.total_dense_mass(), initial);
        assert!((manager.fluid_sample_at(center).mass as i32 - before).abs() <= 32);
    }
}
