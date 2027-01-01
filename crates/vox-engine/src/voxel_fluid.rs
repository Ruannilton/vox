use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::voxel_engine::floor_div_i32;
use crate::voxel_types::{CHUNK_SIZE, CHUNK_VOXEL_COUNT, ChunkCoordinate};
use crate::voxel_water_settlement::GeneratedWater;

pub const FLUID_MASS_UNIT: u16 = 1024;
pub const FLUID_MAX_COMPRESSION_PER_LAYER: u16 = 16;
pub const FLUID_MASS_HARD_CAP: u16 = 32768;
pub const FLUID_SLEEP_TICKS: u8 = 8;
pub const FLUID_DISPLACE_BFS_MAX_RADIUS: i32 = 4;

// bit 0 = OCEAN_BOUNDARY | bit 1 = RIVER_INFLOW_BOUNDARY | bit 2 = SPRING_SOURCE | bit 3 = SINK_OUTFLOW
pub const FLUID_BOUNDARY_OCEAN: u8 = 1 << 0;
pub const FLUID_BOUNDARY_RIVER_INFLOW: u8 = 1 << 1;
pub const FLUID_BOUNDARY_SPRING_SOURCE: u8 = 1 << 2;
pub const FLUID_BOUNDARY_SINK_OUTFLOW: u8 = 1 << 3;

const LATERAL_DIFFUSION_DIVISOR: i32 = 5;
const DRAIN_ENTRY_DIVISOR: i32 = 4;
const CURRENT_PULL_DIVISOR: i32 = 8;
const FALLING_RETENTION_DIVISOR: i32 = 3;
const FALLING_SPLIT_MIN_MASS: i32 = 32;
pub(crate) const FLUID_MIN_LATERAL_SPREAD_MASS: i32 = 64;
const FILM_DRAIN_DISTANCE: u8 = 4;
pub(crate) const FLUID_LATERAL_EQUILIBRIUM_THRESHOLD: i32 = 24;
const FLUID_VERTICAL_COMPRESSION_THRESHOLD: i32 = 8;
const FLUID_UPWARD_PRESSURE_THRESHOLD: i32 = 64;
const FLUID_DRAIN_MAX_DIST: u8 = 24;
const FLUID_CURRENT_PULL_RANGE: u8 = 16;
const FLUID_BELOW_OPEN_MAX_MASS: u16 = FLUID_MASS_UNIT / 2;
pub(crate) const FLUID_DRAIN_NONE: u8 = 255;
pub(crate) const GENERATED_WATER_FLUID_ID: u8 = 1;

const CARDINAL_NEIGHBORS_6: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FluidSample {
    pub fluid_id: u8,
    pub mass: u16,
    pub fill_fraction: f32,
    pub flow_xz: [f32; 2],
    pub body_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FluidChunkStorage {
    Empty,
    Drained,
    UniformStatic {
        fluid_id: u8,
        surface_local_y: u8,
        body_id: u32,
        is_open_ocean: bool,
    },
    Dense(usize),
}

pub struct FluidDensePage {
    pub coord: ChunkCoordinate,
    pub fluid_id: Box<[u8; CHUNK_VOXEL_COUNT]>,
    pub mass: Box<[u16; CHUNK_VOXEL_COUNT]>,
    pub flow_xz: Box<[[i8; 2]; CHUNK_VOXEL_COUNT]>,
    pub drain_dist: Box<[u8; CHUNK_VOXEL_COUNT]>,
    pub local_body_id: Box<[u16; CHUNK_VOXEL_COUNT]>,
    pub local_to_global_body: Vec<u32>,
    pub boundary_flags: Box<[u8; CHUNK_VOXEL_COUNT]>,
    pub active_bricks: [u32; 32],
    pub sleep_counter: Box<[u8; 1024]>,
    pub dirty_revision: u64,
}

impl FluidDensePage {
    pub(crate) fn has_active_bricks(&self) -> bool {
        self.active_bricks.iter().any(|&word| word != 0)
    }

    fn new_empty() -> Self {
        Self {
            coord: [0, 0, 0],
            fluid_id: Box::new([0u8; CHUNK_VOXEL_COUNT]),
            mass: Box::new([0u16; CHUNK_VOXEL_COUNT]),
            flow_xz: Box::new([[0i8; 2]; CHUNK_VOXEL_COUNT]),
            drain_dist: Box::new([FLUID_DRAIN_NONE; CHUNK_VOXEL_COUNT]),
            local_body_id: Box::new([0u16; CHUNK_VOXEL_COUNT]),
            local_to_global_body: vec![0],
            boundary_flags: Box::new([0u8; CHUNK_VOXEL_COUNT]),
            active_bricks: [0u32; 32],
            sleep_counter: Box::new([0u8; 1024]),
            dirty_revision: 0,
        }
    }

    fn reset(&mut self, coord: ChunkCoordinate) {
        self.coord = coord;
        self.fluid_id.fill(0);
        self.mass.fill(0);
        self.flow_xz.fill([0, 0]);
        self.drain_dist.fill(FLUID_DRAIN_NONE);
        self.local_body_id.fill(0);
        self.local_to_global_body.clear();
        self.local_to_global_body.push(0);
        self.boundary_flags.fill(0);
        self.active_bricks = [0u32; 32];
        self.sleep_counter.fill(0);
        self.dirty_revision = 0;
    }

    pub fn wake_voxel(&mut self, local_x: usize, local_y: usize, local_z: usize) {
        let brick = fluid_brick_index(local_x, local_y, local_z);
        self.active_bricks[brick >> 5] |= 1u32 << (brick & 31);
        self.sleep_counter[brick] = 0;
    }

    pub fn global_body_of(&self, local_index: usize) -> u32 {
        let local_id = self.local_body_id[local_index] as usize;
        self.local_to_global_body.get(local_id).copied().unwrap_or(0)
    }

    pub fn intern_body_id(&mut self, global_body_id: u32) -> u16 {
        if global_body_id == 0 {
            return 0;
        }
        if let Some(pos) = self
            .local_to_global_body
            .iter()
            .position(|&id| id == global_body_id)
        {
            return pos as u16;
        }
        if self.local_to_global_body.len() >= u16::MAX as usize {
            return 0;
        }
        let next = self.local_to_global_body.len() as u16;
        self.local_to_global_body.push(global_body_id);
        next
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DormantFluidRun {
    pub start_index: u16,
    pub count: u16,
    pub fluid_id: u8,
    pub mass: u16,
    pub boundary_flags: u8,
    pub body_id: u32,
}

#[derive(Default, Debug)]
pub struct DormantFluidStore {
    chunks: HashMap<ChunkCoordinate, Vec<DormantFluidRun>>,
    resting_chunks: HashSet<ChunkCoordinate>,
}

impl DormantFluidStore {
    pub fn store_page(&mut self, page: &FluidDensePage) {
        self.chunks.insert(page.coord, page_runs(page));
        if page.has_active_bricks() {
            self.resting_chunks.remove(&page.coord);
        } else {
            self.resting_chunks.insert(page.coord);
        }
    }

    pub(crate) fn restore_chunk(&mut self, coord: ChunkCoordinate, runs: Vec<DormantFluidRun>) {
        self.chunks.insert(coord, runs);
        self.resting_chunks.remove(&coord);
    }

    pub(crate) fn runs(&self, coord: ChunkCoordinate) -> Option<&[DormantFluidRun]> {
        self.chunks.get(&coord).map(Vec::as_slice)
    }

    pub(crate) fn is_resting(&self, coord: ChunkCoordinate) -> bool {
        self.resting_chunks.contains(&coord)
    }

    pub(crate) fn chunks_in(
        &self,
        is_selected: impl Fn(ChunkCoordinate) -> bool,
    ) -> Vec<ChunkCoordinate> {
        self.chunks
            .keys()
            .copied()
            .filter(|&coord| is_selected(coord))
            .collect()
    }

    pub fn store_drained(&mut self, coord: ChunkCoordinate) {
        self.chunks.insert(coord, Vec::new());
        self.resting_chunks.remove(&coord);
    }

    pub fn contains_chunk(&self, coord: ChunkCoordinate) -> bool {
        self.chunks.contains_key(&coord)
    }

    pub fn is_chunk_drained(&self, coord: ChunkCoordinate) -> bool {
        self.chunks.get(&coord).is_some_and(|runs| runs.is_empty())
    }

    pub fn take_chunk(&mut self, coord: ChunkCoordinate) -> Option<Vec<DormantFluidRun>> {
        self.resting_chunks.remove(&coord);
        self.chunks.remove(&coord)
    }

    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }
}

pub struct FluidSolidChunkCache {
    chunks: HashMap<ChunkCoordinate, [u32; 1024]>,
}

impl Default for FluidSolidChunkCache {
    fn default() -> Self {
        Self::new()
    }
}

impl FluidSolidChunkCache {
    pub fn new() -> Self {
        Self {
            chunks: HashMap::new(),
        }
    }

    pub fn insert_chunk(&mut self, coord: ChunkCoordinate, solid_bits: [u32; 1024]) {
        self.chunks.insert(coord, solid_bits);
    }

    pub(crate) fn chunk_columns(&self, coord: ChunkCoordinate) -> Option<&[u32; 1024]> {
        self.chunks.get(&coord)
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
    }

    pub fn is_solid_world(&self, world: [i32; 3]) -> bool {
        let (coord, local) = fluid_chunk_and_local(world);
        let Some(bits) = self.chunks.get(&coord) else {
            return true;
        };
        let index = local[1] | (local[2] << 5) | (local[0] << 10);
        ((bits[index >> 5] >> (index & 31)) & 1) != 0
    }
}

pub struct FluidManager {
    pub chunks: HashMap<ChunkCoordinate, FluidChunkStorage>,
    pub pages: Vec<FluidDensePage>,
    free_pages: Vec<usize>,
    pub dormant_store: DormantFluidStore,
    pub dirty_chunks: HashSet<ChunkCoordinate>,
    pub active_brick_budget: u32,
    pub(crate) generated_water: GeneratedWater,
    settled_bricks: HashSet<(ChunkCoordinate, usize)>,
    revision_counter: u64,
    brick_cursor: usize,
    audit_cursor: usize,
    outgoing_flat: Vec<i32>,
    dirty_outgoing: Vec<usize>,
    incoming_vert_flat: Vec<i32>,
    incoming_lat_flat: Vec<i32>,
    max_lat_src_flat: Vec<i32>,
    dirty_incoming: Vec<usize>,
    snapshot_mass_flat: Vec<u16>,
    snapshot_stamp_flat: Vec<u32>,
    tick_stamp: u32,
    fluxes_scratch: Vec<(usize, usize, usize, usize, i32, u8, i8, i8)>,
}

impl FluidManager {
    pub fn new(max_dense_pages: usize, active_brick_budget: u32) -> Self {
        let mut pages = Vec::with_capacity(max_dense_pages);
        let mut free_pages = Vec::with_capacity(max_dense_pages);
        for index in 0..max_dense_pages {
            pages.push(FluidDensePage::new_empty());
            free_pages.push(index);
        }
        Self {
            chunks: HashMap::new(),
            pages,
            free_pages,
            dormant_store: DormantFluidStore::default(),
            dirty_chunks: HashSet::new(),
            active_brick_budget,
            generated_water: GeneratedWater::default(),
            settled_bricks: HashSet::new(),
            revision_counter: 1,
            brick_cursor: 0,
            audit_cursor: 0,
            outgoing_flat: Vec::new(),
            dirty_outgoing: Vec::new(),
            incoming_vert_flat: Vec::new(),
            incoming_lat_flat: Vec::new(),
            max_lat_src_flat: Vec::new(),
            dirty_incoming: Vec::new(),
            snapshot_mass_flat: Vec::new(),
            snapshot_stamp_flat: Vec::new(),
            tick_stamp: 1,
            fluxes_scratch: Vec::with_capacity(4096),
        }
    }

    pub fn dense_page_count(&self) -> usize {
        self.pages.len() - self.free_pages.len()
    }

    pub fn free_page_count(&self) -> usize {
        self.free_pages.len()
    }

    pub fn has_active_dense_pages(&self) -> bool {
        self.chunks.values().any(|storage| match storage {
            FluidChunkStorage::Dense(idx) => {
                self.pages[*idx].has_active_bricks()
            }
            _ => false,
        })
    }

    pub(crate) fn take_settled_water_cells(&mut self) -> Vec<[i32; 3]> {
        let mut cells = Vec::new();
        for (coord, brick) in std::mem::take(&mut self.settled_bricks) {
            let Some(FluidChunkStorage::Dense(page_index)) = self.chunks.get(&coord) else {
                continue;
            };
            let page = &self.pages[*page_index];
            let base = [(brick & 7) * 4, (brick >> 6) * 2, ((brick >> 3) & 7) * 4];
            for offset in 0..32usize {
                let local = [
                    base[0] + (offset & 3),
                    base[1] + (offset >> 4),
                    base[2] + ((offset >> 2) & 3),
                ];
                if page.mass[fluid_local_index(local[0], local[1], local[2])] > 0 {
                    cells.push([
                        coord[0] * CHUNK_SIZE + local[0] as i32,
                        coord[1] * CHUNK_SIZE + local[1] as i32,
                        coord[2] * CHUNK_SIZE + local[2] as i32,
                    ]);
                }
            }
        }
        cells
    }

    pub(crate) fn dense_page(&self, coord: ChunkCoordinate) -> Option<&FluidDensePage> {
        match self.chunks.get(&coord) {
            Some(FluidChunkStorage::Dense(page_index)) => Some(&self.pages[*page_index]),
            _ => None,
        }
    }

    pub(crate) fn set_resting_mass(
        &mut self,
        page_index: usize,
        voxel_index: usize,
        fluid_id: u8,
        mass: i32,
    ) {
        let page = &mut self.pages[page_index];
        page.mass[voxel_index] = mass.clamp(0, FLUID_MASS_HARD_CAP as i32) as u16;
        page.fluid_id[voxel_index] = if mass > 0 { fluid_id } else { 0 };
        page.flow_xz[voxel_index] = [0, 0];
        page.drain_dist[voxel_index] = FLUID_DRAIN_NONE;
        let coord = page.coord;
        self.mark_dirty(coord, page_index);
    }

    pub fn take_dirty_chunks(&mut self, max_count: usize) -> Vec<ChunkCoordinate> {
        let mut taken = Vec::with_capacity(max_count.min(self.dirty_chunks.len()));
        while taken.len() < max_count {
            let Some(&coord) = self.dirty_chunks.iter().next() else {
                break;
            };
            self.dirty_chunks.remove(&coord);
            taken.push(coord);
        }
        taken
    }

    pub(crate) fn has_own_water_state(&self, coord: ChunkCoordinate) -> bool {
        self.chunks.contains_key(&coord) || self.dormant_store.contains_chunk(coord)
    }

    pub fn wake_region(&mut self, center: [i32; 3], radius: i32) {
        for dx in -radius..=radius {
            for dy in -radius..=radius {
                for dz in -radius..=radius {
                    let world = [center[0] + dx, center[1] + dy, center[2] + dz];
                    let (coord, local) = fluid_chunk_and_local(world);
                    if let Some(FluidChunkStorage::Dense(page_index)) =
                        self.chunks.get(&coord).copied()
                    {
                        self.pages[page_index].wake_voxel(local[0], local[1], local[2]);
                    }
                }
            }
        }
    }

    pub(crate) fn hydrate_chunk_from_generation<F>(
        &mut self,
        coord: ChunkCoordinate,
        generated_water: &GeneratedWater,
        is_solid: &F,
        bodies: &mut crate::voxel_fluid_bodies::WaterBodyRegistry,
    ) -> bool
    where
        F: Fn([i32; 3]) -> bool,
    {
        if matches!(
            self.chunks.get(&coord),
            Some(FluidChunkStorage::Dense(_) | FluidChunkStorage::Drained)
        ) {
            return false;
        }
        if self.dormant_store.contains_chunk(coord) {
            return self.hydrate_chunk(coord);
        }
        if self.free_pages.is_empty() {
            return false;
        }
        let origin_x = coord[0] * CHUNK_SIZE;
        let origin_y = coord[1] * CHUNK_SIZE;
        let origin_z = coord[2] * CHUNK_SIZE;

        let mut wet_cells = Vec::new();
        let mut has_ocean = false;
        for local_x in 0..CHUNK_SIZE {
            for local_z in 0..CHUNK_SIZE {
                let Some(column) =
                    generated_water.column_at(origin_x + local_x, origin_z + local_z)
                else {
                    continue;
                };
                for local_y in 0..CHUNK_SIZE {
                    let mass = column.mass_at(origin_y + local_y);
                    let world = [origin_x + local_x, origin_y + local_y, origin_z + local_z];
                    if mass == 0 || is_solid(world) {
                        continue;
                    }
                    has_ocean |= column.is_ocean;
                    wet_cells.push(([local_x, local_y, local_z], mass, column.is_ocean));
                }
            }
        }
        if wet_cells.is_empty() {
            return false;
        }

        let Some(page_index) = self.ensure_dense_page(coord) else {
            return false;
        };
        let ocean_body_id = if has_ocean {
            bodies
                .bodies
                .iter()
                .find_map(|(&id, body)| body.is_open_ocean.then_some(id))
                .unwrap_or_else(|| bodies.allocate_body(GENERATED_WATER_FLUID_ID, true))
        } else {
            0
        };
        let page = &mut self.pages[page_index];
        let local_ocean_body = if ocean_body_id != 0 {
            page.intern_body_id(ocean_body_id)
        } else {
            0
        };
        for (local, mass, is_ocean) in wet_cells {
            let index =
                fluid_local_index(local[0] as usize, local[1] as usize, local[2] as usize);
            page.fluid_id[index] = GENERATED_WATER_FLUID_ID;
            page.mass[index] = mass;
            page.drain_dist[index] = FLUID_DRAIN_NONE;
            if is_ocean {
                page.local_body_id[index] = local_ocean_body;
                let is_chunk_side = [local[0], local[2]]
                    .iter()
                    .any(|&axis| axis == 0 || axis == CHUNK_SIZE - 1);
                if is_chunk_side {
                    page.boundary_flags[index] |= FLUID_BOUNDARY_OCEAN;
                }
            }
        }
        self.mark_dirty(coord, page_index);
        true
    }

    pub fn ensure_dense_page(&mut self, coord: ChunkCoordinate) -> Option<usize> {
        match self.chunks.get(&coord).copied() {
            Some(FluidChunkStorage::Dense(index)) => Some(index),
            Some(FluidChunkStorage::UniformStatic {
                fluid_id,
                surface_local_y,
                body_id,
                is_open_ocean,
            }) => {
                let page_index = self.free_pages.pop()?;
                let page = &mut self.pages[page_index];
                page.reset(coord);
                let local_body = page.intern_body_id(body_id);
                let max_y = (surface_local_y as usize).min((CHUNK_SIZE - 1) as usize);
                for x in 0..CHUNK_SIZE as usize {
                    for z in 0..CHUNK_SIZE as usize {
                        for y in 0..=max_y {
                            let idx = fluid_local_index(x, y, z);
                            let head_mass = (max_y as i32 - y as i32).max(0) * FLUID_MASS_UNIT as i32;
                            page.fluid_id[idx] = fluid_id;
                            page.mass[idx] = hydrostatic_mass(head_mass) as u16;
                            page.drain_dist[idx] = FLUID_DRAIN_NONE;
                            page.local_body_id[idx] = local_body;
                            if is_open_ocean
                                && (x == 0
                                    || z == 0
                                    || x == CHUNK_SIZE as usize - 1
                                    || z == CHUNK_SIZE as usize - 1)
                            {
                                page.boundary_flags[idx] |= FLUID_BOUNDARY_OCEAN;
                            }
                        }
                    }
                }
                self.chunks.insert(coord, FluidChunkStorage::Dense(page_index));
                self.mark_dirty(coord, page_index);
                Some(page_index)
            }
            Some(FluidChunkStorage::Empty | FluidChunkStorage::Drained) | None => {
                let page_index = self.free_pages.pop()?;
                self.pages[page_index].reset(coord);
                self.chunks.insert(coord, FluidChunkStorage::Dense(page_index));
                self.restore_dormant_runs(coord, page_index);
                self.mark_dirty(coord, page_index);
                Some(page_index)
            }
        }
    }

    pub fn release_dense_page(&mut self, coord: ChunkCoordinate, demote_to: FluidChunkStorage) {
        if let Some(FluidChunkStorage::Dense(page_index)) = self.chunks.get(&coord).copied() {
            self.free_pages.push(page_index);
            self.chunks.insert(coord, demote_to);
            self.dirty_chunks.insert(coord);
        }
    }

    pub fn dehydrate_chunk(&mut self, coord: ChunkCoordinate) {
        if let Some(storage) = self.chunks.remove(&coord) {
            match storage {
                FluidChunkStorage::Dense(page_index) => {
                    self.dormant_store.store_page(&self.pages[page_index]);
                    self.free_pages.push(page_index);
                }
                FluidChunkStorage::Drained => {
                    self.dormant_store.store_drained(coord);
                }
                FluidChunkStorage::Empty | FluidChunkStorage::UniformStatic { .. } => {}
            }
            self.dirty_chunks.remove(&coord);
        }
    }

    pub(crate) fn capture_chunks(
        &self,
        is_generated: impl Fn(ChunkCoordinate, &[DormantFluidRun]) -> bool,
    ) -> BTreeMap<ChunkCoordinate, Vec<DormantFluidRun>> {
        let mut chunks: BTreeMap<ChunkCoordinate, Vec<DormantFluidRun>> = self
            .dormant_store
            .chunks
            .iter()
            .map(|(&coord, runs)| (coord, runs.clone()))
            .collect();
        for (&coord, storage) in &self.chunks {
            match *storage {
                FluidChunkStorage::Dense(page_index) => {
                    chunks.insert(coord, page_runs(&self.pages[page_index]));
                }
                FluidChunkStorage::Drained => {
                    chunks.insert(coord, Vec::new());
                }
                FluidChunkStorage::Empty | FluidChunkStorage::UniformStatic { .. } => {}
            }
        }
        chunks.retain(|&coord, runs| !is_generated(coord, runs));
        chunks
    }

    pub fn hydrate_chunk(&mut self, coord: ChunkCoordinate) -> bool {
        if !self.dormant_store.contains_chunk(coord) {
            return false;
        }
        if self.dormant_store.is_chunk_drained(coord) {
            let _ = self.dormant_store.take_chunk(coord);
            self.chunks.insert(coord, FluidChunkStorage::Drained);
            return false;
        }
        self.ensure_dense_page(coord).is_some()
    }

    fn restore_dormant_runs(&mut self, coord: ChunkCoordinate, page_index: usize) -> bool {
        let is_resting = self.dormant_store.is_resting(coord);
        let Some(runs) = self.dormant_store.take_chunk(coord) else {
            return false;
        };
        let page = &mut self.pages[page_index];
        for run in runs {
            let local_body = page.intern_body_id(run.body_id);
            for offset in 0..run.count as usize {
                let idx = run.start_index as usize + offset;
                if idx < CHUNK_VOXEL_COUNT {
                    page.fluid_id[idx] = run.fluid_id;
                    page.mass[idx] = run.mass;
                    page.boundary_flags[idx] = run.boundary_flags;
                    page.local_body_id[idx] = local_body;
                    page.drain_dist[idx] = FLUID_DRAIN_NONE;
                    if !is_resting {
                        let (lx, ly, lz) = fluid_local_coord(idx);
                        page.wake_voxel(lx, ly, lz);
                    }
                }
            }
        }
        true
    }

    pub fn dense_coords_for_audit(&mut self, max_chunks: usize) -> Vec<ChunkCoordinate> {
        let mut dense_coords: Vec<ChunkCoordinate> = self
            .chunks
            .iter()
            .filter_map(|(&coord, storage)| match storage {
                FluidChunkStorage::Dense(_) => Some(coord),
                _ => None,
            })
            .collect();
        if dense_coords.is_empty() || max_chunks == 0 {
            return Vec::new();
        }
        dense_coords.sort_unstable();
        let count = max_chunks.min(dense_coords.len());
        let start = self.audit_cursor % dense_coords.len();
        let mut result = Vec::with_capacity(count);
        for offset in 0..count {
            result.push(dense_coords[(start + offset) % dense_coords.len()]);
        }
        self.audit_cursor = (start + count) % dense_coords.len();
        result
    }

    pub fn audit_sleeping_frontiers<F>(&mut self, coords: &[ChunkCoordinate], is_solid: F) -> u32
    where
        F: Fn([i32; 3]) -> bool,
    {
        let _zone = vox_tracy::zone_span("fluid_frontier_audit");
        let mut total_woken = 0u32;

        for &coord in coords {
            let Some(FluidChunkStorage::Dense(page_index)) = self.chunks.get(&coord).copied() else {
                continue;
            };
            let origin = [
                coord[0] * CHUNK_SIZE,
                coord[1] * CHUNK_SIZE,
                coord[2] * CHUNK_SIZE,
            ];
            let mut bricks_to_wake = Vec::new();

            {
                let page = &self.pages[page_index];
                for brick in 0..1024usize {
                    if (page.active_bricks[brick >> 5] & (1u32 << (brick & 31))) != 0 {
                        continue;
                    }
                    let bx = (brick & 7) * 4;
                    let bz = ((brick >> 3) & 7) * 4;
                    let by = (brick >> 6) * 2;
                    let mut should_wake = false;

                    'brick_loop: for dy in 0..2usize {
                        let ly = by + dy;
                        for dz in 0..4usize {
                            let lz = bz + dz;
                            for dx in 0..4usize {
                                let lx = bx + dx;
                                let idx = fluid_local_index(lx, ly, lz);
                                let mass = page.mass[idx] as i32;
                                if mass == 0 {
                                    continue;
                                }
                                let world = [
                                    origin[0] + lx as i32,
                                    origin[1] + ly as i32,
                                    origin[2] + lz as i32,
                                ];
                                let below = [world[0], world[1] - 1, world[2]];
                                if !is_solid(below) && self.settled_mass_at(below) < FLUID_MASS_UNIT
                                {
                                    should_wake = true;
                                    break 'brick_loop;
                                }
                                for offset in [
                                    [1, 0, 0],
                                    [-1, 0, 0],
                                    [0, 0, 1],
                                    [0, 0, -1],
                                ] {
                                    let nb = [
                                        world[0] + offset[0],
                                        world[1] + offset[1],
                                        world[2] + offset[2],
                                    ];
                                    if is_solid(nb) {
                                        continue;
                                    }
                                    let nb_mass = i32::from(self.settled_mass_at(nb));
                                    if (nb_mass == 0 && mass > FLUID_MIN_LATERAL_SPREAD_MASS)
                                        || (nb_mass > 0
                                            && mass - nb_mass > FLUID_LATERAL_EQUILIBRIUM_THRESHOLD)
                                    {
                                        should_wake = true;
                                        break 'brick_loop;
                                    }
                                }
                            }
                        }
                    }

                    if should_wake {
                        bricks_to_wake.push(brick);
                    }
                }
            }

            if !bricks_to_wake.is_empty() {
                let page_mut = &mut self.pages[page_index];
                for brick in bricks_to_wake {
                    page_mut.active_bricks[brick >> 5] |= 1u32 << (brick & 31);
                    page_mut.sleep_counter[brick] = 0;
                    total_woken += 1;
                }
            }
        }

        total_woken
    }

    pub fn fluid_sample_at(&self, world_voxel: [i32; 3]) -> FluidSample {
        let (coord, local) = fluid_chunk_and_local(world_voxel);
        match self.chunks.get(&coord) {
            Some(FluidChunkStorage::Dense(page_index)) => {
                let page = &self.pages[*page_index];
                let idx = fluid_local_index(local[0], local[1], local[2]);
                let mass = page.mass[idx];
                FluidSample {
                    fluid_id: page.fluid_id[idx],
                    mass,
                    fill_fraction: (mass as f32 / FLUID_MASS_UNIT as f32).clamp(0.0, 1.0),
                    flow_xz: [
                        page.flow_xz[idx][0] as f32 / 127.0,
                        page.flow_xz[idx][1] as f32 / 127.0,
                    ],
                    body_id: page.global_body_of(idx),
                }
            }
            Some(FluidChunkStorage::UniformStatic {
                fluid_id,
                surface_local_y,
                body_id,
                ..
            }) => {
                if local[1] <= *surface_local_y as usize {
                    FluidSample {
                        fluid_id: *fluid_id,
                        mass: FLUID_MASS_UNIT,
                        fill_fraction: 1.0,
                        flow_xz: [0.0, 0.0],
                        body_id: *body_id,
                    }
                } else {
                    FluidSample::default()
                }
            }
            Some(FluidChunkStorage::Empty | FluidChunkStorage::Drained) | None => {
                FluidSample::default()
            }
        }
    }

    pub fn add_mass(&mut self, world_voxel: [i32; 3], fluid_id: u8, delta_mass: i32) -> i32 {
        let (coord, local) = fluid_chunk_and_local(world_voxel);
        if delta_mass == 0 {
            return 0;
        }
        if delta_mass > 0 && fluid_id == 0 {
            return 0;
        }
        let Some(page_index) = self.ensure_dense_page(coord) else {
            return 0;
        };
        let page = &mut self.pages[page_index];
        let idx = fluid_local_index(local[0], local[1], local[2]);
        let old_mass = page.mass[idx] as i32;
        let old_fluid = page.fluid_id[idx];
        if delta_mass > 0 {
            if old_mass > 0 && old_fluid != 0 && old_fluid != fluid_id {
                return 0;
            }
        } else {
            if old_mass == 0 {
                return 0;
            }
            if fluid_id != 0 && old_fluid != 0 && old_fluid != fluid_id {
                return 0;
            }
        }
        let new_mass = (old_mass + delta_mass).clamp(0, FLUID_MASS_HARD_CAP as i32);
        let applied = new_mass - old_mass;
        if applied != 0 {
            let effective_fluid = if old_mass > 0 && old_fluid != 0 {
                old_fluid
            } else {
                fluid_id
            };
            page.mass[idx] = new_mass as u16;
            page.fluid_id[idx] = if new_mass > 0 { effective_fluid } else { 0 };
            if new_mass == 0 {
                page.drain_dist[idx] = FLUID_DRAIN_NONE;
            }
            page.wake_voxel(local[0], local[1], local[2]);
            self.mark_dirty(coord, page_index);
        }
        applied
    }

    pub fn total_dense_mass(&self) -> u64 {
        let mut total = 0u64;
        for storage in self.chunks.values() {
            if let FluidChunkStorage::Dense(page_index) = storage {
                for &mass in self.pages[*page_index].mass.iter() {
                    total += mass as u64;
                }
            }
        }
        total
    }

    pub fn displace_solid_bfs<F>(&mut self, world_voxel: [i32; 3], is_solid: F) -> u32
    where
        F: Fn([i32; 3]) -> bool,
    {
        let origin_sample = self.fluid_sample_at(world_voxel);
        if origin_sample.mass == 0 || origin_sample.fluid_id == 0 {
            return 0;
        }
        let fluid_id = origin_sample.fluid_id;
        let mut remaining = origin_sample.mass as i32;
        self.add_mass(world_voxel, fluid_id, -remaining);

        let mut visited = HashSet::new();
        visited.insert(world_voxel);
        let mut queue = VecDeque::new();
        queue.push_back((world_voxel, 0i32));

        while let Some((pos, dist)) = queue.pop_front() {
            if remaining <= 0 || dist >= FLUID_DISPLACE_BFS_MAX_RADIUS {
                continue;
            }
            for offset in CARDINAL_NEIGHBORS_6 {
                let next = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
                if !visited.insert(next) || is_solid(next) {
                    continue;
                }
                let sample = self.fluid_sample_at(next);
                if sample.fluid_id != 0 && sample.fluid_id != fluid_id {
                    continue;
                }
                let space = (FLUID_MASS_HARD_CAP as i32) - (sample.mass as i32);
                if space > 0 {
                    let put = remaining.min(space);
                    let applied = self.add_mass(next, fluid_id, put);
                    remaining -= applied;
                }
                queue.push_back((next, dist + 1));
            }
        }
        remaining.max(0) as u32
    }

    pub fn step_simulation<F>(&mut self, is_solid: F) -> u32
    where
        F: Fn([i32; 3]) -> bool,
    {
        self.step_simulation_with_seeder(is_solid, |manager, coord| {
            let _ = manager.ensure_dense_page(coord);
        })
    }

    pub fn step_simulation_with_seeder<F, H>(&mut self, is_solid: F, mut ensure_neighbor: H) -> u32
    where
        F: Fn([i32; 3]) -> bool,
        H: FnMut(&mut Self, ChunkCoordinate),
    {
        let _zone = vox_tracy::zone_span("fluid_sim_step");
        let (scheduled_list, scheduled_masks) = self.schedule_active_bricks();
        if scheduled_list.is_empty() {
            return 0;
        }

        let needed_neighbors = self.collect_needed_boundary_neighbors(&scheduled_list, &is_solid);
        for nb_coord in needed_neighbors {
            ensure_neighbor(self, nb_coord);
        }

        let stamp = self.prepare_simulation_scratch();

        let mut drain_updates: Vec<(usize, usize, u8)> = Vec::new();
        for &(coord, page_index, brick) in &scheduled_list {
            let origin = [
                coord[0] * CHUNK_SIZE,
                coord[1] * CHUNK_SIZE,
                coord[2] * CHUNK_SIZE,
            ];
            let nb_px = match self.chunks.get(&[coord[0] + 1, coord[1], coord[2]]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };
            let nb_nx = match self.chunks.get(&[coord[0] - 1, coord[1], coord[2]]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };
            let nb_pz = match self.chunks.get(&[coord[0], coord[1], coord[2] + 1]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };
            let nb_nz = match self.chunks.get(&[coord[0], coord[1], coord[2] - 1]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };

            let bx = (brick & 7) * 4;
            let bz = ((brick >> 3) & 7) * 4;
            let by = (brick >> 6) * 2;
            let page = &self.pages[page_index];

            for dy in 0..2usize {
                let ly = by + dy;
                for dz in 0..4usize {
                    let lz = bz + dz;
                    for dx in 0..4usize {
                        let lx = bx + dx;
                        let a = fluid_local_index(lx, ly, lz);
                        let wa = [
                            origin[0] + lx as i32,
                            origin[1] + ly as i32,
                            origin[2] + lz as i32,
                        ];
                        if is_solid(wa) {
                            drain_updates.push((page_index, a, FLUID_DRAIN_NONE));
                            continue;
                        }
                        let next_drain = if cell_below_is_open(
                            &self.chunks,
                            &self.pages,
                            page_index,
                            lx,
                            ly,
                            lz,
                            wa,
                            &is_solid,
                        ) {
                            0
                        } else {
                            let mut min_nb = FLUID_DRAIN_NONE;
                            if lx + 1 < CHUNK_SIZE as usize {
                                let nb_world = [wa[0] + 1, wa[1], wa[2]];
                                if !is_solid(nb_world) {
                                    let nb_idx_local = fluid_local_index(lx + 1, ly, lz);
                                    let nb_open = cell_below_is_open(
                                        &self.chunks,
                                        &self.pages,
                                        page_index,
                                        lx + 1,
                                        ly,
                                        lz,
                                        nb_world,
                                        &is_solid,
                                    );
                                    min_nb = min_nb.min(effective_drain(
                                        page.drain_dist[nb_idx_local],
                                        nb_open,
                                    ));
                                }
                            } else if let Some(nb_idx) = nb_px
                                && !is_solid([wa[0] + 1, wa[1], wa[2]])
                            {
                                let nb_world = [wa[0] + 1, wa[1], wa[2]];
                                let nb_idx_local = fluid_local_index(0, ly, lz);
                                let nb_open = cell_below_is_open(
                                    &self.chunks,
                                    &self.pages,
                                    nb_idx,
                                    0,
                                    ly,
                                    lz,
                                    nb_world,
                                    &is_solid,
                                );
                                min_nb = min_nb.min(effective_drain(
                                    self.pages[nb_idx].drain_dist[nb_idx_local],
                                    nb_open,
                                ));
                            }
                            if lx > 0 {
                                let nb_world = [wa[0] - 1, wa[1], wa[2]];
                                if !is_solid(nb_world) {
                                    let nb_idx_local = fluid_local_index(lx - 1, ly, lz);
                                    let nb_open = cell_below_is_open(
                                        &self.chunks,
                                        &self.pages,
                                        page_index,
                                        lx - 1,
                                        ly,
                                        lz,
                                        nb_world,
                                        &is_solid,
                                    );
                                    min_nb = min_nb.min(effective_drain(
                                        page.drain_dist[nb_idx_local],
                                        nb_open,
                                    ));
                                }
                            } else if let Some(nb_idx) = nb_nx
                                && !is_solid([wa[0] - 1, wa[1], wa[2]])
                            {
                                let nb_world = [wa[0] - 1, wa[1], wa[2]];
                                let nb_idx_local = fluid_local_index(31, ly, lz);
                                let nb_open = cell_below_is_open(
                                    &self.chunks,
                                    &self.pages,
                                    nb_idx,
                                    31,
                                    ly,
                                    lz,
                                    nb_world,
                                    &is_solid,
                                );
                                min_nb = min_nb.min(effective_drain(
                                    self.pages[nb_idx].drain_dist[nb_idx_local],
                                    nb_open,
                                ));
                            }
                            if lz + 1 < CHUNK_SIZE as usize {
                                let nb_world = [wa[0], wa[1], wa[2] + 1];
                                if !is_solid(nb_world) {
                                    let nb_idx_local = fluid_local_index(lx, ly, lz + 1);
                                    let nb_open = cell_below_is_open(
                                        &self.chunks,
                                        &self.pages,
                                        page_index,
                                        lx,
                                        ly,
                                        lz + 1,
                                        nb_world,
                                        &is_solid,
                                    );
                                    min_nb = min_nb.min(effective_drain(
                                        page.drain_dist[nb_idx_local],
                                        nb_open,
                                    ));
                                }
                            } else if let Some(nb_idx) = nb_pz
                                && !is_solid([wa[0], wa[1], wa[2] + 1])
                            {
                                let nb_world = [wa[0], wa[1], wa[2] + 1];
                                let nb_idx_local = fluid_local_index(lx, ly, 0);
                                let nb_open = cell_below_is_open(
                                    &self.chunks,
                                    &self.pages,
                                    nb_idx,
                                    lx,
                                    ly,
                                    0,
                                    nb_world,
                                    &is_solid,
                                );
                                min_nb = min_nb.min(effective_drain(
                                    self.pages[nb_idx].drain_dist[nb_idx_local],
                                    nb_open,
                                ));
                            }
                            if lz > 0 {
                                let nb_world = [wa[0], wa[1], wa[2] - 1];
                                if !is_solid(nb_world) {
                                    let nb_idx_local = fluid_local_index(lx, ly, lz - 1);
                                    let nb_open = cell_below_is_open(
                                        &self.chunks,
                                        &self.pages,
                                        page_index,
                                        lx,
                                        ly,
                                        lz - 1,
                                        nb_world,
                                        &is_solid,
                                    );
                                    min_nb = min_nb.min(effective_drain(
                                        page.drain_dist[nb_idx_local],
                                        nb_open,
                                    ));
                                }
                            } else if let Some(nb_idx) = nb_nz
                                && !is_solid([wa[0], wa[1], wa[2] - 1])
                            {
                                let nb_world = [wa[0], wa[1], wa[2] - 1];
                                let nb_idx_local = fluid_local_index(lx, ly, 31);
                                let nb_open = cell_below_is_open(
                                    &self.chunks,
                                    &self.pages,
                                    nb_idx,
                                    lx,
                                    ly,
                                    31,
                                    nb_world,
                                    &is_solid,
                                );
                                min_nb = min_nb.min(effective_drain(
                                    self.pages[nb_idx].drain_dist[nb_idx_local],
                                    nb_open,
                                ));
                            }
                            if min_nb < FLUID_DRAIN_MAX_DIST {
                                min_nb + 1
                            } else {
                                FLUID_DRAIN_NONE
                            }
                        };
                        drain_updates.push((page_index, a, next_drain));
                    }
                }
            }
        }
        for (page_index, idx, val) in drain_updates {
            self.pages[page_index].drain_dist[idx] = val;
        }

        let brick_is_scheduled = |page_idx: usize, b_idx: usize| -> bool {
            scheduled_masks
                .get(&page_idx)
                .is_some_and(|words| (words[b_idx >> 5] & (1u32 << (b_idx & 31))) != 0)
        };

        for &(coord, page_index, brick) in &scheduled_list {
            let origin = [
                coord[0] * CHUNK_SIZE,
                coord[1] * CHUNK_SIZE,
                coord[2] * CHUNK_SIZE,
            ];
            let nb_px = match self.chunks.get(&[coord[0] + 1, coord[1], coord[2]]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };
            let nb_nx = match self.chunks.get(&[coord[0] - 1, coord[1], coord[2]]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };
            let nb_py = match self.chunks.get(&[coord[0], coord[1] + 1, coord[2]]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };
            let nb_ny = match self.chunks.get(&[coord[0], coord[1] - 1, coord[2]]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };
            let nb_pz = match self.chunks.get(&[coord[0], coord[1], coord[2] + 1]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };
            let nb_nz = match self.chunks.get(&[coord[0], coord[1], coord[2] - 1]) {
                Some(FluidChunkStorage::Dense(idx)) => Some(*idx),
                _ => None,
            };

            let bx = (brick & 7) * 4;
            let bz = ((brick >> 3) & 7) * 4;
            let by = (brick >> 6) * 2;
            let page = &self.pages[page_index];

            for dy in 0..2usize {
                let ly = by + dy;
                for dz in 0..4usize {
                    let lz = bz + dz;
                    for dx in 0..4usize {
                        let lx = bx + dx;
                        let a = fluid_local_index(lx, ly, lz);
                        let ma = page.mass[a] as i32;
                        let fa = page.fluid_id[a];
                        let wa = [
                            origin[0] + lx as i32,
                            origin[1] + ly as i32,
                            origin[2] + lz as i32,
                        ];
                        if is_solid(wa) {
                            continue;
                        }

                        if ly + 1 < CHUNK_SIZE as usize {
                            let b = fluid_local_index(lx, ly + 1, lz);
                            let wb = [wa[0], wa[1] + 1, wa[2]];
                            let mb = page.mass[b] as i32;
                            if (ma > 0 || mb > 0) && !is_solid(wb) {
                                push_vertical_flux(
                                    page_index, a, ma, fa,
                                    page_index, b, mb, page.fluid_id[b],
                                    &mut self.fluxes_scratch,
                                    &mut self.outgoing_flat,
                                    &mut self.dirty_outgoing,
                                );
                            }
                        } else if let Some(nb_idx) = nb_py {
                            let b = fluid_local_index(lx, 0, lz);
                            let wb = [wa[0], wa[1] + 1, wa[2]];
                            let mb = self.pages[nb_idx].mass[b] as i32;
                            if (ma > 0 || mb > 0) && !is_solid(wb) {
                                push_vertical_flux(
                                    page_index, a, ma, fa,
                                    nb_idx, b, mb, self.pages[nb_idx].fluid_id[b],
                                    &mut self.fluxes_scratch,
                                    &mut self.outgoing_flat,
                                    &mut self.dirty_outgoing,
                                );
                            }
                        }

                        if ly > 0 {
                            let nb_brick = fluid_brick_index(lx, ly - 1, lz);
                            if !brick_is_scheduled(page_index, nb_brick) {
                                let b = fluid_local_index(lx, ly - 1, lz);
                                let wb = [wa[0], wa[1] - 1, wa[2]];
                                let mb = page.mass[b] as i32;
                                if (ma > 0 || mb > 0) && !is_solid(wb) {
                                    push_vertical_flux(
                                        page_index, b, mb, page.fluid_id[b],
                                        page_index, a, ma, fa,
                                        &mut self.fluxes_scratch,
                                        &mut self.outgoing_flat,
                                        &mut self.dirty_outgoing,
                                    );
                                }
                            }
                        } else if let Some(nb_idx) = nb_ny {
                            let nb_brick = fluid_brick_index(lx, 31, lz);
                            if !brick_is_scheduled(nb_idx, nb_brick) {
                                let b = fluid_local_index(lx, 31, lz);
                                let wb = [wa[0], wa[1] - 1, wa[2]];
                                let mb = self.pages[nb_idx].mass[b] as i32;
                                if (ma > 0 || mb > 0) && !is_solid(wb) {
                                    push_vertical_flux(
                                        nb_idx, b, mb, self.pages[nb_idx].fluid_id[b],
                                        page_index, a, ma, fa,
                                        &mut self.fluxes_scratch,
                                        &mut self.outgoing_flat,
                                        &mut self.dirty_outgoing,
                                    );
                                }
                            }
                        }

                        let a_drain = effective_drain(
                            page.drain_dist[a],
                            cell_below_is_open(&self.chunks, &self.pages, page_index, lx, ly, lz, wa, &is_solid),
                        );
                        if lx + 1 < CHUNK_SIZE as usize {
                            let b = fluid_local_index(lx + 1, ly, lz);
                            let wb = [wa[0] + 1, wa[1], wa[2]];
                            let mb = page.mass[b] as i32;
                            if (ma > 0 || mb > 0) && !is_solid(wb) {
                                let b_drain = effective_drain(
                                    page.drain_dist[b],
                                    cell_below_is_open(&self.chunks, &self.pages, page_index, lx + 1, ly, lz, wb, &is_solid),
                                );
                                push_lateral_flux(
                                    page_index, a, ma, fa, a_drain,
                                    page_index, b, mb, page.fluid_id[b], b_drain,
                                    1, 0,
                                    &mut self.fluxes_scratch,
                                    &mut self.outgoing_flat,
                                    &mut self.dirty_outgoing,
                                );
                            }
                        } else if let Some(nb_idx) = nb_px {
                            let b = fluid_local_index(0, ly, lz);
                            let wb = [wa[0] + 1, wa[1], wa[2]];
                            let mb = self.pages[nb_idx].mass[b] as i32;
                            if (ma > 0 || mb > 0) && !is_solid(wb) {
                                let b_drain = effective_drain(
                                    self.pages[nb_idx].drain_dist[b],
                                    cell_below_is_open(&self.chunks, &self.pages, nb_idx, 0, ly, lz, wb, &is_solid),
                                );
                                push_lateral_flux(
                                    page_index, a, ma, fa, a_drain,
                                    nb_idx, b, mb, self.pages[nb_idx].fluid_id[b], b_drain,
                                    1, 0,
                                    &mut self.fluxes_scratch,
                                    &mut self.outgoing_flat,
                                    &mut self.dirty_outgoing,
                                );
                            }
                        }

                        if lx > 0 {
                            let nb_brick = fluid_brick_index(lx - 1, ly, lz);
                            if !brick_is_scheduled(page_index, nb_brick) {
                                let b = fluid_local_index(lx - 1, ly, lz);
                                let wb = [wa[0] - 1, wa[1], wa[2]];
                                let mb = page.mass[b] as i32;
                                if (ma > 0 || mb > 0) && !is_solid(wb) {
                                    let b_drain = effective_drain(
                                        page.drain_dist[b],
                                        cell_below_is_open(&self.chunks, &self.pages, page_index, lx - 1, ly, lz, wb, &is_solid),
                                    );
                                    push_lateral_flux(
                                        page_index, b, mb, page.fluid_id[b], b_drain,
                                        page_index, a, ma, fa, a_drain,
                                        1, 0,
                                        &mut self.fluxes_scratch,
                                        &mut self.outgoing_flat,
                                        &mut self.dirty_outgoing,
                                    );
                                }
                            }
                        } else if let Some(nb_idx) = nb_nx {
                            let nb_brick = fluid_brick_index(31, ly, lz);
                            if !brick_is_scheduled(nb_idx, nb_brick) {
                                let b = fluid_local_index(31, ly, lz);
                                let wb = [wa[0] - 1, wa[1], wa[2]];
                                let mb = self.pages[nb_idx].mass[b] as i32;
                                if (ma > 0 || mb > 0) && !is_solid(wb) {
                                    let b_drain = effective_drain(
                                        self.pages[nb_idx].drain_dist[b],
                                        cell_below_is_open(&self.chunks, &self.pages, nb_idx, 31, ly, lz, wb, &is_solid),
                                    );
                                    push_lateral_flux(
                                        nb_idx, b, mb, self.pages[nb_idx].fluid_id[b], b_drain,
                                        page_index, a, ma, fa, a_drain,
                                        1, 0,
                                        &mut self.fluxes_scratch,
                                        &mut self.outgoing_flat,
                                        &mut self.dirty_outgoing,
                                    );
                                }
                            }
                        }

                        if lz + 1 < CHUNK_SIZE as usize {
                            let b = fluid_local_index(lx, ly, lz + 1);
                            let wb = [wa[0], wa[1], wa[2] + 1];
                            let mb = page.mass[b] as i32;
                            if (ma > 0 || mb > 0) && !is_solid(wb) {
                                let b_drain = effective_drain(
                                    page.drain_dist[b],
                                    cell_below_is_open(&self.chunks, &self.pages, page_index, lx, ly, lz + 1, wb, &is_solid),
                                );
                                push_lateral_flux(
                                    page_index, a, ma, fa, a_drain,
                                    page_index, b, mb, page.fluid_id[b], b_drain,
                                    0, 1,
                                    &mut self.fluxes_scratch,
                                    &mut self.outgoing_flat,
                                    &mut self.dirty_outgoing,
                                );
                            }
                        } else if let Some(nb_idx) = nb_pz {
                            let b = fluid_local_index(lx, ly, 0);
                            let wb = [wa[0], wa[1], wa[2] + 1];
                            let mb = self.pages[nb_idx].mass[b] as i32;
                            if (ma > 0 || mb > 0) && !is_solid(wb) {
                                let b_drain = effective_drain(
                                    self.pages[nb_idx].drain_dist[b],
                                    cell_below_is_open(&self.chunks, &self.pages, nb_idx, lx, ly, 0, wb, &is_solid),
                                );
                                push_lateral_flux(
                                    page_index, a, ma, fa, a_drain,
                                    nb_idx, b, mb, self.pages[nb_idx].fluid_id[b], b_drain,
                                    0, 1,
                                    &mut self.fluxes_scratch,
                                    &mut self.outgoing_flat,
                                    &mut self.dirty_outgoing,
                                );
                            }
                        }

                        if lz > 0 {
                            let nb_brick = fluid_brick_index(lx, ly, lz - 1);
                            if !brick_is_scheduled(page_index, nb_brick) {
                                let b = fluid_local_index(lx, ly, lz - 1);
                                let wb = [wa[0], wa[1], wa[2] - 1];
                                let mb = page.mass[b] as i32;
                                if (ma > 0 || mb > 0) && !is_solid(wb) {
                                    let b_drain = effective_drain(
                                        page.drain_dist[b],
                                        cell_below_is_open(&self.chunks, &self.pages, page_index, lx, ly, lz - 1, wb, &is_solid),
                                    );
                                    push_lateral_flux(
                                        page_index, b, mb, page.fluid_id[b], b_drain,
                                        page_index, a, ma, fa, a_drain,
                                        0, 1,
                                        &mut self.fluxes_scratch,
                                        &mut self.outgoing_flat,
                                        &mut self.dirty_outgoing,
                                    );
                                }
                            }
                        } else if let Some(nb_idx) = nb_nz {
                            let nb_brick = fluid_brick_index(lx, ly, 31);
                            if !brick_is_scheduled(nb_idx, nb_brick) {
                                let b = fluid_local_index(lx, ly, 31);
                                let wb = [wa[0], wa[1], wa[2] - 1];
                                let mb = self.pages[nb_idx].mass[b] as i32;
                                if (ma > 0 || mb > 0) && !is_solid(wb) {
                                    let b_drain = effective_drain(
                                        self.pages[nb_idx].drain_dist[b],
                                        cell_below_is_open(&self.chunks, &self.pages, nb_idx, lx, ly, 31, wb, &is_solid),
                                    );
                                    push_lateral_flux(
                                        nb_idx, b, mb, self.pages[nb_idx].fluid_id[b], b_drain,
                                        page_index, a, ma, fa, a_drain,
                                        0, 1,
                                        &mut self.fluxes_scratch,
                                        &mut self.outgoing_flat,
                                        &mut self.dirty_outgoing,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        for &(src_page, src_idx, dst_page, dst_idx, _, _, _, _) in &self.fluxes_scratch {
            let src_flat = src_page * CHUNK_VOXEL_COUNT + src_idx;
            if self.snapshot_stamp_flat[src_flat] != stamp {
                self.snapshot_stamp_flat[src_flat] = stamp;
                self.snapshot_mass_flat[src_flat] = self.pages[src_page].mass[src_idx];
            }
            let dst_flat = dst_page * CHUNK_VOXEL_COUNT + dst_idx;
            if self.snapshot_stamp_flat[dst_flat] != stamp {
                self.snapshot_stamp_flat[dst_flat] = stamp;
                self.snapshot_mass_flat[dst_flat] = self.pages[dst_page].mass[dst_idx];
            }
        }

        for &(src_page, src_idx, dst_page, dst_idx, f, _, dir_x, dir_z) in &self.fluxes_scratch {
            let src_flat = src_page * CHUNK_VOXEL_COUNT + src_idx;
            let avail = self.snapshot_mass_flat[src_flat] as i32;
            let out_total = self.outgoing_flat[src_flat];
            let f_out = if out_total > avail && out_total > 0 {
                (f * avail) / out_total
            } else {
                f
            };
            if f_out > 0 {
                let dst_flat = dst_page * CHUNK_VOXEL_COUNT + dst_idx;
                if self.incoming_vert_flat[dst_flat] == 0 && self.incoming_lat_flat[dst_flat] == 0 {
                    self.dirty_incoming.push(dst_flat);
                }
                if dir_x == 0 && dir_z == 0 {
                    self.incoming_vert_flat[dst_flat] += f_out;
                } else {
                    self.incoming_lat_flat[dst_flat] += f_out;
                    self.max_lat_src_flat[dst_flat] = self.max_lat_src_flat[dst_flat].max(avail);
                }
            }
        }

        let mut flow_touched_pages: HashMap<usize, [bool; 1024]> = HashMap::new();
        for &(_, page_index, brick) in &scheduled_list {
            let bx = (brick & 7) * 4;
            let bz = ((brick >> 3) & 7) * 4;
            let by = (brick >> 6) * 2;
            let page = &mut self.pages[page_index];
            let mut brick_decayed = false;
            for dy in 0..2usize {
                for dz in 0..4usize {
                    for dx in 0..4usize {
                        let idx = fluid_local_index(bx + dx, by + dy, bz + dz);
                        let [fx, fz] = page.flow_xz[idx];
                        if fx != 0 || fz != 0 {
                            page.flow_xz[idx] = [((fx as i32) * 3 / 4) as i8, ((fz as i32) * 3 / 4) as i8];
                            brick_decayed = true;
                        }
                    }
                }
            }
            if brick_decayed {
                flow_touched_pages.entry(page_index).or_insert([false; 1024])[brick] = true;
            }
        }

        let mut touched_pages: HashMap<usize, [bool; 1024]> = HashMap::new();
        for &(src_page, src_idx, dst_page, dst_idx, f, fid, dir_x, dir_z) in &self.fluxes_scratch {
            let src_flat = src_page * CHUNK_VOXEL_COUNT + src_idx;
            let dst_flat = dst_page * CHUNK_VOXEL_COUNT + dst_idx;
            let avail = self.snapshot_mass_flat[src_flat] as i32;
            let out_total = self.outgoing_flat[src_flat];
            let f_out = if out_total > avail && out_total > 0 {
                (f * avail) / out_total
            } else {
                f
            };
            let scaled = if (dir_x != 0 || dir_z != 0) && f_out > 0 {
                let dst_mass = self.snapshot_mass_flat[dst_flat] as i32;
                let in_vert = self.incoming_vert_flat[dst_flat];
                let in_lat = self.incoming_lat_flat[dst_flat];
                let dst_drain = self.pages[dst_page].drain_dist[dst_idx];
                let max_src = self.max_lat_src_flat[dst_flat];
                let target_cap = if dst_drain < FLUID_CURRENT_PULL_RANGE {
                    max_src.max(FLUID_MASS_UNIT as i32)
                } else {
                    max_src
                };
                let cap = (target_cap - (dst_mass + in_vert)).max(0);
                if in_lat > cap && in_lat > 0 {
                    (f_out * cap) / in_lat
                } else {
                    f_out
                }
            } else {
                f_out
            };
            if scaled > 0 {
                let mag = if dir_x != 0 || dir_z != 0 {
                    ((scaled * 100) / FLUID_MASS_UNIT as i32).clamp(1, 100)
                } else {
                    0
                };
                let add_x = ((dir_x as i32) * mag) / 4;
                let add_z = ((dir_z as i32) * mag) / 4;
                let s_page = &mut self.pages[src_page];
                s_page.mass[src_idx] = s_page.mass[src_idx].saturating_sub(scaled as u16);
                if s_page.mass[src_idx] == 0 {
                    s_page.fluid_id[src_idx] = 0;
                    s_page.flow_xz[src_idx] = [0, 0];
                    s_page.drain_dist[src_idx] = FLUID_DRAIN_NONE;
                } else if dir_x != 0 || dir_z != 0 {
                    let old_fx = s_page.flow_xz[src_idx][0] as i32;
                    let old_fz = s_page.flow_xz[src_idx][1] as i32;
                    s_page.flow_xz[src_idx] = [
                        (old_fx + add_x).clamp(-127, 127) as i8,
                        (old_fz + add_z).clamp(-127, 127) as i8,
                    ];
                }
                let d_page = &mut self.pages[dst_page];
                d_page.mass[dst_idx] = d_page.mass[dst_idx].saturating_add(scaled as u16);
                if d_page.fluid_id[dst_idx] == 0 {
                    d_page.fluid_id[dst_idx] = fid;
                }
                if dir_x != 0 || dir_z != 0 {
                    let old_fx = d_page.flow_xz[dst_idx][0] as i32;
                    let old_fz = d_page.flow_xz[dst_idx][1] as i32;
                    d_page.flow_xz[dst_idx] = [
                        (old_fx + add_x).clamp(-127, 127) as i8,
                        (old_fz + add_z).clamp(-127, 127) as i8,
                    ];
                }
                let (sx, sy, sz) = fluid_local_coord(src_idx);
                let (dx, dy, dz) = fluid_local_coord(dst_idx);
                touched_pages.entry(src_page).or_insert([false; 1024])
                    [fluid_brick_index(sx, sy, sz)] = true;
                touched_pages.entry(dst_page).or_insert([false; 1024])
                    [fluid_brick_index(dx, dy, dz)] = true;
            }
        }

        self.settle_and_cleanup_bricks(&scheduled_list, &touched_pages, &flow_touched_pages)
    }

    fn schedule_active_bricks(
        &mut self,
    ) -> (Vec<(ChunkCoordinate, usize, usize)>, HashMap<usize, [u32; 32]>) {
        let active_coords: Vec<ChunkCoordinate> = self
            .chunks
            .iter()
            .filter_map(|(&coord, storage)| match storage {
                FluidChunkStorage::Dense(idx)
                    if self.pages[*idx].active_bricks.iter().any(|&w| w != 0) =>
                {
                    Some(coord)
                }
                _ => None,
            })
            .collect();

        if active_coords.is_empty() {
            return (Vec::new(), HashMap::new());
        }

        let budget = (self.active_brick_budget as usize).max(1);
        let start_chunk = self.brick_cursor % active_coords.len();
        let mut scheduled_list: Vec<(ChunkCoordinate, usize, usize)> =
            Vec::with_capacity(budget.min(512));
        let mut scheduled_masks: HashMap<usize, [u32; 32]> = HashMap::new();

        let mut chunks_scanned = 0usize;
        while chunks_scanned < active_coords.len() && scheduled_list.len() < budget {
            let coord = active_coords[(start_chunk + chunks_scanned) % active_coords.len()];
            chunks_scanned += 1;
            let Some(FluidChunkStorage::Dense(page_index)) = self.chunks.get(&coord).copied() else {
                continue;
            };
            let active_words = self.pages[page_index].active_bricks;
            for (word_idx, mut word) in active_words.into_iter().enumerate() {
                while word != 0 && scheduled_list.len() < budget {
                    let bit = word.trailing_zeros() as usize;
                    word &= word - 1;
                    let brick = word_idx * 32 + bit;
                    scheduled_list.push((coord, page_index, brick));
                    scheduled_masks.entry(page_index).or_insert([0u32; 32])[word_idx] |=
                        1u32 << bit;
                }
                if scheduled_list.len() >= budget {
                    break;
                }
            }
        }
        self.brick_cursor = (start_chunk + 1) % active_coords.len();
        (scheduled_list, scheduled_masks)
    }

    fn collect_needed_boundary_neighbors<F: Fn([i32; 3]) -> bool>(
        &self,
        scheduled_list: &[(ChunkCoordinate, usize, usize)],
        is_solid: &F,
    ) -> Vec<ChunkCoordinate> {
        let mut needed_neighbors: Vec<ChunkCoordinate> = Vec::new();
        for &(coord, page_index, brick) in scheduled_list {
            let bx = (brick & 7) * 4;
            let bz = ((brick >> 3) & 7) * 4;
            let by = (brick >> 6) * 2;
            if bx != 0 && bx != 28 && bz != 0 && bz != 28 && by != 0 && by != 30 {
                continue;
            }
            let origin = [
                coord[0] * CHUNK_SIZE,
                coord[1] * CHUNK_SIZE,
                coord[2] * CHUNK_SIZE,
            ];
            let page = &self.pages[page_index];
            for dy in 0..2usize {
                for dz in 0..4usize {
                    for dx in 0..4usize {
                        let lx = bx + dx;
                        let ly = by + dy;
                        let lz = bz + dz;
                        if lx != 0 && lx != 31 && ly != 0 && ly != 31 && lz != 0 && lz != 31 {
                            continue;
                        }
                        let idx = fluid_local_index(lx, ly, lz);
                        if page.mass[idx] == 0 {
                            continue;
                        }
                        let world = [
                            origin[0] + lx as i32,
                            origin[1] + ly as i32,
                            origin[2] + lz as i32,
                        ];
                        for offset in CARDINAL_NEIGHBORS_6 {
                            let nb_world = [
                                world[0] + offset[0],
                                world[1] + offset[1],
                                world[2] + offset[2],
                            ];
                            let (nb_coord, _) = fluid_chunk_and_local(nb_world);
                            let is_resting_side = || offset[1] == 0
                                && page.drain_dist[idx] >= FLUID_CURRENT_PULL_RANGE
                                && self.resting_mass_at(nb_world).is_some_and(|resting_mass| {
                                    resting_mass > 0
                                        && page.mass[idx].abs_diff(resting_mass)
                                            <= FLUID_LATERAL_EQUILIBRIUM_THRESHOLD as u16
                                });
                            if nb_coord != coord
                                && !matches!(
                                    self.chunks.get(&nb_coord),
                                    Some(FluidChunkStorage::Dense(_))
                                )
                                && !is_solid(nb_world)
                                && !needed_neighbors.contains(&nb_coord)
                                && !is_resting_side()
                            {
                                needed_neighbors.push(nb_coord);
                            }
                        }
                    }
                }
            }
        }
        needed_neighbors
    }

    fn settled_mass_at(&self, world_voxel: [i32; 3]) -> u16 {
        self.resting_mass_at(world_voxel)
            .unwrap_or_else(|| self.fluid_sample_at(world_voxel).mass)
    }

    fn resting_mass_at(&self, world_voxel: [i32; 3]) -> Option<u16> {
        let (coord, local) = fluid_chunk_and_local(world_voxel);
        if self.chunks.contains_key(&coord) {
            return None;
        }
        if let Some(runs) = self.dormant_store.runs(coord) {
            let index = fluid_local_index(local[0], local[1], local[2]);
            let following_run = runs.partition_point(|run| usize::from(run.start_index) <= index);
            let covering_run = following_run
                .checked_sub(1)
                .map(|run_index| &runs[run_index])
                .filter(|run| index < usize::from(run.start_index) + usize::from(run.count));
            return Some(covering_run.map_or(0, |run| run.mass));
        }
        self.generated_water
            .column_at(world_voxel[0], world_voxel[2])
            .map(|column| column.mass_at(world_voxel[1]))
    }

    fn prepare_simulation_scratch(&mut self) -> u32 {
        let total_cells = self.pages.len() * CHUNK_VOXEL_COUNT;
        if self.outgoing_flat.len() < total_cells {
            self.outgoing_flat.resize(total_cells, 0);
            self.incoming_vert_flat.resize(total_cells, 0);
            self.incoming_lat_flat.resize(total_cells, 0);
            self.max_lat_src_flat.resize(total_cells, 0);
            self.snapshot_mass_flat.resize(total_cells, 0);
            self.snapshot_stamp_flat.resize(total_cells, 0);
        }
        self.tick_stamp = self.tick_stamp.wrapping_add(1);
        if self.tick_stamp == 0 {
            self.snapshot_stamp_flat.fill(0);
            self.tick_stamp = 1;
        }
        self.dirty_outgoing.clear();
        self.dirty_incoming.clear();
        self.fluxes_scratch.clear();
        self.tick_stamp
    }

    fn settle_and_cleanup_bricks(
        &mut self,
        scheduled_list: &[(ChunkCoordinate, usize, usize)],
        touched_pages: &HashMap<usize, [bool; 1024]>,
        flow_touched_pages: &HashMap<usize, [bool; 1024]>,
    ) -> u32 {
        for &flat in &self.dirty_outgoing {
            self.outgoing_flat[flat] = 0;
        }
        self.dirty_outgoing.clear();
        for &flat in &self.dirty_incoming {
            self.incoming_vert_flat[flat] = 0;
            self.incoming_lat_flat[flat] = 0;
            self.max_lat_src_flat[flat] = 0;
        }
        self.dirty_incoming.clear();

        let mut updated_pages: HashSet<usize> = HashSet::new();
        for &(_, page_index, brick) in scheduled_list {
            let touched = touched_pages.get(&page_index).is_some_and(|t| t[brick])
                || flow_touched_pages.get(&page_index).is_some_and(|t| t[brick]);
            let page_mut = &mut self.pages[page_index];
            if touched {
                page_mut.sleep_counter[brick] = 0;
                page_mut.active_bricks[brick >> 5] |= 1u32 << (brick & 31);
                updated_pages.insert(page_index);
            } else {
                let count = page_mut.sleep_counter[brick].saturating_add(1);
                page_mut.sleep_counter[brick] = count;
                if count >= FLUID_SLEEP_TICKS {
                    page_mut.active_bricks[brick >> 5] &= !(1u32 << (brick & 31));
                    self.settled_bricks.insert((page_mut.coord, brick));
                }
            }
        }
        for (&page_index, touched) in touched_pages {
            let page_mut = &mut self.pages[page_index];
            for brick in 0..1024usize {
                if touched[brick] {
                    page_mut.sleep_counter[brick] = 0;
                    page_mut.active_bricks[brick >> 5] |= 1u32 << (brick & 31);
                    updated_pages.insert(page_index);
                }
            }
        }

        let mut updated_chunks = 0u32;
        let mut to_release = Vec::new();
        for (&coord, storage) in &self.chunks {
            if let FluidChunkStorage::Dense(page_index) = *storage {
                if updated_pages.contains(&page_index) {
                    updated_chunks += 1;
                } else if self.pages[page_index].active_bricks.iter().all(|&w| w == 0)
                    && self.pages[page_index].mass.iter().all(|&m| m == 0)
                {
                    to_release.push(coord);
                }
            }
        }
        for page_index in updated_pages {
            let coord = self.pages[page_index].coord;
            self.mark_dirty(coord, page_index);
        }
        for coord in to_release {
            self.release_dense_page(coord, FluidChunkStorage::Drained);
        }
        updated_chunks
    }

    fn mark_dirty(&mut self, coord: ChunkCoordinate, page_index: usize) {
        self.revision_counter = self.revision_counter.wrapping_add(1);
        self.pages[page_index].dirty_revision = self.revision_counter;
        self.dirty_chunks.insert(coord);
    }
}

pub fn fluid_local_index(local_x: usize, local_y: usize, local_z: usize) -> usize {
    local_y | (local_z << 5) | (local_x << 10)
}

pub fn fluid_local_coord(index: usize) -> (usize, usize, usize) {
    (index >> 10, index & 31, (index >> 5) & 31)
}

pub fn fluid_brick_index(local_x: usize, local_y: usize, local_z: usize) -> usize {
    (local_x >> 2) | ((local_z >> 2) << 3) | ((local_y >> 1) << 6)
}

pub fn fluid_chunk_and_local(world_voxel: [i32; 3]) -> (ChunkCoordinate, [usize; 3]) {
    let chunk_coord = [
        floor_div_i32(world_voxel[0], CHUNK_SIZE),
        floor_div_i32(world_voxel[1], CHUNK_SIZE),
        floor_div_i32(world_voxel[2], CHUNK_SIZE),
    ];
    let local = [
        (world_voxel[0] - chunk_coord[0] * CHUNK_SIZE) as usize,
        (world_voxel[1] - chunk_coord[1] * CHUNK_SIZE) as usize,
        (world_voxel[2] - chunk_coord[2] * CHUNK_SIZE) as usize,
    ];
    (chunk_coord, local)
}

pub(crate) fn hydrostatic_mass(head_mass: i32) -> i32 {
    let unit = FLUID_MASS_UNIT as i64;
    let compression = FLUID_MAX_COMPRESSION_PER_LAYER as i64;
    let head = head_mass.max(0) as i64;
    let target = unit + (head * compression) / unit;
    target.min(FLUID_MASS_HARD_CAP as i64) as i32
}

fn page_runs(page: &FluidDensePage) -> Vec<DormantFluidRun> {
    let mut runs = Vec::new();
    let mut index = 0usize;
    while index < CHUNK_VOXEL_COUNT {
        let fluid = page.fluid_id[index];
        let mass = page.mass[index];
        if fluid == 0 || mass == 0 {
            index += 1;
            continue;
        }
        let boundary_flags = page.boundary_flags[index];
        let body_id = page.global_body_of(index);
        let start = index;
        let mut count = 1usize;
        while index + count < CHUNK_VOXEL_COUNT
            && count < u16::MAX as usize
            && page.fluid_id[index + count] == fluid
            && page.mass[index + count] == mass
            && page.boundary_flags[index + count] == boundary_flags
            && page.global_body_of(index + count) == body_id
        {
            count += 1;
        }
        runs.push(DormantFluidRun {
            start_index: start as u16,
            count: count as u16,
            fluid_id: fluid,
            mass,
            boundary_flags,
            body_id,
        });
        index += count;
    }
    runs
}

#[allow(clippy::too_many_arguments)]
fn push_vertical_flux(
    bottom_page: usize,
    bottom_idx: usize,
    bottom_mass: i32,
    bottom_fluid: u8,
    top_page: usize,
    top_idx: usize,
    top_mass: i32,
    top_fluid: u8,
    fluxes: &mut Vec<(usize, usize, usize, usize, i32, u8, i8, i8)>,
    outgoing_flat: &mut [i32],
    dirty_outgoing: &mut Vec<usize>,
) {
    if bottom_fluid != 0 && top_fluid != 0 && bottom_fluid != top_fluid {
        return;
    }
    let flux_up = stable_bottom_mass(bottom_mass + top_mass) - bottom_mass;
    let submerged = bottom_mass >= FLUID_MASS_UNIT as i32 && top_mass > 0;
    if submerged && flux_up.abs() <= FLUID_VERTICAL_COMPRESSION_THRESHOLD {
        return;
    }
    if flux_up < 0 && bottom_fluid != 0 {
        let raw = if top_mass == 0 {
            let pressure_limit = (FLUID_MASS_UNIT as i32) + FLUID_UPWARD_PRESSURE_THRESHOLD;
            if bottom_mass <= pressure_limit {
                return;
            }
            (-flux_up).min(bottom_mass - pressure_limit)
        } else {
            (-flux_up).min(bottom_mass)
        };
        let f = if submerged && raw > 0 {
            (raw / 2).max(1)
        } else {
            raw
        };
        if f > 0 {
            fluxes.push((bottom_page, bottom_idx, top_page, top_idx, f, bottom_fluid, 0, 0));
            let flat = bottom_page * CHUNK_VOXEL_COUNT + bottom_idx;
            if outgoing_flat[flat] == 0 {
                dirty_outgoing.push(flat);
            }
            outgoing_flat[flat] += f;
        }
    } else if flux_up > 0 && top_fluid != 0 {
        let raw = flux_up.min(top_mass);
        let f = if submerged && raw > 0 {
            (raw / 2).max(1)
        } else if raw > FALLING_SPLIT_MIN_MASS {
            raw - raw / FALLING_RETENTION_DIVISOR
        } else {
            raw
        };
        if f > 0 {
            fluxes.push((top_page, top_idx, bottom_page, bottom_idx, f, top_fluid, 0, 0));
            let flat = top_page * CHUNK_VOXEL_COUNT + top_idx;
            if outgoing_flat[flat] == 0 {
                dirty_outgoing.push(flat);
            }
            outgoing_flat[flat] += f;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_lateral_flux(
    a_page: usize,
    a_idx: usize,
    a_mass: i32,
    a_fluid: u8,
    a_drain: u8,
    b_page: usize,
    b_idx: usize,
    b_mass: i32,
    b_fluid: u8,
    b_drain: u8,
    dir_x: i8,
    dir_z: i8,
    fluxes: &mut Vec<(usize, usize, usize, usize, i32, u8, i8, i8)>,
    outgoing_flat: &mut [i32],
    dirty_outgoing: &mut Vec<usize>,
) {
    if a_fluid != 0 && b_fluid != 0 && a_fluid != b_fluid {
        return;
    }
    let net_flux = net_lateral_flux(a_mass, b_mass, a_drain, b_drain);
    let (source_page, source_index, destination_page, destination_index, fluid, sign) =
        if net_flux > 0 {
            (a_page, a_idx, b_page, b_idx, a_fluid, 1)
        } else {
            (b_page, b_idx, a_page, a_idx, b_fluid, -1)
        };
    if net_flux == 0 || fluid == 0 {
        return;
    }
    let amount = net_flux.abs();
    fluxes.push((
        source_page,
        source_index,
        destination_page,
        destination_index,
        amount,
        fluid,
        dir_x * sign,
        dir_z * sign,
    ));
    let flat = source_page * CHUNK_VOXEL_COUNT + source_index;
    if outgoing_flat[flat] == 0 {
        dirty_outgoing.push(flat);
    }
    outgoing_flat[flat] += amount;
}

#[allow(clippy::too_many_arguments)]
fn cell_below_is_open<F>(
    chunks: &HashMap<ChunkCoordinate, FluidChunkStorage>,
    pages: &[FluidDensePage],
    target_page: usize,
    local_x: usize,
    local_y: usize,
    local_z: usize,
    world_pos: [i32; 3],
    is_solid: &F,
) -> bool
where
    F: Fn([i32; 3]) -> bool,
{
    let below_world = [world_pos[0], world_pos[1] - 1, world_pos[2]];
    if is_solid(below_world) {
        return false;
    }
    if local_y > 0 {
        return pages[target_page].mass[fluid_local_index(local_x, local_y - 1, local_z)]
            < FLUID_BELOW_OPEN_MAX_MASS;
    }
    let (below_coord, below_local) = fluid_chunk_and_local(below_world);
    match chunks.get(&below_coord) {
        Some(FluidChunkStorage::Dense(below_page)) => {
            pages[*below_page].mass[fluid_local_index(below_local[0], below_local[1], below_local[2])]
                < FLUID_BELOW_OPEN_MAX_MASS
        }
        Some(FluidChunkStorage::UniformStatic {
            surface_local_y, ..
        }) => below_local[1] > *surface_local_y as usize,
        Some(FluidChunkStorage::Empty | FluidChunkStorage::Drained) | None => true,
    }
}

fn effective_drain(stored_drain: u8, below_open: bool) -> u8 {
    if below_open {
        0
    } else {
        stored_drain
    }
}

fn current_pull(source_mass: i32, destination_mass: i32, destination_drain: u8) -> i32 {
    if destination_drain >= FLUID_CURRENT_PULL_RANGE {
        return 0;
    }
    let capacity = (FLUID_MASS_UNIT as i32 - destination_mass).max(0);
    let range = FLUID_CURRENT_PULL_RANGE as i32;
    let strength = range - destination_drain as i32;
    let divisor = if destination_drain == 0 {
        DRAIN_ENTRY_DIVISOR
    } else {
        CURRENT_PULL_DIVISOR
    };
    let demand = (source_mass.min(FLUID_MASS_UNIT as i32) * strength) / (range * divisor);
    (demand * capacity) / FLUID_MASS_UNIT as i32
}

fn net_lateral_flux(first_mass: i32, second_mass: i32, first_drain: u8, second_drain: u8) -> i32 {
    let pull = match second_drain.cmp(&first_drain) {
        std::cmp::Ordering::Less => current_pull(first_mass, second_mass, second_drain),
        std::cmp::Ordering::Greater => -current_pull(second_mass, first_mass, first_drain),
        std::cmp::Ordering::Equal => 0,
    };
    let difference = first_mass - second_mass;
    if pull == 0 && difference.abs() <= FLUID_LATERAL_EQUILIBRIUM_THRESHOLD {
        return 0;
    }
    let flux = difference / LATERAL_DIFFUSION_DIVISOR + pull;
    let (source_mass, destination_mass, destination_drain) = if flux > 0 {
        (first_mass, second_mass, second_drain)
    } else {
        (second_mass, first_mass, first_drain)
    };
    if destination_mass == 0
        && destination_drain > FILM_DRAIN_DISTANCE
        && source_mass <= FLUID_MIN_LATERAL_SPREAD_MASS
    {
        return 0;
    }
    flux.clamp(-second_mass, first_mass)
}

fn stable_bottom_mass(total: i32) -> i32 {
    let unit = FLUID_MASS_UNIT as i64;
    let compression = FLUID_MAX_COMPRESSION_PER_LAYER as i64;
    let total_wide = total as i64;
    if total_wide <= unit {
        return total;
    }
    let target = if total_wide < 2 * unit + compression {
        (unit * unit + total_wide * compression) / (unit + compression)
    } else {
        (total_wide + compression) / 2
    };
    target.clamp(unit, total_wide.min(FLUID_MASS_HARD_CAP as i64)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_fluid_bodies::WaterBodyRegistry;

    #[test]
    fn closed_conservation_and_symmetry_in_dense_chunk() {
        let mut manager = FluidManager::new(4, 4096);
        let center_x = 16;
        let center_z = 16;
        for y in 2..6 {
            manager.add_mass([center_x, y, center_z], 1, FLUID_MASS_UNIT as i32);
        }
        let initial = manager.total_dense_mass();
        let is_solid = |p: [i32; 3]| p[1] < 1;

        for _ in 0..24 {
            manager.step_simulation(is_solid);
            assert_eq!(manager.total_dense_mass(), initial);
        }

        for dx in 1..4 {
            for dz in 0..4 {
                let px = manager.fluid_sample_at([center_x + dx, 1, center_z + dz]).mass;
                let nx = manager.fluid_sample_at([center_x - dx, 1, center_z + dz]).mass;
                assert_eq!(px, nx);
            }
        }
    }

    #[test]
    fn displacement_and_dormant_roundtrip_preserve_mass() {
        let mut manager = FluidManager::new(4, 4096);
        manager.add_mass([5, 5, 5], 1, FLUID_MASS_UNIT as i32);
        let before = manager.total_dense_mass();
        let unplaced = manager.displace_solid_bfs([5, 5, 5], |p| p == [5, 5, 5]);
        assert_eq!(unplaced, 0);
        assert_eq!(manager.total_dense_mass(), before);

        manager.dehydrate_chunk([0, 0, 0]);
        assert_eq!(manager.dense_page_count(), 0);
        assert!(manager.hydrate_chunk([0, 0, 0]));
        assert_eq!(manager.total_dense_mass(), before);
    }

    #[test]
    fn cross_chunk_flow_conserves_mass() {
        let mut manager = FluidManager::new(8, 4096);
        manager.add_mass([31, 4, 16], 1, FLUID_MASS_UNIT as i32);
        let initial = manager.total_dense_mass();
        let is_solid = |p: [i32; 3]| p[1] < 4;

        for _ in 0..12 {
            manager.step_simulation(is_solid);
            assert_eq!(manager.total_dense_mass(), initial);
        }

        let flowed_into_neighbor = manager.fluid_sample_at([32, 4, 16]).mass;
        assert!(flowed_into_neighbor > 0);
    }

    #[test]
    fn budgeted_active_bricks_conserve_mass_across_ticks() {
        let mut manager = FluidManager::new(8, 4);
        for y in 2..6 {
            manager.add_mass([31, y, 16], 1, FLUID_MASS_UNIT as i32);
        }
        let initial = manager.total_dense_mass();
        let is_solid = |p: [i32; 3]| p[1] < 2;

        for _ in 0..24 {
            manager.step_simulation(is_solid);
            assert_eq!(manager.total_dense_mass(), initial);
        }

        assert!(manager.fluid_sample_at([32, 2, 16]).mass > 0);
    }

    #[test]
    fn water_settles_and_sleeps_with_equilibrium_threshold() {
        let mut manager = FluidManager::new(4, 64);
        for x in 10..14 {
            for z in 10..14 {
                manager.add_mass([x, 4, z], 1, FLUID_MASS_UNIT as i32);
            }
        }
        let initial = manager.total_dense_mass();
        let is_solid = |p: [i32; 3]| {
            p[1] < 4 || p[0] < 9 || p[0] > 16 || p[2] < 9 || p[2] > 16
        };
        for _ in 0..80 {
            manager.step_simulation(is_solid);
            assert_eq!(manager.total_dense_mass(), initial);
        }
        assert!(!manager.has_active_dense_pages());
    }

    #[test]
    fn periodic_frontier_audit_wakes_overhanging_sleeping_water() {
        let mut manager = FluidManager::new(4, 64);
        for x in 10..12 {
            for z in 10..12 {
                for y in 4..6 {
                    manager.add_mass([x, y, z], 1, FLUID_MASS_UNIT as i32);
                }
            }
        }
        let initial = manager.total_dense_mass();
        let is_solid_walled = |p: [i32; 3]| {
            p[1] < 4 || p[0] < 10 || p[0] > 11 || p[2] < 10 || p[2] > 11
        };
        for _ in 0..40 {
            manager.step_simulation(is_solid_walled);
        }
        assert!(!manager.has_active_dense_pages());

        let is_solid_opened = |p: [i32; 3]| {
            p[1] < 4 || p[0] < 10 || p[0] > 13 || p[2] < 10 || p[2] > 11
        };
        let woken = manager.audit_sleeping_frontiers(&[[0, 0, 0]], is_solid_opened);
        assert!(woken > 0);
        assert!(manager.has_active_dense_pages());

        manager.step_simulation(is_solid_opened);
        assert_eq!(manager.total_dense_mass(), initial);
        assert!(manager.fluid_sample_at([12, 4, 10]).mass > 0);
    }

    #[test]
    fn dam_break_transfers_mass_without_large_jumps_or_flicker() {
        let mut manager = FluidManager::new(4, 65536);
        for x in 0..8 {
            for y in 1..=3 {
                for z in 0..8 {
                    manager.add_mass([x, y, z], 1, FLUID_MASS_UNIT as i32);
                }
            }
        }
        let initial = manager.total_dense_mass();
        let is_solid = |p: [i32; 3]| {
            p[1] < 1 || p[0] < 0 || p[0] >= 24 || p[2] < 0 || p[2] >= 8
        };
        let cells: Vec<[i32; 3]> = (0..24)
            .flat_map(|x| (1..=4).flat_map(move |y| (0..8).map(move |z| [x, y, z])))
            .collect();
        let mut previous_mass: Vec<i32> = cells
            .iter()
            .map(|&cell| manager.fluid_sample_at(cell).mass as i32)
            .collect();
        let mut previous_delta = vec![0i32; cells.len()];
        let mut largest_jump = 0;
        let mut direction_flips = 0;
        for _ in 0..800 {
            manager.step_simulation(is_solid);
            for (index, &cell) in cells.iter().enumerate() {
                let mass = manager.fluid_sample_at(cell).mass as i32;
                let delta = mass - previous_mass[index];
                largest_jump = largest_jump.max(delta.abs());
                if delta * previous_delta[index] < 0
                    && delta.abs() > 32
                    && previous_delta[index].abs() > 32
                {
                    direction_flips += 1;
                }
                previous_mass[index] = mass;
                previous_delta[index] = delta;
            }
        }
        assert_eq!(manager.total_dense_mass(), initial);
        assert!(!manager.has_active_dense_pages());
        assert!(largest_jump <= FLUID_MASS_UNIT as i32 / 2);
        assert!(direction_flips <= 400);
    }

    #[test]
    fn surface_never_pops_above_initial_level_and_current_accelerates_drain() {
        let mut manager = FluidManager::new(4, 128);
        for x in 10..=15 {
            for z in 10..=15 {
                for y in 4..=5 {
                    manager.add_mass([x, y, z], 1, FLUID_MASS_UNIT as i32);
                }
            }
        }
        let initial = manager.total_dense_mass();
        let is_solid = |p: [i32; 3]| {
            p[1] < 4 || p[0] < 10 || p[0] > 20 || p[2] < 10 || p[2] > 15
        };

        for _ in 0..40 {
            manager.step_simulation(is_solid);
            assert_eq!(manager.total_dense_mass(), initial);
            for x in 10..=20 {
                for z in 10..=15 {
                    assert_eq!(manager.fluid_sample_at([x, 6, z]).mass, 0);
                }
            }
        }

        let drained_mass: u64 = (16..=20)
            .flat_map(|x| (10..=15).map(move |z| (x, z)))
            .map(|(x, z)| manager.fluid_sample_at([x, 4, z]).mass as u64)
            .sum();
        assert!(drained_mass > (FLUID_MASS_UNIT as u64) * 4);
    }

    #[test]
    fn elevated_basin_drains_fast_into_lower_basin_without_ledge_carpet() {
        let mut manager = FluidManager::new(4, 256);
        for x in 10..=15 {
            for z in 10..=13 {
                for y in 6..=7 {
                    manager.add_mass([x, y, z], 1, FLUID_MASS_UNIT as i32);
                }
            }
        }
        let initial = manager.total_dense_mass();
        let is_solid = |p: [i32; 3]| {
            let [x, y, z] = p;
            if (10..=15).contains(&x) && (10..=13).contains(&z) {
                return y < 6;
            }
            if (16..=17).contains(&x) && (11..=12).contains(&z) {
                return y < 6;
            }
            if (18..=22).contains(&x) && (10..=13).contains(&z) {
                return y < 2;
            }
            true
        };

        for _ in 0..80 {
            manager.step_simulation(is_solid);
            assert_eq!(manager.total_dense_mass(), initial);
            for x in 10..=22 {
                for z in 10..=13 {
                    assert_eq!(manager.fluid_sample_at([x, 8, z]).mass, 0);
                }
            }
        }

        let lower_basin_mass: u64 = (18..=22)
            .flat_map(|x| (10..=13).flat_map(move |z| (2..=5).map(move |y| (x, y, z))))
            .map(|(x, y, z)| manager.fluid_sample_at([x, y, z]).mass as u64)
            .sum();
        assert!(lower_basin_mass > (FLUID_MASS_UNIT as u64) * 16);
    }

    #[test]
    fn drained_lake_stays_drained_on_neighbor_touch_and_reload() {
        let mut manager = FluidManager::new(4, 256);
        let mut bodies = crate::voxel_fluid_bodies::WaterBodyRegistry::new();
        let page_idx = manager.ensure_dense_page([0, 0, 0]).unwrap();
        let idx = fluid_local_index(10, 4, 10);
        manager.pages[page_idx].fluid_id[idx] = 1;
        manager.pages[page_idx].mass[idx] = FLUID_MASS_UNIT;
        manager.pages[page_idx].wake_voxel(10, 4, 10);
        manager.add_mass([10, 4, 10], 1, -(FLUID_MASS_UNIT as i32));
        for _ in 0..FLUID_SLEEP_TICKS + 2 {
            manager.step_simulation(|p| p[1] < 4);
        }
        assert_eq!(manager.chunks.get(&[0, 0, 0]), Some(&FluidChunkStorage::Drained));
        let generated_water = GeneratedWater::uniform([0, 0], 0, 8);
        let hydrated = manager.hydrate_chunk_from_generation(
            [0, 0, 0],
            &generated_water,
            &|p| p[1] < 1,
            &mut bodies,
        );
        assert!(!hydrated);
        manager.dehydrate_chunk([0, 0, 0]);
        assert!(manager.dormant_store.is_chunk_drained([0, 0, 0]));
        assert!(!manager.hydrate_chunk([0, 0, 0]));
        assert_eq!(manager.chunks.get(&[0, 0, 0]), Some(&FluidChunkStorage::Drained));
    }

    #[test]
    fn dormant_runs_survive_full_pool_and_preserve_ocean_metadata() {
        let mut manager = FluidManager::new(1, 64);
        let page_idx = manager.ensure_dense_page([0, 0, 0]).unwrap();
        let idx = fluid_local_index(0, 4, 0);
        manager.pages[page_idx].fluid_id[idx] = 1;
        manager.pages[page_idx].mass[idx] = FLUID_MASS_UNIT;
        manager.pages[page_idx].boundary_flags[idx] = FLUID_BOUNDARY_OCEAN;
        manager.pages[page_idx].local_body_id[idx] = manager.pages[page_idx].intern_body_id(42);
        manager.dehydrate_chunk([0, 0, 0]);
        let _ = manager.ensure_dense_page([1, 0, 0]).unwrap();
        assert!(!manager.hydrate_chunk([0, 0, 0]));
        assert!(manager.dormant_store.contains_chunk([0, 0, 0]));
        manager.release_dense_page([1, 0, 0], FluidChunkStorage::Empty);
        let reloaded = manager.ensure_dense_page([0, 0, 0]).unwrap();
        assert_eq!(manager.pages[reloaded].boundary_flags[idx], FLUID_BOUNDARY_OCEAN);
        assert_eq!(manager.pages[reloaded].global_body_of(idx), 42);
        assert_eq!(manager.pages[reloaded].mass[idx], FLUID_MASS_UNIT);
    }

    #[test]
    fn add_mass_preserves_fluid_id_on_zero_removal_and_rejects_mismatch() {
        let mut manager = FluidManager::new(2, 64);
        assert_eq!(manager.add_mass([5, 5, 5], 1, FLUID_MASS_UNIT as i32), FLUID_MASS_UNIT as i32);
        assert_eq!(manager.add_mass([5, 5, 5], 0, -200), -200);
        let sample = manager.fluid_sample_at([5, 5, 5]);
        assert_eq!(sample.fluid_id, 1);
        assert_eq!(sample.mass, FLUID_MASS_UNIT - 200);
        assert_eq!(manager.add_mass([5, 5, 5], 2, 100), 0);
        assert_eq!(manager.add_mass([5, 5, 5], 2, -100), 0);
    }

    #[test]
    fn stable_bottom_mass_matches_hydrostatic_compression() {
        assert_eq!(stable_bottom_mass(4096), 2056);
        assert_eq!(hydrostatic_mass(0), FLUID_MASS_UNIT as i32);
        assert_eq!(
            hydrostatic_mass(FLUID_MASS_UNIT as i32),
            (FLUID_MASS_UNIT + FLUID_MAX_COMPRESSION_PER_LAYER) as i32
        );
    }

    #[test]
    fn open_ocean_touch_sleeps_on_single_page_without_pumping() {
        let mut manager = FluidManager::new(16, 4096);
        let mut bodies = crate::voxel_fluid_bodies::WaterBodyRegistry::new();
        let sea_level = 20i32;
        let ocean_body = bodies.allocate_body(1, true);
        let page_idx = manager.ensure_dense_page([0, 0, 0]).unwrap();
        let local_body = manager.pages[page_idx].intern_body_id(ocean_body);
        for x in 0..32usize {
            for z in 0..32usize {
                for y in 4..20usize {
                    let idx = fluid_local_index(x, y, z);
                    let head_mass = (sea_level - 1 - y as i32).max(0) * FLUID_MASS_UNIT as i32;
                    manager.pages[page_idx].fluid_id[idx] = 1;
                    manager.pages[page_idx].mass[idx] = hydrostatic_mass(head_mass) as u16;
                    manager.pages[page_idx].local_body_id[idx] = local_body;
                    manager.pages[page_idx].drain_dist[idx] = FLUID_DRAIN_NONE;
                    if x == 0 || x == 31 || z == 0 || z == 31 {
                        manager.pages[page_idx].boundary_flags[idx] = FLUID_BOUNDARY_OCEAN;
                    }
                }
            }
        }
        manager.pages[page_idx].wake_voxel(16, 19, 16);
        let is_solid = |p: [i32; 3]| p[1] < 4;
        for _ in 0..16 {
            manager.apply_boundary_conditions(sea_level, &[], &bodies);
            manager.step_simulation(is_solid);
        }
        assert_eq!(manager.dense_page_count(), 1);
        assert!(!manager.has_active_dense_pages());
        assert_eq!(manager.fluid_sample_at([16, 20, 16]).mass, 0);
    }

    #[test]
    fn ocean_seabed_hole_settles_without_cascade() {
        let mut manager = FluidManager::new(16, 4096);
        let mut bodies = crate::voxel_fluid_bodies::WaterBodyRegistry::new();
        let sea_level = 20i32;
        let ocean_body = bodies.allocate_body(1, true);
        let page_idx = manager.ensure_dense_page([0, 0, 0]).unwrap();
        let local_body = manager.pages[page_idx].intern_body_id(ocean_body);
        for x in 0..32usize {
            for z in 0..32usize {
                for y in 4..20usize {
                    let idx = fluid_local_index(x, y, z);
                    let head_mass = (sea_level - 1 - y as i32).max(0) * FLUID_MASS_UNIT as i32;
                    manager.pages[page_idx].fluid_id[idx] = 1;
                    manager.pages[page_idx].mass[idx] = hydrostatic_mass(head_mass) as u16;
                    manager.pages[page_idx].local_body_id[idx] = local_body;
                    manager.pages[page_idx].drain_dist[idx] = FLUID_DRAIN_NONE;
                    if x == 0 || x == 31 || z == 0 || z == 31 {
                        manager.pages[page_idx].boundary_flags[idx] = FLUID_BOUNDARY_OCEAN;
                    }
                }
            }
        }
        let is_solid = |p: [i32; 3]| {
            let in_hole = (15..=17).contains(&p[0])
                && (15..=17).contains(&p[2])
                && (1..=3).contains(&p[1]);
            !in_hole && p[1] < 4
        };
        for x in 15..=17 {
            for z in 15..=17 {
                manager.pages[page_idx].wake_voxel(x, 4, z);
            }
        }
        for _ in 0..120 {
            manager.apply_boundary_conditions(sea_level, &[], &bodies);
            manager.step_simulation(is_solid);
        }
        assert_eq!(manager.dense_page_count(), 1);
        assert_eq!(manager.fluid_sample_at([16, 20, 16]).mass, 0);
    }

    #[test]
    fn flow_xz_decays_to_zero_before_sleep() {
        let mut manager = FluidManager::new(4, 64);
        for x in 10..14 {
            for z in 10..14 {
                manager.add_mass([x, 4, z], 1, FLUID_MASS_UNIT as i32);
            }
        }
        let is_solid = |p: [i32; 3]| p[1] < 4 || p[0] < 9 || p[0] > 16 || p[2] < 9 || p[2] > 16;
        for _ in 0..120 {
            manager.step_simulation(is_solid);
        }
        assert!(!manager.has_active_dense_pages());
        for x in 9..=16 {
            for z in 9..=16 {
                assert_eq!(manager.fluid_sample_at([x, 4, z]).flow_xz, [0.0, 0.0]);
            }
        }
    }

    fn manager_with_generated_lake() -> (FluidManager, WaterBodyRegistry) {
        let mut manager = FluidManager::new(8, 4096);
        manager.generated_water = GeneratedWater::uniform([0, 0], 3, 20);
        let mut bodies = WaterBodyRegistry::new();
        let generated_water = manager.generated_water.clone();
        assert!(manager.hydrate_chunk_from_generation(
            [1, 0, 1],
            &generated_water,
            &is_lake_solid,
            &mut bodies,
        ));
        (manager, bodies)
    }

    fn is_lake_solid(world: [i32; 3]) -> bool {
        world[1] <= 3
    }

    fn step_with_generated_neighbors(manager: &mut FluidManager, bodies: &mut WaterBodyRegistry) {
        let generated_water = manager.generated_water.clone();
        manager.step_simulation_with_seeder(is_lake_solid, |fluid, coord| {
            if !fluid.hydrate_chunk_from_generation(
                coord,
                &generated_water,
                &is_lake_solid,
                bodies,
            ) {
                let _ = fluid.ensure_dense_page(coord);
            }
        });
    }

    #[test]
    fn resting_water_does_not_load_or_wake_its_equal_neighbors() {
        let (mut manager, mut bodies) = manager_with_generated_lake();
        assert_eq!(
            manager.audit_sleeping_frontiers(&[[1, 0, 1]], is_lake_solid),
            0
        );
        manager
            .pages
            .iter_mut()
            .filter(|page| page.coord == [1, 0, 1])
            .for_each(|page| page.wake_voxel(0, 10, 16));
        for _ in 0..FLUID_SLEEP_TICKS + 2 {
            step_with_generated_neighbors(&mut manager, &mut bodies);
        }
        assert_eq!(manager.dense_page_count(), 1);
        assert!(!manager.has_active_dense_pages());
    }

    #[test]
    fn border_water_that_drops_still_pulls_in_its_neighbor() {
        let (mut manager, mut bodies) = manager_with_generated_lake();
        manager.add_mass([32, 10, 48], 1, -(FLUID_MASS_UNIT as i32 / 2));
        step_with_generated_neighbors(&mut manager, &mut bodies);
        assert!(matches!(
            manager.chunks.get(&[0, 0, 1]),
            Some(FluidChunkStorage::Dense(_))
        ));
    }

    #[test]
    fn resting_dormant_water_returns_asleep() {
        let (mut manager, _) = manager_with_generated_lake();
        let resting_mass = manager.total_dense_mass();
        manager.dehydrate_chunk([1, 0, 1]);
        assert_eq!(
            manager.settled_mass_at([40, 10, 40]),
            manager
                .generated_water
                .column_at(40, 40)
                .map_or(0, |column| column.mass_at(10))
        );
        assert!(manager.hydrate_chunk([1, 0, 1]));
        assert!(!manager.has_active_dense_pages());
        assert_eq!(manager.total_dense_mass(), resting_mass);
        manager
            .pages
            .iter_mut()
            .filter(|page| page.coord == [1, 0, 1])
            .for_each(|page| page.wake_voxel(8, 10, 8));
        manager.dehydrate_chunk([1, 0, 1]);
        assert!(manager.hydrate_chunk([1, 0, 1]));
        assert!(manager.has_active_dense_pages());
    }

    #[test]
    fn distinct_fluid_ids_never_mix_in_simulation() {
        let mut manager = FluidManager::new(2, 64);
        manager.add_mass([10, 4, 10], 1, FLUID_MASS_UNIT as i32);
        manager.add_mass([11, 4, 10], 2, (FLUID_MASS_UNIT / 2) as i32);
        let is_solid = |p: [i32; 3]| p[1] < 4 || p[0] < 10 || p[0] > 11 || p[2] != 10;
        for _ in 0..20 {
            manager.step_simulation(is_solid);
        }
        let a = manager.fluid_sample_at([10, 4, 10]);
        let b = manager.fluid_sample_at([11, 4, 10]);
        assert_eq!(a.fluid_id, 1);
        assert_eq!(a.mass, FLUID_MASS_UNIT);
        assert_eq!(b.fluid_id, 2);
        assert_eq!(b.mass, FLUID_MASS_UNIT / 2);
    }
}

impl FluidManager {
    pub fn apply_boundary_conditions(
        &mut self,
        sea_level: i32,
        springs: &[crate::voxel_hydrology::SpringSource],
        bodies: &crate::voxel_fluid_bodies::WaterBodyRegistry,
    ) {
        let dense_coords: Vec<ChunkCoordinate> = self
            .chunks
            .iter()
            .filter_map(|(&coord, storage)| match storage {
                FluidChunkStorage::Dense(index) if self.pages[*index].has_active_bricks() => {
                    Some(coord)
                }
                _ => None,
            })
            .collect();

        for coord in dense_coords {
            let Some(FluidChunkStorage::Dense(page_index)) = self.chunks.get(&coord).copied() else {
                continue;
            };
            let origin_y = coord[1] * CHUNK_SIZE;
            let page = &mut self.pages[page_index];
            for x in 0..CHUNK_SIZE as usize {
                for z in 0..CHUNK_SIZE as usize {
                    for y in 0..CHUNK_SIZE as usize {
                        let idx = fluid_local_index(x, y, z);
                        let flags = page.boundary_flags[idx];
                        if flags == 0 {
                            continue;
                        }
                        let world_y = origin_y + y as i32;
                        if (flags & FLUID_BOUNDARY_OCEAN) != 0 {
                            let body_id = page.global_body_of(idx);
                            let is_open = bodies
                                .bodies
                                .get(&body_id)
                                .map(|b| b.is_open_ocean)
                                .unwrap_or(false);
                            if is_open {
                                if world_y < sea_level {
                                    let head_mass =
                                        (sea_level - 1 - world_y).max(0) * FLUID_MASS_UNIT as i32;
                                    let target = hydrostatic_mass(head_mass) as u16;
                                    let diff = (target as i32) - (page.mass[idx] as i32);
                                    if diff.abs() > FLUID_VERTICAL_COMPRESSION_THRESHOLD {
                                        page.mass[idx] = target;
                                        if page.fluid_id[idx] == 0 {
                                            page.fluid_id[idx] = 1;
                                        }
                                        page.wake_voxel(x, y, z);
                                    }
                                } else if page.mass[idx] > 0 {
                                    page.mass[idx] = 0;
                                    page.fluid_id[idx] = 0;
                                    page.drain_dist[idx] = FLUID_DRAIN_NONE;
                                    page.wake_voxel(x, y, z);
                                }
                            }
                        }
                        if (flags & FLUID_BOUNDARY_SINK_OUTFLOW) != 0 && page.mass[idx] > FLUID_MASS_UNIT {
                            page.mass[idx] = FLUID_MASS_UNIT;
                            page.wake_voxel(x, y, z);
                        }
                    }
                }
            }
        }

        for spring in springs {
            let world_voxel = [spring.world_x, spring.head_y - 1, spring.world_z];
            let (coord, _) = fluid_chunk_and_local(world_voxel);
            if !matches!(self.chunks.get(&coord), Some(FluidChunkStorage::Dense(_))) {
                continue;
            }
            let current = self.fluid_sample_at(world_voxel);
            if current.mass < FLUID_MASS_UNIT {
                let inject = (spring.discharge_per_tick as i32)
                    .min((FLUID_MASS_UNIT - current.mass) as i32);
                self.add_mass(world_voxel, spring.fluid_id, inject);
            }
        }
    }

    pub fn on_voxel_edit<F>(
        &mut self,
        world_voxel: [i32; 3],
        new_block_is_solid: bool,
        is_solid: F,
        bodies: &mut crate::voxel_fluid_bodies::WaterBodyRegistry,
    ) -> u32
    where
        F: Fn([i32; 3]) -> bool,
    {
        if new_block_is_solid {
            let unplaced = self.displace_solid_bfs(world_voxel, is_solid);
            bodies.enqueue_event(crate::voxel_fluid_bodies::WaterBodyTopologyEvent::SolidPlaced {
                world_voxel,
            });
            return unplaced;
        }
        for offset in CARDINAL_NEIGHBORS_6 {
            let neighbor = [
                world_voxel[0] + offset[0],
                world_voxel[1] + offset[1],
                world_voxel[2] + offset[2],
            ];
            let (coord, local) = fluid_chunk_and_local(neighbor);
            if matches!(
                self.chunks.get(&coord),
                Some(FluidChunkStorage::UniformStatic { .. })
            ) {
                let _ = self.ensure_dense_page(coord);
            }
            if let Some(FluidChunkStorage::Dense(page_index)) = self.chunks.get(&coord).copied() {
                self.pages[page_index].wake_voxel(local[0], local[1], local[2]);
            }
        }
        0
    }
}
