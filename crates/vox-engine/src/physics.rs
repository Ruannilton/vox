use std::collections::HashSet;
use std::sync::atomic::{AtomicI32, Ordering};

use parking_lot::{Mutex, RwLock};
use vox_vpack::PHYSICS_DEFAULT_RESTITUTION;

use crate::voxel_assets::VoxelAssets;
use crate::voxel_mirror::{MirrorManager, mirror_chunk_and_local};
use crate::voxel_types::ChunkCoordinate;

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
            return PhysicsRayHit {
                result: PhysicsRayResult::Hit,
                voxel: cell,
                block_id: sample.block_id,
                distance: traveled_distance,
                normal: hit_normal,
                unknown_chunk: [0; 3],
            };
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
}
