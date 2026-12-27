use std::collections::HashSet;
use std::sync::atomic::{AtomicI32, Ordering};

use parking_lot::{Mutex, RwLock};
use vox_vpack::PHYSICS_DEFAULT_RESTITUTION;

use crate::subvoxel_grid::{SUBVOXEL_GRID_DIMENSION, SubvoxelSlotGpu};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_mirror::{MirrorManager, mirror_chunk_and_local};
use crate::voxel_types::{ChunkCoordinate, SubvoxelCollisionMode};

pub const PHYSICS_GROUND_EPSILON: f32 = 0.0001;
pub const JUMP_HEIGHT_VOXELS: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicsRayResult {
    Hit,
    Miss,
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct PhysicsRayHit {
    pub result: PhysicsRayResult,
    pub voxel: [i32; 3],
    pub block_id: u16,
    pub distance: f32,
    pub normal: [i32; 3],
    pub unknown_chunk: ChunkCoordinate,
}

impl Default for PhysicsRayHit {
    fn default() -> Self {
        Self {
            result: PhysicsRayResult::Miss,
            voxel: [0; 3],
            block_id: 0,
            distance: 0.0,
            normal: [0; 3],
            unknown_chunk: [0; 3],
        }
    }
}

#[derive(Clone, Debug)]
pub struct BlockPhysicsTables {
    pub solid: Vec<bool>,
    pub blocking: Vec<bool>,
    pub hittable: Vec<bool>,
    pub restitution: Vec<f32>,
}

impl BlockPhysicsTables {
    pub fn from_assets(assets: &VoxelAssets) -> Self {
        let count = assets.registry.len().max(assets.block_physics.len());
        let mut solid = Vec::with_capacity(count);
        let mut blocking = Vec::with_capacity(count);
        let mut hittable = Vec::with_capacity(count);
        let mut restitution = Vec::with_capacity(count);
        for block_id in 0..count as u32 {
            solid.push(assets.block_is_solid(block_id));
            blocking.push(assets.block_is_blocking(block_id));
            hittable.push(assets.block_is_hittable(block_id));
            restitution.push(assets.block_restitution(block_id));
        }
        Self {
            solid,
            blocking,
            hittable,
            restitution,
        }
    }

    pub fn is_blocking(&self, block_id: u32) -> bool {
        self.blocking
            .get(block_id as usize)
            .copied()
            .unwrap_or(false)
    }

    pub fn is_hittable(&self, block_id: u32) -> bool {
        self.hittable
            .get(block_id as usize)
            .copied()
            .unwrap_or(false)
    }

    pub fn restitution_for(&self, block_id: u32) -> f32 {
        self.restitution
            .get(block_id as usize)
            .copied()
            .unwrap_or(PHYSICS_DEFAULT_RESTITUTION)
    }
}

pub fn physics_aabb_voxels(position: [f32; 3], size: [f32; 3]) -> ([i32; 3], [i32; 3]) {
    let epsilon = PHYSICS_GROUND_EPSILON;
    let lower_bounds = [
        position[0].floor() as i32,
        position[1].floor() as i32,
        position[2].floor() as i32,
    ];
    let upper_bounds = [
        (position[0] + size[0] - epsilon).floor() as i32,
        (position[1] + size[1] - epsilon).floor() as i32,
        (position[2] + size[2] - epsilon).floor() as i32,
    ];
    (lower_bounds, upper_bounds)
}

pub fn physics_raycast_with_mirror(
    mirror_mutex: &RwLock<MirrorManager>,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    origin: [f32; 3],
    direction: [f32; 3],
    max_distance: f32,
) -> PhysicsRayHit {
    physics_raycast_with_mirror_and_subvoxels(
        mirror_mutex,
        tables,
        pending_requests,
        pending_requests_count,
        origin,
        direction,
        max_distance,
        |_, _| None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn physics_raycast_with_mirror_and_subvoxels<'a, F>(
    mirror_mutex: &RwLock<MirrorManager>,
    tables: &BlockPhysicsTables,
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    origin: [f32; 3],
    direction: [f32; 3],
    max_distance: f32,
    subvoxel_lookup: F,
) -> PhysicsRayHit
where
    F: Fn([i32; 3], u32) -> Option<(&'a SubvoxelSlotGpu, u8, SubvoxelCollisionMode)>,
{
    let _zone = vox_tracy::zone_span("physics_raycast");
    if max_distance <= 0.0 {
        return PhysicsRayHit::default();
    }
    let length =
        (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2])
            .sqrt();
    if length < 1e-9 {
        return PhysicsRayHit::default();
    }
    let normalized = [
        direction[0] / length,
        direction[1] / length,
        direction[2] / length,
    ];

    let mut cell = [
        origin[0].floor() as i32,
        origin[1].floor() as i32,
        origin[2].floor() as i32,
    ];
    let mut step_direction = [1i32; 3];
    let mut t_max = [0.0f32; 3];
    let mut t_delta = [0.0f32; 3];
    for axis in 0..3 {
        if normalized[axis] < 0.0 {
            step_direction[axis] = -1;
        }
        if normalized[axis] != 0.0 {
            let boundary = cell[axis] as f32 + if step_direction[axis] > 0 { 1.0 } else { 0.0 };
            t_max[axis] = (boundary - origin[axis]) / normalized[axis];
            t_delta[axis] = (1.0 / normalized[axis]).abs();
        } else {
            t_max[axis] = f32::MAX / 4.0;
            t_delta[axis] = f32::MAX / 4.0;
        }
    }

    let mut traveled_distance = 0.0f32;
    let mut hit_normal = [0i32; 3];
    let mirror = mirror_mutex.read();
    loop {
        let Some(sample) = mirror.voxel_get(cell) else {
            let (chunk_coordinate, _) = mirror_chunk_and_local(cell);
            drop(mirror);
            request_chunk(pending_requests, pending_requests_count, chunk_coordinate);
            return PhysicsRayHit {
                result: PhysicsRayResult::Unknown,
                unknown_chunk: chunk_coordinate,
                distance: traveled_distance,
                ..Default::default()
            };
        };
        if tables.is_hittable(sample.block_id as u32) {
            if let Some((grid, rotation_yaw, mode)) = subvoxel_lookup(cell, sample.block_id as u32)
                && mode != SubvoxelCollisionMode::BoundingBox
            {
                if let Some((sub_distance, sub_normal)) = subvoxel_raycast_cpu(
                    grid,
                    cell,
                    rotation_yaw,
                    origin,
                    normalized,
                    traveled_distance,
                    max_distance,
                ) {
                    return PhysicsRayHit {
                        result: PhysicsRayResult::Hit,
                        voxel: cell,
                        block_id: sample.block_id,
                        distance: sub_distance,
                        normal: sub_normal,
                        unknown_chunk: [0; 3],
                    };
                }
            } else {
                return PhysicsRayHit {
                    result: PhysicsRayResult::Hit,
                    voxel: cell,
                    block_id: sample.block_id,
                    distance: traveled_distance,
                    normal: hit_normal,
                    unknown_chunk: [0; 3],
                };
            }
        }

        let mut stepping_axis = 0usize;
        if t_max[1] < t_max[0] {
            stepping_axis = 1;
        }
        if t_max[stepping_axis] > t_max[2] {
            stepping_axis = 2;
        }
        traveled_distance = t_max[stepping_axis];
        if traveled_distance > max_distance {
            break;
        }
        t_max[stepping_axis] += t_delta[stepping_axis];
        cell[stepping_axis] += step_direction[stepping_axis];
        hit_normal = [0; 3];
        hit_normal[stepping_axis] = -step_direction[stepping_axis];
    }
    PhysicsRayHit::default()
}

pub fn subvoxel_raycast_cpu(
    grid: &SubvoxelSlotGpu,
    world_voxel: [i32; 3],
    rotation_yaw: u8,
    origin: [f32; 3],
    direction: [f32; 3],
    t_min: f32,
    t_max: f32,
) -> Option<(f32, [i32; 3])> {
    if grid.header.occupied_count == 0 {
        return None;
    }
    let inv_rot = (4 - (rotation_yaw & 3)) & 3;
    let voxel_origin = [
        origin[0] - world_voxel[0] as f32,
        origin[1] - world_voxel[1] as f32,
        origin[2] - world_voxel[2] as f32,
    ];
    let local_origin = rotate_point_yaw(voxel_origin, inv_rot);
    let end_point = [
        voxel_origin[0] + direction[0],
        voxel_origin[1] + direction[1],
        voxel_origin[2] + direction[2],
    ];
    let local_end = rotate_point_yaw(end_point, inv_rot);
    let mut local_dir = [
        local_end[0] - local_origin[0],
        local_end[1] - local_origin[1],
        local_end[2] - local_origin[2],
    ];
    for axis in 0..3 {
        if local_dir[axis].abs() < 1e-6 {
            local_dir[axis] = if local_dir[axis] >= 0.0 { 1e-6 } else { -1e-6 };
        }
    }

    let dim = SUBVOXEL_GRID_DIMENSION as f32;
    let grid_origin = [
        local_origin[0] * dim,
        local_origin[1] * dim,
        local_origin[2] * dim,
    ];
    let grid_dir = [local_dir[0] * dim, local_dir[1] * dim, local_dir[2] * dim];
    let inv_dir = [1.0 / grid_dir[0], 1.0 / grid_dir[1], 1.0 / grid_dir[2]];

    let mut t_enter = -1e30f32;
    let mut t_exit = 1e30f32;
    let mut entry_axis: i32 = -1;
    for axis in 0..3 {
        let mut t0 = (0.0 - grid_origin[axis]) * inv_dir[axis];
        let mut t1 = (dim - grid_origin[axis]) * inv_dir[axis];
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
        }
        if t0 > t_enter {
            t_enter = t0;
            entry_axis = axis as i32;
        }
        if t1 < t_exit {
            t_exit = t1;
        }
        if t_enter > t_exit {
            return None;
        }
    }
    let t_start = t_enter.max(t_min);
    let t_limit = t_exit.min(t_max);
    if t_start >= t_limit {
        return None;
    }

    let step_sign = [
        if grid_dir[0] >= 0.0 { 1i32 } else { -1i32 },
        if grid_dir[1] >= 0.0 { 1i32 } else { -1i32 },
        if grid_dir[2] >= 0.0 { 1i32 } else { -1i32 },
    ];
    let step_pos = [
        if step_sign[0] > 0 { 1.0 } else { 0.0 },
        if step_sign[1] > 0 { 1.0 } else { 0.0 },
        if step_sign[2] > 0 { 1.0 } else { 0.0 },
    ];
    let t_delta = [inv_dir[0].abs(), inv_dir[1].abs(), inv_dir[2].abs()];

    let mut t = t_start;
    let mut cell = [0i32; 3];
    for axis in 0..3 {
        let p = grid_origin[axis] + grid_dir[axis] * (t + 1e-4);
        cell[axis] = (p.floor() as i32).clamp(0, 15);
    }
    let mut t_axis = [
        (cell[0] as f32 + step_pos[0] - grid_origin[0]) * inv_dir[0],
        (cell[1] as f32 + step_pos[1] - grid_origin[1]) * inv_dir[1],
        (cell[2] as f32 + step_pos[2] - grid_origin[2]) * inv_dir[2],
    ];
    if t_enter <= t_min {
        entry_axis = -1;
    }

    for _ in 0..48 {
        if t >= t_limit {
            break;
        }
        let cx = (cell[0] >> 2) as u32;
        let cy = (cell[1] >> 2) as u32;
        let cz = (cell[2] >> 2) as u32;
        let cidx = (cx | (cz << 2) | (cy << 4)) as usize;
        let coarse_hit = ((grid.header.coarse_mask[cidx >> 5] >> (cidx & 31)) & 1) != 0;
        if !coarse_hit {
            let t_c = [
                (((cell[0] >> 2) + if step_sign[0] > 0 { 1 } else { 0 }) * 4) as f32,
                (((cell[1] >> 2) + if step_sign[1] > 0 { 1 } else { 0 }) * 4) as f32,
                (((cell[2] >> 2) + if step_sign[2] > 0 { 1 } else { 0 }) * 4) as f32,
            ];
            let ts = [
                (t_c[0] - grid_origin[0]) * inv_dir[0],
                (t_c[1] - grid_origin[1]) * inv_dir[1],
                (t_c[2] - grid_origin[2]) * inv_dir[2],
            ];
            let adv = if ts[0] <= ts[1] && ts[0] <= ts[2] {
                0
            } else if ts[1] <= ts[2] {
                1
            } else {
                2
            };
            t = ts[adv];
            if t >= t_limit {
                break;
            }
            entry_axis = adv as i32;
            for axis in 0..3 {
                let p = grid_origin[axis] + grid_dir[axis] * (t + 1e-4);
                cell[axis] = (p.floor() as i32).clamp(0, 15);
            }
            for axis in 0..3 {
                t_axis[axis] = (cell[axis] as f32 + step_pos[axis] - grid_origin[axis]) * inv_dir[axis];
            }
            continue;
        }

        if grid.is_occupied(cell[0] as u32, cell[1] as u32, cell[2] as u32) {
            let t_hit = if entry_axis < 0 { t_start } else { t };
            if t_hit >= t_limit {
                return None;
            }
            let mut local_normal = [0.0f32; 3];
            if entry_axis < 0 {
                let mags = [grid_dir[0].abs(), grid_dir[1].abs(), grid_dir[2].abs()];
                let dom = if mags[0] >= mags[1] && mags[0] >= mags[2] {
                    0
                } else if mags[1] >= mags[2] {
                    1
                } else {
                    2
                };
                local_normal[dom] = -(step_sign[dom] as f32);
            } else {
                local_normal[entry_axis as usize] = -(step_sign[entry_axis as usize] as f32);
            }
            let rotated = rotate_vec_yaw(local_normal, rotation_yaw & 3);
            let world_normal = [
                rotated[0].round() as i32,
                rotated[1].round() as i32,
                rotated[2].round() as i32,
            ];
            return Some((t_hit, world_normal));
        }

        let adv = if t_axis[0] <= t_axis[1] && t_axis[0] <= t_axis[2] {
            0
        } else if t_axis[1] <= t_axis[2] {
            1
        } else {
            2
        };
        t = t_axis[adv];
        t_axis[adv] += t_delta[adv];
        cell[adv] += step_sign[adv];
        entry_axis = adv as i32;
        if cell[adv] < 0 || cell[adv] >= 16 {
            break;
        }
    }
    None
}

fn rotate_point_yaw(point: [f32; 3], rotation: u8) -> [f32; 3] {
    match rotation & 3 {
        1 => [1.0 - point[2], point[1], point[0]],
        2 => [1.0 - point[0], point[1], 1.0 - point[2]],
        3 => [point[2], point[1], 1.0 - point[0]],
        _ => point,
    }
}

fn rotate_vec_yaw(vector: [f32; 3], rotation: u8) -> [f32; 3] {
    match rotation & 3 {
        1 => [-vector[2], vector[1], vector[0]],
        2 => [-vector[0], vector[1], -vector[2]],
        3 => [vector[2], vector[1], -vector[0]],
        _ => vector,
    }
}

fn request_chunk(
    pending_requests: &Mutex<HashSet<ChunkCoordinate>>,
    pending_requests_count: &AtomicI32,
    coord: ChunkCoordinate,
) {
    let mut requests = pending_requests.lock();
    if requests.insert(coord) {
        pending_requests_count.store(requests.len() as i32, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_mirror::MirrorPageState;

    #[test]
    fn test_physics_aabb_and_raycast_hit() {
        let (lower, upper) = physics_aabb_voxels([0.2, 1.0, 0.2], [0.6, 2.0, 0.6]);
        assert_eq!(lower, [0, 1, 0]);
        assert_eq!(upper, [0, 2, 0]);

        let mut mirror = MirrorManager::new(4, 2);
        let page_index = mirror.free_pages.pop().unwrap() as usize;
        let page = &mut mirror.pool[page_index];
        page.coord = [0, 0, 0];
        page.state = MirrorPageState::Materialized;
        page.ids[0 | (0 << 5) | (3 << 10)] = 1;
        page.solid[0 | (3 << 5)] |= 1u32 << 0;
        mirror.pages.insert([0, 0, 0], page_index);

        let tables = BlockPhysicsTables {
            solid: vec![false, true],
            blocking: vec![false, true],
            hittable: vec![false, true],
            restitution: vec![0.0, 0.0],
        };
        let mirror_mutex = RwLock::new(mirror);
        let pending = Mutex::new(HashSet::new());
        let pending_count = AtomicI32::new(0);

        let hit = physics_raycast_with_mirror(
            &mirror_mutex,
            &tables,
            &pending,
            &pending_count,
            [0.5, 0.5, 0.5],
            [1.0, 0.0, 0.0],
            10.0,
        );
        assert_eq!(hit.result, PhysicsRayResult::Hit);
        assert_eq!(hit.voxel, [3, 0, 0]);
        assert_eq!(hit.normal, [-1, 0, 0]);
    }

    #[test]
    fn test_subvoxel_raycast_passes_through_empty_interior_and_hits_filament() {
        use crate::subvoxel_grid::{SUBVOXEL_ALPHA_OPAQUE, pack_rgb565_srgb};

        let mut mirror = MirrorManager::new(4, 2);
        let page_index = mirror.free_pages.pop().unwrap() as usize;
        let page = &mut mirror.pool[page_index];
        page.coord = [0, 0, 0];
        page.state = MirrorPageState::Materialized;
        page.ids[0 | (0 << 5) | (2 << 10)] = 2;
        page.ids[0 | (0 << 5) | (4 << 10)] = 1;
        page.solid[0 | (4 << 5)] |= 1u32 << 0;
        mirror.pages.insert([0, 0, 0], page_index);

        let mut grid = SubvoxelSlotGpu::new_boxed();
        let green = pack_rgb565_srgb(60, 180, 70);
        for y in 0..16u32 {
            grid.set_voxel(8, y, 8, green, SUBVOXEL_ALPHA_OPAQUE);
        }
        grid.rebuild_header();

        let tables = BlockPhysicsTables {
            solid: vec![false, true, false],
            blocking: vec![false, true, false],
            hittable: vec![false, true, true],
            restitution: vec![0.0, 0.0, 0.0],
        };
        let mirror_mutex = RwLock::new(mirror);
        let pending = Mutex::new(HashSet::new());
        let pending_count = AtomicI32::new(0);

        let hit_miss_interior = physics_raycast_with_mirror_and_subvoxels(
            &mirror_mutex,
            &tables,
            &pending,
            &pending_count,
            [0.5, 0.5, 0.1],
            [1.0, 0.0, 0.0],
            10.0,
            |pos, id| {
                if pos == [2, 0, 0] && id == 2 {
                    Some((grid.as_ref(), 0, SubvoxelCollisionMode::Exact))
                } else {
                    None
                }
            },
        );
        assert_eq!(hit_miss_interior.result, PhysicsRayResult::Hit);
        assert_eq!(hit_miss_interior.voxel, [4, 0, 0]);

        let hit_filament = physics_raycast_with_mirror_and_subvoxels(
            &mirror_mutex,
            &tables,
            &pending,
            &pending_count,
            [0.5, 0.5, 0.53],
            [1.0, 0.0, 0.0],
            10.0,
            |pos, id| {
                if pos == [2, 0, 0] && id == 2 {
                    Some((grid.as_ref(), 0, SubvoxelCollisionMode::Exact))
                } else {
                    None
                }
            },
        );
        assert_eq!(hit_filament.result, PhysicsRayResult::Hit);
        assert_eq!(hit_filament.voxel, [2, 0, 0]);
        assert_eq!(hit_filament.normal, [-1, 0, 0]);
    }
}
