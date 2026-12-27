use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use bevy_ecs::prelude::*;
use glam::Vec3;
use parking_lot::Mutex;
use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::prelude::*;

use crate::ecs::{FixedTimeAccumulator, PreviousTransform, Transform};
use crate::physics_math::{
    ivec3_to_rapier, pose_to_translation, rapier_to_vec3, translation_to_pose, vec3_to_rapier,
};
use crate::voxel_engine::chunk_coordinate_from_world;
use crate::voxel_mirror::{MirrorManager, MirrorPageState};
use crate::voxel_types::ChunkCoordinate;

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

#[derive(Resource, Default)]
pub struct VoxelColliderCache {
    entries: HashMap<ChunkCoordinate, VoxelColliderEntry>,
    pub last_rebuild_microseconds: u64,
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

    #[cfg(test)]
    pub(crate) fn insert_empty_chunk(&mut self, coord: ChunkCoordinate) {
        self.entries.insert(
            coord,
            VoxelColliderEntry {
                last_edit_seq: 0,
                collider_handle: None,
            },
        );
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
}
