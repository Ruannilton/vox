use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use bevy_ecs::prelude::*;
use glam::Vec3;
use parking_lot::{Condvar, Mutex};
use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::prelude::*;

use crate::ecs::{FixedTimeAccumulator, PreviousTransform, Transform};
use crate::job_system::{JobPriority, JobSystem};
use crate::physics_math::{
    ivec3_to_rapier, pose_to_translation, rapier_to_vec3, translation_to_pose, vec3_to_rapier,
};
use crate::subvoxel_grid::extract_surface_subvoxels_16;
use crate::subvoxel_pool::{SubvoxelShapeId, SubvoxelShapePool};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::chunk_coordinate_from_world;
use crate::voxel_mirror::{MirrorManager, MirrorPageState};
use crate::voxel_types::{ChunkCoordinate, SubvoxelCollisionMode};

pub const PHYSICS_GRAVITY_Y: f32 = -24.0;
pub const PHYSICS_TERMINAL_VELOCITY_Y: f32 = -60.0;
pub const VOXEL_COLLIDER_REBUILD_BUDGET_PER_FRAME: usize = 4;
const CHUNK_SIZE_I32: i32 = 32;
const FLOOR_SEAM_STEP_UP: f32 = 0.1;
const BLOCKED_MOVEMENT_FRACTION: f32 = 0.5;

#[derive(Clone, Copy, Debug)]
pub struct CharacterControllerConfig {
    pub max_step_up: f32,
    pub min_step_width: f32,
    pub snap_to_ground: f32,
}

impl CharacterControllerConfig {
    pub const fn player_default() -> Self {
        Self {
            max_step_up: 1.05,
            min_step_width: 0.25,
            snap_to_ground: 0.5,
        }
    }
}

impl Default for CharacterControllerConfig {
    fn default() -> Self {
        Self::player_default()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CharacterMoveResult {
    pub translation: Vec3,
    pub grounded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RigidBodyKind {
    Dynamic,
    KinematicPositionBased,
    Fixed,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct RigidBodyDesc {
    pub kind: RigidBodyKind,
    pub half_extents: Vec3,
    pub enable_ccd: bool,
    pub active_collision_events: bool,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct PhysicsHandle {
    pub body_handle: RigidBodyHandle,
    pub collider_handle: ColliderHandle,
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct FrozenInUnknownChunk;

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameCollisionEvent {
    pub entity_a: Option<Entity>,
    pub entity_b: Option<Entity>,
    pub started: bool,
    pub sensor: bool,
}

#[derive(Resource)]
pub struct PhysicsWorld {
    pub gravity: Vector,
    pub integration_parameters: IntegrationParameters,
    pub physics_pipeline: PhysicsPipeline,
    pub island_manager: IslandManager,
    pub broad_phase: BroadPhaseBvh,
    pub narrow_phase: NarrowPhase,
    pub rigid_body_set: RigidBodySet,
    pub collider_set: ColliderSet,
    pub impulse_joint_set: ImpulseJointSet,
    pub multibody_joint_set: MultibodyJointSet,
    pub soft_body_set: SoftBodySet,
    pub ccd_solver: CCDSolver,
    event_collector: ChannelEventCollector,
    collision_receiver: Mutex<Receiver<CollisionEvent>>,
    contact_force_receiver: Mutex<Receiver<ContactForceEvent>>,
}

#[derive(Clone, Copy, Debug)]
struct VoxelColliderEntry {
    last_edit_seq: u32,
    collider_handle: Option<ColliderHandle>,
}

struct VoxelColliderBuildResult {
    coord: ChunkCoordinate,
    edit_seq: u32,
    collider: Option<Collider>,
}

#[derive(Default)]
struct ColliderJobQueue {
    state: Mutex<ColliderJobState>,
    idle: Condvar,
}

#[derive(Default)]
struct ColliderJobState {
    completed: VecDeque<VoxelColliderBuildResult>,
    in_flight_jobs: usize,
    stopping: bool,
}

struct ColliderJobGuard {
    queue: Arc<ColliderJobQueue>,
}

impl Drop for ColliderJobGuard {
    fn drop(&mut self) {
        let mut state = self.queue.state.lock();
        state.in_flight_jobs = state.in_flight_jobs.saturating_sub(1);
        if state.in_flight_jobs == 0 {
            self.queue.idle.notify_all();
        }
    }
}

#[derive(Resource, Default)]
pub struct VoxelColliderCache {
    entries: HashMap<ChunkCoordinate, VoxelColliderEntry>,
    in_flight: HashMap<ChunkCoordinate, u32>,
    job_system: Option<Arc<JobSystem>>,
    jobs: Arc<ColliderJobQueue>,
    pub last_rebuild_microseconds: u64,
}

impl Drop for VoxelColliderCache {
    fn drop(&mut self) {
        self.shutdown_jobs();
    }
}

#[derive(Clone, Copy, Debug)]
struct SubvoxelColliderEntry {
    shape_id: SubvoxelShapeId,
    rotation_yaw: u8,
    mode: SubvoxelCollisionMode,
    collider_handle: Option<ColliderHandle>,
}

#[derive(Resource, Default)]
pub struct SubvoxelColliderCache {
    shared_exact_shapes: HashMap<SubvoxelShapeId, SharedShape>,
    entries: HashMap<[i32; 3], SubvoxelColliderEntry>,
}

impl SubvoxelColliderCache {
    pub fn collider_count(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.collider_handle.is_some())
            .count()
    }

    pub fn shared_shape_count(&self) -> usize {
        self.shared_exact_shapes.len()
    }

    pub fn clear(&mut self, physics_world: &mut PhysicsWorld) {
        for entry in self.entries.values() {
            if let Some(handle) = entry.collider_handle {
                physics_world.remove_collider(handle);
            }
        }
        self.entries.clear();
        self.shared_exact_shapes.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_from_subvoxels(
        &mut self,
        physics_world: &mut PhysicsWorld,
        pool: &SubvoxelShapePool,
        assets: &VoxelAssets,
        instances: &[([i32; 3], u32, SubvoxelShapeId, u8)],
        camera_chunk: ChunkCoordinate,
        simulation_radius: i32,
        rebuild_budget: usize,
    ) -> usize {
        let _zone = vox_tracy::zone_span("subvoxel_collider_sync");
        let mut active_positions = std::collections::HashSet::with_capacity(instances.len());
        for &(world_voxel, _, _, _) in instances {
            let chunk = chunk_coordinate_from_world([
                world_voxel[0] as f32,
                world_voxel[1] as f32,
                world_voxel[2] as f32,
            ]);
            if (chunk[0] - camera_chunk[0]).abs() <= simulation_radius
                && (chunk[1] - camera_chunk[1]).abs() <= simulation_radius
                && (chunk[2] - camera_chunk[2]).abs() <= simulation_radius
            {
                active_positions.insert(world_voxel);
            }
        }

        let stale_positions: Vec<[i32; 3]> = self
            .entries
            .keys()
            .copied()
            .filter(|pos| !active_positions.contains(pos))
            .collect();
        for pos in stale_positions {
            if let Some(entry) = self.entries.remove(&pos)
                && let Some(handle) = entry.collider_handle
            {
                physics_world.remove_collider(handle);
            }
        }

        self.shared_exact_shapes
            .retain(|&shape_id, _| pool.grid(shape_id).is_some());

        let limit = rebuild_budget.max(1);
        let mut rebuilt = 0usize;

        for &(world_voxel, block_id, shape_id, rotation_yaw) in instances {
            if !active_positions.contains(&world_voxel) {
                continue;
            }
            let mode = assets.block_subvoxel_collision_mode(block_id);
            if matches!(
                mode,
                SubvoxelCollisionMode::None | SubvoxelCollisionMode::BoundingBox
            ) {
                if let Some(previous) = self.entries.remove(&world_voxel)
                    && let Some(handle) = previous.collider_handle
                {
                    physics_world.remove_collider(handle);
                }
                continue;
            }
            if !shape_id.is_valid() {
                continue;
            }
            let needs_rebuild = match self.entries.get(&world_voxel) {
                Some(entry) => {
                    entry.shape_id != shape_id
                        || entry.rotation_yaw != (rotation_yaw & 3)
                        || entry.mode != mode
                }
                None => true,
            };
            if !needs_rebuild || rebuilt >= limit {
                continue;
            }

            if let Some(previous) = self.entries.remove(&world_voxel)
                && let Some(handle) = previous.collider_handle
            {
                physics_world.remove_collider(handle);
            }

            let collider_handle = match mode {
                SubvoxelCollisionMode::TightAabb => pool.header(shape_id).and_then(|header| {
                    if header.occupied_count == 0 {
                        return None;
                    }
                    let packed = header.packed_bounds_and_flags;
                    let lmin = [
                        (packed & 0xF) as f32 / 16.0,
                        ((packed >> 4) & 0xF) as f32 / 16.0,
                        ((packed >> 8) & 0xF) as f32 / 16.0,
                    ];
                    let lmax = [
                        (((packed >> 12) & 0xF) + 1) as f32 / 16.0,
                        (((packed >> 16) & 0xF) + 1) as f32 / 16.0,
                        (((packed >> 20) & 0xF) + 1) as f32 / 16.0,
                    ];
                    let (wmin, wmax) = rotated_tight_aabb(world_voxel, lmin, lmax, rotation_yaw & 3);
                    let half = (wmax - wmin) * 0.5;
                    let center = (wmin + wmax) * 0.5;
                    let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                        .translation(vec3_to_rapier(center))
                        .friction(0.0)
                        .build();
                    Some(physics_world.collider_set.insert(collider))
                }),
                SubvoxelCollisionMode::Exact => {
                    let shared = if let Some(existing) = self.shared_exact_shapes.get(&shape_id) {
                        Some(existing.clone())
                    } else if let Some(grid) = pool.grid(shape_id) {
                        let surface = extract_surface_subvoxels_16(&grid.occupancy);
                        if surface.is_empty() {
                            None
                        } else {
                            let coords: Vec<IVector> = surface
                                .into_iter()
                                .map(ivec3_to_rapier)
                                .collect();
                            let shape = SharedShape::voxels(
                                Vector::new(1.0 / 16.0, 1.0 / 16.0, 1.0 / 16.0),
                                &coords,
                            );
                            self.shared_exact_shapes.insert(shape_id, shape.clone());
                            Some(shape)
                        }
                    } else {
                        None
                    };
                    shared.map(|shape| {
                        let angle = -((rotation_yaw & 3) as f32) * std::f32::consts::FRAC_PI_2;
                        let center = Vec3::new(
                            world_voxel[0] as f32 + 0.5,
                            world_voxel[1] as f32,
                            world_voxel[2] as f32 + 0.5,
                        );
                        let local_shift = glam::Quat::from_rotation_y(angle)
                            * Vec3::new(-0.5, 0.0, -0.5);
                        let pose = Pose::from_parts(
                            vec3_to_rapier(center + local_shift),
                            Rotation::from_rotation_y(angle),
                        );
                        let collider = ColliderBuilder::new(shape)
                            .position(pose)
                            .friction(0.0)
                            .build();
                        physics_world.collider_set.insert(collider)
                    })
                }
                SubvoxelCollisionMode::None | SubvoxelCollisionMode::BoundingBox => None,
            };

            self.entries.insert(
                world_voxel,
                SubvoxelColliderEntry {
                    shape_id,
                    rotation_yaw: rotation_yaw & 3,
                    mode,
                    collider_handle,
                },
            );
            rebuilt += 1;
        }
        rebuilt
    }
}

fn rotated_tight_aabb(
    world_voxel: [i32; 3],
    lmin: [f32; 3],
    lmax: [f32; 3],
    rotation_yaw: u8,
) -> (Vec3, Vec3) {
    let mut rmin = Vec3::splat(f32::MAX);
    let mut rmax = Vec3::splat(f32::MIN);
    for mask in 0..8u8 {
        let px = if (mask & 1) != 0 { lmax[0] } else { lmin[0] };
        let py = if (mask & 2) != 0 { lmax[1] } else { lmin[1] };
        let pz = if (mask & 4) != 0 { lmax[2] } else { lmin[2] };
        let rotated = match rotation_yaw & 3 {
            1 => Vec3::new(1.0 - pz, py, px),
            2 => Vec3::new(1.0 - px, py, 1.0 - pz),
            3 => Vec3::new(pz, py, 1.0 - px),
            _ => Vec3::new(px, py, pz),
        };
        rmin = rmin.min(rotated);
        rmax = rmax.max(rotated);
    }
    let origin = Vec3::new(
        world_voxel[0] as f32,
        world_voxel[1] as f32,
        world_voxel[2] as f32,
    );
    (origin + rmin, origin + rmax)
}

impl Default for PhysicsWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl PhysicsWorld {
    pub fn new() -> Self {
        let (collision_sender, collision_receiver) = mpsc::channel();
        let (contact_force_sender, contact_force_receiver) = mpsc::channel();
        let (soft_body_tear_sender, _soft_body_tear_receiver) = mpsc::channel();
        let event_collector = ChannelEventCollector::new(
            collision_sender,
            contact_force_sender,
            soft_body_tear_sender,
        );
        Self {
            gravity: Vector::new(0.0, PHYSICS_GRAVITY_Y, 0.0),
            integration_parameters: IntegrationParameters::default(),
            physics_pipeline: PhysicsPipeline::new(),
            island_manager: IslandManager::new(),
            broad_phase: BroadPhaseBvh::new(),
            narrow_phase: NarrowPhase::new(),
            rigid_body_set: RigidBodySet::new(),
            collider_set: ColliderSet::new(),
            impulse_joint_set: ImpulseJointSet::new(),
            multibody_joint_set: MultibodyJointSet::new(),
            soft_body_set: SoftBodySet::new(),
            ccd_solver: CCDSolver::new(),
            event_collector,
            collision_receiver: Mutex::new(collision_receiver),
            contact_force_receiver: Mutex::new(contact_force_receiver),
        }
    }

    pub fn step(&mut self, delta_seconds: f32) -> Vec<GameCollisionEvent> {
        let _zone = vox_tracy::zone_span("rapier_step");
        self.integration_parameters.dt = delta_seconds;
        self.physics_pipeline.step(
            self.gravity,
            &self.integration_parameters,
            &mut self.island_manager,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.rigid_body_set,
            &mut self.collider_set,
            &mut self.impulse_joint_set,
            &mut self.multibody_joint_set,
            &mut self.soft_body_set,
            &mut self.ccd_solver,
            &(),
            &self.event_collector,
        );

        let mut events = Vec::new();
        {
            let receiver = self.collision_receiver.lock();
            while let Ok(collision_event) = receiver.try_recv() {
                let (collider_a, collider_b, started, flags) = match collision_event {
                    CollisionEvent::Started(a, b, flags) => (a, b, true, flags),
                    CollisionEvent::Stopped(a, b, flags) => (a, b, false, flags),
                };
                let entity_a = self.entity_from_collider(collider_a);
                let entity_b = self.entity_from_collider(collider_b);
                events.push(GameCollisionEvent {
                    entity_a,
                    entity_b,
                    started,
                    sensor: flags.contains(CollisionEventFlags::SENSOR),
                });
            }
        }
        {
            let force_receiver = self.contact_force_receiver.lock();
            while force_receiver.try_recv().is_ok() {}
        }
        events
    }

    pub fn remove_body(&mut self, body_handle: RigidBodyHandle) {
        self.rigid_body_set.remove(
            body_handle,
            &mut self.island_manager,
            &mut self.collider_set,
            &mut self.impulse_joint_set,
            &mut self.multibody_joint_set,
            &mut self.soft_body_set,
            true,
        );
    }

    pub fn remove_collider(&mut self, collider_handle: ColliderHandle) {
        self.collider_set.remove(
            collider_handle,
            &mut self.island_manager,
            &mut self.rigid_body_set,
            &mut self.soft_body_set,
            true,
        );
    }

    pub fn query_pipeline<'a>(&'a self, filter: QueryFilter<'a>) -> QueryPipeline<'a> {
        self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.rigid_body_set,
            &self.collider_set,
            filter,
        )
    }

    pub fn move_character_cuboid(
        &self,
        delta_seconds: f32,
        center: Vec3,
        half_extents: Vec3,
        desired_translation: Vec3,
        jumping_this_step: bool,
        exclude_collider: Option<ColliderHandle>,
    ) -> CharacterMoveResult {
        self.move_character_cuboid_with_config(
            delta_seconds,
            center,
            half_extents,
            desired_translation,
            jumping_this_step,
            exclude_collider,
            CharacterControllerConfig::player_default(),
        )
    }

    pub fn move_character_cuboid_with_config(
        &self,
        delta_seconds: f32,
        center: Vec3,
        half_extents: Vec3,
        desired_translation: Vec3,
        jumping_this_step: bool,
        exclude_collider: Option<ColliderHandle>,
        config: CharacterControllerConfig,
    ) -> CharacterMoveResult {
        let filter = match exclude_collider {
            Some(handle) => QueryFilter::default().exclude_collider(handle),
            None => QueryFilter::default(),
        };
        let queries = self.query_pipeline(filter);
        let shape = Cuboid::new(vec3_to_rapier(half_extents));
        let pose = translation_to_pose(center);
        let move_with_step = |max_step_up: f32| {
            let mut controller = KinematicCharacterController::default();
            controller.offset = CharacterLength::Absolute(0.01);
            controller.autostep = Some(CharacterAutostep {
                max_height: CharacterLength::Absolute(max_step_up),
                min_width: CharacterLength::Absolute(config.min_step_width),
                include_dynamic_bodies: false,
            });
            controller.snap_to_ground =
                (!jumping_this_step).then_some(CharacterLength::Absolute(config.snap_to_ground));
            controller.slide = true;
            controller.up = Vector::Y;
            let movement = controller.move_shape(
                delta_seconds,
                &queries,
                &shape,
                &pose,
                vec3_to_rapier(desired_translation),
                |_| {},
            );
            CharacterMoveResult {
                translation: rapier_to_vec3(movement.translation),
                grounded: movement.grounded,
            }
        };

        let full_step = move_with_step(config.max_step_up);
        let desired_horizontal = Vec3::new(desired_translation.x, 0.0, desired_translation.z);
        let progress = |result: &CharacterMoveResult| result.translation.dot(desired_horizontal);
        let is_blocked =
            progress(&full_step) < desired_horizontal.length_squared() * BLOCKED_MOVEMENT_FRACTION;
        if !is_blocked || config.max_step_up <= FLOOR_SEAM_STEP_UP {
            return full_step;
        }
        let seam_step = move_with_step(FLOOR_SEAM_STEP_UP);
        if progress(&seam_step) > progress(&full_step) {
            seam_step
        } else {
            full_step
        }
    }

    pub fn body_count(&self) -> usize {
        self.rigid_body_set.len()
    }

    pub fn collider_count(&self) -> usize {
        self.collider_set.len()
    }

    fn entity_from_collider(&self, handle: ColliderHandle) -> Option<Entity> {
        let user_data = self.collider_set.get(handle)?.user_data;
        if user_data == 0 {
            return None;
        }
        Entity::try_from_bits(user_data as u64)
    }
}

impl VoxelColliderCache {
    pub fn collider_count(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.collider_handle.is_some())
            .count()
    }

    pub fn contains_chunk(&self, coord: ChunkCoordinate) -> bool {
        self.entries.contains_key(&coord)
    }

    pub fn clear(&mut self, physics_world: &mut PhysicsWorld) {
        for entry in self.entries.values() {
            if let Some(handle) = entry.collider_handle {
                physics_world.remove_collider(handle);
            }
        }
        self.entries.clear();
    }

    pub fn sync_from_mirror(
        &mut self,
        physics_world: &mut PhysicsWorld,
        mirror: &MirrorManager,
        camera_chunk: ChunkCoordinate,
        budget: usize,
    ) -> usize {
        let _zone = vox_tracy::zone_span("rapier_sync_chunks");
        let start_time = Instant::now();

        let stale_coords: Vec<ChunkCoordinate> = self
            .entries
            .keys()
            .copied()
            .filter(|coord| {
                mirror
                    .pages
                    .get(coord)
                    .map(|&index| &mirror.pool[index])
                    .is_none_or(|page| page.state != MirrorPageState::Materialized)
            })
            .collect();
        for coord in stale_coords {
            if let Some(entry) = self.entries.remove(&coord)
                && let Some(handle) = entry.collider_handle
            {
                physics_world.remove_collider(handle);
            }
        }

        let mut dirty_candidates: Vec<(i64, ChunkCoordinate, u32)> = Vec::new();
        for (&coord, &page_index) in &mirror.pages {
            let page = &mirror.pool[page_index];
            if page.state != MirrorPageState::Materialized {
                continue;
            }
            let needs_rebuild = match self.entries.get(&coord) {
                Some(entry) => entry.last_edit_seq != page.edit_seq,
                None => true,
            };
            if needs_rebuild {
                let dx = (coord[0] - camera_chunk[0]) as i64;
                let dy = (coord[1] - camera_chunk[1]) as i64;
                let dz = (coord[2] - camera_chunk[2]) as i64;
                let dist_sq = dx * dx + dy * dy + dz * dz;
                dirty_candidates.push((dist_sq, coord, page.edit_seq));
            }
        }

        dirty_candidates.sort_unstable_by_key(|(dist_sq, _, _)| *dist_sq);
        let rebuild_limit = budget.max(1);
        let mut rebuilt_count = 0usize;

        for (_, coord, edit_seq) in dirty_candidates.into_iter().take(rebuild_limit) {
            let Some(&page_index) = mirror.pages.get(&coord) else {
                continue;
            };
            let page = &mirror.pool[page_index];
            if let Some(previous) = self.entries.remove(&coord)
                && let Some(handle) = previous.collider_handle
            {
                physics_world.remove_collider(handle);
            }
            let surface_voxels = extract_surface_voxels(&page.solid);
            let collider_handle = if surface_voxels.is_empty() {
                None
            } else {
                let origin = Vec3::new(
                    (coord[0] * CHUNK_SIZE_I32) as f32,
                    (coord[1] * CHUNK_SIZE_I32) as f32,
                    (coord[2] * CHUNK_SIZE_I32) as f32,
                );
                let collider = ColliderBuilder::voxels(Vector::new(1.0, 1.0, 1.0), &surface_voxels)
                    .translation(vec3_to_rapier(origin))
                    .friction(0.0)
                    .build();
                Some(physics_world.collider_set.insert(collider))
            };
            self.entries.insert(
                coord,
                VoxelColliderEntry {
                    last_edit_seq: edit_seq,
                    collider_handle,
                },
            );
            rebuilt_count += 1;
        }

        self.last_rebuild_microseconds = start_time.elapsed().as_micros() as u64;
        vox_tracy::plot_f64("rapier_chunk_colliders", self.collider_count() as f64);
        vox_tracy::plot_f64("rapier_rebuild_us", self.last_rebuild_microseconds as f64);
        vox_tracy::plot_f64("rapier_bodies", physics_world.body_count() as f64);
        rebuilt_count
    }

    pub(crate) fn configure_job_system(&mut self, job_system: Arc<JobSystem>) {
        let mut state = self.jobs.state.lock();
        state.stopping = false;
        drop(state);
        self.job_system = Some(job_system);
    }

    pub(crate) fn shutdown_jobs(&mut self) {
        let mut state = self.jobs.state.lock();
        state.stopping = true;
        while state.in_flight_jobs > 0 {
            self.jobs.idle.wait(&mut state);
        }
        state.completed.clear();
        drop(state);
        self.in_flight.clear();
    }

    pub(crate) fn sync_from_mirror_async(
        &mut self,
        physics_world: &mut PhysicsWorld,
        mirror: &MirrorManager,
        focus_chunks: &[ChunkCoordinate],
        max_radius_chunks: i32,
        dispatch_budget: usize,
        apply_budget_microseconds: u64,
    ) -> usize {
        let _zone = vox_tracy::zone_span("rapier_sync_chunks");
        let start_time = Instant::now();
        let primary_focus = focus_chunks.first().copied().unwrap_or([0, 0, 0]);
        let radius_sq = (max_radius_chunks as i64) * (max_radius_chunks as i64);
        let retain_radius = max_radius_chunks + 1;
        let retain_radius_sq = (retain_radius as i64) * (retain_radius as i64);

        let mut applied_count = 0usize;
        loop {
            let Some(result) = self.jobs.state.lock().completed.pop_front() else {
                break;
            };
            if self.in_flight.get(&result.coord).copied() == Some(result.edit_seq) {
                self.in_flight.remove(&result.coord);
            }
            let page_matches = mirror
                .pages
                .get(&result.coord)
                .map(|&index| &mirror.pool[index])
                .is_some_and(|page| {
                    page.state == MirrorPageState::Materialized
                        && page.edit_seq == result.edit_seq
                });
            if !page_matches || !is_within_any_focus(result.coord, focus_chunks, retain_radius_sq) {
                continue;
            }
            if let Some(previous) = self.entries.remove(&result.coord)
                && let Some(handle) = previous.collider_handle
            {
                physics_world.remove_collider(handle);
            }
            let collider_handle = result
                .collider
                .map(|collider| physics_world.collider_set.insert(collider));
            self.entries.insert(
                result.coord,
                VoxelColliderEntry {
                    last_edit_seq: result.edit_seq,
                    collider_handle,
                },
            );
            applied_count += 1;
            if start_time.elapsed().as_micros() as u64 >= apply_budget_microseconds {
                break;
            }
        }

        let stale_coords: Vec<ChunkCoordinate> = self
            .entries
            .keys()
            .copied()
            .filter(|&coord| {
                !is_within_any_focus(coord, focus_chunks, retain_radius_sq)
                    || mirror
                        .pages
                        .get(&coord)
                        .map(|&index| &mirror.pool[index])
                        .is_none_or(|page| page.state != MirrorPageState::Materialized)
            })
            .collect();
        for coord in stale_coords {
            if let Some(entry) = self.entries.remove(&coord)
                && let Some(handle) = entry.collider_handle
            {
                physics_world.remove_collider(handle);
            }
            self.in_flight.remove(&coord);
        }

        let mut dirty_candidates: Vec<(i64, ChunkCoordinate, u32)> = Vec::new();
        for (&coord, &page_index) in &mirror.pages {
            let page = &mirror.pool[page_index];
            if page.state != MirrorPageState::Materialized {
                continue;
            }
            if !is_within_any_focus(coord, focus_chunks, radius_sq) {
                continue;
            }
            let up_to_date = self
                .entries
                .get(&coord)
                .is_some_and(|entry| entry.last_edit_seq == page.edit_seq);
            let queued = self
                .in_flight
                .get(&coord)
                .is_some_and(|&seq| seq == page.edit_seq);
            if !up_to_date && !queued {
                let dx = (coord[0] - primary_focus[0]) as i64;
                let dy = (coord[1] - primary_focus[1]) as i64;
                let dz = (coord[2] - primary_focus[2]) as i64;
                dirty_candidates.push((dx * dx + dy * dy + dz * dz, coord, page.edit_seq));
            }
        }

        dirty_candidates.sort_unstable_by_key(|(dist_sq, _, _)| *dist_sq);
        let dispatch_limit = dispatch_budget.max(1);
        let mut dispatched_count = 0usize;
        let mut built_immediate = false;

        for (dist_sq, coord, edit_seq) in dirty_candidates {
            if !built_immediate && dist_sq == 0 && !self.entries.contains_key(&coord) {
                let Some(&page_index) = mirror.pages.get(&coord) else {
                    continue;
                };
                let page = &mirror.pool[page_index];
                let collider_handle = build_voxel_collider_from_bits(coord, &page.solid)
                    .map(|collider| physics_world.collider_set.insert(collider));
                self.entries.insert(
                    coord,
                    VoxelColliderEntry {
                        last_edit_seq: edit_seq,
                        collider_handle,
                    },
                );
                self.in_flight.remove(&coord);
                applied_count += 1;
                built_immediate = true;
                continue;
            }
            if dispatched_count >= dispatch_limit {
                break;
            }
            let Some(&page_index) = mirror.pages.get(&coord) else {
                continue;
            };
            let page = &mirror.pool[page_index];
            let solid_bits = page.solid.clone();
            if let Some(job_system) = self.job_system.as_ref() {
                let accepted = {
                    let mut state = self.jobs.state.lock();
                    if state.stopping {
                        false
                    } else {
                        state.in_flight_jobs += 1;
                        true
                    }
                };
                if !accepted {
                    break;
                }
                let queue = Arc::clone(&self.jobs);
                let submitted = job_system.submit(JobPriority::Interactive, move || {
                    let _zone = vox_tracy::zone_span("job_build_voxel_collider");
                    let _guard = ColliderJobGuard {
                        queue: Arc::clone(&queue),
                    };
                    let collider = build_voxel_collider_from_bits(coord, &solid_bits);
                    let mut state = queue.state.lock();
                    if !state.stopping {
                        state.completed.push_back(VoxelColliderBuildResult {
                            coord,
                            edit_seq,
                            collider,
                        });
                    }
                });
                if submitted {
                    self.in_flight.insert(coord, edit_seq);
                    dispatched_count += 1;
                } else {
                    let mut state = self.jobs.state.lock();
                    state.in_flight_jobs = state.in_flight_jobs.saturating_sub(1);
                    if state.in_flight_jobs == 0 {
                        self.jobs.idle.notify_all();
                    }
                }
            } else {
                let collider = build_voxel_collider_from_bits(coord, &solid_bits);
                self.jobs
                    .state
                    .lock()
                    .completed
                    .push_back(VoxelColliderBuildResult {
                        coord,
                        edit_seq,
                        collider,
                    });
                self.in_flight.insert(coord, edit_seq);
                dispatched_count += 1;
            }
        }

        self.last_rebuild_microseconds = start_time.elapsed().as_micros() as u64;
        vox_tracy::plot_f64("rapier_chunk_colliders", self.collider_count() as f64);
        vox_tracy::plot_f64("rapier_rebuild_us", self.last_rebuild_microseconds as f64);
        vox_tracy::plot_f64("rapier_bodies", physics_world.body_count() as f64);
        applied_count
    }

    pub fn is_aabb_ready(
        &self,
        mirror: &MirrorManager,
        min_world: Vec3,
        max_world: Vec3,
    ) -> (bool, Vec<ChunkCoordinate>) {
        let min_chunk = chunk_coordinate_from_world(min_world.to_array());
        let max_chunk = chunk_coordinate_from_world(max_world.to_array());
        let mut missing_chunks = Vec::new();
        for cx in min_chunk[0]..=max_chunk[0] {
            for cy in min_chunk[1]..=max_chunk[1] {
                for cz in min_chunk[2]..=max_chunk[2] {
                    let coord = [cx, cy, cz];
                    let materialized = mirror
                        .pages
                        .get(&coord)
                        .map(|&index| &mirror.pool[index])
                        .is_some_and(|page| page.state == MirrorPageState::Materialized);
                    if !materialized || !self.entries.contains_key(&coord) {
                        missing_chunks.push(coord);
                    }
                }
            }
        }
        (missing_chunks.is_empty(), missing_chunks)
    }
}

pub fn extract_surface_voxels(solid_bits: &[u32; 1024]) -> Vec<IVector> {
    let mut coords = Vec::new();
    for x in 0..32i32 {
        for z in 0..32i32 {
            let column = solid_bits[(z as usize) | ((x as usize) << 5)];
            if column == 0 {
                continue;
            }
            let exposed_y = column & (!(column << 1) | !(column >> 1));
            let exposed_x_neg = if x == 0 {
                column
            } else {
                column & !solid_bits[(z as usize) | (((x - 1) as usize) << 5)]
            };
            let exposed_x_pos = if x == 31 {
                column
            } else {
                column & !solid_bits[(z as usize) | (((x + 1) as usize) << 5)]
            };
            let exposed_z_neg = if z == 0 {
                column
            } else {
                column & !solid_bits[((z - 1) as usize) | ((x as usize) << 5)]
            };
            let exposed_z_pos = if z == 31 {
                column
            } else {
                column & !solid_bits[((z + 1) as usize) | ((x as usize) << 5)]
            };
            let mut surface_mask =
                exposed_y | exposed_x_neg | exposed_x_pos | exposed_z_neg | exposed_z_pos;
            while surface_mask != 0 {
                let y = surface_mask.trailing_zeros() as i32;
                coords.push(ivec3_to_rapier([x, y, z]));
                surface_mask &= surface_mask - 1;
            }
        }
    }
    coords
}

pub(crate) fn spawn_physics_bodies_system(
    mut commands: Commands,
    physics_world: ResMut<PhysicsWorld>,
    query: Query<(Entity, &Transform, &RigidBodyDesc), Added<RigidBodyDesc>>,
) {
    let physics_world = physics_world.into_inner();
    for (entity, transform, desc) in &query {
        let mut body_builder = match desc.kind {
            RigidBodyKind::Dynamic => RigidBodyBuilder::dynamic(),
            RigidBodyKind::KinematicPositionBased => RigidBodyBuilder::kinematic_position_based(),
            RigidBodyKind::Fixed => RigidBodyBuilder::fixed(),
        };
        body_builder = body_builder
            .translation(vec3_to_rapier(transform.position))
            .ccd_enabled(desc.enable_ccd);
        let body_handle = physics_world.rigid_body_set.insert(body_builder.build());

        let mut collider_builder = ColliderBuilder::cuboid(
            desc.half_extents.x,
            desc.half_extents.y,
            desc.half_extents.z,
        )
        .user_data(entity.to_bits() as u128);
        if desc.active_collision_events {
            collider_builder = collider_builder.active_events(ActiveEvents::COLLISION_EVENTS);
        }
        let collider_handle = physics_world.collider_set.insert_with_parent(
            collider_builder.build(),
            body_handle,
            &mut physics_world.rigid_body_set,
        );
        commands.entity(entity).insert(PhysicsHandle {
            body_handle,
            collider_handle,
        });
    }
}

pub(crate) fn sync_ecs_to_physics_system(
    mut physics_world: ResMut<PhysicsWorld>,
    query: Query<(&Transform, &PhysicsHandle), (Changed<Transform>, Without<FrozenInUnknownChunk>)>,
) {
    for (transform, handle) in &query {
        if let Some(body) = physics_world.rigid_body_set.get_mut(handle.body_handle) {
            body.set_position(translation_to_pose(transform.position), true);
        }
    }
}

pub(crate) fn step_physics_world_system(
    fixed_time: Res<FixedTimeAccumulator>,
    mut physics_world: ResMut<PhysicsWorld>,
    mut collision_writer: MessageWriter<GameCollisionEvent>,
) {
    let events = physics_world.step(fixed_time.fixed_delta_seconds);
    for event in events {
        collision_writer.write(event);
    }
}

pub(crate) fn sync_physics_to_ecs_system(
    physics_world: Res<PhysicsWorld>,
    mut query: Query<
        (&PhysicsHandle, &mut PreviousTransform, &mut Transform),
        Without<FrozenInUnknownChunk>,
    >,
) {
    for (handle, mut previous, mut transform) in &mut query {
        let Some(body) = physics_world.rigid_body_set.get(handle.body_handle) else {
            continue;
        };
        if !body.is_dynamic() {
            continue;
        }
        previous.position = transform.position;
        previous.rotation = transform.rotation;
        transform.bypass_change_detection().position = pose_to_translation(body.position());
    }
}

pub(crate) fn on_remove_physics_handle(
    trigger: On<Remove<PhysicsHandle>>,
    handles: Query<&PhysicsHandle>,
    mut physics_world: ResMut<PhysicsWorld>,
) {
    if let Ok(handle) = handles.get(trigger.entity) {
        physics_world.remove_body(handle.body_handle);
    }
}

fn build_voxel_collider_from_bits(
    coord: ChunkCoordinate,
    solid_bits: &[u32; 1024],
) -> Option<Collider> {
    let surface_voxels = extract_surface_voxels(solid_bits);
    if surface_voxels.is_empty() {
        return None;
    }
    let origin = Vec3::new(
        (coord[0] * CHUNK_SIZE_I32) as f32,
        (coord[1] * CHUNK_SIZE_I32) as f32,
        (coord[2] * CHUNK_SIZE_I32) as f32,
    );
    Some(
        ColliderBuilder::voxels(Vector::new(1.0, 1.0, 1.0), &surface_voxels)
            .translation(vec3_to_rapier(origin))
            .friction(0.0)
            .build(),
    )
}

fn is_within_any_focus(
    coord: ChunkCoordinate,
    focus_chunks: &[ChunkCoordinate],
    radius_sq: i64,
) -> bool {
    focus_chunks.iter().any(|focus| {
        let dx = (coord[0] - focus[0]) as i64;
        let dy = (coord[1] - focus[1]) as i64;
        let dz = (coord[2] - focus[2]) as i64;
        dx * dx + dy * dy + dz * dz <= radius_sq
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{PLAYER_HALF_WIDTH, PLAYER_SIZE};
    use crate::voxel_mirror::MirrorChunkPage;

    fn set_solid_voxel(page: &mut MirrorChunkPage, x: usize, y: usize, z: usize) {
        page.solid[z | (x << 5)] |= 1u32 << y;
    }

    #[test]
    fn test_physics_world_create_and_step() {
        let mut physics_world = PhysicsWorld::new();
        assert_eq!(physics_world.body_count(), 0);
        assert_eq!(physics_world.collider_count(), 0);
        let events = physics_world.step(1.0 / 60.0);
        assert!(events.is_empty());
    }

    #[test]
    fn test_four_stage_pipeline_bypass_change_detection_and_despawn_cleanup() {
        let mut world = World::new();
        world.insert_resource(FixedTimeAccumulator::default());
        world.insert_resource(PhysicsWorld::new());
        world.insert_resource(Messages::<GameCollisionEvent>::default());
        world.add_observer(on_remove_physics_handle);

        let mut schedule = Schedule::default();
        schedule.add_systems(
            (
                spawn_physics_bodies_system,
                sync_ecs_to_physics_system,
                step_physics_world_system,
                sync_physics_to_ecs_system,
            )
                .chain(),
        );

        let entity = world
            .spawn((
                Transform {
                    position: Vec3::new(0.0, 10.0, 0.0),
                    rotation: Vec3::ZERO,
                },
                PreviousTransform {
                    position: Vec3::new(0.0, 10.0, 0.0),
                    rotation: Vec3::ZERO,
                },
                RigidBodyDesc {
                    kind: RigidBodyKind::Dynamic,
                    half_extents: Vec3::splat(0.5),
                    enable_ccd: false,
                    active_collision_events: true,
                },
            ))
            .id();

        schedule.run(&mut world);
        assert_eq!(world.resource::<PhysicsWorld>().body_count(), 1);
        assert_eq!(world.resource::<PhysicsWorld>().collider_count(), 1);

        let after_first = world.get::<Transform>(entity).unwrap().position.y;
        assert!(after_first < 10.0);

        schedule.run(&mut world);
        let after_second = world.get::<Transform>(entity).unwrap().position.y;
        assert!(after_second < after_first);

        world.despawn(entity);
        assert_eq!(world.resource::<PhysicsWorld>().body_count(), 0);
        assert_eq!(world.resource::<PhysicsWorld>().collider_count(), 0);
    }

    #[test]
    fn test_surface_voxel_extraction_and_dirty_chunk_rebuild_no_ghost_collisions() {
        let mut mirror = MirrorManager::new(4, 2);
        let coord = [0, 0, 0];
        let page_index = mirror.free_pages.pop().unwrap() as usize;
        let page = &mut mirror.pool[page_index];
        page.coord = coord;
        page.state = MirrorPageState::Materialized;
        page.edit_seq = 1;
        for x in 1..=3 {
            for y in 1..=3 {
                for z in 1..=3 {
                    set_solid_voxel(page, x, y, z);
                }
            }
        }
        let surface = extract_surface_voxels(&page.solid);
        assert_eq!(surface.len(), 26);

        mirror.pages.insert(coord, page_index);
        let mut physics_world = PhysicsWorld::new();
        let mut cache = VoxelColliderCache::default();

        let rebuilt = cache.sync_from_mirror(&mut physics_world, &mirror, coord, 4);
        assert_eq!(rebuilt, 1);
        assert_eq!(cache.collider_count(), 1);

        let rebuilt_again = cache.sync_from_mirror(&mut physics_world, &mirror, coord, 4);
        assert_eq!(rebuilt_again, 0);

        mirror.pool[page_index].edit_seq = 2;
        let rebuilt_dirty = cache.sync_from_mirror(&mut physics_world, &mirror, coord, 4);
        assert_eq!(rebuilt_dirty, 1);
        assert_eq!(cache.collider_count(), 1);

        mirror.pages.remove(&coord);
        let _ = cache.sync_from_mirror(&mut physics_world, &mirror, coord, 4);
        assert_eq!(cache.collider_count(), 0);
        assert_eq!(physics_world.collider_count(), 0);
    }

    #[test]
    fn test_sync_from_mirror_async_builds_applies_and_evicts() {
        let mut physics_world = PhysicsWorld::new();
        let mut mirror = MirrorManager::new(4, 2);
        let mut cache = VoxelColliderCache::default();

        let near_coord = [1, 0, 0];
        let far_coord = [10, 0, 0];

        let near_page = mirror.free_pages.pop().unwrap() as usize;
        mirror.pool[near_page].coord = near_coord;
        mirror.pool[near_page].state = MirrorPageState::Materialized;
        mirror.pool[near_page].edit_seq = 1;
        set_solid_voxel(&mut mirror.pool[near_page], 4, 4, 4);
        mirror.pages.insert(near_coord, near_page);

        let far_page = mirror.free_pages.pop().unwrap() as usize;
        mirror.pool[far_page].coord = far_coord;
        mirror.pool[far_page].state = MirrorPageState::Materialized;
        mirror.pool[far_page].edit_seq = 1;
        set_solid_voxel(&mut mirror.pool[far_page], 4, 4, 4);
        mirror.pages.insert(far_coord, far_page);

        let focus = [[0, 0, 0]];
        let _ = cache.sync_from_mirror_async(&mut physics_world, &mirror, &focus, 2, 4, 2000);
        for _ in 0..100 {
            if cache.contains_chunk(near_coord) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            let _ = cache.sync_from_mirror_async(&mut physics_world, &mirror, &focus, 2, 4, 2000);
        }
        assert!(cache.contains_chunk(near_coord));
        assert!(!cache.contains_chunk(far_coord));

        mirror.pool[near_page].edit_seq = 2;
        let _ = cache.sync_from_mirror_async(&mut physics_world, &mirror, &focus, 2, 4, 2000);
        for _ in 0..100 {
            if cache
                .entries
                .get(&near_coord)
                .is_some_and(|entry| entry.last_edit_seq == 2)
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            let _ = cache.sync_from_mirror_async(&mut physics_world, &mirror, &focus, 2, 4, 2000);
        }
        assert_eq!(cache.entries.get(&near_coord).unwrap().last_edit_seq, 2);

        let far_focus = [[20, 0, 0]];
        let _ = cache.sync_from_mirror_async(&mut physics_world, &mirror, &far_focus, 2, 4, 2000);
        assert!(!cache.contains_chunk(near_coord));
        assert_eq!(cache.collider_count(), 0);
    }

    #[test]
    fn test_frozen_in_unknown_chunk_guard_and_resume() {
        let mut mirror = MirrorManager::new(4, 2);
        let mut physics_world = PhysicsWorld::new();
        let mut cache = VoxelColliderCache::default();
        let coord = [0, 0, 0];

        let (ready_before, missing_before) =
            cache.is_aabb_ready(&mirror, Vec3::new(0.2, 0.2, 0.2), Vec3::new(0.8, 2.2, 0.8));
        assert!(!ready_before);
        assert_eq!(missing_before, vec![coord]);

        let page_index = mirror.free_pages.pop().unwrap() as usize;
        let page = &mut mirror.pool[page_index];
        page.coord = coord;
        page.state = MirrorPageState::Materialized;
        page.edit_seq = 1;
        set_solid_voxel(page, 0, 0, 0);
        mirror.pages.insert(coord, page_index);

        let (ready_before_sync, _) =
            cache.is_aabb_ready(&mirror, Vec3::new(0.2, 0.2, 0.2), Vec3::new(0.8, 2.2, 0.8));
        assert!(!ready_before_sync);

        cache.sync_from_mirror(&mut physics_world, &mirror, coord, 4);
        let (ready_after_sync, missing_after) =
            cache.is_aabb_ready(&mirror, Vec3::new(0.2, 0.2, 0.2), Vec3::new(0.8, 2.2, 0.8));
        assert!(ready_after_sync);
        assert!(missing_after.is_empty());
    }

    fn build_flat_floor_world(extra_voxels: &[(usize, usize, usize)]) -> PhysicsWorld {
        let mut mirror = MirrorManager::new(4, 2);
        let coord = [0, 0, 0];
        let page_index = mirror.free_pages.pop().unwrap() as usize;
        let page = &mut mirror.pool[page_index];
        page.coord = coord;
        page.state = MirrorPageState::Materialized;
        page.edit_seq = 1;
        for x in 0..16 {
            for z in 0..16 {
                set_solid_voxel(page, x, 0, z);
            }
        }
        for &(x, y, z) in extra_voxels {
            set_solid_voxel(page, x, y, z);
        }
        mirror.pages.insert(coord, page_index);
        let mut physics_world = PhysicsWorld::new();
        let mut cache = VoxelColliderCache::default();
        cache.sync_from_mirror(&mut physics_world, &mirror, coord, 4);
        let _ = physics_world.step(0.0);
        physics_world
    }

    #[test]
    fn test_character_controller_autostep_one_voxel() {
        let mut step_voxels = Vec::new();
        for z in 0..16 {
            step_voxels.push((4, 1, z));
            step_voxels.push((5, 1, z));
        }
        let physics_world = build_flat_floor_world(&step_voxels);
        let half_extents = Vec3::new(0.3, 1.0, 0.3);
        let mut center = Vec3::new(3.2, 2.01, 4.5);
        let dt = 1.0 / 60.0;
        for _ in 0..30 {
            let result = physics_world.move_character_cuboid(
                dt,
                center,
                half_extents,
                Vec3::new(6.0 * dt, -0.1 * dt, 0.0),
                false,
                None,
            );
            center += result.translation;
        }
        assert!(
            center.x > 4.2,
            "expected player to cross x=4 step, got {}",
            center.x
        );
        assert!(
            center.y > 2.95,
            "expected player to autostep onto y=2 surface, got {}",
            center.y
        );
    }

    fn crossings_through_doorway(opening_height: usize) -> usize {
        let mut wall_voxels = Vec::new();
        for z in 0..16usize {
            for y in 1..=6usize {
                let is_opening = (4..6).contains(&z) && y <= opening_height;
                if !is_opening {
                    wall_voxels.push((8, y, z));
                }
            }
        }
        let physics_world = build_flat_floor_world(&wall_voxels);
        let half_extents = Vec3::new(PLAYER_HALF_WIDTH, PLAYER_SIZE[1] * 0.5, PLAYER_HALF_WIDTH);
        let dt = 1.0 / 60.0;
        (0..16)
            .filter(|&attempt| {
                let mut center = Vec3::new(
                    4.0 + attempt as f32 * 0.037,
                    1.02 + half_extents.y,
                    4.4 + attempt as f32 * 0.08,
                );
                let mut velocity_y = 0.0f32;
                for _ in 0..180 {
                    velocity_y += PHYSICS_GRAVITY_Y * dt;
                    let result = physics_world.move_character_cuboid(
                        dt,
                        center,
                        half_extents,
                        Vec3::new(5.0 * dt, velocity_y * dt, 0.0),
                        false,
                        None,
                    );
                    center += result.translation;
                    if result.grounded {
                        velocity_y = 0.0;
                    }
                }
                center.x > 10.0
            })
            .count()
    }

    #[test]
    fn test_character_controller_crosses_low_doorways() {
        assert_eq!([3, 4].map(crossings_through_doorway), [16, 16]);
    }

    #[test]
    fn test_character_controller_wall_sliding() {
        let mut wall_voxels = Vec::new();
        for z in 0..16 {
            for y in 1..=4 {
                wall_voxels.push((5, y, z));
            }
        }
        let physics_world = build_flat_floor_world(&wall_voxels);
        let half_extents = Vec3::new(0.3, 1.0, 0.3);
        let mut center = Vec3::new(4.5, 2.01, 4.5);
        let dt = 1.0 / 60.0;
        for _ in 0..20 {
            let result = physics_world.move_character_cuboid(
                dt,
                center,
                half_extents,
                Vec3::new(6.0 * dt, 0.0, 6.0 * dt),
                false,
                None,
            );
            center += result.translation;
        }
        assert!(
            center.x < 4.75,
            "expected wall to block x movement, got {}",
            center.x
        );
        assert!(
            center.z > 6.0,
            "expected wall sliding along +z, got {}",
            center.z
        );
    }

    #[test]
    fn test_character_controller_jump_apex_1_5_voxels() {
        let physics_world = build_flat_floor_world(&[]);
        let half_extents = Vec3::new(0.3, 1.0, 0.3);
        let mut center = Vec3::new(4.5, 2.01, 4.5);
        let dt = 1.0 / 60.0;
        let settle = physics_world.move_character_cuboid(
            dt,
            center,
            half_extents,
            Vec3::new(0.0, -0.5, 0.0),
            false,
            None,
        );
        center += settle.translation;
        assert!(settle.grounded);

        let base_y = center.y;
        let mut velocity_y = (2.0 * (-PHYSICS_GRAVITY_Y) * 1.5_f32).sqrt();
        let mut apex_y = base_y;
        for step_index in 0..90 {
            let jumping = step_index == 0;
            velocity_y = (velocity_y + PHYSICS_GRAVITY_Y * dt).max(PHYSICS_TERMINAL_VELOCITY_Y);
            let result = physics_world.move_character_cuboid(
                dt,
                center,
                half_extents,
                Vec3::new(0.0, velocity_y * dt, 0.0),
                jumping,
                None,
            );
            center += result.translation;
            apex_y = apex_y.max(center.y);
            if result.grounded && velocity_y < 0.0 {
                break;
            }
        }
        let delta = apex_y - base_y;
        assert!(
            (1.35..=1.65).contains(&delta),
            "expected jump apex ~1.5 voxels, got {:.3}",
            delta
        );
    }

    #[test]
    fn test_subvoxel_collider_cache_modes_and_shared_shape() {
        use crate::subvoxel_grid::{SUBVOXEL_ALPHA_OPAQUE, SubvoxelSlotGpu, pack_rgb565_srgb};
        use crate::voxel_types::{
            BLOCK_DEFINITION_FLAG_SUBVOXEL, BlockDefinition, PhysicsDefinition,
        };
        use vox_vpack::{
            PHYSICS_FLAG_BLOCKING, PHYSICS_FLAG_SUBVOXEL_EXACT, PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB,
        };

        let mut physics_world = PhysicsWorld::new();
        let mut pool = SubvoxelShapePool::new(8);
        let mut grid = SubvoxelSlotGpu::new_boxed();
        let white = pack_rgb565_srgb(255, 255, 255);
        for y in 0..8u32 {
            grid.set_voxel(8, y, 8, white, SUBVOXEL_ALPHA_OPAQUE);
        }
        grid.rebuild_header();
        let shape_id = pool.insert_or_acquire(None, grid, 1).unwrap();

        let mut assets = VoxelAssets::default();
        assets.registry = vec![
            BlockDefinition::default(),
            BlockDefinition {
                flags: BLOCK_DEFINITION_FLAG_SUBVOXEL,
                ..Default::default()
            },
            BlockDefinition {
                flags: BLOCK_DEFINITION_FLAG_SUBVOXEL,
                ..Default::default()
            },
            BlockDefinition {
                flags: BLOCK_DEFINITION_FLAG_SUBVOXEL,
                ..Default::default()
            },
            BlockDefinition {
                flags: BLOCK_DEFINITION_FLAG_SUBVOXEL,
                ..Default::default()
            },
        ];
        assets.block_physics = vec![
            PhysicsDefinition::default(),
            PhysicsDefinition {
                flags: 0,
                ..Default::default()
            },
            PhysicsDefinition {
                flags: PHYSICS_FLAG_BLOCKING,
                ..Default::default()
            },
            PhysicsDefinition {
                flags: PHYSICS_FLAG_BLOCKING | PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB,
                ..Default::default()
            },
            PhysicsDefinition {
                flags: PHYSICS_FLAG_BLOCKING | PHYSICS_FLAG_SUBVOXEL_EXACT,
                ..Default::default()
            },
        ];

        let mut cache = SubvoxelColliderCache::default();
        let instances = [
            ([0, 0, 0], 1, shape_id, 0),
            ([1, 0, 0], 2, shape_id, 0),
            ([2, 0, 0], 3, shape_id, 0),
            ([3, 0, 0], 4, shape_id, 0),
            ([4, 0, 0], 4, shape_id, 1),
        ];
        cache.sync_from_subvoxels(
            &mut physics_world,
            &pool,
            &assets,
            &instances,
            [0, 0, 0],
            2,
            16,
        );
        assert_eq!(cache.collider_count(), 3);
        assert_eq!(cache.shared_shape_count(), 1);
        cache.clear(&mut physics_world);
        assert_eq!(cache.collider_count(), 0);
    }
}
