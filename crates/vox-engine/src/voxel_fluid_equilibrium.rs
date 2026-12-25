use std::collections::{BTreeMap, HashSet, VecDeque};
use std::ops::Range;
use std::time::Duration;

use crate::voxel_fluid::{
    FLUID_BOUNDARY_OCEAN, FLUID_LATERAL_EQUILIBRIUM_THRESHOLD, FLUID_MASS_HARD_CAP,
    FLUID_MASS_UNIT, FLUID_MIN_LATERAL_SPREAD_MASS, FluidChunkStorage, FluidManager,
    fluid_chunk_and_local, fluid_local_index, hydrostatic_mass,
};
use crate::voxel_types::ChunkCoordinate;

const MAX_EQUILIBRIUM_CELLS: usize = 32768;
const MAX_HYDRATED_CHUNKS_PER_BODY: usize = 8;
const EQUILIBRIUM_CELL_STEP_MASS: i32 = 48;
const MAX_SURVEY_BACKOFF_DOUBLINGS: u32 = 5;

const CARDINAL_NEIGHBORS_6: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EquilibriumCellTarget {
    world: [i32; 3],
    target_mass: u16,
}

#[derive(Clone, Debug)]
pub(crate) struct FluidEquilibriumPlan {
    fluid_id: u8,
    expected_total_mass: u64,
    targets: Vec<EquilibriumCellTarget>,
    layers: Vec<Range<usize>>,
    chunks: Vec<ChunkCoordinate>,
}

struct ConnectedWater {
    fluid_id: u8,
    total_mass: u64,
    cells: Vec<[i32; 3]>,
    lowest_y: i32,
    highest_y: i32,
}

struct TerrainQuery<'a, F, K> {
    is_solid: &'a F,
    is_known_chunk: &'a K,
}

struct SurveyIssues {
    refusal: Option<EquilibriumRefusal>,
    missing_chunks: Vec<ChunkCoordinate>,
}

#[derive(Default)]
pub(crate) struct EquilibriumPlanRunner {
    active_plan: Option<FluidEquilibriumPlan>,
    pending_seeds: VecDeque<[i32; 3]>,
    queued_seeds: HashSet<[i32; 3]>,
    hydrated_chunks: usize,
    consecutive_refusals: u32,
}

impl FluidEquilibriumPlan {
    pub(crate) fn chunks(&self) -> &[ChunkCoordinate] {
        &self.chunks
    }

    pub(crate) fn step_apply<F>(
        &mut self,
        manager: &mut FluidManager,
        is_solid: &F,
    ) -> EquilibriumStepResult
    where
        F: Fn([i32; 3]) -> bool,
    {
        let _zone = vox_tracy::zone_span("fluid_equilibrium_apply");
        for &coord in &self.chunks {
            if manager.ensure_dense_page(coord).is_none() {
                return EquilibriumStepResult::Canceled;
            }
        }
        let mut masses = Vec::with_capacity(self.targets.len());
        let mut current_total = 0u64;
        for target in &self.targets {
            let sample = manager.fluid_sample_at(target.world);
            if (sample.mass > 0 && sample.fluid_id != self.fluid_id)
                || manager.is_brick_active(target.world)
                || is_solid(target.world)
            {
                return EquilibriumStepResult::Canceled;
            }
            current_total += sample.mass as u64;
            masses.push(sample.mass as i32);
        }
        if current_total != self.expected_total_mass {
            return EquilibriumStepResult::Canceled;
        }

        let target_of = |index: usize| self.targets[index].target_mass as i32;
        let surplus: Vec<usize> = self
            .layers
            .iter()
            .rev()
            .map(|layer| layer.clone().filter(|&i| masses[i] > target_of(i)).collect())
            .find(|cells: &Vec<usize>| !cells.is_empty())
            .unwrap_or_default();
        let deficit: Vec<usize> = self
            .layers
            .iter()
            .map(|layer| layer.clone().filter(|&i| masses[i] < target_of(i)).collect())
            .find(|cells: &Vec<usize>| !cells.is_empty())
            .unwrap_or_default();
        if surplus.is_empty() || deficit.is_empty() {
            return EquilibriumStepResult::Completed;
        }

        let drains: Vec<(i32, i32)> = surplus
            .iter()
            .map(|&i| (-masses[i], (masses[i] - target_of(i)).min(EQUILIBRIUM_CELL_STEP_MASS)))
            .collect();
        let fills: Vec<(i32, i32)> = deficit
            .iter()
            .map(|&i| (masses[i], (target_of(i) - masses[i]).min(EQUILIBRIUM_CELL_STEP_MASS)))
            .collect();
        let removable: i32 = drains.iter().map(|cell| cell.1).sum();
        let addable: i32 = fills.iter().map(|cell| cell.1).sum();
        let transfer = removable.min(addable);
        for (&index, amount) in surplus.iter().zip(distribute_evenly(&drains, transfer)) {
            masses[index] -= amount;
            manager.set_resting_mass(self.targets[index].world, self.fluid_id, masses[index]);
        }
        for (&index, amount) in deficit.iter().zip(distribute_evenly(&fills, transfer)) {
            masses[index] += amount;
            manager.set_resting_mass(self.targets[index].world, self.fluid_id, masses[index]);
        }
        EquilibriumStepResult::InProgress
    }

    fn largest_deviation(&self, manager: &FluidManager) -> i32 {
        self.targets
            .iter()
            .map(|target| {
                let mass = manager.fluid_sample_at(target.world).mass as i32;
                (mass - target.target_mass as i32).abs()
            })
            .max()
            .unwrap_or(0)
    }
}

impl SurveyIssues {
    fn new() -> Self {
        Self {
            refusal: None,
            missing_chunks: Vec::new(),
        }
    }

    fn refuse(&mut self, refusal: EquilibriumRefusal) {
        self.refusal.get_or_insert(refusal);
    }

    fn into_result(self) -> Result<(), EquilibriumRefusal> {
        match self.refusal {
            Some(refusal) => Err(refusal),
            None if !self.missing_chunks.is_empty() => {
                Err(EquilibriumRefusal::NeedsHydration(self.missing_chunks))
            }
            None => Ok(()),
        }
    }
}

impl<F, K> TerrainQuery<'_, F, K>
where
    F: Fn([i32; 3]) -> bool,
    K: Fn(ChunkCoordinate) -> bool,
{
    fn is_open(&self, manager: &FluidManager, world: [i32; 3], issues: &mut SurveyIssues) -> bool {
        let (coord, _) = fluid_chunk_and_local(world);
        if !(self.is_known_chunk)(coord) {
            issues.refuse(EquilibriumRefusal::UnknownTerrain);
            return false;
        }
        if (self.is_solid)(world) {
            return false;
        }
        if !matches!(
            manager.chunks.get(&coord),
            Some(FluidChunkStorage::Dense(_) | FluidChunkStorage::Drained)
        ) {
            if !issues.missing_chunks.contains(&coord) {
                issues.missing_chunks.push(coord);
            }
            return false;
        }
        true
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

    pub(crate) fn step_plan<F>(&mut self, manager: &mut FluidManager, is_solid: &F)
    where
        F: Fn([i32; 3]) -> bool,
    {
        let Some(plan) = self.active_plan.as_mut() else {
            return;
        };
        match plan.step_apply(manager, is_solid) {
            EquilibriumStepResult::InProgress => {}
            EquilibriumStepResult::Completed => self.active_plan = None,
            EquilibriumStepResult::Canceled => {
                let retry_seed = plan
                    .targets
                    .iter()
                    .map(|target| target.world)
                    .find(|&world| manager.fluid_sample_at(world).mass > 0);
                self.active_plan = None;
                if let Some(seed) = retry_seed {
                    self.enqueue_seed(seed);
                }
            }
        }
    }

    pub(crate) fn start_next_plan<F, K>(
        &mut self,
        manager: &FluidManager,
        is_solid: &F,
        is_known_chunk: &K,
    ) -> Vec<ChunkCoordinate>
    where
        F: Fn([i32; 3]) -> bool,
        K: Fn(ChunkCoordinate) -> bool,
    {
        if self.active_plan.is_some() {
            return Vec::new();
        }
        let _zone = vox_tracy::zone_span("fluid_equilibrium_plan");
        while let Some(seed) = self.pending_seeds.pop_front() {
            self.queued_seeds.remove(&seed);
            if manager.fluid_sample_at(seed).mass == 0 {
                continue;
            }
            let mut visited_water = HashSet::new();
            let result = build_plan(manager, seed, is_solid, is_known_chunk, &mut visited_water);
            if let Err(EquilibriumRefusal::NeedsHydration(missing_chunks)) = &result {
                let hydrated_chunks = self.hydrated_chunks + missing_chunks.len();
                if hydrated_chunks <= MAX_HYDRATED_CHUNKS_PER_BODY
                    && manager.free_page_count() > missing_chunks.len()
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
        visited_water: &HashSet<[i32; 3]>,
        refusal: Option<&EquilibriumRefusal>,
    ) {
        let oversized_chunks: HashSet<ChunkCoordinate> =
            if refusal == Some(&EquilibriumRefusal::TooLarge) {
                visited_water
                    .iter()
                    .map(|&cell| fluid_chunk_and_local(cell).0)
                    .collect()
            } else {
                HashSet::new()
            };
        self.pending_seeds.retain(|seed| {
            !visited_water.contains(seed)
                && !oversized_chunks.contains(&fluid_chunk_and_local(*seed).0)
        });
        self.queued_seeds = self.pending_seeds.iter().copied().collect();
    }
}

fn build_plan<F, K>(
    manager: &FluidManager,
    seed: [i32; 3],
    is_solid: &F,
    is_known_chunk: &K,
    visited_water: &mut HashSet<[i32; 3]>,
) -> Result<FluidEquilibriumPlan, EquilibriumRefusal>
where
    F: Fn([i32; 3]) -> bool,
    K: Fn(ChunkCoordinate) -> bool,
{
    let terrain = TerrainQuery {
        is_solid,
        is_known_chunk,
    };
    let water = survey_connected_water(manager, seed, &terrain, visited_water)?;
    let layers = survey_basin_layers(manager, &water, &terrain, visited_water)?;
    let (top_index, top_mass) = find_resting_level(&layers, water.total_mass)?;
    let spreads_into_dry_film = (top_mass as i32) < FLUID_MIN_LATERAL_SPREAD_MASS
        && layers[top_index].1.iter().any(|&cell| {
            !visited_water.contains(&cell) && is_solid([cell[0], cell[1] - 1, cell[2]])
        });
    if spreads_into_dry_film {
        return Err(EquilibriumRefusal::ShallowSpread);
    }

    let mut remainder = water.total_mass - layer_volume_for(&layers, top_index, top_mass);
    let top_y = layers[top_index].0;
    let mut targets = Vec::new();
    let mut layer_ranges = Vec::with_capacity(layers.len());
    for (index, (y, cells)) in layers.iter().enumerate() {
        let layer_start = targets.len();
        let layer_mass = resting_mass_at(index, *y, top_index, top_y, top_mass);
        for &world in cells {
            let extra = u16::from(index <= top_index && remainder > 0);
            remainder -= extra as u64;
            targets.push(EquilibriumCellTarget {
                world,
                target_mass: layer_mass + extra,
            });
        }
        layer_ranges.push(layer_start..targets.len());
    }
    if remainder > 0 {
        return Err(EquilibriumRefusal::OpenOverflow);
    }
    let chunks: HashSet<ChunkCoordinate> = targets
        .iter()
        .map(|target| fluid_chunk_and_local(target.world).0)
        .collect();
    Ok(FluidEquilibriumPlan {
        fluid_id: water.fluid_id,
        expected_total_mass: water.total_mass,
        targets,
        layers: layer_ranges,
        chunks: chunks.into_iter().collect(),
    })
}

fn survey_connected_water<F, K>(
    manager: &FluidManager,
    seed: [i32; 3],
    terrain: &TerrainQuery<F, K>,
    visited_water: &mut HashSet<[i32; 3]>,
) -> Result<ConnectedWater, EquilibriumRefusal>
where
    F: Fn([i32; 3]) -> bool,
    K: Fn(ChunkCoordinate) -> bool,
{
    let mut water = ConnectedWater {
        fluid_id: manager.fluid_sample_at(seed).fluid_id,
        total_mass: 0,
        cells: Vec::new(),
        lowest_y: seed[1],
        highest_y: seed[1],
    };
    let mut issues = SurveyIssues::new();
    let mut queue = VecDeque::from([seed]);
    visited_water.insert(seed);
    while let Some(cell) = queue.pop_front() {
        if water.cells.len() >= MAX_EQUILIBRIUM_CELLS {
            return Err(EquilibriumRefusal::TooLarge);
        }
        if manager.is_brick_active(cell) {
            issues.refuse(EquilibriumRefusal::NotAtRest);
        }
        if is_ocean_boundary(manager, cell) {
            issues.refuse(EquilibriumRefusal::OpenOcean);
        }
        let below = [cell[0], cell[1] - 1, cell[2]];
        if terrain.is_open(manager, below, &mut issues)
            && (manager.fluid_sample_at(below).mass as i32)
                < FLUID_MASS_UNIT as i32 - FLUID_LATERAL_EQUILIBRIUM_THRESHOLD
        {
            issues.refuse(EquilibriumRefusal::NotAtRest);
        }
        water.total_mass += manager.fluid_sample_at(cell).mass as u64;
        water.lowest_y = water.lowest_y.min(cell[1]);
        water.highest_y = water.highest_y.max(cell[1]);
        water.cells.push(cell);
        for offset in CARDINAL_NEIGHBORS_6 {
            let neighbor = [
                cell[0] + offset[0],
                cell[1] + offset[1],
                cell[2] + offset[2],
            ];
            if visited_water.contains(&neighbor) || !terrain.is_open(manager, neighbor, &mut issues)
            {
                continue;
            }
            let sample = manager.fluid_sample_at(neighbor);
            if sample.mass == 0 {
                continue;
            }
            if sample.fluid_id != water.fluid_id {
                issues.refuse(EquilibriumRefusal::MixedFluids);
                continue;
            }
            visited_water.insert(neighbor);
            queue.push_back(neighbor);
        }
    }
    issues.into_result()?;
    Ok(water)
}

fn survey_basin_layers<F, K>(
    manager: &FluidManager,
    water: &ConnectedWater,
    terrain: &TerrainQuery<F, K>,
    visited_water: &HashSet<[i32; 3]>,
) -> Result<Vec<(i32, Vec<[i32; 3]>)>, EquilibriumRefusal>
where
    F: Fn([i32; 3]) -> bool,
    K: Fn(ChunkCoordinate) -> bool,
{
    let mut issues = SurveyIssues::new();
    let mut layers: BTreeMap<i32, Vec<[i32; 3]>> = BTreeMap::new();
    let mut visited_basin = visited_water.clone();
    let mut queue: VecDeque<[i32; 3]> = water.cells.iter().copied().collect();
    let mut cell_count = 0usize;
    while let Some(cell) = queue.pop_front() {
        cell_count += 1;
        if cell_count > MAX_EQUILIBRIUM_CELLS {
            return Err(EquilibriumRefusal::TooLarge);
        }
        layers.entry(cell[1]).or_default().push(cell);
        for offset in CARDINAL_NEIGHBORS_6 {
            let neighbor = [
                cell[0] + offset[0],
                cell[1] + offset[1],
                cell[2] + offset[2],
            ];
            if neighbor[1] > water.highest_y
                || visited_basin.contains(&neighbor)
                || !terrain.is_open(manager, neighbor, &mut issues)
            {
                continue;
            }
            if neighbor[1] < water.lowest_y {
                return Err(EquilibriumRefusal::OpenOverflow);
            }
            if manager.fluid_sample_at(neighbor).mass > 0 {
                return Err(EquilibriumRefusal::NotAtRest);
            }
            visited_basin.insert(neighbor);
            queue.push_back(neighbor);
        }
    }
    issues.into_result()?;
    Ok(layers.into_iter().collect())
}

fn is_ocean_boundary(manager: &FluidManager, world: [i32; 3]) -> bool {
    let (coord, local) = fluid_chunk_and_local(world);
    let Some(FluidChunkStorage::Dense(page_index)) = manager.chunks.get(&coord) else {
        return false;
    };
    let index = fluid_local_index(local[0], local[1], local[2]);
    (manager.pages[*page_index].boundary_flags[index] & FLUID_BOUNDARY_OCEAN) != 0
}

fn find_resting_level(
    layers: &[(i32, Vec<[i32; 3]>)],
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

fn layer_volume_for(layers: &[(i32, Vec<[i32; 3]>)], top_index: usize, top_mass: u16) -> u64 {
    let top_y = layers[top_index].0;
    layers[..=top_index]
        .iter()
        .enumerate()
        .map(|(index, (y, cells))| {
            resting_mass_at(index, *y, top_index, top_y, top_mass) as u64 * cells.len() as u64
        })
        .sum()
}

fn distribute_evenly(cells: &[(i32, i32)], total: i32) -> Vec<i32> {
    let share = |level: i32| {
        cells
            .iter()
            .map(move |&(height, capacity)| (level - height).clamp(0, capacity))
    };
    let mut low = cells.iter().map(|cell| cell.0).min().unwrap_or(0);
    let mut high = cells.iter().map(|cell| cell.0 + cell.1).max().unwrap_or(0);
    while low < high {
        let middle = low + (high - low + 1).div_euclid(2);
        if share(middle).map(i64::from).sum::<i64>() <= i64::from(total) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    let mut amounts: Vec<i32> = share(low).collect();
    let mut remainder = total - amounts.iter().sum::<i32>();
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
    use super::*;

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
        runner.enqueue_settled_bricks(manager);
        let mut steps = 0;
        while runner.active_plan().is_some() || runner.has_pending_seeds() {
            for coord in runner.start_next_plan(manager, is_solid, &|_| true) {
                manager.ensure_dense_page(coord);
            }
            runner.step_plan(manager, is_solid);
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
        let mut manager = FluidManager::new(16, 65536);
        let mut runner = EquilibriumPlanRunner::default();
        fill_u_tube(&mut manager);
        settle(&mut manager, &u_tube_is_solid);
        runner.enqueue_settled_bricks(&mut manager);
        for coord in runner.start_next_plan(&manager, &u_tube_is_solid, &|_| true) {
            manager.ensure_dense_page(coord);
        }
        runner.start_next_plan(&manager, &u_tube_is_solid, &|_| true);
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
            runner.step_plan(&mut manager, &u_tube_is_solid);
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
    fn blocking_the_shaft_cancels_the_plan_without_losing_mass() {
        let mut manager = FluidManager::new(16, 65536);
        let mut runner = EquilibriumPlanRunner::default();
        fill_u_tube(&mut manager);
        let initial = manager.total_dense_mass();
        settle(&mut manager, &u_tube_is_solid);
        runner.enqueue_settled_bricks(&mut manager);
        runner.start_next_plan(&manager, &u_tube_is_solid, &|_| true);
        for _ in 0..4 {
            runner.step_plan(&mut manager, &u_tube_is_solid);
        }
        assert!(runner.active_plan().is_some());
        let blocked = |p: [i32; 3]| u_tube_is_solid(p) || p == [14, 6, 10];
        runner.step_plan(&mut manager, &blocked);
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
        let refusal = |manager: &FluidManager, known: &dyn Fn(ChunkCoordinate) -> bool| {
            build_plan(manager, [28, 1, 10], &is_solid, &known, &mut HashSet::new()).err()
        };
        assert_eq!(
            refusal(&manager, &|coord| coord == [0, 0, 0]),
            Some(EquilibriumRefusal::UnknownTerrain)
        );
        assert_eq!(
            refusal(&manager, &|_| true),
            Some(EquilibriumRefusal::NeedsHydration(vec![[1, 0, 0]]))
        );
        manager.pages.iter_mut().for_each(|page| {
            page.boundary_flags[fluid_local_index(28, 1, 10)] = FLUID_BOUNDARY_OCEAN;
        });
        assert_eq!(
            refusal(&manager, &|_| true),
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
