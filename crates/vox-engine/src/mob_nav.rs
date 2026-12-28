use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, VecDeque};

use bevy_ecs::prelude::{Entity, Query, Res, ResMut, Resource};
use glam::Vec3;

use crate::ecs::Transform;
use crate::mob::{
    MobGroundLocomotion, MobLocomotion, MobMovementConfig, MobNavigation, MobSpeciesCatalog,
    MobSpeciesId, PathStatus,
};
use crate::mob_lifecycle::MobActionMemory;
use crate::voxel_mirror::MirrorManager;
use crate::wasm_ecs_runtime::{BlockTagLookup, MirrorHandle};

pub const MAX_ASTAR_EXPANSIONS_PER_TICK: usize = 512;
pub const NAV_WINDOW_RADIUS_XZ: i32 = 16;
pub const WANDER_NAV_WINDOW_RADIUS_XZ: i32 = 6;
pub const NAV_WINDOW_RADIUS_Y: i32 = 6;
const NAV_CARDINAL_DIRS: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];
const STEERING_ARRIVAL_RADIUS_SQ: f32 = 0.25;
const STEERING_EDGE_LOOKAHEAD: f32 = 0.65;
const CONTEXT_DIRECTIONS: usize = 16;
const DEEP_WATER_STEP_COST: u16 = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavCellState {
    Air,
    Solid,
    Unknown,
}

#[derive(Clone, Copy, Debug)]
struct NavCell {
    state: NavCellState,
    block_id: u16,
    fluid_cost: u16,
}

impl Default for NavCell {
    fn default() -> Self {
        Self {
            state: NavCellState::Unknown,
            block_id: 0,
            fluid_cost: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShoreSpot {
    pub(crate) standing_voxel: [i32; 3],
    pub(crate) water_voxel: [i32; 3],
}

pub struct LocalNavWindow {
    origin: [i32; 3],
    size_x: usize,
    size_y: usize,
    size_z: usize,
    cells: Vec<NavCell>,
}

impl LocalNavWindow {
    pub fn capture(
        mirror: &MirrorManager,
        center: [i32; 3],
        radius_xz: i32,
        radius_y: i32,
    ) -> Self {
        Self::capture_with_fluid(mirror, None, center, radius_xz, radius_y)
    }

    pub fn capture_with_fluid(
        mirror: &MirrorManager,
        fluid: Option<&crate::voxel_fluid_worker::FluidBridge>,
        center: [i32; 3],
        radius_xz: i32,
        radius_y: i32,
    ) -> Self {
        let origin = [
            center[0] - radius_xz,
            center[1] - radius_y,
            center[2] - radius_xz,
        ];
        let size_x = (radius_xz * 2 + 1) as usize;
        let size_y = (radius_y * 2 + 1) as usize;
        let size_z = (radius_xz * 2 + 1) as usize;
        let mut cells = vec![NavCell::default(); size_x * size_y * size_z];
        let fluid_snapshot = fluid.map(crate::voxel_fluid_worker::FluidBridge::snapshot);

        let max_wx = origin[0] + size_x as i32 - 1;
        let max_wy = origin[1] + size_y as i32 - 1;
        let max_wz = origin[2] + size_z as i32 - 1;
        let min_chunk_x = origin[0].div_euclid(32);
        let max_chunk_x = max_wx.div_euclid(32);
        let min_chunk_y = origin[1].div_euclid(32);
        let max_chunk_y = max_wy.div_euclid(32);
        let min_chunk_z = origin[2].div_euclid(32);
        let max_chunk_z = max_wz.div_euclid(32);

        for chunk_x in min_chunk_x..=max_chunk_x {
            let chunk_min_x = chunk_x * 32;
            let start_wx = origin[0].max(chunk_min_x);
            let end_wx = max_wx.min(chunk_min_x + 31);
            for chunk_z in min_chunk_z..=max_chunk_z {
                let chunk_min_z = chunk_z * 32;
                let start_wz = origin[2].max(chunk_min_z);
                let end_wz = max_wz.min(chunk_min_z + 31);
                for chunk_y in min_chunk_y..=max_chunk_y {
                    let Some(&page_index) = mirror.pages.get(&[chunk_x, chunk_y, chunk_z]) else {
                        continue;
                    };
                    let page = &mirror.pool[page_index];
                    if page.state != crate::voxel_mirror::MirrorPageState::Materialized {
                        continue;
                    }
                    let chunk_min_y = chunk_y * 32;
                    let start_wy = origin[1].max(chunk_min_y);
                    let end_wy = max_wy.min(chunk_min_y + 31);
                    for wx in start_wx..=end_wx {
                        let local_x = (wx - chunk_min_x) as usize;
                        let out_x = (wx - origin[0]) as usize;
                        let x_shift = local_x << 10;
                        for wz in start_wz..=end_wz {
                            let local_z = (wz - chunk_min_z) as usize;
                            let out_z = (wz - origin[2]) as usize;
                            let base_idx = (local_z << 5) | x_shift;
                            let out_xz = out_x + out_z * size_x;
                            for wy in start_wy..=end_wy {
                                let local_y = (wy - chunk_min_y) as usize;
                                let linear_index = base_idx | local_y;
                                let solid = (page.solid[linear_index >> 5]
                                    & (1u32 << (linear_index & 31)))
                                    != 0;
                                let fluid_cost = if !solid {
                                    fluid_snapshot
                                        .as_deref()
                                        .map(|snapshot| {
                                            aquatic_step_cost(snapshot.fluid_sample_at([wx, wy, wz]))
                                                as u16
                                        })
                                        .unwrap_or(0)
                                } else {
                                    0
                                };
                                let out_y = (wy - origin[1]) as usize;
                                cells[out_xz + out_y * size_x * size_z] = NavCell {
                                    state: if solid {
                                        NavCellState::Solid
                                    } else {
                                        NavCellState::Air
                                    },
                                    block_id: page.ids[linear_index],
                                    fluid_cost,
                                };
                            }
                        }
                    }
                }
            }
        }

        Self {
            origin,
            size_x,
            size_y,
            size_z,
            cells,
        }
    }

    pub fn fluid_cost(&self, world_voxel: [i32; 3]) -> u16 {
        let Some(idx) = self.index_of(world_voxel) else {
            return 0;
        };
        self.cells[idx].fluid_cost
    }

    pub fn cell_state(&self, world_voxel: [i32; 3]) -> NavCellState {
        let Some(idx) = self.index_of(world_voxel) else {
            return NavCellState::Unknown;
        };
        self.cells[idx].state
    }

    pub fn block_id(&self, world_voxel: [i32; 3]) -> Option<u16> {
        let idx = self.index_of(world_voxel)?;
        let cell = self.cells[idx];
        (cell.state != NavCellState::Unknown).then_some(cell.block_id)
    }

    pub fn is_standable(&self, feet_voxel: [i32; 3], clearance_height: i32) -> bool {
        let floor_below = [feet_voxel[0], feet_voxel[1] - 1, feet_voxel[2]];
        if self.cell_state(floor_below) != NavCellState::Solid {
            return false;
        }
        let height = clearance_height.max(1);
        for dy in 0..height {
            if self.cell_state([feet_voxel[0], feet_voxel[1] + dy, feet_voxel[2]])
                != NavCellState::Air
            {
                return false;
            }
        }
        true
    }

    pub fn find_nearest_edible(
        &self,
        center: [i32; 3],
        edible_ids: &[u16],
        max_radius_xz: i32,
        clearance_height: i32,
    ) -> Option<[i32; 3]> {
        if edible_ids.is_empty() {
            return None;
        }
        let mut best: Option<(i32, [i32; 3])> = None;
        for dx in -max_radius_xz..=max_radius_xz {
            for dz in -max_radius_xz..=max_radius_xz {
                let wx = center[0] + dx;
                let wz = center[2] + dz;
                for dy in -NAV_WINDOW_RADIUS_Y..=NAV_WINDOW_RADIUS_Y {
                    let wy = center[1] + dy;
                    let ground = [wx, wy, wz];
                    let Some(block_id) = self.block_id(ground) else {
                        continue;
                    };
                    if !edible_ids.contains(&block_id) {
                        continue;
                    }
                    if !self.is_standable([wx, wy + 1, wz], clearance_height) {
                        continue;
                    }
                    let dist_sq = dx * dx + dy * dy + dz * dz;
                    if best.is_none_or(|(best_dist, _)| dist_sq < best_dist) {
                        best = Some((dist_sq, ground));
                    }
                }
            }
        }
        best.map(|(_, coord)| coord)
    }

    pub(crate) fn find_nearest_standable(
        &self,
        goal: [i32; 3],
        search_radius: i32,
        clearance_height: i32,
    ) -> Option<[i32; 3]> {
        if self.is_standable(goal, clearance_height) {
            return Some(goal);
        }
        let mut best: Option<(i32, [i32; 3])> = None;
        for offset_x in -search_radius..=search_radius {
            for offset_z in -search_radius..=search_radius {
                for offset_y in -NAV_WINDOW_RADIUS_Y..=NAV_WINDOW_RADIUS_Y {
                    let distance =
                        offset_x * offset_x + offset_y * offset_y + offset_z * offset_z;
                    if best.is_some_and(|(best_distance, _)| distance >= best_distance) {
                        continue;
                    }
                    let candidate = [goal[0] + offset_x, goal[1] + offset_y, goal[2] + offset_z];
                    if self.is_standable(candidate, clearance_height) {
                        best = Some((distance, candidate));
                    }
                }
            }
        }
        best.map(|(_, candidate)| candidate)
    }

    pub(crate) fn find_nearest_shore(
        &self,
        feet_voxel: [i32; 3],
        clearance_height: i32,
    ) -> Option<ShoreSpot> {
        let mut best: Option<(i32, ShoreSpot)> = None;
        for (index, cell) in self.cells.iter().enumerate() {
            if cell.fluid_cost == 0 || cell.state != NavCellState::Air {
                continue;
            }
            let water_voxel = self.voxel_at_index(index);
            for direction in NAV_CARDINAL_DIRS {
                for rise in 0..=1 {
                    let standing_voxel = [
                        water_voxel[0] + direction[0],
                        water_voxel[1] + rise,
                        water_voxel[2] + direction[1],
                    ];
                    let distance = (0..3)
                        .map(|axis| (standing_voxel[axis] - feet_voxel[axis]).pow(2))
                        .sum();
                    if best
                        .as_ref()
                        .is_some_and(|(best_distance, _)| distance >= *best_distance)
                        || self.fluid_cost(standing_voxel) > 0
                        || !self.is_standable(standing_voxel, clearance_height)
                    {
                        continue;
                    }
                    best = Some((
                        distance,
                        ShoreSpot {
                            standing_voxel,
                            water_voxel,
                        },
                    ));
                }
            }
        }
        best.map(|(_, spot)| spot)
    }

    pub(crate) fn find_nearest_water(&self, origin_voxel: [i32; 3]) -> Option<[i32; 3]> {
        self.cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| {
                cell.state == NavCellState::Air && cell.fluid_cost >= DEEP_WATER_STEP_COST
            })
            .map(|(index, _)| self.voxel_at_index(index))
            .min_by_key(|voxel| {
                (0..3)
                    .map(|axis| (voxel[axis] - origin_voxel[axis]).pow(2))
                    .sum::<i32>()
            })
    }

    fn voxel_at_index(&self, index: usize) -> [i32; 3] {
        [
            self.origin[0] + (index % self.size_x) as i32,
            self.origin[1] + (index / (self.size_x * self.size_z)) as i32,
            self.origin[2] + (index / self.size_x % self.size_z) as i32,
        ]
    }

    fn index_of(&self, world_voxel: [i32; 3]) -> Option<usize> {
        let lx = world_voxel[0] - self.origin[0];
        let ly = world_voxel[1] - self.origin[1];
        let lz = world_voxel[2] - self.origin[2];
        if lx < 0
            || ly < 0
            || lz < 0
            || lx >= self.size_x as i32
            || ly >= self.size_y as i32
            || lz >= self.size_z as i32
        {
            return None;
        }
        Some(lx as usize + lz as usize * self.size_x + ly as usize * self.size_x * self.size_z)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeapEntry {
    f_score: i32,
    coord: [i32; 3],
}

impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f_score.cmp(&self.f_score)
    }
}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct ActivePathJob {
    entity: Entity,
    goal: [i32; 3],
    max_step_up: i32,
    max_safe_drop: i32,
    clearance_height: i32,
    avoid_block_ids: Vec<u16>,
    window: LocalNavWindow,
    open: BinaryHeap<HeapEntry>,
    came_from: HashMap<[i32; 3], [i32; 3]>,
    g_score: HashMap<[i32; 3], i32>,
    expansions_done: usize,
    max_expansions: usize,
}

#[derive(Resource, Default)]
pub struct MobPathfinderQueue {
    jobs: VecDeque<ActivePathJob>,
}

impl MobPathfinderQueue {
    pub fn enqueue(
        &mut self,
        entity: Entity,
        start: [i32; 3],
        goal: [i32; 3],
        max_step_up: i32,
        max_safe_drop: i32,
        clearance_height: i32,
        window: LocalNavWindow,
    ) {
        self.enqueue_with_avoid(
            entity,
            start,
            goal,
            max_step_up,
            max_safe_drop,
            clearance_height,
            Vec::new(),
            window,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_with_avoid(
        &mut self,
        entity: Entity,
        start: [i32; 3],
        goal: [i32; 3],
        max_step_up: i32,
        max_safe_drop: i32,
        clearance_height: i32,
        avoid_block_ids: Vec<u16>,
        window: LocalNavWindow,
    ) {
        self.jobs.retain(|job| job.entity != entity);
        let mut open = BinaryHeap::new();
        let mut g_score = HashMap::new();
        g_score.insert(start, 0);
        open.push(HeapEntry {
            f_score: manhattan_3d(start, goal),
            coord: start,
        });
        self.jobs.push_back(ActivePathJob {
            entity,
            goal,
            max_step_up: max_step_up.max(0),
            max_safe_drop: max_safe_drop.max(0),
            clearance_height: clearance_height.max(1),
            avoid_block_ids,
            window,
            open,
            came_from: HashMap::new(),
            g_score,
            expansions_done: 0,
            max_expansions: 256,
        });
    }

    pub fn cancel_for(&mut self, entity: Entity) {
        self.jobs.retain(|job| job.entity != entity);
    }

    pub fn step_budget(&mut self, budget: usize) -> Vec<(Entity, Result<Vec<[i32; 3]>, ()>)> {
        let mut finished = Vec::new();
        let mut remaining = budget;

        while remaining > 0 && !self.jobs.is_empty() {
            let Some(mut job) = self.jobs.pop_front() else {
                break;
            };
            let outcome = advance_astar_job(&mut job, &mut remaining);
            match outcome {
                Some(result) => finished.push((job.entity, result)),
                None => self.jobs.push_back(job),
            }
        }
        finished
    }

    pub fn pending_count(&self) -> usize {
        self.jobs.len()
    }
}

pub(crate) fn mob_astar_step_system(
    mut queue: ResMut<MobPathfinderQueue>,
    mut nav_query: Query<&mut MobNavigation>,
) {
    let _zone = vox_tracy::zone_span("mob_astar_step");
    let finished = queue.step_budget(MAX_ASTAR_EXPANSIONS_PER_TICK);
    for (entity, result) in finished {
        let Ok(mut nav) = nav_query.get_mut(entity) else {
            continue;
        };
        match result {
            Ok(waypoints) => {
                nav.waypoints = waypoints;
                nav.current_waypoint = 0;
                nav.pending_goal = None;
                nav.path_status = PathStatus::Ready;
                nav.edge_blocked_ticks = 0;
            }
            Err(()) => {
                nav.waypoints.clear();
                nav.current_waypoint = 0;
                nav.pending_goal = None;
                nav.path_status = PathStatus::Unreachable;
                nav.replan_cooldown_ticks = 20;
            }
        }
    }
}

pub fn compute_context_flee_2d(
    origin: Vec3,
    threat_pos: Vec3,
    mirror: &MirrorManager,
    max_safe_drop: i32,
    avoid_block_ids: &[u16],
    half_height: f32,
) -> [f32; 2] {
    let away = Vec3::new(origin.x - threat_pos.x, 0.0, origin.z - threat_pos.z);
    let preferred = away.normalize_or_zero();
    if preferred.length_squared() < 1e-6 {
        return [0.0, 0.0];
    }

    let feet_y = (origin.y - half_height + 0.05).floor() as i32;
    let body_height = ((half_height * 2.0).ceil() as i32).max(1);
    let mut best_score = f32::NEG_INFINITY;
    let mut best_dir = [0.0f32, 0.0f32];

    for index in 0..CONTEXT_DIRECTIONS {
        let angle = (index as f32) * (std::f32::consts::TAU / CONTEXT_DIRECTIONS as f32);
        let dir_x = angle.cos();
        let dir_z = angle.sin();
        let interest = (dir_x * preferred.x + dir_z * preferred.z).max(0.0);

        let mut danger = 0.0f32;
        for step in 1..=2 {
            let probe_dist = STEERING_EDGE_LOOKAHEAD * step as f32;
            let probe_x = (origin.x + dir_x * probe_dist).floor() as i32;
            let probe_z = (origin.z + dir_z * probe_dist).floor() as i32;
            let weight = if step == 1 { 1.0 } else { 0.55 };

            for dy in 0..body_height {
                if let Some(sample) = mirror.voxel_get([probe_x, feet_y + dy, probe_z]) {
                    if sample.solid {
                        danger = danger.max(1.0 * weight);
                    } else if !avoid_block_ids.is_empty()
                        && avoid_block_ids.contains(&sample.block_id)
                    {
                        danger = danger.max(0.95 * weight);
                    }
                } else {
                    danger = danger.max(0.8 * weight);
                }
            }

            if !is_edge_safe(mirror, probe_x, feet_y, probe_z, max_safe_drop) {
                danger = danger.max(0.9 * weight);
            } else if !avoid_block_ids.is_empty() {
                for drop in 1..=(max_safe_drop + 1) {
                    if let Some(floor_sample) =
                        mirror.voxel_get([probe_x, feet_y - drop, probe_z])
                        && floor_sample.solid
                    {
                        if avoid_block_ids.contains(&floor_sample.block_id) {
                            danger = danger.max(0.9 * weight);
                        }
                        break;
                    }
                }
            }
        }

        let score = interest - danger * 1.15;
        if score > best_score {
            best_score = score;
            best_dir = [dir_x, dir_z];
        }
    }

    if best_score <= 0.0 {
        return [0.0, 0.0];
    }
    best_dir
}

pub(crate) fn collect_avoid_block_ids(
    ground_locomotion: Option<&MobGroundLocomotion>,
    block_tags: Option<&BlockTagLookup>,
) -> Vec<u16> {
    let (Some(ground), Some(tags)) = (ground_locomotion, block_tags) else {
        return Vec::new();
    };
    let count = (ground.avoid_block_tag_count as usize).min(ground.avoid_block_tag_hashes.len());
    let mut ids = Vec::new();
    for &hash in &ground.avoid_block_tag_hashes[..count] {
        if hash == 0 {
            continue;
        }
        if let Some(list) = tags.0.get(&hash) {
            for &block_id in list {
                if block_id > 0 && block_id <= u16::MAX as u32 {
                    let id_u16 = block_id as u16;
                    if !ids.contains(&id_u16) {
                        ids.push(id_u16);
                    }
                }
            }
        }
    }
    ids
}

pub(crate) fn is_standable_in_mirror(
    mirror: &MirrorManager,
    feet_voxel: [i32; 3],
    clearance_height: i32,
) -> bool {
    let floor_below = [feet_voxel[0], feet_voxel[1] - 1, feet_voxel[2]];
    let Some(floor) = mirror.voxel_get(floor_below) else {
        return false;
    };
    if !floor.solid {
        return false;
    }
    let height = clearance_height.max(1);
    for dy in 0..height {
        let Some(sample) = mirror.voxel_get([feet_voxel[0], feet_voxel[1] + dy, feet_voxel[2]])
        else {
            return false;
        };
        if sample.solid {
            return false;
        }
    }
    true
}

pub(crate) fn clearance_height_from_half_extents(half_height: f32) -> i32 {
    ((half_height * 2.0).ceil() as i32).max(1)
}

pub(crate) fn mob_steering_system(
    catalog: Res<MobSpeciesCatalog>,
    mirror_handle: Option<Res<MirrorHandle>>,
    block_tags: Option<Res<BlockTagLookup>>,
    mut query: Query<(
        &MobSpeciesId,
        &Transform,
        &mut MobLocomotion,
        &mut MobNavigation,
        Option<&MobGroundLocomotion>,
        Option<&MobMovementConfig>,
        Option<&MobActionMemory>,
    )>,
) {
    let _zone = vox_tracy::zone_span("mob_steering");
    let Some(mirror_handle) = mirror_handle else {
        return;
    };
    let mirror = mirror_handle.0.read();

    for (
        &MobSpeciesId(species_id),
        transform,
        mut locomotion,
        mut nav,
        ground_locomotion,
        movement_config,
        memory,
    ) in &mut query
    {
        if nav.replan_cooldown_ticks > 0 {
            nav.replan_cooldown_ticks -= 1;
        }
        if locomotion.frozen != 0
            || matches!(
                locomotion.locomotion_mode,
                vox_mod_abi::MOB_LOCOMOTION_MODE_AERIAL | vox_mod_abi::MOB_LOCOMOTION_MODE_AQUATIC
            )
            || nav.path_status != PathStatus::Ready
        {
            continue;
        }
        let Some(spec) = catalog.get(species_id) else {
            continue;
        };
        let walk_speed = ground_locomotion
            .map(|cfg| cfg.walk_speed)
            .or_else(|| movement_config.map(|cfg| cfg.walk_speed))
            .unwrap_or(spec.walk_speed);
        let max_safe_drop = ground_locomotion
            .map(|cfg| cfg.max_safe_drop)
            .or_else(|| movement_config.map(|cfg| cfg.max_safe_drop))
            .unwrap_or(spec.max_safe_drop);
        while nav.current_waypoint < nav.waypoints.len() {
            let wp = nav.waypoints[nav.current_waypoint];
            let dx = (wp[0] as f32 + 0.5) - transform.position.x;
            let dz = (wp[2] as f32 + 0.5) - transform.position.z;
            if dx * dx + dz * dz <= STEERING_ARRIVAL_RADIUS_SQ {
                nav.current_waypoint += 1;
            } else {
                break;
            }
        }
        let Some(&wp) = nav.waypoints.get(nav.current_waypoint) else {
            locomotion.desired_velocity_xz = [0.0, 0.0];
            nav.path_status = PathStatus::Idle;
            continue;
        };

        let dx = (wp[0] as f32 + 0.5) - transform.position.x;
        let dz = (wp[2] as f32 + 0.5) - transform.position.z;
        let dist = (dx * dx + dz * dz).sqrt();
        if dist < 1e-4 {
            locomotion.desired_velocity_xz = [0.0, 0.0];
            continue;
        }
        let dir_x = dx / dist;
        let dir_z = dz / dist;

        let ahead_x = (transform.position.x + dir_x * STEERING_EDGE_LOOKAHEAD).floor() as i32;
        let ahead_z = (transform.position.z + dir_z * STEERING_EDGE_LOOKAHEAD).floor() as i32;
        let feet_y = (transform.position.y - locomotion.half_extents[1] + 0.05).floor() as i32;
        let avoid_ids = collect_avoid_block_ids(ground_locomotion, block_tags.as_deref());
        let avoided_ahead = !avoid_ids.is_empty()
            && (mirror
                .voxel_get([ahead_x, feet_y, ahead_z])
                .is_some_and(|sample| avoid_ids.contains(&sample.block_id))
                || mirror
                    .voxel_get([ahead_x, feet_y - 1, ahead_z])
                    .is_some_and(|sample| avoid_ids.contains(&sample.block_id)));
        if avoided_ahead || !is_edge_safe(&mirror, ahead_x, feet_y, ahead_z, max_safe_drop as i32) {
            locomotion.desired_velocity_xz = [0.0, 0.0];
            nav.waypoints.clear();
            nav.current_waypoint = 0;
            nav.path_status = PathStatus::Idle;
            nav.replan_cooldown_ticks = 10;
            nav.edge_blocked_ticks = nav.edge_blocked_ticks.saturating_add(1);
            continue;
        }

        let speed = memory
            .map(|memory| memory.move_speed)
            .filter(|move_speed| *move_speed > 0.0)
            .unwrap_or(walk_speed);
        locomotion.yaw_radians = dir_x.atan2(dir_z);
        locomotion.desired_velocity_xz = [dir_x * speed, dir_z * speed];
    }
}

fn is_edge_safe(
    mirror: &MirrorManager,
    world_x: i32,
    feet_y: i32,
    world_z: i32,
    max_safe_drop: i32,
) -> bool {
    for drop in 1..=(max_safe_drop + 1) {
        let Some(sample) = mirror.voxel_get([world_x, feet_y - drop, world_z]) else {
            return false;
        };
        if sample.solid {
            return true;
        }
    }
    false
}

fn advance_astar_job(
    job: &mut ActivePathJob,
    remaining_budget: &mut usize,
) -> Option<Result<Vec<[i32; 3]>, ()>> {
    while *remaining_budget > 0 && job.expansions_done < job.max_expansions {
        let Some(current) = job.open.pop() else {
            return Some(Err(()));
        };
        *remaining_budget -= 1;
        job.expansions_done += 1;

        if current.coord == job.goal {
            return Some(Ok(reconstruct_path(&job.came_from, current.coord)));
        }

        let current_g = *job.g_score.get(&current.coord).unwrap_or(&(i32::MAX / 4));
        for dir in NAV_CARDINAL_DIRS {
            let nx = current.coord[0] + dir[0];
            let nz = current.coord[2] + dir[1];
            let Some(neighbor) = resolve_step_neighbor(
                &job.window,
                nx,
                current.coord[1],
                nz,
                job.max_step_up,
                job.max_safe_drop,
                job.clearance_height,
                &job.avoid_block_ids,
            ) else {
                continue;
            };
            let step_cost =
                10 + (neighbor[1] - current.coord[1]).abs() * 3 + job.window.fluid_cost(neighbor) as i32;
            let tentative_g = current_g + step_cost;
            if tentative_g < *job.g_score.get(&neighbor).unwrap_or(&(i32::MAX / 4)) {
                job.came_from.insert(neighbor, current.coord);
                job.g_score.insert(neighbor, tentative_g);
                let f = tentative_g + manhattan_3d(neighbor, job.goal) * 10;
                job.open.push(HeapEntry {
                    f_score: f,
                    coord: neighbor,
                });
            }
        }
    }
    if job.expansions_done >= job.max_expansions {
        return Some(Err(()));
    }
    None
}

fn resolve_step_neighbor(
    window: &LocalNavWindow,
    x: i32,
    y: i32,
    z: i32,
    max_step_up: i32,
    max_safe_drop: i32,
    clearance_height: i32,
    avoid_block_ids: &[u16],
) -> Option<[i32; 3]> {
    for dy in (-max_safe_drop..=max_step_up).rev() {
        let candidate = [x, y + dy, z];
        if !window.is_standable(candidate, clearance_height) {
            continue;
        }
        if !avoid_block_ids.is_empty() {
            let floor_block = window.block_id([x, y + dy - 1, z]).unwrap_or(0);
            if avoid_block_ids.contains(&floor_block) {
                continue;
            }
            let mut blocked = false;
            for h in 0..clearance_height {
                if window
                    .block_id([x, y + dy + h, z])
                    .is_some_and(|id| avoid_block_ids.contains(&id))
                {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                continue;
            }
        }
        return Some(candidate);
    }
    None
}

fn reconstruct_path(came_from: &HashMap<[i32; 3], [i32; 3]>, mut current: [i32; 3]) -> Vec<[i32; 3]> {
    let mut path = vec![current];
    while let Some(&prev) = came_from.get(&current) {
        current = prev;
        path.push(current);
    }
    path.reverse();
    path
}

fn manhattan_3d(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::World;

    use super::*;
    use crate::voxel_mirror::{MirrorChunkPage, MirrorPageState};

    fn set_solid(page: &mut MirrorChunkPage, x: usize, y: usize, z: usize, block_id: u16) {
        page.solid[z | (x << 5)] |= 1u32 << y;
        page.ids[y | (z << 5) | (x << 10)] = block_id;
    }

    fn flat_mirror() -> MirrorManager {
        let mut mirror = MirrorManager::new(4, 2);
        let idx = mirror.acquire_page([0, 0, 0]).unwrap();
        let page = &mut mirror.pool[idx];
        page.state = MirrorPageState::Materialized;
        for x in 0..16 {
            for z in 0..16 {
                set_solid(page, x, 5, z, 1);
            }
        }
        mirror
    }

    #[test]
    fn astar_steps_up_one_and_rejects_deep_drop_and_unknown_pages() {
        let mut mirror = flat_mirror();
        let idx = *mirror.pages.get(&[0, 0, 0]).unwrap();
        set_solid(&mut mirror.pool[idx], 4, 6, 4, 1);

        let window = LocalNavWindow::capture(&mirror, [4, 6, 4], 6, 4);
        assert_eq!(window.cell_state([-1, 5, 4]), NavCellState::Unknown);

        let mut world = World::new();
        let entity = world.spawn_empty().id();
        let mut queue = MobPathfinderQueue::default();
        queue.enqueue(entity, [3, 6, 4], [4, 7, 4], 1, 3, 2, window);

        let first = queue.step_budget(1);
        assert!(first.is_empty());
        let done = queue.step_budget(64);
        assert_eq!(done.len(), 1);
        let path = done[0].1.as_ref().expect("rota valida subindo 1 bloco");
        assert_eq!(*path.last().unwrap(), [4, 7, 4]);

        assert!(!is_edge_safe(&mirror, -1, 6, 4, 3));
        assert!(is_edge_safe(&mirror, 4, 6, 4, 3));
        assert!(!is_edge_safe(&mirror, 4, 12, 4, 3));
    }

    #[test]
    fn context_flee_avoids_wall_and_astar_avoids_hazard_blocks() {
        let mut mirror = flat_mirror();
        let idx = *mirror.pages.get(&[0, 0, 0]).unwrap();
        for z in 2..=6 {
            set_solid(&mut mirror.pool[idx], 6, 6, z, 1);
            set_solid(&mut mirror.pool[idx], 6, 7, z, 1);
        }
        let flee_dir = compute_context_flee_2d(
            Vec3::new(5.5, 6.55, 4.5),
            Vec3::new(3.5, 6.55, 4.5),
            &mirror,
            3,
            &[],
            0.55,
        );
        assert!(flee_dir[0] * flee_dir[0] + flee_dir[1] * flee_dir[1] > 0.5);
        assert!(flee_dir[1].abs() > 0.35);

        let mut hazard_mirror = flat_mirror();
        let hidx = *hazard_mirror.pages.get(&[0, 0, 0]).unwrap();
        set_solid(&mut hazard_mirror.pool[hidx], 4, 5, 4, 9);
        let window = LocalNavWindow::capture(&hazard_mirror, [4, 6, 4], 6, 4);

        let mut world = World::new();
        let entity = world.spawn_empty().id();
        let mut queue = MobPathfinderQueue::default();
        queue.enqueue_with_avoid(entity, [3, 6, 4], [5, 6, 4], 1, 3, 2, vec![9], window);
        let done = queue.step_budget(128);
        assert_eq!(done.len(), 1);
        let path = done[0].1.as_ref().expect("rota desviando do bloco perigoso");
        assert!(!path.contains(&[4, 6, 4]));
    }

    #[test]
    fn astar_avoids_deep_water_when_dry_detour_exists() {
        let mirror = flat_mirror();
        let mut window = LocalNavWindow::capture(&mirror, [4, 6, 4], 6, 4);
        let idx = window.index_of([4, 6, 4]).unwrap();
        window.cells[idx].fluid_cost = aquatic_step_cost(crate::voxel_fluid::FluidSample {
            fluid_id: 1,
            mass: crate::voxel_fluid::FLUID_MASS_UNIT,
            fill_fraction: 1.0,
            flow_xz: [0.0, 0.0],
            body_id: 0,
        }) as u16;

        let mut world = World::new();
        let entity = world.spawn_empty().id();
        let mut queue = MobPathfinderQueue::default();
        queue.enqueue(entity, [3, 6, 4], [5, 6, 4], 1, 3, 2, window);
        let done = queue.step_budget(128);
        assert_eq!(done.len(), 1);
        let path = done[0].1.as_ref().expect("rota desviando da agua profunda");
        assert!(!path.contains(&[4, 6, 4]));
    }
}

pub fn aquatic_step_cost(fluid_sample: crate::voxel_fluid::FluidSample) -> u32 {
    if fluid_sample.fluid_id == 0 || fluid_sample.fill_fraction < 0.15 {
        return 0;
    }
    if fluid_sample.fill_fraction < 0.6 {
        20
    } else {
        u32::from(DEEP_WATER_STEP_COST)
    }
}
