use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::time::Duration;

use crate::voxel_fluid::{
    FLUID_BOUNDARY_OCEAN, FLUID_LATERAL_EQUILIBRIUM_THRESHOLD, FLUID_MASS_HARD_CAP,
    FLUID_MASS_UNIT, FLUID_MIN_LATERAL_SPREAD_MASS, FluidChunkStorage, FluidDensePage,
    FluidManager, FluidSolidChunkCache, fluid_brick_index, fluid_chunk_and_local, hydrostatic_mass,
};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};

const MAX_EQUILIBRIUM_CELLS: usize = 1 << 20;
const BODY_PAGE_DIVISOR: usize = 2;
const RESERVED_PAGE_DIVISOR: usize = 4;
const EQUILIBRIUM_CELL_STEP_MASS: i32 = 48;
const MAX_SURVEY_BACKOFF_DOUBLINGS: u32 = 5;
const CHUNK_COLUMNS: usize = (CHUNK_SIZE * CHUNK_SIZE) as usize;
const COLUMN_TOP_BIT: u32 = 31;

// indice da coluna: z | (x << 5) | bit da palavra = y local
type ChunkColumns = [u32; CHUNK_COLUMNS];

pub(crate) trait FluidTerrain {
    fn solid_columns(&self, coord: ChunkCoordinate) -> Option<ChunkColumns>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EquilibriumRefusal {
    NotAtRest,
    MixedFluids,
    OpenOverflow,
    OpenOcean,
    ShallowSpread,
    TooLarge,
    UnknownTerrain,
    NeedsHydration(Vec<ChunkCoordinate>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EquilibriumStepResult {
    InProgress,
    Completed,
    Canceled,
}

#[derive(Clone, Copy, Debug)]
struct EquilibriumCell {
    chunk_slot: u16,
    voxel_index: u16,
    target_mass: u16,
}

#[derive(Clone, Debug)]
struct PlannedChunk {
    cells: Box<ChunkColumns>,
    bricks: [u32; 32],
}

#[derive(Clone, Debug)]
pub(crate) struct FluidEquilibriumPlan {
    fluid_id: u8,
    expected_total_mass: u64,
    cells: Vec<EquilibriumCell>,
    layers: Vec<Range<usize>>,
    chunks: Vec<ChunkCoordinate>,
    planned_chunks: Vec<PlannedChunk>,
}

#[derive(Clone, Copy, Debug)]
struct ColumnSpan {
    coord: ChunkCoordinate,
    column: usize,
    bits: u32,
}

#[derive(Clone, Default)]
struct CellSet {
    chunks: BTreeMap<ChunkCoordinate, Box<ChunkColumns>>,
    cell_count: usize,
}

struct ChunkSurvey {
    is_hydrated: bool,
    open: Box<ChunkColumns>,
    wet: Box<ChunkColumns>,
    other_fluid: Box<ChunkColumns>,
    supporting: Box<ChunkColumns>,
    active: Box<ChunkColumns>,
    ocean: Box<ChunkColumns>,
}

struct BodySurvey<'a, T> {
    manager: &'a FluidManager,
    terrain: &'a T,
    fluid_id: u8,
    chunks: HashMap<ChunkCoordinate, Option<ChunkSurvey>>,
    refusal: Option<EquilibriumRefusal>,
    missing_chunks: Vec<ChunkCoordinate>,
}

struct ConnectedWater {
    total_mass: u64,
    lowest_y: i32,
    highest_y: i32,
}

#[derive(Default)]
pub(crate) struct EquilibriumPlanRunner {
    active_plan: Option<FluidEquilibriumPlan>,
    pending_seeds: VecDeque<[i32; 3]>,
    queued_seeds: HashSet<[i32; 3]>,
    hydrated_chunks: usize,
    consecutive_refusals: u32,
}

impl FluidTerrain for FluidSolidChunkCache {
    fn solid_columns(&self, coord: ChunkCoordinate) -> Option<ChunkColumns> {
        self.chunk_columns(coord).copied()
    }
}

impl FluidEquilibriumPlan {
    pub(crate) fn chunks(&self) -> &[ChunkCoordinate] {
        &self.chunks
    }

    pub(crate) fn step_apply(
        &mut self,
        manager: &mut FluidManager,
        terrain: &impl FluidTerrain,
    ) -> EquilibriumStepResult {
        let _zone = vox_tracy::zone_span("fluid_equilibrium_apply");
        let Some(pages) = self.undisturbed_pages(manager, terrain) else {
            return EquilibriumStepResult::Canceled;
        };
        let Some(mut masses) = self.current_masses(manager, &pages) else {
            return EquilibriumStepResult::Canceled;
        };

        let target_of = |index: usize| self.cells[index].target_mass as i32;
        let surplus: Vec<usize> = self
            .layers
            .iter()
            .rev()
            .map(|layer| {
                layer
                    .clone()
                    .filter(|&i| masses[i] > target_of(i))
                    .collect()
            })
            .find(|cells: &Vec<usize>| !cells.is_empty())
            .unwrap_or_default();
        let deficit: Vec<usize> = self
            .layers
            .iter()
            .map(|layer| {
                layer
                    .clone()
                    .filter(|&i| masses[i] < target_of(i))
                    .collect()
            })
            .find(|cells: &Vec<usize>| !cells.is_empty())
            .unwrap_or_default();
        if surplus.is_empty() || deficit.is_empty() {
            return EquilibriumStepResult::Completed;
        }

        let drains: Vec<(i32, i32)> = surplus
            .iter()
            .map(|&i| {
                (
                    -masses[i],
                    (masses[i] - target_of(i)).min(EQUILIBRIUM_CELL_STEP_MASS),
                )
            })
            .collect();
        let fills: Vec<(i32, i32)> = deficit
            .iter()
            .map(|&i| {
                (
                    masses[i],
                    (target_of(i) - masses[i]).min(EQUILIBRIUM_CELL_STEP_MASS),
                )
            })
            .collect();
        let removable: i64 = drains.iter().map(|cell| i64::from(cell.1)).sum();
        let addable: i64 = fills.iter().map(|cell| i64::from(cell.1)).sum();
        let transfer = removable.min(addable);
        let removals = surplus
            .iter()
            .zip(distribute_evenly(&drains, transfer))
            .map(|(&index, amount)| (index, -amount));
        let additions = deficit
            .iter()
            .zip(distribute_evenly(&fills, transfer))
            .map(|(&index, amount)| (index, amount));
        for (index, change) in removals.chain(additions).filter(|change| change.1 != 0) {
            masses[index] += change;
            let cell = self.cells[index];
            manager.set_resting_mass(
                pages[usize::from(cell.chunk_slot)],
                usize::from(cell.voxel_index),
                self.fluid_id,
                masses[index],
            );
        }
        EquilibriumStepResult::InProgress
    }

    fn undisturbed_pages(
        &self,
        manager: &mut FluidManager,
        terrain: &impl FluidTerrain,
    ) -> Option<Vec<usize>> {
        let mut pages = Vec::with_capacity(self.chunks.len());
        for (&coord, planned) in self.chunks.iter().zip(&self.planned_chunks) {
            let page_index = manager.ensure_dense_page(coord)?;
            let is_active = manager.pages[page_index]
                .active_bricks
                .iter()
                .zip(&planned.bricks)
                .any(|(active, planned)| active & planned != 0);
            let is_blocked = terrain.solid_columns(coord).is_none_or(|solid| {
                solid
                    .iter()
                    .zip(planned.cells.iter())
                    .any(|(solid, planned)| solid & planned != 0)
            });
            if is_active || is_blocked {
                return None;
            }
            pages.push(page_index);
        }
        Some(pages)
    }

    fn current_masses(&self, manager: &FluidManager, pages: &[usize]) -> Option<Vec<i32>> {
        let mut masses = Vec::with_capacity(self.cells.len());
        let mut current_total = 0u64;
        for cell in &self.cells {
            let page = &manager.pages[pages[usize::from(cell.chunk_slot)]];
            let voxel_index = usize::from(cell.voxel_index);
            let mass = page.mass[voxel_index];
            if mass > 0 && page.fluid_id[voxel_index] != self.fluid_id {
                return None;
            }
            current_total += u64::from(mass);
            masses.push(i32::from(mass));
        }
        (current_total == self.expected_total_mass).then_some(masses)
    }

    fn largest_deviation(&self, manager: &FluidManager) -> i32 {
        let pages: Vec<Option<&FluidDensePage>> = self
            .chunks
            .iter()
            .map(|&coord| manager.dense_page(coord))
            .collect();
        self.cells
            .iter()
            .map(|cell| {
                let mass = pages[usize::from(cell.chunk_slot)]
                    .map_or(0, |page| page.mass[usize::from(cell.voxel_index)]);
                (i32::from(mass) - i32::from(cell.target_mass)).abs()
            })
            .max()
            .unwrap_or(0)
    }

    fn wet_cell(&self, manager: &FluidManager) -> Option<[i32; 3]> {
        self.cells.iter().find_map(|cell| {
            let coord = self.chunks[usize::from(cell.chunk_slot)];
            let voxel_index = usize::from(cell.voxel_index);
            (manager.dense_page(coord)?.mass[voxel_index] > 0)
                .then(|| world_of(coord, voxel_index >> 5, (voxel_index & 31) as u32))
        })
    }
}

impl ColumnSpan {
    fn side_spans(self) -> [ColumnSpan; 4] {
        let local_z = self.column & 31;
        let local_x = self.column >> 5;
        let shifted = |axis: usize, step: i32| {
            let mut coord = self.coord;
            coord[axis] += step;
            coord
        };
        let last = CHUNK_SIZE as usize - 1;
        let side = |coord: ChunkCoordinate, x: usize, z: usize| ColumnSpan {
            coord,
            column: z | (x << 5),
            bits: self.bits,
        };
        [
            if local_x == last {
                side(shifted(0, 1), 0, local_z)
            } else {
                side(self.coord, local_x + 1, local_z)
            },
            if local_x == 0 {
                side(shifted(0, -1), last, local_z)
            } else {
                side(self.coord, local_x - 1, local_z)
            },
            if local_z == last {
                side(shifted(2, 1), local_x, 0)
            } else {
                side(self.coord, local_x, local_z + 1)
            },
            if local_z == 0 {
                side(shifted(2, -1), local_x, last)
            } else {
                side(self.coord, local_x, local_z - 1)
            },
        ]
    }

    fn spans_above(self) -> [ColumnSpan; 2] {
        self.vertical_spans(1, self.bits << 1, self.bits >> COLUMN_TOP_BIT)
    }

    fn spans_below(self) -> [ColumnSpan; 2] {
        self.vertical_spans(-1, self.bits >> 1, self.bits << COLUMN_TOP_BIT)
    }

    fn vertical_spans(self, step: i32, inside: u32, crossing: u32) -> [ColumnSpan; 2] {
        let [x, y, z] = self.coord;
        [
            ColumnSpan {
                bits: inside,
                ..self
            },
            ColumnSpan {
                coord: [x, y + step, z],
                bits: crossing,
                ..self
            },
        ]
    }

    fn lowest_y(self) -> i32 {
        self.coord[1] * CHUNK_SIZE + self.bits.trailing_zeros() as i32
    }

    fn highest_y(self) -> i32 {
        self.coord[1] * CHUNK_SIZE + self.bits.ilog2() as i32
    }
}

impl CellSet {
    fn bits(&self, coord: ChunkCoordinate, column: usize) -> u32 {
        self.chunks.get(&coord).map_or(0, |columns| columns[column])
    }

    fn insert(&mut self, span: ColumnSpan) {
        let columns = self
            .chunks
            .entry(span.coord)
            .or_insert_with(|| Box::new([0; CHUNK_COLUMNS]));
        self.cell_count += (span.bits & !columns[span.column]).count_ones() as usize;
        columns[span.column] |= span.bits;
    }

    fn contains(&self, world: [i32; 3]) -> bool {
        let (coord, local) = fluid_chunk_and_local(world);
        self.bits(coord, local[2] | (local[0] << 5)) & (1 << local[1]) != 0
    }

    fn spans(&self) -> impl Iterator<Item = ColumnSpan> {
        self.chunks.iter().flat_map(|(&coord, columns)| {
            columns
                .iter()
                .enumerate()
                .filter(|&(_, &bits)| bits != 0)
                .map(move |(column, &bits)| ColumnSpan {
                    coord,
                    column,
                    bits,
                })
        })
    }

    fn layer_sizes(&self) -> Vec<(i32, u64)> {
        let mut sizes: BTreeMap<i32, u64> = BTreeMap::new();
        for (coord, columns) in &self.chunks {
            for local_y in 0..CHUNK_SIZE {
                let size: u64 = columns
                    .iter()
                    .map(|bits| u64::from((bits >> local_y) & 1))
                    .sum();
                if size > 0 {
                    *sizes.entry(coord[1] * CHUNK_SIZE + local_y).or_default() += size;
                }
            }
        }
        sizes.into_iter().collect()
    }
}

impl ChunkSurvey {
    fn new(
        manager: &FluidManager,
        coord: ChunkCoordinate,
        solid: &ChunkColumns,
        fluid_id: u8,
    ) -> Self {
        let empty = || Box::new([0u32; CHUNK_COLUMNS]);
        let mut survey = Self {
            is_hydrated: matches!(
                manager.chunks.get(&coord),
                Some(FluidChunkStorage::Dense(_) | FluidChunkStorage::Drained)
            ),
            open: Box::new(solid.map(|bits| !bits)),
            wet: empty(),
            other_fluid: empty(),
            supporting: empty(),
            active: empty(),
            ocean: empty(),
        };
        let Some(page) = manager.dense_page(coord) else {
            return survey;
        };
        let supporting_mass = FLUID_MASS_UNIT - FLUID_LATERAL_EQUILIBRIUM_THRESHOLD as u16;
        for column in 0..CHUNK_COLUMNS {
            for local_y in 0..CHUNK_SIZE as usize {
                let voxel_index = local_y | (column << 5);
                let mass = page.mass[voxel_index];
                let bit = 1u32 << local_y;
                if mass > 0 && page.fluid_id[voxel_index] == fluid_id {
                    survey.wet[column] |= bit;
                } else if mass > 0 {
                    survey.other_fluid[column] |= bit;
                }
                if mass >= supporting_mass {
                    survey.supporting[column] |= bit;
                }
                if page.boundary_flags[voxel_index] & FLUID_BOUNDARY_OCEAN != 0 {
                    survey.ocean[column] |= bit;
                }
                let brick = fluid_brick_index(column >> 5, local_y, column & 31);
                if (page.active_bricks[brick >> 5] >> (brick & 31)) & 1 != 0 {
                    survey.active[column] |= bit;
                }
            }
        }
        survey
    }
}

impl<'a, T: FluidTerrain> BodySurvey<'a, T> {
    fn new(manager: &'a FluidManager, terrain: &'a T, fluid_id: u8) -> Self {
        Self {
            manager,
            terrain,
            fluid_id,
            chunks: HashMap::new(),
            refusal: None,
            missing_chunks: Vec::new(),
        }
    }

    fn chunk(&mut self, coord: ChunkCoordinate) -> Option<&ChunkSurvey> {
        self.chunks
            .entry(coord)
            .or_insert_with(|| {
                self.terrain
                    .solid_columns(coord)
                    .map(|solid| ChunkSurvey::new(self.manager, coord, &solid, self.fluid_id))
            })
            .as_ref()
    }

    fn refuse(&mut self, refusal: EquilibriumRefusal) {
        self.refusal.get_or_insert(refusal);
    }

    fn open_bits(&mut self, span: ColumnSpan) -> u32 {
        if span.bits == 0 {
            return 0;
        }
        let Some(chunk) = self.chunk(span.coord) else {
            self.refuse(EquilibriumRefusal::UnknownTerrain);
            return 0;
        };
        let open = span.bits & chunk.open[span.column];
        if open == 0 || chunk.is_hydrated {
            return open;
        }
        if !self.missing_chunks.contains(&span.coord) {
            self.missing_chunks.push(span.coord);
        }
        0
    }

    fn finish_pass(&mut self) -> Result<(), EquilibriumRefusal> {
        match self.refusal.take() {
            Some(refusal) => Err(refusal),
            None if !self.missing_chunks.is_empty() => Err(EquilibriumRefusal::NeedsHydration(
                std::mem::take(&mut self.missing_chunks),
            )),
            None => Ok(()),
        }
    }

    fn connected_water(
        &mut self,
        seed: [i32; 3],
        water_cells: &mut CellSet,
    ) -> Result<ConnectedWater, EquilibriumRefusal> {
        let (coord, local) = fluid_chunk_and_local(seed);
        let mut water = ConnectedWater {
            total_mass: 0,
            lowest_y: seed[1],
            highest_y: seed[1],
        };
        let mut pending = Vec::new();
        self.enter_water(
            ColumnSpan {
                coord,
                column: local[2] | (local[0] << 5),
                bits: 1 << local[1],
            },
            &mut water,
            water_cells,
            &mut pending,
        );
        while let Some(span) = pending.pop() {
            if water_cells.cell_count > MAX_EQUILIBRIUM_CELLS {
                return Err(EquilibriumRefusal::TooLarge);
            }
            for below in span.spans_below() {
                let open = self.open_bits(below);
                if open != 0
                    && self
                        .chunk(below.coord)
                        .is_some_and(|chunk| open & !chunk.supporting[below.column] != 0)
                {
                    self.refuse(EquilibriumRefusal::NotAtRest);
                }
            }
            let neighbors = span
                .side_spans()
                .into_iter()
                .chain(span.spans_above())
                .chain(span.spans_below());
            for neighbor in neighbors {
                self.enter_water(neighbor, &mut water, water_cells, &mut pending);
            }
        }
        self.finish_pass()?;
        Ok(water)
    }

    fn enter_water(
        &mut self,
        touched: ColumnSpan,
        water: &mut ConnectedWater,
        water_cells: &mut CellSet,
        pending: &mut Vec<ColumnSpan>,
    ) {
        let open = self.open_bits(touched);
        if open == 0 {
            return;
        }
        let manager = self.manager;
        let Some(chunk) = self.chunk(touched.coord) else {
            return;
        };
        let column = touched.column;
        let touches_other_fluid = open & chunk.other_fluid[column] != 0;
        let unvisited =
            chunk.open[column] & chunk.wet[column] & !water_cells.bits(touched.coord, column);
        let bits = grow_within(open & unvisited, unvisited);
        let is_active = bits & chunk.active[column] != 0;
        let is_ocean = bits & chunk.ocean[column] != 0;
        if touches_other_fluid {
            self.refuse(EquilibriumRefusal::MixedFluids);
        }
        if bits == 0 {
            return;
        }
        if is_active {
            self.refuse(EquilibriumRefusal::NotAtRest);
        }
        if is_ocean {
            self.refuse(EquilibriumRefusal::OpenOcean);
        }
        let span = ColumnSpan { bits, ..touched };
        if let Some(page) = manager.dense_page(span.coord) {
            water.total_mass += set_bits(bits)
                .map(|local_y| u64::from(page.mass[local_y as usize | (column << 5)]))
                .sum::<u64>();
        }
        water.lowest_y = water.lowest_y.min(span.lowest_y());
        water.highest_y = water.highest_y.max(span.highest_y());
        water_cells.insert(span);
        pending.push(span);
    }

    fn basin(
        &mut self,
        water: &ConnectedWater,
        water_cells: &CellSet,
    ) -> Result<CellSet, EquilibriumRefusal> {
        let mut basin_cells = water_cells.clone();
        let mut pending: Vec<ColumnSpan> = water_cells.spans().collect();
        while let Some(span) = pending.pop() {
            if basin_cells.cell_count > MAX_EQUILIBRIUM_CELLS {
                return Err(EquilibriumRefusal::TooLarge);
            }
            let neighbors = span
                .side_spans()
                .into_iter()
                .chain(span.spans_above())
                .chain(span.spans_below());
            for neighbor in neighbors {
                let reachable = bits_up_to(neighbor.coord[1], water.highest_y);
                let open = self.open_bits(ColumnSpan {
                    bits: neighbor.bits & reachable,
                    ..neighbor
                });
                if open == 0 {
                    continue;
                }
                let Some(chunk) = self.chunk(neighbor.coord) else {
                    continue;
                };
                let column = neighbor.column;
                let unvisited =
                    chunk.open[column] & reachable & !basin_cells.bits(neighbor.coord, column);
                let bits = grow_within(open & unvisited, unvisited);
                if bits == 0 {
                    continue;
                }
                let entered = ColumnSpan { bits, ..neighbor };
                if entered.lowest_y() < water.lowest_y {
                    return Err(EquilibriumRefusal::OpenOverflow);
                }
                if bits & (chunk.wet[column] | chunk.other_fluid[column]) != 0 {
                    return Err(EquilibriumRefusal::NotAtRest);
                }
                basin_cells.insert(entered);
                pending.push(entered);
            }
        }
        self.finish_pass()?;
        Ok(basin_cells)
    }

    fn spreads_into_dry_film(
        &mut self,
        top_y: i32,
        water_cells: &CellSet,
        basin_cells: &CellSet,
    ) -> bool {
        let (top_chunk, top_local) = (top_y.div_euclid(CHUNK_SIZE), top_y.rem_euclid(CHUNK_SIZE));
        let dry_top_cells: Vec<ColumnSpan> = basin_cells
            .spans()
            .filter(|span| span.coord[1] == top_chunk)
            .map(|span| ColumnSpan {
                bits: span.bits & !water_cells.bits(span.coord, span.column) & (1 << top_local),
                ..span
            })
            .filter(|span| span.bits != 0)
            .collect();
        dry_top_cells.into_iter().any(|cell| {
            cell.spans_below()
                .into_iter()
                .filter(|below| below.bits != 0)
                .any(|below| {
                    self.chunk(below.coord)
                        .is_none_or(|chunk| below.bits & chunk.open[below.column] == 0)
                })
        })
    }
}

impl EquilibriumPlanRunner {
    pub(crate) fn enqueue_settled_bricks(&mut self, manager: &mut FluidManager) {
        for cell in manager.take_settled_water_cells() {
            self.enqueue_seed(cell);
        }
    }

    pub(crate) fn active_plan(&self) -> Option<&FluidEquilibriumPlan> {
        self.active_plan.as_ref()
    }

    pub(crate) fn survey_interval(&self, step_interval: Duration) -> Duration {
        step_interval * (1 << self.consecutive_refusals.min(MAX_SURVEY_BACKOFF_DOUBLINGS))
    }

    pub(crate) fn has_pending_seeds(&self) -> bool {
        !self.pending_seeds.is_empty()
    }

    pub(crate) fn cancel_plan_touching(&mut self, is_removed: impl Fn(ChunkCoordinate) -> bool) {
        self.active_plan
            .take_if(|plan| plan.chunks().iter().any(|&coord| is_removed(coord)));
    }

    pub(crate) fn step_plan(&mut self, manager: &mut FluidManager, terrain: &impl FluidTerrain) {
        let Some(plan) = self.active_plan.as_mut() else {
            return;
        };
        match plan.step_apply(manager, terrain) {
            EquilibriumStepResult::InProgress => {}
            EquilibriumStepResult::Completed => self.active_plan = None,
            EquilibriumStepResult::Canceled => {
                let retry_seed = plan.wet_cell(manager);
                self.active_plan = None;
                if let Some(seed) = retry_seed {
                    self.enqueue_seed(seed);
                }
            }
        }
    }

    pub(crate) fn start_next_plan(
        &mut self,
        manager: &FluidManager,
        terrain: &impl FluidTerrain,
    ) -> Vec<ChunkCoordinate> {
        if self.active_plan.is_some() {
            return Vec::new();
        }
        let _zone = vox_tracy::zone_span("fluid_equilibrium_plan");
        while let Some(seed) = self.pending_seeds.pop_front() {
            self.queued_seeds.remove(&seed);
            if manager.fluid_sample_at(seed).mass == 0 {
                continue;
            }
            let mut visited_water = CellSet::default();
            let result = build_plan(manager, seed, terrain, &mut visited_water);
            if let Err(EquilibriumRefusal::NeedsHydration(missing_chunks)) = &result {
                let hydrated_chunks = self.hydrated_chunks + missing_chunks.len();
                let page_count = manager.pages.len();
                if hydrated_chunks <= page_count / BODY_PAGE_DIVISOR
                    && manager.free_page_count()
                        > missing_chunks.len() + page_count / RESERVED_PAGE_DIVISOR
                {
                    self.hydrated_chunks = hydrated_chunks;
                    self.queued_seeds.insert(seed);
                    self.pending_seeds.push_front(seed);
                    return missing_chunks.clone();
                }
            }
            self.hydrated_chunks = 0;
            self.consecutive_refusals = match &result {
                Ok(_) => 0,
                Err(_) => self.consecutive_refusals.saturating_add(1),
            };
            self.discard_surveyed_seeds(&visited_water, result.as_ref().err());
            if let Ok(plan) = result
                && plan.largest_deviation(manager) > FLUID_LATERAL_EQUILIBRIUM_THRESHOLD
            {
                self.active_plan = Some(plan);
            }
            break;
        }
        Vec::new()
    }

    fn enqueue_seed(&mut self, seed: [i32; 3]) {
        if self.queued_seeds.insert(seed) {
            self.pending_seeds.push_back(seed);
        }
    }

    fn discard_surveyed_seeds(
        &mut self,
        visited_water: &CellSet,
        refusal: Option<&EquilibriumRefusal>,
    ) {
        let is_oversized = refusal == Some(&EquilibriumRefusal::TooLarge);
        self.pending_seeds.retain(|&seed| {
            !visited_water.contains(seed)
                && !(is_oversized
                    && visited_water
                        .chunks
                        .contains_key(&fluid_chunk_and_local(seed).0))
        });
        self.queued_seeds = self.pending_seeds.iter().copied().collect();
    }
}

fn build_plan(
    manager: &FluidManager,
    seed: [i32; 3],
    terrain: &impl FluidTerrain,
    water_cells: &mut CellSet,
) -> Result<FluidEquilibriumPlan, EquilibriumRefusal> {
    let fluid_id = manager.fluid_sample_at(seed).fluid_id;
    let mut survey = BodySurvey::new(manager, terrain, fluid_id);
    let water = survey.connected_water(seed, water_cells)?;
    let basin_cells = survey.basin(&water, water_cells)?;
    let layer_sizes = basin_cells.layer_sizes();
    let (top_index, top_mass) = find_resting_level(&layer_sizes, water.total_mass)?;
    let top_y = layer_sizes[top_index].0;
    if (top_mass as i32) < FLUID_MIN_LATERAL_SPREAD_MASS
        && survey.spreads_into_dry_film(top_y, water_cells, &basin_cells)
    {
        return Err(EquilibriumRefusal::ShallowSpread);
    }

    let mut remainder = water.total_mass - layer_volume_for(&layer_sizes, top_index, top_mass);
    let chunks: Vec<ChunkCoordinate> = basin_cells.chunks.keys().copied().collect();
    let mut cells = Vec::with_capacity(basin_cells.cell_count);
    let mut layers = Vec::with_capacity(layer_sizes.len());
    for (index, &(y, _)) in layer_sizes.iter().enumerate() {
        let layer_start = cells.len();
        let layer_mass = resting_mass_at(index, y, top_index, top_y, top_mass);
        let (chunk_y, local_y) = (y.div_euclid(CHUNK_SIZE), y.rem_euclid(CHUNK_SIZE));
        for (chunk_slot, (coord, columns)) in basin_cells.chunks.iter().enumerate() {
            if coord[1] != chunk_y {
                continue;
            }
            for (column, bits) in columns.iter().enumerate() {
                if (bits >> local_y) & 1 == 0 {
                    continue;
                }
                let extra = u16::from(index <= top_index && remainder > 0);
                remainder -= u64::from(extra);
                cells.push(EquilibriumCell {
                    chunk_slot: chunk_slot as u16,
                    voxel_index: (local_y as usize | (column << 5)) as u16,
                    target_mass: layer_mass + extra,
                });
            }
        }
        layers.push(layer_start..cells.len());
    }
    if remainder > 0 {
        return Err(EquilibriumRefusal::OpenOverflow);
    }
    Ok(FluidEquilibriumPlan {
        fluid_id,
        expected_total_mass: water.total_mass,
        cells,
        layers,
        chunks,
        planned_chunks: basin_cells
            .chunks
            .into_values()
            .map(|cells| PlannedChunk {
                bricks: occupied_bricks(&cells),
                cells,
            })
            .collect(),
    })
}

fn occupied_bricks(columns: &ChunkColumns) -> [u32; 32] {
    let mut bricks = [0u32; 32];
    for (column, &bits) in columns.iter().enumerate() {
        for local_y in set_bits(bits) {
            let brick = fluid_brick_index(column >> 5, local_y as usize, column & 31);
            bricks[brick >> 5] |= 1 << (brick & 31);
        }
    }
    bricks
}

fn grow_within(seeds: u32, allowed: u32) -> u32 {
    let mut grown = seeds & allowed;
    loop {
        let next = (grown | (grown << 1) | (grown >> 1)) & allowed;
        if next == grown {
            return grown;
        }
        grown = next;
    }
}

fn bits_up_to(chunk_y: i32, highest_y: i32) -> u32 {
    let height = (highest_y + 1 - chunk_y * CHUNK_SIZE).clamp(0, CHUNK_SIZE) as u32;
    u32::MAX
        .checked_shr(CHUNK_SIZE as u32 - height)
        .unwrap_or(0)
}

fn set_bits(mut bits: u32) -> impl Iterator<Item = u32> {
    std::iter::from_fn(move || {
        (bits != 0).then(|| {
            let lowest = bits.trailing_zeros();
            bits &= bits - 1;
            lowest
        })
    })
}

fn world_of(coord: ChunkCoordinate, column: usize, local_y: u32) -> [i32; 3] {
    [
        coord[0] * CHUNK_SIZE + (column >> 5) as i32,
        coord[1] * CHUNK_SIZE + local_y as i32,
        coord[2] * CHUNK_SIZE + (column & 31) as i32,
    ]
}

fn find_resting_level(
    layers: &[(i32, u64)],
    total_mass: u64,
) -> Result<(usize, u16), EquilibriumRefusal> {
    let top_index = (0..layers.len())
        .find(|&index| layer_volume_for(layers, index, FLUID_MASS_UNIT) >= total_mass)
        .ok_or(EquilibriumRefusal::OpenOverflow)?;
    let mut low = 0u16;
    let mut high = FLUID_MASS_UNIT;
    while low < high {
        let middle = low + (high - low).div_ceil(2);
        if layer_volume_for(layers, top_index, middle) <= total_mass {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    Ok((top_index, low))
}

fn resting_mass_at(index: usize, y: i32, top_index: usize, top_y: i32, top_mass: u16) -> u16 {
    match index.cmp(&top_index) {
        std::cmp::Ordering::Less => {
            let head = (top_y - 1 - y).max(0) * FLUID_MASS_UNIT as i32 + top_mass as i32;
            (hydrostatic_mass(head) as u16).min(FLUID_MASS_HARD_CAP - 1)
        }
        std::cmp::Ordering::Equal => top_mass,
        std::cmp::Ordering::Greater => 0,
    }
}

fn layer_volume_for(layers: &[(i32, u64)], top_index: usize, top_mass: u16) -> u64 {
    let top_y = layers[top_index].0;
    layers[..=top_index]
        .iter()
        .enumerate()
        .map(|(index, &(y, size))| {
            resting_mass_at(index, y, top_index, top_y, top_mass) as u64 * size
        })
        .sum()
}

fn distribute_evenly(cells: &[(i32, i32)], total: i64) -> Vec<i32> {
    let share = |level: i32| {
        cells
            .iter()
            .map(move |&(height, capacity)| (level - height).clamp(0, capacity))
    };
    let mut low = cells.iter().map(|cell| cell.0).min().unwrap_or(0);
    let mut high = cells.iter().map(|cell| cell.0 + cell.1).max().unwrap_or(0);
    while low < high {
        let middle = low + (high - low + 1).div_euclid(2);
        if share(middle).map(i64::from).sum::<i64>() <= total {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    let mut amounts: Vec<i32> = share(low).collect();
    let mut remainder = total - amounts.iter().copied().map(i64::from).sum::<i64>();
    for (amount, next_amount) in amounts.iter_mut().zip(share(low + 1)) {
        if remainder == 0 {
            break;
        }
        if next_amount > *amount {
            *amount = next_amount;
            remainder -= 1;
        }
    }
    amounts
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::voxel_fluid::fluid_local_index;

    struct TestTerrain<F> {
        is_solid: F,
        columns: RefCell<HashMap<ChunkCoordinate, ChunkColumns>>,
    }

    impl<F: Fn([i32; 3]) -> bool> TestTerrain<F> {
        fn new(is_solid: F) -> Self {
            Self {
                is_solid,
                columns: RefCell::default(),
            }
        }
    }

    impl<F: Fn([i32; 3]) -> bool> FluidTerrain for TestTerrain<F> {
        fn solid_columns(&self, coord: ChunkCoordinate) -> Option<ChunkColumns> {
            let columns = *self.columns.borrow_mut().entry(coord).or_insert_with(|| {
                std::array::from_fn(|column| {
                    (0..CHUNK_SIZE as u32)
                        .filter(|&local_y| (self.is_solid)(world_of(coord, column, local_y)))
                        .fold(0, |bits, local_y| bits | (1 << local_y))
                })
            });
            Some(columns)
        }
    }

    struct PartialTerrain<T> {
        terrain: T,
        known_chunks: Vec<ChunkCoordinate>,
    }

    impl<T: FluidTerrain> FluidTerrain for PartialTerrain<T> {
        fn solid_columns(&self, coord: ChunkCoordinate) -> Option<ChunkColumns> {
            self.known_chunks
                .contains(&coord)
                .then(|| self.terrain.solid_columns(coord))
                .flatten()
        }
    }

    fn fill(manager: &mut FluidManager, cells: impl IntoIterator<Item = [i32; 3]>) {
        for cell in cells {
            manager.add_mass(cell, 1, FLUID_MASS_UNIT as i32);
        }
    }

    fn column_mass(manager: &FluidManager, x: i32, z: i32) -> i64 {
        (0..32)
            .map(|y| manager.fluid_sample_at([x, y, z]).mass as i64)
            .sum()
    }

    fn u_tube_is_solid(p: [i32; 3]) -> bool {
        let [x, y, z] = p;
        let is_shaft = (x == 10 || x == 14) && (1..=16).contains(&y);
        let is_channel = (11..=13).contains(&x) && y == 1;
        z != 10 || !(is_shaft || is_channel)
    }

    fn fill_u_tube(manager: &mut FluidManager) {
        fill(manager, (1..=14).map(|y| [10, y, 10]));
        fill(manager, (11..=13).map(|x| [x, 1, 10]));
        fill(manager, (1..=3).map(|y| [14, y, 10]));
    }

    fn settle<F: Fn([i32; 3]) -> bool>(manager: &mut FluidManager, is_solid: &F) {
        for _ in 0..4000 {
            if !manager.has_active_dense_pages() {
                return;
            }
            manager.step_simulation(is_solid);
        }
        panic!("water did not settle");
    }

    fn level<F: Fn([i32; 3]) -> bool>(
        manager: &mut FluidManager,
        runner: &mut EquilibriumPlanRunner,
        is_solid: &F,
    ) -> usize {
        let terrain = TestTerrain::new(is_solid);
        runner.enqueue_settled_bricks(manager);
        let mut steps = 0;
        while runner.active_plan().is_some() || runner.has_pending_seeds() {
            for coord in runner.start_next_plan(manager, &terrain) {
                manager.ensure_dense_page(coord);
            }
            runner.step_plan(manager, &terrain);
            steps += 1;
            assert!(steps < 4000);
        }
        steps
    }

    #[test]
    fn u_tube_levels_after_settling_and_stays_at_rest() {
        let mut manager = FluidManager::new(16, 65536);
        let mut runner = EquilibriumPlanRunner::default();
        fill_u_tube(&mut manager);
        let initial = manager.total_dense_mass();
        settle(&mut manager, &u_tube_is_solid);
        assert!(column_mass(&manager, 10, 10) - column_mass(&manager, 14, 10) > 4096);
        level(&mut manager, &mut runner, &u_tube_is_solid);
        assert_eq!(manager.total_dense_mass(), initial);
        assert!((column_mass(&manager, 10, 10) - column_mass(&manager, 14, 10)).abs() <= 32);

        let leveled: Vec<i64> = (10..=14).map(|x| column_mass(&manager, x, 10)).collect();
        manager.wake_region([12, 6, 10], 8);
        settle(&mut manager, &u_tube_is_solid);
        level(&mut manager, &mut runner, &u_tube_is_solid);
        let after_wake: Vec<i64> = (10..=14).map(|x| column_mass(&manager, x, 10)).collect();
        assert_eq!(leveled, after_wake);
    }

    #[test]
    fn plan_moves_each_cell_gradually() {
        let terrain = TestTerrain::new(u_tube_is_solid);
        let mut manager = FluidManager::new(16, 65536);
        let mut runner = EquilibriumPlanRunner::default();
        fill_u_tube(&mut manager);
        settle(&mut manager, &u_tube_is_solid);
        runner.enqueue_settled_bricks(&mut manager);
        for coord in runner.start_next_plan(&manager, &terrain) {
            manager.ensure_dense_page(coord);
        }
        runner.start_next_plan(&manager, &terrain);
        let cells: Vec<[i32; 3]> = (10..=14)
            .flat_map(|x| (1..=16).map(move |y| [x, y, 10]))
            .collect();
        let masses = |manager: &FluidManager| -> Vec<i32> {
            cells
                .iter()
                .map(|&cell| manager.fluid_sample_at(cell).mass as i32)
                .collect()
        };
        let mut previous = masses(&manager);
        let mut moved = false;
        while runner.active_plan().is_some() {
            runner.step_plan(&mut manager, &terrain);
            let current = masses(&manager);
            for (before, after) in previous.iter().zip(&current) {
                assert!((before - after).abs() <= EQUILIBRIUM_CELL_STEP_MASS);
                moved |= before != after;
            }
            previous = current;
        }
        assert!(moved);
        assert!(!manager.has_active_dense_pages());
    }

    #[test]
    fn lake_fills_narrow_shaft_up_to_its_own_level() {
        let mut manager = FluidManager::new(16, 65536);
        let mut runner = EquilibriumPlanRunner::default();
        let is_solid = |p: [i32; 3]| {
            let [x, y, z] = p;
            let is_lake = (2..=13).contains(&x) && (2..=13).contains(&z) && y >= 4;
            let is_tunnel = (10..=20).contains(&x) && z == 8 && y == 3;
            let is_shaft = x == 20 && z == 8 && y >= 3;
            y > 20 || !(is_lake || is_tunnel || is_shaft)
        };
        fill(
            &mut manager,
            (2..=13).flat_map(|x| (2..=13).flat_map(move |z| (4..=9).map(move |y| [x, y, z]))),
        );
        let initial = manager.total_dense_mass();
        settle(&mut manager, &is_solid);
        level(&mut manager, &mut runner, &is_solid);
        assert_eq!(manager.total_dense_mass(), initial);
        let lake_surface = column_mass(&manager, 5, 5);
        let shaft_surface = column_mass(&manager, 20, 8) - FLUID_MASS_UNIT as i64;
        assert!((lake_surface - shaft_surface).abs() <= 128);
    }

    #[test]
    fn lake_larger_than_the_old_limit_levels_with_a_distant_shaft() {
        const LAKE_CELLS: usize = 96 * 96 * 6;
        const _: () = assert!(LAKE_CELLS > 32768);
        let is_solid = |p: [i32; 3]| {
            let [x, y, z] = p;
            let is_lake = (2..98).contains(&x) && (2..98).contains(&z) && y >= 28;
            let is_tunnel = (97..=130).contains(&x) && z == 40 && y == 27;
            let is_shaft = x == 130 && z == 40 && y >= 27;
            let is_mouth = x == 97 && z == 40 && y == 27;
            y > 40 || !(is_lake || is_tunnel || is_shaft || is_mouth)
        };
        let terrain = TestTerrain::new(is_solid);
        let mut manager = FluidManager::new(64, 65536);
        let mut runner = EquilibriumPlanRunner::default();
        fill(
            &mut manager,
            (2..98).flat_map(|x| (2..98).flat_map(move |z| (28..34).map(move |y| [x, y, z]))),
        );
        fill(&mut manager, (97..=130).map(|x| [x, 27, 40]));
        for page in &mut manager.pages {
            page.active_bricks = [0; 32];
        }
        for world in (2..98).flat_map(|x| (2..98).map(move |z| [x, 0, z])) {
            for y in 28..34 {
                let (coord, local) = fluid_chunk_and_local([world[0], y, world[2]]);
                let page_index = manager.ensure_dense_page(coord).unwrap();
                manager.pages[page_index].mass[fluid_local_index(local[0], local[1], local[2])] =
                    hydrostatic_mass((33 - y) * FLUID_MASS_UNIT as i32) as u16;
            }
        }
        let initial = manager.total_dense_mass();
        assert_eq!(manager.fluid_sample_at([130, 28, 40]).mass, 0);

        runner.enqueue_seed([50, 30, 50]);
        let start = std::time::Instant::now();
        let mut steps = 0;
        while runner.active_plan().is_some() || runner.has_pending_seeds() {
            for coord in runner.start_next_plan(&manager, &terrain) {
                manager.ensure_dense_page(coord);
            }
            runner.step_plan(&mut manager, &terrain);
            steps += 1;
            assert!(steps < 4000);
        }
        eprintln!("{steps} passos em {:?}", start.elapsed());
        assert_eq!(manager.total_dense_mass(), initial);
        let surface = |x: i32, z: i32| -> i64 {
            (28..=40)
                .map(|y| manager.fluid_sample_at([x, y, z]).mass as i64)
                .sum()
        };
        assert!(surface(130, 40) > 5 * FLUID_MASS_UNIT as i64);
        assert!((surface(50, 50) - surface(130, 40)).abs() <= 32);
    }

    #[test]
    fn blocking_the_shaft_cancels_the_plan_without_losing_mass() {
        let terrain = TestTerrain::new(u_tube_is_solid);
        let mut manager = FluidManager::new(16, 65536);
        let mut runner = EquilibriumPlanRunner::default();
        fill_u_tube(&mut manager);
        let initial = manager.total_dense_mass();
        settle(&mut manager, &u_tube_is_solid);
        runner.enqueue_settled_bricks(&mut manager);
        runner.start_next_plan(&manager, &terrain);
        for _ in 0..4 {
            runner.step_plan(&mut manager, &terrain);
        }
        assert!(runner.active_plan().is_some());
        let blocked = |p: [i32; 3]| u_tube_is_solid(p) || p == [14, 6, 10];
        runner.step_plan(&mut manager, &TestTerrain::new(blocked));
        assert!(runner.active_plan().is_none());
        level(&mut manager, &mut runner, &blocked);
        assert_eq!(manager.total_dense_mass(), initial);
        assert_eq!(manager.fluid_sample_at([14, 6, 10]).mass, 0);
    }

    #[test]
    fn unknown_missing_and_ocean_water_are_not_leveled() {
        let mut manager = FluidManager::new(16, 65536);
        fill(&mut manager, (28..=31).map(|x| [x, 1, 10]));
        let is_solid = |p: [i32; 3]| p[1] != 1 || p[2] != 10 || !(28..=40).contains(&p[0]);
        manager
            .pages
            .iter_mut()
            .for_each(|page| page.active_bricks = [0u32; 32]);
        let terrain = PartialTerrain {
            terrain: TestTerrain::new(is_solid),
            known_chunks: vec![[0, 0, 0], [1, 0, 0]],
        };
        let only_first_chunk = PartialTerrain {
            terrain: TestTerrain::new(is_solid),
            known_chunks: vec![[0, 0, 0]],
        };
        let refusal = |manager: &FluidManager, terrain: &PartialTerrain<_>| {
            build_plan(manager, [28, 1, 10], terrain, &mut CellSet::default()).err()
        };
        assert_eq!(
            refusal(&manager, &only_first_chunk),
            Some(EquilibriumRefusal::UnknownTerrain)
        );
        assert_eq!(
            refusal(&manager, &terrain),
            Some(EquilibriumRefusal::NeedsHydration(vec![[1, 0, 0]]))
        );
        manager.pages.iter_mut().for_each(|page| {
            page.boundary_flags[fluid_local_index(28, 1, 10)] = FLUID_BOUNDARY_OCEAN;
        });
        assert_eq!(
            refusal(&manager, &terrain),
            Some(EquilibriumRefusal::OpenOcean)
        );
    }

    #[test]
    fn distribution_levels_heights_and_respects_capacity() {
        assert_eq!(distribute_evenly(&[(0, 48), (10, 48)], 30), vec![20, 10]);
        assert_eq!(distribute_evenly(&[(0, 5), (0, 48)], 20), vec![5, 15]);
        assert_eq!(distribute_evenly(&[(-100, 48), (-90, 48)], 13), vec![12, 1]);
    }
}
