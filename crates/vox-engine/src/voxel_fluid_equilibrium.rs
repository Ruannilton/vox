use std::collections::{BTreeMap, HashSet, VecDeque};

use crate::voxel_fluid::{
    FLUID_BOUNDARY_OCEAN, FLUID_DRAIN_NONE, FLUID_LATERAL_EQUILIBRIUM_THRESHOLD,
    FLUID_MASS_HARD_CAP, FLUID_MASS_UNIT, FluidChunkStorage, FluidManager, fluid_chunk_and_local,
    fluid_local_index, hydrostatic_mass,
};
use crate::voxel_types::ChunkCoordinate;

pub const MAX_EQUILIBRIUM_CELLS: usize = 32768;
pub const EQUILIBRIUM_BFS_BUDGET_PER_TICK: usize = 4096;
pub const EQUILIBRIUM_MIN_BUDGET_PER_TICK: i32 = 256;
pub const EQUILIBRIUM_BUDGET_PER_SURFACE_CELL: i32 = 128;

const CARDINAL_NEIGHBORS_6: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EquilibriumRefusal {
    NotAtRest,
    MixedFluids,
    OpenOverflow,
    TooLarge,
    NeedsHydration(ChunkCoordinate),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EquilibriumStepResult {
    InProgress,
    Completed,
    Canceled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquilibriumCellTarget {
    pub world: [i32; 3],
    pub target_mass: u16,
}

#[derive(Clone, Debug)]
pub struct FluidEquilibriumPlan {
    pub fluid_id: u8,
    pub is_open_ocean: bool,
    pub expected_total_mass: u64,
    pub surface_cell_count: usize,
    pub targets: Vec<EquilibriumCellTarget>,
}

impl FluidEquilibriumPlan {
    pub fn step_apply(&mut self, manager: &mut FluidManager) -> EquilibriumStepResult {
        if self.targets.is_empty() {
            return EquilibriumStepResult::Completed;
        }
        let mut current_total = 0u64;
        let mut surplus: Vec<(usize, i32, i32)> = Vec::new();
        let mut deficit: Vec<(usize, i32, i32)> = Vec::new();

        for (index, target) in self.targets.iter().enumerate() {
            let sample = manager.fluid_sample_at(target.world);
            if sample.mass > 0 && sample.fluid_id != 0 && sample.fluid_id != self.fluid_id {
                return EquilibriumStepResult::Canceled;
            }
            current_total += sample.mass as u64;
            let diff = sample.mass as i32 - target.target_mass as i32;
            if diff > 0 {
                surplus.push((index, target.world[1], diff));
            } else if diff < 0 {
                deficit.push((index, target.world[1], -diff));
            }
        }

        if !self.is_open_ocean && current_total != self.expected_total_mass {
            return EquilibriumStepResult::Canceled;
        }
        if surplus.is_empty() && deficit.is_empty() {
            return EquilibriumStepResult::Completed;
        }

        let budget = (self.surface_cell_count as i32)
            .saturating_mul(EQUILIBRIUM_BUDGET_PER_SURFACE_CELL)
            .max(EQUILIBRIUM_MIN_BUDGET_PER_TICK) as u64;

        if self.is_open_ocean {
            let mut remaining = budget;
            for (index, _, amount) in &surplus {
                if remaining == 0 {
                    break;
                }
                let take = (*amount as u64).min(remaining) as i32;
                set_cell_mass_delta(manager, self.targets[*index].world, self.fluid_id, -take);
                remaining -= take as u64;
            }
            remaining = budget;
            for (index, _, amount) in &deficit {
                if remaining == 0 {
                    break;
                }
                let put = (*amount as u64).min(remaining) as i32;
                set_cell_mass_delta(manager, self.targets[*index].world, self.fluid_id, put);
                remaining -= put as u64;
            }
            let still_dirty = self
                .targets
                .iter()
                .any(|t| manager.fluid_sample_at(t.world).mass != t.target_mass);
            return if still_dirty {
                EquilibriumStepResult::InProgress
            } else {
                EquilibriumStepResult::Completed
            };
        }

        if surplus.is_empty() || deficit.is_empty() {
            return EquilibriumStepResult::Completed;
        }

        surplus.sort_unstable_by(|a, b| b.1.cmp(&a.1));
        deficit.sort_unstable_by(|a, b| a.1.cmp(&b.1));

        let total_surplus: u64 = surplus.iter().map(|e| e.2 as u64).sum();
        let total_deficit: u64 = deficit.iter().map(|e| e.2 as u64).sum();
        let transfer = total_surplus.min(total_deficit).min(budget);

        let mut to_remove = transfer;
        for (index, _, amount) in surplus {
            if to_remove == 0 {
                break;
            }
            let take = (amount as u64).min(to_remove) as i32;
            set_cell_mass_delta(manager, self.targets[index].world, self.fluid_id, -take);
            to_remove -= take as u64;
        }
        let mut to_add = transfer;
        for (index, _, amount) in deficit {
            if to_add == 0 {
                break;
            }
            let put = (amount as u64).min(to_add) as i32;
            set_cell_mass_delta(manager, self.targets[index].world, self.fluid_id, put);
            to_add -= put as u64;
        }

        if transfer == total_surplus && transfer == total_deficit {
            EquilibriumStepResult::Completed
        } else {
            EquilibriumStepResult::InProgress
        }
    }
}

pub struct EquilibriumPlanRunner {
    active_plan: Option<FluidEquilibriumPlan>,
    pending_seeds: VecDeque<[i32; 3]>,
}

impl Default for EquilibriumPlanRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl EquilibriumPlanRunner {
    pub fn new() -> Self {
        Self {
            active_plan: None,
            pending_seeds: VecDeque::new(),
        }
    }

    pub fn enqueue_seed(&mut self, seed: [i32; 3]) {
        if !self.pending_seeds.contains(&seed) {
            self.pending_seeds.push_back(seed);
        }
    }

    pub fn is_busy(&self) -> bool {
        self.active_plan.is_some() || !self.pending_seeds.is_empty()
    }

    pub fn step<F>(&mut self, manager: &mut FluidManager, sea_level: i32, is_solid: &F)
    where
        F: Fn([i32; 3]) -> bool,
    {
        if let Some(plan) = self.active_plan.as_mut() {
            match plan.step_apply(manager) {
                EquilibriumStepResult::InProgress => return,
                EquilibriumStepResult::Completed | EquilibriumStepResult::Canceled => {
                    self.active_plan = None;
                }
            }
        }
        let Some(seed) = self.pending_seeds.pop_front() else {
            return;
        };
        if let Ok(plan) = build_plan_immediate(manager, seed, sea_level, is_solid) {
            self.active_plan = Some(plan);
        }
    }
}

pub fn build_plan_immediate<F>(
    manager: &FluidManager,
    seed: [i32; 3],
    sea_level: i32,
    is_solid: &F,
) -> Result<FluidEquilibriumPlan, EquilibriumRefusal>
where
    F: Fn([i32; 3]) -> bool,
{
    let seed_sample = manager.fluid_sample_at(seed);
    if seed_sample.mass == 0 || seed_sample.fluid_id == 0 {
        return Err(EquilibriumRefusal::NotAtRest);
    }
    let fluid_id = seed_sample.fluid_id;
    let mut water_cells = Vec::new();
    let mut visited_water = HashSet::new();
    let mut queue = VecDeque::new();
    visited_water.insert(seed);
    queue.push_back(seed);

    let mut total_volume = 0u64;
    let mut is_open_ocean = false;
    let mut min_y = seed[1];
    let mut max_y = seed[1];

    while let Some(pos) = queue.pop_front() {
        let sample = manager.fluid_sample_at(pos);
        if sample.mass == 0 || sample.fluid_id == 0 {
            continue;
        }
        if sample.fluid_id != fluid_id {
            return Err(EquilibriumRefusal::MixedFluids);
        }
        if water_cells.len() >= MAX_EQUILIBRIUM_CELLS {
            return Err(EquilibriumRefusal::TooLarge);
        }
        let below = [pos[0], pos[1] - 1, pos[2]];
        if !is_solid(below) {
            let below_mass = manager.fluid_sample_at(below).mass as i32;
            if below_mass < (FLUID_MASS_UNIT as i32 - FLUID_LATERAL_EQUILIBRIUM_THRESHOLD) {
                return Err(EquilibriumRefusal::NotAtRest);
            }
        }
        let (coord, local) = fluid_chunk_and_local(pos);
        if let Some(FluidChunkStorage::Dense(page_index)) = manager.chunks.get(&coord).copied() {
            let idx = fluid_local_index(local[0], local[1], local[2]);
            if (manager.pages[page_index].boundary_flags[idx] & FLUID_BOUNDARY_OCEAN) != 0 {
                is_open_ocean = true;
            }
        }
        total_volume += sample.mass as u64;
        min_y = min_y.min(pos[1]);
        max_y = max_y.max(pos[1]);
        water_cells.push(pos);

        for offset in CARDINAL_NEIGHBORS_6 {
            let nb = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
            if visited_water.contains(&nb) || is_solid(nb) {
                continue;
            }
            let nb_sample = manager.fluid_sample_at(nb);
            if nb_sample.mass > 0 {
                if nb_sample.fluid_id != 0 && nb_sample.fluid_id != fluid_id {
                    return Err(EquilibriumRefusal::MixedFluids);
                }
                visited_water.insert(nb);
                queue.push_back(nb);
            }
        }
    }

    let mut basin_by_y: BTreeMap<i32, Vec<[i32; 3]>> = BTreeMap::new();
    let mut visited_basin = HashSet::new();
    let mut basin_queue = VecDeque::new();
    for &pos in &water_cells {
        if visited_basin.insert(pos) {
            basin_queue.push_back(pos);
        }
    }
    let ceiling_y = if is_open_ocean {
        sea_level.max(max_y)
    } else {
        max_y
    };
    let mut basin_count = 0usize;

    while let Some(pos) = basin_queue.pop_front() {
        if basin_count >= MAX_EQUILIBRIUM_CELLS {
            return Err(EquilibriumRefusal::TooLarge);
        }
        basin_count += 1;
        basin_by_y.entry(pos[1]).or_default().push(pos);

        for offset in CARDINAL_NEIGHBORS_6 {
            let nb = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
            if nb[1] > ceiling_y || visited_basin.contains(&nb) || is_solid(nb) {
                continue;
            }
            if nb[1] < min_y {
                return Err(EquilibriumRefusal::OpenOverflow);
            }
            visited_basin.insert(nb);
            basin_queue.push_back(nb);
        }
    }

    if is_open_ocean {
        let mut targets = Vec::with_capacity(basin_count);
        let mut surface_count = 0usize;
        for (y, cells) in basin_by_y {
            let target_mass = if y < sea_level {
                let head = (sea_level - 1 - y).max(0) * FLUID_MASS_UNIT as i32;
                hydrostatic_mass(head) as u16
            } else {
                0
            };
            if y == sea_level - 1 {
                surface_count = cells.len();
            }
            for world in cells {
                targets.push(EquilibriumCellTarget { world, target_mass });
            }
        }
        return Ok(FluidEquilibriumPlan {
            fluid_id,
            is_open_ocean: true,
            expected_total_mass: total_volume,
            surface_cell_count: surface_count.max(1),
            targets,
        });
    }

    let layers: Vec<(i32, Vec<[i32; 3]>)> = basin_by_y.into_iter().collect();
    let total_capacity = layer_volume_for(&layers, layers.len() - 1, FLUID_MASS_UNIT);
    if total_capacity < total_volume {
        return Err(EquilibriumRefusal::OpenOverflow);
    }

    let mut chosen_top_idx = 0usize;
    for idx in 0..layers.len() {
        let full_vol = layer_volume_for(&layers, idx, FLUID_MASS_UNIT);
        if full_vol >= total_volume {
            chosen_top_idx = idx;
            break;
        }
    }

    let mut low = 0u16;
    let mut high = FLUID_MASS_UNIT;
    let mut best_top_mass = 0u16;
    while low <= high {
        let mid = low + (high - low) / 2;
        let vol = layer_volume_for(&layers, chosen_top_idx, mid);
        if vol <= total_volume {
            best_top_mass = mid;
            if mid == FLUID_MASS_UNIT {
                break;
            }
            low = mid + 1;
        } else {
            if mid == 0 {
                break;
            }
            high = mid - 1;
        }
    }

    let base_vol = layer_volume_for(&layers, chosen_top_idx, best_top_mass);
    let mut remainder = total_volume - base_vol;
    let top_y = layers[chosen_top_idx].0;
    let mut targets = Vec::with_capacity(basin_count);

    for (idx, (y, cells)) in layers.iter().enumerate() {
        if idx < chosen_top_idx {
            let head = (top_y - 1 - *y).max(0) * FLUID_MASS_UNIT as i32 + best_top_mass as i32;
            let mass = hydrostatic_mass(head) as u16;
            for &world in cells {
                let extra = if remainder > 0 && (mass as u32) < FLUID_MASS_HARD_CAP as u32 {
                    remainder -= 1;
                    1
                } else {
                    0
                };
                targets.push(EquilibriumCellTarget {
                    world,
                    target_mass: mass + extra,
                });
            }
        } else if idx == chosen_top_idx {
            for &world in cells {
                let extra = if remainder > 0 && best_top_mass < FLUID_MASS_HARD_CAP {
                    remainder -= 1;
                    1
                } else {
                    0
                };
                targets.push(EquilibriumCellTarget {
                    world,
                    target_mass: best_top_mass + extra,
                });
            }
        } else {
            for &world in cells {
                targets.push(EquilibriumCellTarget {
                    world,
                    target_mass: 0,
                });
            }
        }
    }

    Ok(FluidEquilibriumPlan {
        fluid_id,
        is_open_ocean: false,
        expected_total_mass: total_volume,
        surface_cell_count: layers[chosen_top_idx].1.len().max(1),
        targets,
    })
}

fn layer_volume_for(layers: &[(i32, Vec<[i32; 3]>)], top_idx: usize, top_mass: u16) -> u64 {
    let top_y = layers[top_idx].0;
    let mut volume = 0u64;
    for (idx, (y, cells)) in layers.iter().enumerate() {
        if idx < top_idx {
            let head = (top_y - 1 - *y).max(0) * FLUID_MASS_UNIT as i32 + top_mass as i32;
            volume += (hydrostatic_mass(head) as u64) * (cells.len() as u64);
        } else if idx == top_idx {
            volume += (top_mass as u64) * (cells.len() as u64);
        }
    }
    volume
}

fn set_cell_mass_delta(manager: &mut FluidManager, world: [i32; 3], fluid_id: u8, delta: i32) {
    if delta == 0 {
        return;
    }
    let _ = manager.add_mass(world, fluid_id, delta);
    let (coord, local) = fluid_chunk_and_local(world);
    if let Some(FluidChunkStorage::Dense(page_index)) = manager.chunks.get(&coord).copied() {
        let idx = fluid_local_index(local[0], local[1], local[2]);
        let page = &mut manager.pages[page_index];
        page.flow_xz[idx] = [0, 0];
        if page.mass[idx] == 0 {
            page.drain_dist[idx] = FLUID_DRAIN_NONE;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u_tube_20_blocks_levels_to_equal_shafts_with_exact_conservation() {
        let mut manager = FluidManager::new(4, 256);
        for y in 1..=14 {
            manager.add_mass([10, y, 10], 1, FLUID_MASS_UNIT as i32);
        }
        for x in 11..=13 {
            manager.add_mass([x, 1, 10], 1, FLUID_MASS_UNIT as i32);
        }
        for y in 1..=3 {
            manager.add_mass([14, y, 10], 1, FLUID_MASS_UNIT as i32);
        }
        let initial = manager.total_dense_mass();
        let is_solid = |p: [i32; 3]| {
            let [x, y, z] = p;
            if z != 10 || y < 1 || y > 16 {
                return true;
            }
            if x == 10 || x == 14 {
                return false;
            }
            if (11..=13).contains(&x) && y == 1 {
                return false;
            }
            true
        };
        let mut plan = build_plan_immediate(&manager, [10, 1, 10], 0, &is_solid).unwrap();
        for _ in 0..64 {
            let res = plan.step_apply(&mut manager);
            assert_eq!(manager.total_dense_mass(), initial);
            if res == EquilibriumStepResult::Completed {
                break;
            }
        }
        let left_col: u64 = (1..=14)
            .map(|y| manager.fluid_sample_at([10, y, 10]).mass as u64)
            .sum();
        let right_col: u64 = (1..=14)
            .map(|y| manager.fluid_sample_at([14, y, 10]).mass as u64)
            .sum();
        assert!((left_col as i64 - right_col as i64).abs() <= 32);
        assert_eq!(manager.total_dense_mass(), initial);
    }

    #[test]
    fn lake_32x32_levels_to_zero_tilt_with_exact_conservation() {
        let mut manager = FluidManager::new(4, 256);
        for x in 0..32 {
            for z in 0..32 {
                let top_y = if x < 16 { 6 } else { 5 };
                for y in 2..=top_y {
                    manager.add_mass([x, y, z], 1, FLUID_MASS_UNIT as i32);
                }
            }
        }
        let initial = manager.total_dense_mass();
        let is_solid = |p: [i32; 3]| {
            p[1] < 2 || p[0] < 0 || p[0] >= 32 || p[2] < 0 || p[2] >= 32
        };
        let mut plan = build_plan_immediate(&manager, [0, 2, 0], 0, &is_solid).unwrap();
        for _ in 0..32 {
            let res = plan.step_apply(&mut manager);
            assert_eq!(manager.total_dense_mass(), initial);
            if res == EquilibriumStepResult::Completed {
                break;
            }
        }
        let m_left = manager.fluid_sample_at([0, 6, 0]).mass as i32;
        let m_right = manager.fluid_sample_at([31, 6, 31]).mass as i32;
        assert!((m_left - m_right).abs() <= 1);
    }

    #[test]
    fn plan_cancels_safely_when_external_edit_changes_mass() {
        let mut manager = FluidManager::new(2, 64);
        for x in 10..=12 {
            manager.add_mass([x, 4, 10], 1, FLUID_MASS_UNIT as i32);
        }
        manager.add_mass([10, 5, 10], 1, FLUID_MASS_UNIT as i32);
        let is_solid = |p: [i32; 3]| p[1] < 4 || p[0] < 10 || p[0] > 12 || p[2] != 10;
        let mut plan = build_plan_immediate(&manager, [10, 4, 10], 0, &is_solid).unwrap();
        manager.add_mass([12, 4, 10], 1, 100);
        assert_eq!(plan.step_apply(&mut manager), EquilibriumStepResult::Canceled);
    }
}
