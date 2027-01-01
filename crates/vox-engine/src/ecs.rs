use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bevy_ecs::prelude::{
    Component, Entity, Event, IntoScheduleConfigs, Message, MessageReader, Messages, Mut, On,
    Query, Res, ResMut, Resource, Schedule, With, World,
};
use glam::{Mat4, Vec3};

use crate::camera::Camera;
use crate::config::Config;
use crate::event_handlers::FrameEventActions;
use crate::events::{EventBus, EventPayload, EventType};
use crate::gameplay::GameplayManager;
use crate::mob::{
    DormantEntityStore, MOB_SPECIES_HERBIVORE_ID, MobChunkIndex, MobRenderProxyBuffer,
    MobSpawnRequest, MobSpawnerState, MobSpeciesCatalog, MobSpeciesId, MobVitals, VoxelReservationTable,
    extract_mob_render_proxies_system, mob_locomotion_system,
    spawn_mob_with_commands,
};
use crate::mob_ai::mob_utility_ai_system;
use crate::mob_nav::{MobPathfinderQueue, mob_astar_step_system, mob_steering_system};
use crate::particle_emitters::{
    ParticleEffectLookup, ParticleSpawnQueue, ParticleSpawnRequest,
};
use crate::physics::{JUMP_HEIGHT_VOXELS, PhysicsRayResult};
use crate::physics_world::{
    FrozenInUnknownChunk, GameCollisionEvent, PHYSICS_GRAVITY_Y, PHYSICS_TERMINAL_VELOCITY_Y,
    PhysicsWorld, VoxelColliderCache,
    on_remove_physics_handle, spawn_physics_bodies_system, step_physics_world_system,
    sync_ecs_to_physics_system, sync_physics_to_ecs_system,
};
use crate::player::{
    PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH, PLAYER_MOUSE_SENSITIVITY, PLAYER_SIZE,
    PLAYER_SPRINT_FACTOR, PLAYER_WALK_SPEED,
};
use crate::stateful_voxel::{
    DormantStructureStore, DormantVoxelStore, EntityPrefabsCatalog, LastSimulatedTick,
    ScannedPrefabChunks, StructureEntityIndex, VoxelBlockId, VoxelChunk, VoxelEntityIndex,
    VoxelPosition, clear_voxel_entity_at, collect_active_voxel_lights, dehydrate_chunk,
    dehydrate_structure_entity, hydrate_chunk, on_add_voxel_position, on_remove_voxel_position,
    scan_chunk_block_prefabs, spawn_block_prefab_entity, spawn_or_hydrate_structure_entity,
};
use crate::tick_schedule::{FixedTickSet, SimulationClock, configure_fixed_tick_sets};
use crate::wind::{WindSource, WindSourceCandidate, WindState, WindTick};
use crate::world_clock::{SkyState, WorldClock};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::{
    StructureInstanceRef, VoxelEngine, WorldLifecycleEvent, chunk_coordinate_from_world,
};
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_mirror::MirrorManager;
use crate::voxel_types::LightInstance;
use crate::wasm_ecs_runtime::{
    BlockNameLookup, BlockTagLookup, ComponentRegistry, DynamicMessageBus, EventRouter,
    MirrorHandle, MobTagLookup, StructureNameLookup, StructureTagLookup, WasmEcsManager,
    WasmFrameContext, route_wasm_events_system,
};

pub const ECS_FIXED_DELTA_TIME: f32 = 1.0 / 60.0;
pub const ECS_MAX_FRAME_DELTA_TIME: f32 = 0.25;
pub const ECS_MAX_FIXED_STEPS_PER_FRAME: u32 = 5;
pub const MAX_NEIGHBOR_CASCADE_DEPTH: u32 = 4;

const BURIED_BODY_OVERLAP_INSET: f32 = 0.05;
const BURIED_BODY_MAX_LIFT_PER_STEP: u32 = 32;
const GLFW_KEY_SPACE: i32 = 32;
const GLFW_KEY_A: i32 = 65;
const GLFW_KEY_D: i32 = 68;
const GLFW_KEY_E: i32 = 69;
const GLFW_KEY_S: i32 = 83;
const GLFW_KEY_W: i32 = 87;
const GLFW_KEY_ESCAPE: i32 = 256;
const GLFW_KEY_TAB: i32 = 258;
const GLFW_KEY_F1: i32 = 290;
const GLFW_KEY_F3: i32 = 292;
const GLFW_KEY_F4: i32 = 293;
const GLFW_KEY_F5: i32 = 294;
const GLFW_KEY_F6: i32 = 295;
const GLFW_KEY_F8: i32 = 297;
const GLFW_KEY_F9: i32 = 298;
const GLFW_KEY_F10: i32 = 299;
const GLFW_KEY_F11: i32 = 300;
const GLFW_KEY_F12: i32 = 301;
const GLFW_KEY_LEFT_SHIFT: i32 = 340;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PlayerTag;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct MainCamera;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Vec3,
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PreviousTransform {
    pub position: Vec3,
    pub rotation: Vec3,
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Velocity {
    pub linear: Vec3,
}

const _: () =
    assert!(std::mem::size_of::<Transform>() == std::mem::size_of::<vox_mod_abi::AbiTransform>());
const _: () =
    assert!(std::mem::align_of::<Transform>() == std::mem::align_of::<vox_mod_abi::AbiTransform>());
const _: () =
    assert!(std::mem::size_of::<Velocity>() == std::mem::size_of::<vox_mod_abi::AbiVelocity>());
const _: () =
    assert!(std::mem::align_of::<Velocity>() == std::mem::align_of::<vox_mod_abi::AbiVelocity>());
const _: () =
    assert!(std::mem::size_of::<PlayerTag>() == std::mem::size_of::<vox_mod_abi::AbiPlayerTag>());

#[derive(Component, Clone, Debug)]
pub struct CameraRig {
    pub camera: Camera,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct PlayerController {
    pub body_min: Vec3,
    pub previous_body_min: Vec3,
    pub velocity: Vec3,
    pub desired_velocity_xz: [f32; 2],
    pub grounded: bool,
    pub frozen: bool,
    pub pending_jump: bool,
    pub space_pressed: bool,
    pub jump_tracking: bool,
    pub jump_base_y: f32,
    pub jump_apex_y: f32,
}

#[derive(Resource, Clone, Copy, Debug)]
struct PlayerUnstuckPending;

#[derive(Resource, Clone)]
pub struct FluidHandle(pub Arc<crate::voxel_fluid_worker::FluidBridge>);

#[derive(Resource, Default, Debug)]
pub struct InputState {
    pub pressed_keys: HashSet<i32>,
    pub ui_capture_mouse: bool,
    pub ui_capture_keyboard: bool,
}

impl InputState {
    pub fn is_pressed(&self, key_code: i32) -> bool {
        self.pressed_keys.contains(&key_code)
    }
}

#[derive(Resource, Clone, Copy, Debug)]
pub struct FixedTimeAccumulator {
    pub accumulator_seconds: f32,
    pub fixed_delta_seconds: f32,
    pub last_frame_delta_seconds: f32,
    pub steps_this_frame: u32,
    pub render_alpha: f32,
}

impl Default for FixedTimeAccumulator {
    fn default() -> Self {
        Self {
            accumulator_seconds: 0.0,
            fixed_delta_seconds: ECS_FIXED_DELTA_TIME,
            last_frame_delta_seconds: 0.0,
            steps_this_frame: 0,
            render_alpha: 0.0,
        }
    }
}

impl FixedTimeAccumulator {
    pub fn advance(&mut self, frame_delta_seconds: f32) -> u32 {
        let clamped_delta = frame_delta_seconds.clamp(0.0, ECS_MAX_FRAME_DELTA_TIME);
        self.last_frame_delta_seconds = clamped_delta;
        self.accumulator_seconds += clamped_delta;

        let mut step_count = 0u32;
        while self.accumulator_seconds >= self.fixed_delta_seconds
            && step_count < ECS_MAX_FIXED_STEPS_PER_FRAME
        {
            self.accumulator_seconds -= self.fixed_delta_seconds;
            step_count += 1;
        }
        if self.accumulator_seconds >= self.fixed_delta_seconds {
            self.accumulator_seconds %= self.fixed_delta_seconds;
        }
        self.steps_this_frame = step_count;
        self.render_alpha = (self.accumulator_seconds / self.fixed_delta_seconds).clamp(0.0, 1.0);
        step_count
    }
}

#[derive(Resource, Debug)]
pub struct GameplayState {
    pub manager: GameplayManager,
}

impl Default for GameplayState {
    fn default() -> Self {
        Self {
            manager: GameplayManager::new(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PendingRadialImpulse {
    pub center: [f32; 3],
    pub radius: f32,
    pub impulse: f32,
    pub damage: f32,
    pub cause: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct PendingNavRequest {
    pub entity_bits: u64,
    pub goal: [i32; 3],
    pub max_step_up: i32,
    pub max_safe_drop: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct PendingNavReservation {
    pub entity_bits: u64,
    pub voxel: [i32; 3],
    pub ttl_ticks: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct PendingStructureSpawn {
    pub structure_id: u32,
    pub anchor: [i32; 3],
    pub rotation_yaw: u32,
    pub instance_seed: u32,
    pub replaceable_tag_hash: u64,
    pub require_clearance: bool,
    pub cause: u8,
}

#[derive(Resource, Default, Debug)]
pub struct PendingWorldCommands {
    pub block_edit_requests: Vec<([i32; 3], u32)>,
    pub block_edit_causes: HashMap<[i32; 3], u8>,
    pub radial_impulses: Vec<PendingRadialImpulse>,
    pub detonations: Vec<crate::voxel_explosion::ExplosionRequest>,
    pub structure_spawns: Vec<PendingStructureSpawn>,
    pub nav_requests: Vec<PendingNavRequest>,
    pub nav_reservations: Vec<PendingNavReservation>,
    pub nav_releases: Vec<u64>,
    pub(crate) particle_spawns: Vec<ParticleSpawnRequest>,
    pub(crate) audio_requests: Vec<crate::audio_events::AudioRequest>,
    pub mouse_press_requests: Vec<i32>,
    pub cycle_block_delta: i32,
}

impl PendingWorldCommands {
    pub fn push_block_edit(&mut self, world_voxel: [i32; 3], block_id: u32, cause: u8) {
        self.block_edit_requests.push((world_voxel, block_id));
        self.block_edit_causes.insert(world_voxel, cause);
    }
}

#[derive(Resource, Default, Debug)]
pub struct NeighborCascadeTracker {
    pub depth_this_tick: u32,
    pub deferred_changes: Vec<([i32; 3], u32, u32, u8)>,
}

#[derive(Resource, Clone, Copy, Debug)]
pub struct InterpolatedRenderPose {
    pub position: Vec3,
    pub rotation: Vec3,
    pub direction: Vec3,
    pub view_projection: Mat4,
    pub selected_block: u32,
}

impl Default for InterpolatedRenderPose {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Vec3::ZERO,
            direction: Vec3::NEG_Z,
            view_projection: Mat4::IDENTITY,
            selected_block: 1,
        }
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub struct MouseDelta {
    pub delta_x: f32,
    pub delta_y: f32,
}

#[derive(Event, Clone, Copy, Debug)]
pub struct JumpAction {
    pub pressed: bool,
}

#[derive(Event, Clone, Copy, Debug)]
pub struct MouseButtonAction {
    pub button: i32,
    pub pressed: bool,
}

#[derive(Event, Clone, Copy, Debug)]
pub struct TeleportAction {
    pub position: Vec3,
}

#[derive(Event, Clone, Copy, Debug)]
pub struct LookAtAction {
    pub target: Vec3,
}

#[derive(Event, Clone, Copy, Debug)]
pub struct VoxelEditAction {
    pub world_voxel: [i32; 3],
    pub block_id: u32,
}

#[derive(Event, Clone, Copy, Debug)]
pub struct CycleSelectedBlockAction {
    pub delta: i32,
    pub from_mouse_wheel: bool,
}

#[derive(Event, Clone, Copy, Debug)]
pub struct SpawnMobAction;

pub struct EcsWorld {
    pub world: World,
    pub player_entity: Option<Entity>,
    pre_fixed_schedule: Schedule,
    fixed_schedule: Schedule,
    post_fixed_schedule: Schedule,
}

impl Default for EcsWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl EcsWorld {
    pub fn new() -> Self {
        let mut world = World::new();
        world.insert_resource(InputState::default());
        world.insert_resource(FixedTimeAccumulator::default());
        world.insert_resource(SimulationClock::default());
        world.insert_resource(WorldClock::default());
        world.insert_resource(GameplayState::default());
        world.insert_resource(PendingWorldCommands::default());
        world.insert_resource(ParticleSpawnQueue::default());
        world.insert_resource(crate::audio_events::AudioRequestQueue::default());
        world.insert_resource(crate::audio_events::AudioActorTracker::default());
        world.insert_resource(crate::audio_events::AudioCatalogHandle::default());
        world.insert_resource(NeighborCascadeTracker::default());
        world.insert_resource(InterpolatedRenderPose::default());
        world.insert_resource(Messages::<MouseDelta>::default());
        world.insert_resource(Messages::<GameCollisionEvent>::default());
        world.insert_resource(PhysicsWorld::new());
        world.insert_resource(VoxelColliderCache::default());
        world.insert_resource(VoxelEntityIndex::default());
        world.insert_resource(DormantVoxelStore::default());
        world.insert_resource(StructureEntityIndex::default());
        world.insert_resource(DormantStructureStore::default());
        world.insert_resource(ScannedPrefabChunks::default());
        world.insert_resource(EntityPrefabsCatalog::default());
        world.insert_resource(MobSpeciesCatalog::default());
        world.insert_resource(crate::biome_lookup::BiomeLookup::default());
        world.insert_resource(MobPathfinderQueue::default());
        world.insert_resource(VoxelReservationTable::default());
        world.insert_resource(DormantEntityStore::default());
        world.insert_resource(MobRenderProxyBuffer::default());
        world.insert_resource(crate::mob_render::MobRenderFrameData::default());
        world.insert_resource(crate::spatial_index::SpatialEntityGrid::default());
        world.insert_resource(crate::world_conditions::WorldConditionCatalog::default());
        world.insert_resource(crate::chunk_ticker::ChunkTickerRegistry::default());
        world.insert_resource(crate::wasm_ecs_runtime::ComponentReflectionCatalog::with_native_schemas());
        world.insert_resource(crate::voxel_explosion::ExplosionWavefrontQueue::default());
        world.insert_resource(crate::voxel_multiblock::BudgetedBfsQueue::default());
        world.insert_resource(crate::flora_tickers::NativeTickerCatalog::default());
        world.insert_resource(crate::mob_spawning::MobSpawnCatalog::default());
        world.insert_resource(crate::mob_ai::MobAttackQueue::default());
        world.insert_resource(MobSpawnerState {
            enabled: true,
            max_active: crate::mob::MOB_DEFAULT_MAX_ACTIVE,
            next_phase: 0,
            seeded_once: false,
        });
        world.insert_resource(WasmFrameContext::default());
        world.insert_resource(DynamicMessageBus::default());
        world.insert_resource(EventRouter::default());
        world.insert_resource(WasmEcsManager::default());
        world.insert_resource(crate::subvoxel_pool::SubvoxelShapePool::new(
            crate::config::SUBVOXEL_MAX_SHAPES_DEFAULT,
        ));
        world.insert_resource(crate::subvoxel_render::SubvoxelGeneratorRegistry::with_defaults());
        world.insert_resource(crate::subvoxel_render::SubvoxelWorldIndex::default());
        world.insert_resource(crate::subvoxel_render::SubvoxelRenderBuffer::default());
        world.insert_resource(crate::physics_world::SubvoxelColliderCache::default());
        world.insert_resource(WindState::default());
        world.insert_resource(crate::simulation_scheduler::SimulationScheduler::default());
        let component_registry = ComponentRegistry::with_native_components(&mut world);
        world.insert_resource(component_registry);

        world.add_observer(on_jump_action);
        world.add_observer(on_mouse_button_action);
        world.add_observer(on_teleport_action);
        world.add_observer(on_look_at_action);
        world.add_observer(on_voxel_edit_action);
        world.add_observer(on_cycle_selected_block);
        world.add_observer(on_spawn_mob_action);
        world.add_observer(on_remove_physics_handle);
        world.add_observer(on_add_voxel_position);
        world.add_observer(on_remove_voxel_position);
        world.add_observer(crate::subvoxel_render::on_add_subvoxel_instance_state);
        world.add_observer(crate::subvoxel_render::on_remove_subvoxel_instance_state);

        let mut fixed_schedule = Schedule::default();
        configure_fixed_tick_sets(&mut fixed_schedule);
        fixed_schedule.add_systems(
            (
                spawn_physics_bodies_system,
                sync_ecs_to_physics_system,
                step_physics_world_system,
                sync_physics_to_ecs_system,
                mob_locomotion_system,
                crate::spatial_index::update_spatial_entity_grid_system,
                crate::mob_anim::mob_animation_controller_system,
            )
                .chain()
                .in_set(FixedTickSet::EveryTick),
        );
        fixed_schedule.add_systems(
            (
                (
                    crate::mob_lifecycle::mob_death_system,
                    crate::mob_perception::mob_perception_system,
                    crate::mob_herd::mob_herd_alert_system,
                    mob_utility_ai_system,
                    crate::mob_ai::mob_attack_resolution_system,
                    mob_astar_step_system,
                    mob_steering_system,
                    crate::mob_aerial::mob_aerial_locomotion_system,
                    crate::mob_aquatic::mob_aquatic_locomotion_system,
                    crate::mob_aquatic::mob_shore_seek_system,
                )
                    .chain(),
                crate::voxel_explosion::explosion_wavefront_system,
                crate::block_behaviors::fuel_burner_tick_system,
                crate::block_behaviors::light_animator_system,
            )
                .chain()
                .in_set(FixedTickSet::Fast),
        );
        fixed_schedule.add_systems(
            (
                crate::chunk_ticker::chunk_ticker_step_system,
                crate::flora_tickers::flora_ticker_apply_system,
            )
                .chain()
                .run_if(crate::simulation_scheduler::on_scheduled_system(
                    crate::simulation_scheduler::ScheduledSystem::ChunkTickers,
                )),
        );
        fixed_schedule.add_systems(
            crate::mob_lifecycle::mob_growth_system.in_set(FixedTickSet::Medium),
        );
        fixed_schedule.add_systems(
            (
                crate::mob_lifecycle::mob_reproduction_system,
                crate::mob_spawning::mob_spawning_system,
            )
                .chain()
                .in_set(FixedTickSet::Slow),
        );

        let mut pre_fixed_schedule = Schedule::default();
        pre_fixed_schedule.add_systems((camera_look_system, player_movement_system).chain());

        let mut post_fixed_schedule = Schedule::default();
        post_fixed_schedule.add_systems(
            (
                route_wasm_events_system,
                consume_collision_events_system,
                sync_camera_rig_system,
                extract_render_pose_system,
                crate::mob_render::extract_mob_render_instances_system,
                extract_mob_render_proxies_system,
                crate::subvoxel_render::sync_subvoxel_render_instances_system,
            )
                .chain(),
        );

        Self {
            world,
            player_entity: None,
            pre_fixed_schedule,
            fixed_schedule,
            post_fixed_schedule,
        }
    }

    pub fn spawn_player(
        &mut self,
        position: Vec3,
        width: u32,
        height: u32,
        config: &Config,
    ) -> Entity {
        let camera = Camera::create(
            position,
            Vec3::new(-50.0, -90.0, 0.0),
            45.0,
            width,
            height,
            config,
        );
        let body_min = Vec3::new(
            camera.position.x - PLAYER_HALF_WIDTH,
            camera.position.y - PLAYER_EYE_HEIGHT,
            camera.position.z - PLAYER_HALF_WIDTH,
        );
        let initial_transform = Transform {
            position: camera.position,
            rotation: camera.rotation,
        };
        let initial_previous = PreviousTransform {
            position: camera.position,
            rotation: camera.rotation,
        };
        let initial_pose = InterpolatedRenderPose {
            position: camera.position,
            rotation: camera.rotation,
            direction: camera.direction,
            view_projection: camera.view_projection(),
            selected_block: self
                .world
                .resource::<GameplayState>()
                .manager
                .selected_block,
        };
        let entity = self
            .world
            .spawn((
                PlayerTag,
                MainCamera,
                PlayerController {
                    body_min,
                    previous_body_min: body_min,
                    velocity: Vec3::ZERO,
                    desired_velocity_xz: [0.0, 0.0],
                    grounded: false,
                    frozen: true,
                    pending_jump: false,
                    space_pressed: false,
                    jump_tracking: false,
                    jump_base_y: 0.0,
                    jump_apex_y: 0.0,
                },
                initial_transform,
                initial_previous,
                Velocity::default(),
                CameraRig { camera },
            ))
            .id();
        self.player_entity = Some(entity);
        *self.world.resource_mut::<InterpolatedRenderPose>() = initial_pose;
        entity
    }

    pub(crate) fn restore_player_pose(&mut self, position: Vec3, rotation: Vec3) {
        let Some(entity) = self.player_entity else {
            return;
        };
        let Some(mut camera_rig) = self.world.get_mut::<CameraRig>(entity) else {
            return;
        };
        camera_rig.camera.position = position;
        camera_rig.camera.rotation = rotation;
        camera_rig.camera.rotate(Vec3::ZERO);
        let camera = camera_rig.camera.clone();
        let body_min =
            position - Vec3::new(PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH);
        if let Some(mut controller) = self.world.get_mut::<PlayerController>(entity) {
            controller.body_min = body_min;
            controller.previous_body_min = body_min;
            controller.velocity = Vec3::ZERO;
            controller.grounded = false;
            controller.frozen = true;
        }
        if let Some(mut transform) = self.world.get_mut::<Transform>(entity) {
            transform.position = position;
            transform.rotation = camera.rotation;
        }
        if let Some(mut previous) = self.world.get_mut::<PreviousTransform>(entity) {
            previous.position = position;
            previous.rotation = camera.rotation;
        }
        let mut render_pose = self.world.resource_mut::<InterpolatedRenderPose>();
        render_pose.position = position;
        render_pose.rotation = camera.rotation;
        render_pose.direction = camera.direction;
        render_pose.view_projection = camera.view_projection();
        self.world.insert_resource(PlayerUnstuckPending);
    }

    pub fn destroy_player(&mut self, _voxel_engine: &VoxelEngine) {
        if let Some(entity) = self.player_entity.take() {
            let _ = self.world.despawn(entity);
        }
    }

    pub fn ingest_event_bus(
        &mut self,
        events: &mut EventBus,
        ui_capture_mouse: bool,
        ui_capture_keyboard: bool,
    ) -> FrameEventActions {
        let _zone = vox_tracy::zone_span("ecs_ingest_events");
        let drained = events.drain();
        {
            let mut input = self.world.resource_mut::<InputState>();
            input.pressed_keys.clear();
            input
                .pressed_keys
                .extend(events.pressed_keys().iter().copied());
            input.ui_capture_mouse = ui_capture_mouse;
            input.ui_capture_keyboard = ui_capture_keyboard;
        }

        let mut actions = FrameEventActions::default();
        for event in drained {
            #[cfg(debug_assertions)]
            crate::debug::journal::ecs_capture::record_input_event(&event);
            match (event.event_type, event.payload) {
                (EventType::CloseRequested, _) => {
                    actions.should_exit = true;
                }
                (EventType::ToggleTelemetry, _) => {
                    actions.toggle_telemetry = true;
                }
                (EventType::TelemetrySnapshot, _) => {
                    actions.take_telemetry_snapshot = true;
                }
                (EventType::Marker, EventPayload::Marker(marker)) => {
                    actions.marker = Some(marker);
                }
                (EventType::WaitStreamingIdle, _) => {}
                (EventType::KeyPress, EventPayload::Key(key)) => match key.key {
                    GLFW_KEY_ESCAPE => actions.toggle_ui_mode = true,
                    GLFW_KEY_F1 => actions.toggle_metrics = true,
                    GLFW_KEY_F3 => actions.toggle_restir_di = true,
                    GLFW_KEY_F4 => actions.toggle_hiz = true,
                    GLFW_KEY_F5 => actions.cycle_debug_light_mode = true,
                    GLFW_KEY_F6 => actions.toggle_torch = true,
                    GLFW_KEY_F8 => actions.toggle_telemetry = true,
                    GLFW_KEY_F9 => actions.take_telemetry_snapshot = true,
                    GLFW_KEY_F10 => actions.toggle_gi = true,
                    GLFW_KEY_F11 => actions.toggle_fullscreen = true,
                    GLFW_KEY_F12 => actions.cycle_gi_debug_view = true,
                    GLFW_KEY_SPACE => {
                        self.world.trigger(JumpAction { pressed: true });
                    }
                    GLFW_KEY_E => {
                        self.world.trigger(SpawnMobAction);
                    }
                    GLFW_KEY_TAB => actions.toggle_selector_modal = true,
                    key_code if !ui_capture_keyboard => {
                        if let Some(slot_index) = hotbar_slot_for_key(key_code) {
                            self.select_hotbar_slot(slot_index);
                        }
                    }
                    _ => {}
                },
                (EventType::KeyRelease, EventPayload::Key(key)) => {
                    if key.key == GLFW_KEY_SPACE {
                        self.world.trigger(JumpAction { pressed: false });
                    }
                }
                (EventType::MouseMove, EventPayload::MouseMove(motion)) => {
                    self.world
                        .resource_mut::<Messages<MouseDelta>>()
                        .write(MouseDelta {
                            delta_x: motion.dx,
                            delta_y: motion.dy,
                        });
                }
                (EventType::MouseButton, EventPayload::MouseButton(button)) => {
                    self.world.trigger(MouseButtonAction {
                        button: button.button,
                        pressed: button.press,
                    });
                }
                (EventType::TeleportTo, EventPayload::Vec3f(payload)) => {
                    self.world.trigger(TeleportAction {
                        position: Vec3::from_array(payload.vector),
                    });
                }
                (EventType::LookAt, EventPayload::Vec3f(payload)) => {
                    self.world.trigger(LookAtAction {
                        target: Vec3::from_array(payload.vector),
                    });
                }
                (EventType::AddBlock, EventPayload::Vec3i(payload)) => {
                    self.world.trigger(VoxelEditAction {
                        world_voxel: payload.vector,
                        block_id: payload.block_id.max(1),
                    });
                }
                (EventType::RemoveBlock, EventPayload::Vec3i(payload)) => {
                    self.world.trigger(VoxelEditAction {
                        world_voxel: payload.vector,
                        block_id: 0,
                    });
                }
                _ => {}
            }
        }
        actions
    }

    pub fn configure_subvoxel_pool(&mut self, max_shapes: u32) {
        self.world
            .insert_resource(crate::subvoxel_pool::SubvoxelShapePool::new(max_shapes));
    }

    pub fn subvoxel_render_instances(&self) -> &[crate::voxel_types::SubvoxelRenderInstance] {
        self.world
            .resource::<crate::subvoxel_render::SubvoxelRenderBuffer>()
            .instances
            .as_slice()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_subvoxel_gpu(
        &mut self,
        gpu: &crate::vulkan::GpuContext,
        command_buffer: ash::vk::CommandBuffer,
        frame_index: u32,
        completed_graphics_timeline: u64,
        next_graphics_timeline: u64,
        subvoxel_gpu: &crate::subvoxel_pool::SubvoxelGpu,
        render_radius_chunks: u32,
    ) -> u32 {
        self.world
            .resource_mut::<crate::subvoxel_render::SubvoxelRenderBuffer>()
            .last_submitted_timeline = next_graphics_timeline;
        {
            let mut pool = self
                .world
                .resource_mut::<crate::subvoxel_pool::SubvoxelShapePool>();
            pool.collect_completed(completed_graphics_timeline);
            subvoxel_gpu.record_pending_uploads(gpu, command_buffer, frame_index, &mut pool);
        }
        let instances = self
            .world
            .resource::<crate::subvoxel_render::SubvoxelRenderBuffer>()
            .instances
            .as_slice();
        subvoxel_gpu.write_frame_instances(gpu, frame_index, instances, render_radius_chunks)
    }

    pub fn trigger_cycle_selected_block(&mut self, delta: i32, from_mouse_wheel: bool) {
        self.world.trigger(CycleSelectedBlockAction {
            delta,
            from_mouse_wheel,
        });
    }

    pub fn load_wasm_mods(&mut self, voxel_engine: &VoxelEngine, assets: &VoxelAssets) {
        self.world
            .insert_resource(MirrorHandle(Arc::clone(voxel_engine.mirror())));
        self.world.insert_resource(
            crate::wasm_ecs_runtime::ProvenanceSnapshotHandle(voxel_engine.provenance_snapshot()),
        );
        self.world.insert_resource(
            crate::wasm_ecs_runtime::StructureProtectionHandle(voxel_engine.multiblock_handle()),
        );
        if let Some(mut conditions) = self
            .world
            .get_resource_mut::<crate::world_conditions::WorldConditionCatalog>()
        {
            conditions.set_provenance_snapshot(voxel_engine.provenance_snapshot());
        }
        self.world
            .insert_resource(FluidHandle(voxel_engine.fluid_bridge()));
        self.world.insert_resource(
            crate::biome_lookup::BiomeLookup::from_assets(
                assets,
                Some(voxel_engine.biome_probe_bridge()),
            ),
        );
        let mut block_map = HashMap::with_capacity(assets.block_names.len());
        for (index, name) in assets.block_names.iter().enumerate() {
            block_map.insert(name.clone(), index as u32);
        }
        let mut block_tags: HashMap<u64, Vec<u32>> = HashMap::new();
        for entry in &assets.block_tags {
            if let Some(&block_id) = block_map.get(&entry.block_name) {
                let hash = vox_mod_abi::fnv1a_64_hash(entry.tag_name.as_bytes());
                let list = block_tags.entry(hash).or_default();
                if !list.contains(&block_id) {
                    list.push(block_id);
                    list.sort_unstable();
                }
            }
        }
        self.world
            .insert_resource(BlockNameLookup(Arc::new(block_map)));
        self.world
            .insert_resource(BlockTagLookup(Arc::new(block_tags)));
        let mut mob_tags: HashMap<u64, Vec<u32>> = HashMap::new();
        for entry in &assets.mob_tags {
            if let Some(species_id) = assets
                .mob_species
                .iter()
                .position(|species| species.species_name == entry.species_name)
                .map(|index| index as u32)
            {
                let hash = vox_mod_abi::fnv1a_64_hash(entry.tag_name.as_bytes());
                let list = mob_tags.entry(hash).or_default();
                if !list.contains(&species_id) {
                    list.push(species_id);
                    list.sort_unstable();
                }
            }
        }
        let mob_tags_arc = Arc::new(mob_tags);
        self.world
            .insert_resource(MobTagLookup(Arc::clone(&mob_tags_arc)));
        let grid_mob_tags = mob_tags_arc
            .iter()
            .map(|(&hash, list)| (hash, list.iter().map(|&id| id as u16).collect()))
            .collect();
        self.world
            .resource_mut::<crate::spatial_index::SpatialEntityGrid>()
            .set_mob_tag_members(grid_mob_tags);
        let mut structure_map = HashMap::with_capacity(assets.structure_names.len());
        for (index, name) in assets.structure_names.iter().enumerate() {
            structure_map.insert(name.clone(), index as u32);
        }
        let mut structure_tags: HashMap<u64, Vec<u32>> = HashMap::new();
        for entry in &assets.structure_tags {
            if let Some(&structure_id) = structure_map.get(&entry.structure_name) {
                let hash = vox_mod_abi::fnv1a_64_hash(entry.tag_name.as_bytes());
                let list = structure_tags.entry(hash).or_default();
                if !list.contains(&structure_id) {
                    list.push(structure_id);
                    list.sort_unstable();
                }
            }
        }
        self.world
            .insert_resource(ParticleEffectLookup(Arc::clone(&assets.particle_catalog)));
        self.world
            .insert_resource(crate::audio_events::AudioCatalogHandle(Arc::clone(
                &assets.audio_catalog,
            )));
        self.world
            .insert_resource(StructureTagLookup(Arc::new(structure_tags)));
        self.world
            .insert_resource(StructureNameLookup(Arc::new(structure_map)));
        self.world
            .insert_resource(EntityPrefabsCatalog::from_assets(assets));
        let mut conditions = crate::world_conditions::WorldConditionCatalog::from_assets(assets);
        if let Some(handle) = self
            .world
            .get_resource::<crate::wasm_ecs_runtime::ProvenanceSnapshotHandle>()
        {
            conditions.set_provenance_snapshot(Arc::clone(&handle.0));
        }
        let native_tickers =
            crate::flora_tickers::NativeTickerCatalog::from_assets(assets, &mut conditions);
        {
            let mut ticker_registry = self
                .world
                .resource_mut::<crate::chunk_ticker::ChunkTickerRegistry>();
            native_tickers.register_interest(&mut ticker_registry);
        }
        self.world.insert_resource(conditions);
        self.world.insert_resource(native_tickers);
        self.world.resource_mut::<WasmFrameContext>().world_seed =
            assets.biomes.globals.semente as u64;

        let mut manager = self
            .world
            .remove_resource::<WasmEcsManager>()
            .unwrap_or_default();
        for module in &assets.ecs_wasm_modules {
            if let Some(mut catalog) = self
                .world
                .get_resource_mut::<crate::wasm_ecs_runtime::ComponentReflectionCatalog>()
            {
                catalog.register_from_wasm(&module.wasm_bytes);
            }
            if let Err(error) = manager.load_and_schedule_module(
                &mut self.world,
                &mut self.fixed_schedule,
                &mut self.post_fixed_schedule,
                &module.mod_id,
                &module.module_name,
                &module.wasm_bytes,
            ) {
                tracing::error!(
                    "WASM ECS: falha ao carregar '{}:{}': {}",
                    module.mod_id,
                    module.module_name,
                    error
                );
            }
        }
        self.world.insert_resource(manager);
    }

    pub fn prepare_for_streaming_reload(&mut self) {
        self.world
            .resource_mut::<WindState>()
            .forget_world();
        let _ = self.world.remove_resource::<MirrorHandle>();
        let _ = self.world.remove_resource::<FluidHandle>();
        self.world
            .resource_scope(|world, mut cache: Mut<VoxelColliderCache>| {
                let mut physics_world = world.resource_mut::<PhysicsWorld>();
                cache.clear(&mut physics_world);
            });
        self.world.resource_scope(
            |world, mut cache: Mut<crate::physics_world::SubvoxelColliderCache>| {
                let mut physics_world = world.resource_mut::<PhysicsWorld>();
                cache.clear(&mut physics_world);
            },
        );
    }

    pub fn configure_job_system(&mut self, job_system: Arc<crate::job_system::JobSystem>) {
        self.world
            .resource_mut::<WindState>()
            .configure_job_system(Arc::clone(&job_system));
        self.world
            .resource_mut::<VoxelColliderCache>()
            .configure_job_system(job_system);
    }

    pub fn apply_scheduler_config(
        &mut self,
        config: &vox_config::SimulationSchedulerConfig,
    ) {
        self.world
            .resource_mut::<crate::simulation_scheduler::SimulationScheduler>()
            .apply_config(config);
        self.world
            .resource_mut::<WindState>()
            .apply_scheduler_config(config);
    }

    pub fn shutdown_background_jobs(&mut self) {
        self.world.resource_mut::<WindState>().stop_jobs();
        self.world
            .resource_mut::<VoxelColliderCache>()
            .shutdown_jobs();
    }

    pub fn shutdown_wasm_mods(&mut self) {
        let _ = self.world.remove_resource::<WasmEcsManager>();
        let _ = self.world.remove_resource::<MirrorHandle>();
        let _ = self.world.remove_resource::<FluidHandle>();
        let _ = self.world.remove_resource::<BlockNameLookup>();
        let _ = self.world.remove_resource::<BlockTagLookup>();
        let _ = self.world.remove_resource::<MobTagLookup>();
        let _ = self.world.remove_resource::<StructureTagLookup>();
        let _ = self.world.remove_resource::<StructureNameLookup>();
    }

    fn ensure_world_handles(&mut self, voxel_engine: &VoxelEngine) {
        if !self.world.contains_resource::<MirrorHandle>() {
            self.world
                .insert_resource(MirrorHandle(Arc::clone(voxel_engine.mirror())));
        }
        if !self
            .world
            .contains_resource::<crate::wasm_ecs_runtime::ProvenanceSnapshotHandle>()
        {
            self.world.insert_resource(
                crate::wasm_ecs_runtime::ProvenanceSnapshotHandle(
                    voxel_engine.provenance_snapshot(),
                ),
            );
        }
        if !self
            .world
            .contains_resource::<crate::wasm_ecs_runtime::StructureProtectionHandle>()
        {
            self.world.insert_resource(
                crate::wasm_ecs_runtime::StructureProtectionHandle(
                    voxel_engine.multiblock_handle(),
                ),
            );
        }
        if let Some(mut conditions) = self
            .world
            .get_resource_mut::<crate::world_conditions::WorldConditionCatalog>()
        {
            conditions.set_provenance_snapshot(voxel_engine.provenance_snapshot());
        }
        if !self.world.contains_resource::<FluidHandle>() {
            self.world
                .insert_resource(FluidHandle(voxel_engine.fluid_bridge()));
        }
    }

    fn sync_physics_colliders_for_step(
        &mut self,
        voxel_engine: &VoxelEngine,
        assets: &VoxelAssets,
    ) -> usize {
        let camera_chunk = chunk_coordinate_from_world(self.render_pose().position.to_array());
        let mut focus_chunks = vec![camera_chunk];
        for transform in self
            .world
            .query_filtered::<&Transform, With<crate::physics_world::RigidBodyDesc>>()
            .iter(&self.world)
        {
            let chunk = chunk_coordinate_from_world(transform.position.to_array());
            if !focus_chunks.contains(&chunk) {
                focus_chunks.push(chunk);
            }
        }
        let collider_budget = {
            let current_tick = self.world.resource::<SimulationClock>().tick;
            let scheduler = self
                .world
                .resource::<crate::simulation_scheduler::SimulationScheduler>();
            let budget =
                scheduler.budget(crate::simulation_scheduler::ScheduledSystem::PhysicsColliders);
            let due = current_tick == 0
                || scheduler.is_due(
                    crate::simulation_scheduler::ScheduledSystem::PhysicsColliders,
                    current_tick,
                );
            if due { budget } else { 0 }
        };
        let rebuilt_chunks = {
            let mirror = voxel_engine.mirror().read();
            self.world
                .resource_scope(|world, mut cache: Mut<VoxelColliderCache>| {
                    let mut physics_world = world.resource_mut::<PhysicsWorld>();
                    cache.sync_from_mirror_async(
                        &mut physics_world,
                        &mirror,
                        &focus_chunks,
                        2,
                        collider_budget,
                        600,
                    )
                })
        };
        {
            let subvoxel_instances: Vec<(
                [i32; 3],
                u32,
                crate::subvoxel_pool::SubvoxelShapeId,
                u8,
            )> = self
                .world
                .query::<(
                    &VoxelPosition,
                    &VoxelBlockId,
                    &crate::subvoxel_render::SubvoxelInstanceState,
                )>()
                .iter(&self.world)
                .map(|(pos, block_id, state)| (pos.0, block_id.0, state.shape_id, state.rotation_yaw))
                .collect();
            self.world.resource_scope(
                |world, mut cache: Mut<crate::physics_world::SubvoxelColliderCache>| {
                    world.resource_scope(
                        |world, pool: Mut<crate::subvoxel_pool::SubvoxelShapePool>| {
                            let mut physics_world = world.resource_mut::<PhysicsWorld>();
                            cache.sync_from_subvoxels(
                                &mut physics_world,
                                &pool,
                                assets,
                                &subvoxel_instances,
                                camera_chunk,
                                4,
                                crate::config::SUBVOXEL_EXACT_COLLIDER_REBUILD_BUDGET_DEFAULT
                                    as usize,
                            );
                        },
                    );
                },
            );
        }
        rebuilt_chunks
    }

    pub fn step_and_update(
        &mut self,
        frame_delta_seconds: f32,
        voxel_engine: &VoxelEngine,
        assets: &VoxelAssets,
    ) {
        self.ensure_world_handles(voxel_engine);
        let rebuilt_chunks = self.sync_physics_colliders_for_step(voxel_engine, assets);

        {
            let _sync_zone = vox_tracy::zone_span("ecs_stateful_sync");
            let deferred_neighbors = {
                let mut tracker = self.world.resource_mut::<NeighborCascadeTracker>();
                tracker.depth_this_tick = 0;
                std::mem::take(&mut tracker.deferred_changes)
            };
            for (world_voxel, old_block_id, new_block_id, cause) in deferred_neighbors {
                emit_neighbor_changed_for_edit(
                    &mut self.world,
                    world_voxel,
                    old_block_id,
                    new_block_id,
                    cause,
                );
            }
            let mut lifecycle_events = Vec::new();
            voxel_engine.drain_lifecycle_events(&mut lifecycle_events);
            let has_chunk_unloads = lifecycle_events
                .iter()
                .any(|event| matches!(event, WorldLifecycleEvent::ChunkUnloaded { .. }));
            let mut mob_chunk_index = if has_chunk_unloads {
                MobChunkIndex::build(&mut self.world)
            } else {
                MobChunkIndex::default()
            };
            for event in lifecycle_events {
                #[cfg(debug_assertions)]
                crate::debug::journal::ecs_capture::record_lifecycle_event(&event);
                match event {
                    WorldLifecycleEvent::VoxelEdited {
                        world_voxel,
                        old_block_id,
                        new_block_id,
                        cause,
                    } => {
                        clear_voxel_entity_at(&mut self.world, world_voxel);
                        if new_block_id != 0
                            && let Some(def) = assets.registry.get(new_block_id as usize)
                            && (def.flags & crate::voxel_types::BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY)
                                != 0
                        {
                            let entity = spawn_block_prefab_entity(
                                &mut self.world,
                                world_voxel,
                                new_block_id,
                                assets.block_prefabs(new_block_id),
                            );
                            if (def.flags & crate::voxel_types::BLOCK_DEFINITION_FLAG_SUBVOXEL) != 0
                            {
                                let block_name = assets
                                    .block_names
                                    .get(new_block_id as usize)
                                    .map(String::as_str)
                                    .unwrap_or(
                                        crate::subvoxel_render::SUBVOXEL_GENERATOR_FILAMENT_PLANT,
                                    );
                                let mut entity_mut = self.world.entity_mut(entity);
                                entity_mut.insert(
                                    crate::subvoxel_render::SubvoxelInstanceState::default(),
                                );
                                if !entity_mut.contains::<crate::subvoxel_render::SubvoxelRecipe>() {
                                    entity_mut.insert(
                                        crate::subvoxel_render::default_subvoxel_recipe_for_voxel(
                                            world_voxel,
                                            block_name,
                                        ),
                                    );
                                }
                            }
                            mob_chunk_index.track(&self.world, entity);
                        } else if new_block_id != 0
                            && assets.block_is_subvoxel(new_block_id)
                        {
                            let chunk = chunk_coordinate_from_world([
                                world_voxel[0] as f32,
                                world_voxel[1] as f32,
                                world_voxel[2] as f32,
                            ]);
                            let tick = self.world.resource::<SimulationClock>().tick;
                            let block_name = assets
                                .block_names
                                .get(new_block_id as usize)
                                .map(String::as_str)
                                .unwrap_or(
                                    crate::subvoxel_render::SUBVOXEL_GENERATOR_FILAMENT_PLANT,
                                );
                            self.world.spawn((
                                VoxelPosition(world_voxel),
                                VoxelChunk(chunk),
                                VoxelBlockId(new_block_id),
                                LastSimulatedTick(tick),
                                crate::subvoxel_render::default_subvoxel_recipe_for_voxel(
                                    world_voxel,
                                    block_name,
                                ),
                                crate::subvoxel_render::SubvoxelInstanceState::default(),
                            ));
                        }
                        if let Some(request) = crate::audio_events::block_edit_request(
                            world_voxel,
                            old_block_id,
                            new_block_id,
                            cause,
                        ) {
                            crate::audio_events::push_audio_request(&mut self.world, request);
                        }
                        let msg_name = if new_block_id == 0 {
                            vox_mod_abi::MESSAGE_BLOCK_BROKEN
                        } else {
                            vox_mod_abi::MESSAGE_BLOCK_PLACED
                        };
                        let payload = vox_mod_abi::BlockChangedMessage {
                            x: world_voxel[0],
                            y: world_voxel[1],
                            z: world_voxel[2],
                            old_block_id,
                            new_block_id,
                            cause,
                            flags: 0,
                            reserved: 0,
                        };
                        {
                            let mut bus = self.world.resource_mut::<DynamicMessageBus>();
                            if let Some(handle) = bus.handle_by_name(msg_name) {
                                bus.push_current(handle, bytemuck::bytes_of(&payload));
                            }
                        }
                        emit_neighbor_changed_for_edit(
                            &mut self.world,
                            world_voxel,
                            old_block_id,
                            new_block_id,
                            cause,
                        );
                        crate::block_behaviors::evaluate_neighbor_support_collapse(
                            &mut self.world,
                            world_voxel,
                            cause,
                        );
                        if new_block_id == 0
                            && old_block_id != 0
                            && cause != vox_mod_abi::EDIT_CAUSE_EXPLOSION
                            && let Some(explosive) = self
                                .world
                                .resource::<crate::world_conditions::WorldConditionCatalog>()
                                .block_rules(old_block_id)
                                .and_then(|rules| rules.explosive)
                            && explosive.trigger_on_broken
                        {
                            self.world
                                .resource_mut::<crate::voxel_explosion::ExplosionWavefrontQueue>()
                                .enqueue_detonation(crate::voxel_explosion::ExplosionRequest {
                                    center: world_voxel,
                                    power: explosive.power,
                                    radius: explosive.radius,
                                    knockback_impulse: explosive.knockback_impulse,
                                    entity_damage: explosive.entity_damage,
                                    delay_ticks: explosive.fuse_ticks,
                                    break_blocks: true,
                                });
                        }
                    }
                    WorldLifecycleEvent::VoxelEditRefused {
                        world_voxel,
                        attempted_block_id,
                        cause,
                    } => {
                        let current_tick = self.world.resource::<WasmFrameContext>().tick;
                        self.world
                            .resource_mut::<crate::flora_tickers::NativeTickerCatalog>()
                            .record_refused_voxel(world_voxel, current_tick);
                        if cause == vox_mod_abi::EDIT_CAUSE_PLAYER && attempted_block_id == 0 {
                            crate::audio_events::push_block_hit(&mut self.world, world_voxel);
                        }
                        let payload = vox_mod_abi::VoxelEditRefusedMessage {
                            x: world_voxel[0],
                            y: world_voxel[1],
                            z: world_voxel[2],
                            attempted_block_id,
                            cause,
                            reserved: [0; 3],
                        };
                        let mut bus = self.world.resource_mut::<DynamicMessageBus>();
                        if let Some(handle) =
                            bus.handle_by_name(vox_mod_abi::MESSAGE_VOXEL_EDIT_REFUSED)
                        {
                            bus.push_current(handle, bytemuck::bytes_of(&payload));
                        }
                    }
                    WorldLifecycleEvent::StructureSpawned { instance } => {
                        if let Some(entity) = spawn_or_hydrate_structure_entity(
                            &mut self.world,
                            instance,
                            assets.structure_prefabs(instance.structure_id),
                        ) {
                            mob_chunk_index.track(&self.world, entity);
                        }
                        publish_structure_lifecycle_message(
                            &mut self.world,
                            vox_mod_abi::MESSAGE_STRUCTURE_SPAWNED,
                            instance,
                        );
                    }
                    WorldLifecycleEvent::StructureUnloaded { instance } => {
                        publish_structure_lifecycle_message(
                            &mut self.world,
                            vox_mod_abi::MESSAGE_STRUCTURE_UNLOADED,
                            instance,
                        );
                        dehydrate_structure_entity(&mut self.world, instance);
                    }
                    WorldLifecycleEvent::StructureVoxelBroken {
                        instance,
                        world_voxel,
                        old_block_id,
                        new_block_id,
                    } => {
                        publish_structure_voxel_message(
                            &mut self.world,
                            vox_mod_abi::MESSAGE_STRUCTURE_VOXEL_BROKEN,
                            instance,
                            world_voxel,
                            old_block_id,
                            new_block_id,
                        );
                    }
                    WorldLifecycleEvent::StructureVoxelReplaced {
                        instance,
                        world_voxel,
                        old_block_id,
                        new_block_id,
                    } => {
                        publish_structure_voxel_message(
                            &mut self.world,
                            vox_mod_abi::MESSAGE_STRUCTURE_VOXEL_REPLACED,
                            instance,
                            world_voxel,
                            old_block_id,
                            new_block_id,
                        );
                    }
                    WorldLifecycleEvent::ChunkUnloaded { coordinate } => {
                        let current_tick = self.world.resource::<SimulationClock>().tick;
                        self.world
                            .resource_mut::<crate::chunk_ticker::ChunkTickerRegistry>()
                            .record_chunk_unloaded(coordinate, current_tick);
                        dehydrate_chunk(&mut self.world, coordinate);
                        mob_chunk_index.dehydrate_chunk(&mut self.world, coordinate);
                        let payload = vox_mod_abi::ChunkLifecycleMessage {
                            chunk_x: coordinate[0],
                            chunk_y: coordinate[1],
                            chunk_z: coordinate[2],
                            reserved: 0,
                        };
                        let mut bus = self.world.resource_mut::<DynamicMessageBus>();
                        if let Some(handle) =
                            bus.handle_by_name(vox_mod_abi::MESSAGE_CHUNK_UNLOADED)
                        {
                            bus.push_current(handle, bytemuck::bytes_of(&payload));
                        }
                    }
                    WorldLifecycleEvent::ChunkLoaded { coordinate } => {
                        let current_tick = self.world.resource::<SimulationClock>().tick;
                        self.world
                            .resource_mut::<crate::chunk_ticker::ChunkTickerRegistry>()
                            .record_chunk_loaded(coordinate, current_tick);
                        hydrate_chunk(&mut self.world, coordinate);
                        for entity in scan_chunk_block_prefabs(&mut self.world, coordinate, assets)
                        {
                            mob_chunk_index.track(&self.world, entity);
                        }
                        mob_chunk_index.hydrate_chunk(&mut self.world, coordinate);
                        let payload = vox_mod_abi::ChunkLifecycleMessage {
                            chunk_x: coordinate[0],
                            chunk_y: coordinate[1],
                            chunk_z: coordinate[2],
                            reserved: 0,
                        };
                        let mut bus = self.world.resource_mut::<DynamicMessageBus>();
                        if let Some(handle) = bus.handle_by_name(vox_mod_abi::MESSAGE_CHUNK_LOADED)
                        {
                            bus.push_current(handle, bytemuck::bytes_of(&payload));
                        }
                    }
                }
            }
        }

        {
            let _pre_fixed_zone = vox_tracy::zone_span("ecs_pre_fixed");
            self.pre_fixed_schedule.run(&mut self.world);
        }

        let fixed_steps = self
            .world
            .resource_mut::<FixedTimeAccumulator>()
            .advance(frame_delta_seconds);
        let fixed_dt = self
            .world
            .resource::<FixedTimeAccumulator>()
            .fixed_delta_seconds;
        if fixed_steps > 0 {
            let _fixed_zone = vox_tracy::zone_span("ecs_fixed_step");
            if rebuilt_chunks > 0 {
                let _ = self.world.resource_mut::<PhysicsWorld>().step(0.0);
            }
            for _ in 0..fixed_steps {
                let _tick_zone = vox_tracy::zone_span("ecs_fixed_tick");
                let current_tick = {
                    let mut clock = self.world.resource_mut::<SimulationClock>();
                    clock.advance_tick();
                    clock.tick
                };
                let (day_fraction, day_index, phase_change) = {
                    let mut world_clock = self.world.resource_mut::<WorldClock>();
                    (
                        world_clock.day_fraction(current_tick),
                        world_clock.day_index(current_tick),
                        world_clock.poll_phase_change(current_tick),
                    )
                };
                if let Some(mut conditions) = self
                    .world
                    .get_resource_mut::<crate::world_conditions::WorldConditionCatalog>()
                {
                    conditions.set_day_fraction(day_fraction);
                }
                if let Some((previous_phase, current_phase)) = phase_change {
                    let payload = vox_mod_abi::DayPhaseChangedMessage {
                        day_index,
                        day_fraction,
                        previous_phase: previous_phase as u8,
                        current_phase: current_phase as u8,
                        reserved: 0,
                    };
                    let mut bus = self.world.resource_mut::<DynamicMessageBus>();
                    if let Some(handle) =
                        bus.handle_by_name(vox_mod_abi::MESSAGE_DAY_PHASE_CHANGED)
                    {
                        bus.push_current(handle, bytemuck::bytes_of(&payload));
                    }
                }
                #[cfg(debug_assertions)]
                crate::debug::journal::set_current_tick(current_tick);
                self.advance_wind(current_tick, fixed_dt);
                {
                    let mut frame_ctx = self.world.resource_mut::<WasmFrameContext>();
                    frame_ctx.dt = frame_delta_seconds;
                    frame_ctx.fixed_delta_seconds = fixed_dt;
                    frame_ctx.tick = current_tick;
                    frame_ctx.elapsed_seconds += fixed_dt as f64;
                }
                self.step_player_character_controller(fixed_dt, voxel_engine);
                self.fixed_schedule.run(&mut self.world);
                #[cfg(debug_assertions)]
                crate::debug::journal::ecs_capture::capture_fixed_tick(&mut self.world);
            }
        } else if rebuilt_chunks > 0 {
            let _ = self.world.resource_mut::<PhysicsWorld>().step(0.0);
        }

        {
            let current_tick = self.world.resource::<SimulationClock>().tick;
            let mut frame_ctx = self.world.resource_mut::<WasmFrameContext>();
            frame_ctx.dt = frame_delta_seconds;
            frame_ctx.fixed_delta_seconds = fixed_dt;
            frame_ctx.tick = current_tick;
        }

        {
            let _update_zone = vox_tracy::zone_span("ecs_update");
            self.post_fixed_schedule.run(&mut self.world);
        }

        let mut pending =
            std::mem::take(&mut *self.world.resource_mut::<PendingWorldCommands>());
        self.world
            .resource_mut::<ParticleSpawnQueue>()
            .push_requests(&mut pending.particle_spawns);
        self.world
            .resource_mut::<crate::audio_events::AudioRequestQueue>()
            .push_requests(&mut pending.audio_requests);
        for (world_voxel, block_id) in pending.block_edit_requests {
            let cause = pending
                .block_edit_causes
                .get(&world_voxel)
                .copied()
                .unwrap_or(vox_mod_abi::EDIT_CAUSE_UNKNOWN);
            voxel_engine.request_voxel_edit_with_cause(world_voxel, block_id, cause);
        }
        apply_pending_radial_impulses(&mut self.world, &pending.radial_impulses);
        if !pending.detonations.is_empty() {
            let mut queue = self
                .world
                .resource_mut::<crate::voxel_explosion::ExplosionWavefrontQueue>();
            for req in pending.detonations {
                queue.enqueue_detonation(req);
            }
        }
        apply_pending_nav_commands(
            &mut self.world,
            voxel_engine,
            &pending.nav_requests,
            &pending.nav_reservations,
            &pending.nav_releases,
        );

        let player_body_min = self
            .player_entity
            .and_then(|entity| self.world.get::<PlayerController>(entity))
            .map(|controller| controller.body_min.to_array())
            .unwrap_or([0.0; 3]);
        let player_entity_bits = self.player_entity.map_or(0, Entity::to_bits);
        let conditions_snapshot = (!pending.mouse_press_requests.is_empty()).then(|| {
            self.world
                .get_resource::<crate::world_conditions::WorldConditionCatalog>()
                .cloned()
                .unwrap_or_default()
        });
        let block_tags_snapshot = self
            .world
            .get_resource::<BlockTagLookup>()
            .map(|lookup| Arc::clone(&lookup.0))
            .unwrap_or_default();
        for spawn_req in pending.structure_spawns {
            let replaceable_ids = if spawn_req.replaceable_tag_hash != 0 {
                block_tags_snapshot
                    .get(&spawn_req.replaceable_tag_hash)
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
            } else {
                &[]
            };
            let allowed = if spawn_req.cause == vox_mod_abi::EDIT_CAUSE_GROWTH {
                !spawn_req.require_clearance
                    || voxel_engine.can_spawn_growth_structure(
                        spawn_req.structure_id,
                        spawn_req.anchor,
                        spawn_req.rotation_yaw,
                        replaceable_ids,
                    )
            } else {
                !spawn_req.require_clearance
                    || voxel_engine.can_spawn_structure_with_clearance(
                        spawn_req.structure_id,
                        spawn_req.anchor,
                        spawn_req.rotation_yaw,
                        replaceable_ids,
                    )
            };
            if allowed {
                let _ = voxel_engine.request_structure_spawn(
                    spawn_req.structure_id,
                    spawn_req.anchor,
                    spawn_req.rotation_yaw,
                    spawn_req.instance_seed,
                    spawn_req.cause,
                );
            }
        }
        {
            let wasm_manager = self.world.remove_resource::<WasmEcsManager>();
            let mut gameplay_state = self.world.resource_mut::<GameplayState>();
            if pending.cycle_block_delta != 0 {
                gameplay_state
                    .manager
                    .cycle_selected_block(assets, pending.cycle_block_delta);
            }
            if let Some(ref conditions_snapshot) = conditions_snapshot {
                for button in pending.mouse_press_requests {
                    gameplay_state.manager.mouse_press_at_body_with_rules(
                        voxel_engine,
                        assets,
                        button,
                        player_body_min,
                        PLAYER_SIZE,
                        player_entity_bits,
                        conditions_snapshot,
                        &block_tags_snapshot,
                        |event| {
                            wasm_manager
                                .as_ref()
                                .map(|mgr| mgr.eval_before_block_place(event))
                                .unwrap_or_else(vox_mod_abi::EditGuardVerdict::allow)
                        },
                        |event| {
                            wasm_manager
                                .as_ref()
                                .map(|mgr| mgr.eval_before_block_break(event))
                                .unwrap_or_else(vox_mod_abi::EditGuardVerdict::allow)
                        },
                    );
                }
            }
            if let Some(mgr) = wasm_manager {
                self.world.insert_resource(mgr);
            }
        }

        let selected_block = self
            .world
            .resource::<GameplayState>()
            .manager
            .selected_block;
        self.world
            .resource_mut::<InterpolatedRenderPose>()
            .selected_block = selected_block;
        crate::audio_events::track_audio_actors(
            &mut self.world,
            self.player_entity,
            frame_delta_seconds,
        );

        self.world.resource_mut::<Messages<MouseDelta>>().update();
        self.world
            .resource_mut::<Messages<GameCollisionEvent>>()
            .update();
        self.world
            .resource_mut::<DynamicMessageBus>()
            .rotate_frame();
    }

    pub fn update_gameplay_target(
        &mut self,
        voxel_engine: &VoxelEngine,
        voxel_gpu: &VoxelGpu,
        frame_index: u32,
    ) {
        let pose = self.render_pose();
        let conditions = self
            .world
            .get_resource::<crate::world_conditions::WorldConditionCatalog>()
            .cloned()
            .unwrap_or_default();
        let block_tags = self
            .world
            .get_resource::<BlockTagLookup>()
            .map(|lookup| Arc::clone(&lookup.0))
            .unwrap_or_default();
        let target = {
            let subvoxel_index = self
                .world
                .resource::<crate::subvoxel_render::SubvoxelWorldIndex>();
            if subvoxel_index.is_empty() {
                voxel_engine.raycast(
                    pose.position.to_array(),
                    pose.direction.to_array(),
                    crate::gameplay::GAMEPLAY_REACH_DISTANCE,
                )
            } else {
                let pool = self
                    .world
                    .resource::<crate::subvoxel_pool::SubvoxelShapePool>();
                voxel_engine.raycast_with_subvoxels(
                    pose.position.to_array(),
                    pose.direction.to_array(),
                    crate::gameplay::GAMEPLAY_REACH_DISTANCE,
                    |pos, _block_id| {
                        let entity = subvoxel_index.get(pos)?;
                        let state = self
                            .world
                            .get::<crate::subvoxel_render::SubvoxelInstanceState>(entity)?;
                        let grid = pool.grid(state.shape_id)?;
                        Some((
                            grid,
                            state.rotation_yaw,
                            crate::voxel_types::SubvoxelCollisionMode::Exact,
                        ))
                    },
                )
            }
        };
        let mut gameplay_state = self.world.resource_mut::<GameplayState>();
        gameplay_state
            .manager
            .update_target_with_conditions_and_subvoxels(
                voxel_engine,
                voxel_gpu,
                frame_index,
                target,
                &conditions,
                &block_tags,
            );
    }

    pub fn resize_camera(&mut self, width: u32, height: u32, config: &Config) {
        if let Some(entity) = self.player_entity
            && let Some(mut camera_rig) = self.world.get_mut::<CameraRig>(entity)
        {
            camera_rig.camera.resize(width, height, config);
            let view_projection = camera_rig.camera.view_projection();
            self.world
                .resource_mut::<InterpolatedRenderPose>()
                .view_projection = view_projection;
        }
    }

    pub fn configure_mob_species(&mut self, assets: &VoxelAssets) {
        let catalog = MobSpeciesCatalog::from_assets(assets);
        let current_species = self
            .world
            .resource::<GameplayState>()
            .manager
            .selected_mob_species;
        if catalog.get(current_species).is_none() {
            self.world
                .resource_mut::<GameplayState>()
                .manager
                .set_selected_mob_species(MOB_SPECIES_HERBIVORE_ID);
        }
        self.world
            .insert_resource(crate::mob_spawning::MobSpawnCatalog(Arc::clone(
                &assets.mob_spawn_rules,
            )));
        self.world.insert_resource(catalog);
        self.world
            .resource_mut::<WindState>()
            .configure_content(assets);
        if !self
            .world
            .contains_resource::<crate::biome_lookup::BiomeLookup>()
        {
            self.world
                .insert_resource(crate::biome_lookup::BiomeLookup::from_assets(assets, None));
        }
        self.world
            .insert_resource(EntityPrefabsCatalog::from_assets(assets));
        let mut conditions = crate::world_conditions::WorldConditionCatalog::from_assets(assets);
        if let Some(handle) = self
            .world
            .get_resource::<crate::wasm_ecs_runtime::ProvenanceSnapshotHandle>()
        {
            conditions.set_provenance_snapshot(Arc::clone(&handle.0));
        }
        let native_tickers =
            crate::flora_tickers::NativeTickerCatalog::from_assets(assets, &mut conditions);
        {
            let mut ticker_registry = self
                .world
                .resource_mut::<crate::chunk_ticker::ChunkTickerRegistry>();
            native_tickers.register_interest(&mut ticker_registry);
        }
        self.world.insert_resource(conditions);
        self.world.insert_resource(native_tickers);
        self.world
            .resource_mut::<crate::mob_render::MobRenderFrameData>()
            .atlas = crate::mob_baker::BakedMobAtlas::build_from_assets(assets);
    }

    pub fn mob_render_proxies(&self) -> &[crate::voxel_types::MobProxyInstance] {
        self.world
            .resource::<MobRenderProxyBuffer>()
            .instances
            .as_slice()
    }

    pub fn mob_render_poses(&self) -> &[crate::voxel_types::BoneTransform] {
        self.world
            .resource::<crate::mob_render::MobRenderFrameData>()
            .poses
            .as_slice()
    }

    pub fn mob_render_instances(&self) -> &[crate::voxel_types::MobRenderInstance] {
        self.world
            .resource::<crate::mob_render::MobRenderFrameData>()
            .instances
            .as_slice()
    }

    pub fn mob_shadow_discs(&self) -> &[crate::voxel_types::MobShadowDisc] {
        self.world
            .resource::<crate::mob_render::MobRenderFrameData>()
            .shadow_discs
            .as_slice()
    }

    pub fn render_pose(&self) -> InterpolatedRenderPose {
        *self.world.resource::<InterpolatedRenderPose>()
    }

    pub fn configure_world_clock(
        &mut self,
        config: &Config,
        cli: &crate::cli::CliOptions,
    ) {
        let clock = WorldClock::from_settings(
            config.world_day_length_minutes,
            config.world_fixed_time,
            cli.time_of_day,
            cli.replay_path.is_some(),
        );
        let tick = self.world.resource::<SimulationClock>().tick;
        let day_fraction = clock.day_fraction(tick);
        self.world.insert_resource(clock);
        self.world
            .resource_mut::<WindState>()
            .configure_runtime(config.wind_push, cli.replay_path.is_some());
        if let Some(mut conditions) = self
            .world
            .get_resource_mut::<crate::world_conditions::WorldConditionCatalog>()
        {
            conditions.set_day_fraction(day_fraction);
        }
    }

    pub(crate) fn simulation_tick(&self) -> u64 {
        self.world.resource::<SimulationClock>().tick
    }

    pub fn world_clock(&self) -> WorldClock {
        *self.world.resource::<WorldClock>()
    }

    pub fn set_time_of_day(&mut self, day_fraction: f32) {
        let tick = self.simulation_tick();
        self.world
            .resource_mut::<WorldClock>()
            .set_day_fraction(tick, day_fraction);
    }

    pub fn current_sky_state(&self) -> SkyState {
        let tick = self.world.resource::<SimulationClock>().tick;
        self.world.resource::<WorldClock>().sky_state(tick)
    }

    pub fn selected_block(&self) -> u32 {
        self.world
            .resource::<GameplayState>()
            .manager
            .selected_block
    }

    pub fn hotbar_slots(&self) -> [u32; crate::gameplay::HOTBAR_SLOT_COUNT] {
        self.world
            .resource::<GameplayState>()
            .manager
            .hotbar_slots
    }

    pub fn active_hotbar_slot(&self) -> usize {
        self.world
            .resource::<GameplayState>()
            .manager
            .active_hotbar_slot
    }

    pub fn select_hotbar_slot(&mut self, slot_index: usize) {
        let selected_block = {
            let mut gameplay = self.world.resource_mut::<GameplayState>();
            gameplay.manager.select_hotbar_slot(slot_index);
            gameplay.manager.selected_block
        };
        self.world
            .resource_mut::<InterpolatedRenderPose>()
            .selected_block = selected_block;
    }

    pub fn set_hotbar_slot(&mut self, slot_index: usize, block_id: u32) {
        let selected_block = {
            let mut gameplay = self.world.resource_mut::<GameplayState>();
            gameplay.manager.set_hotbar_slot(slot_index, block_id);
            gameplay.manager.selected_block
        };
        self.world
            .resource_mut::<InterpolatedRenderPose>()
            .selected_block = selected_block;
    }

    pub fn set_selected_block(&mut self, block_id: u32) {
        if block_id == 0 {
            return;
        }
        self.world
            .resource_mut::<GameplayState>()
            .manager
            .set_selected_block(block_id);
        self.world
            .resource_mut::<InterpolatedRenderPose>()
            .selected_block = block_id;
    }

    pub fn targeted_voxel(&self) -> Option<([i32; 3], u32)> {
        let gameplay_state = self.world.get_resource::<GameplayState>()?;
        if gameplay_state.manager.target.result == crate::physics::PhysicsRayResult::Hit {
            Some((
                gameplay_state.manager.target.voxel,
                gameplay_state.manager.target.block_id.into(),
            ))
        } else {
            None
        }
    }

    pub fn targeted_voxel_entity_bits(&self) -> Option<u64> {
        let (coord, _) = self.targeted_voxel()?;
        let index = self
            .world
            .get_resource::<crate::stateful_voxel::VoxelEntityIndex>()?;
        index.get(coord).map(Entity::to_bits)
    }

    pub fn emit_ui_action_message(
        &mut self,
        screen_id: &str,
        action: &str,
        target_entity: u64,
        int_param: i64,
        float_param: f32,
    ) {
        crate::audio_events::push_ui_action(&mut self.world);
        let payload = vox_mod_abi::UiActionMessage {
            action_hash: vox_mod_abi::ui_hash_name(action),
            screen_hash: vox_mod_abi::ui_hash_name(screen_id),
            target_entity,
            int_param,
            float_param,
            flags: 0,
        };
        if let Some(mut bus) = self
            .world
            .get_resource_mut::<crate::wasm_ecs_runtime::DynamicMessageBus>()
            && let Some(handle) = bus.handle_by_name(vox_mod_abi::MESSAGE_UI_ACTION)
        {
            bus.push_next(handle, bytemuck::bytes_of(&payload));
        }
    }

    pub fn selected_mob_species(&self) -> u16 {
        self.world
            .resource::<GameplayState>()
            .manager
            .selected_mob_species
    }

    pub fn set_selected_mob_species(&mut self, species_id: u16) {
        if self
            .world
            .resource::<MobSpeciesCatalog>()
            .get(species_id)
            .is_some()
        {
            self.world
                .resource_mut::<GameplayState>()
                .manager
                .set_selected_mob_species(species_id);
        }
    }

    pub fn mob_species_catalog(&self) -> &MobSpeciesCatalog {
        self.world.resource::<MobSpeciesCatalog>()
    }

    pub fn collect_dynamic_voxel_lights(
        &mut self,
        camera_position: [f32; 3],
        assets: &VoxelAssets,
        current_time_seconds: f32,
        max_lights: usize,
        out_lights: &mut Vec<LightInstance>,
    ) {
        collect_active_voxel_lights(
            &mut self.world,
            camera_position,
            assets,
            current_time_seconds,
            max_lights,
            out_lights,
        );
    }

    fn release_buried_player(
        &mut self,
        entity: Entity,
        controller: PlayerController,
        mirror: &MirrorManager,
    ) -> bool {
        if !self.world.contains_resource::<PlayerUnstuckPending>() {
            return false;
        }
        let _zone = vox_tracy::zone_span("release_buried_player");
        let free_body_min = raise_out_of_solid(controller.body_min, |voxel| {
            mirror.voxel_get(voxel).is_some_and(|sample| sample.solid)
        });
        if free_body_min == controller.body_min {
            self.world.remove_resource::<PlayerUnstuckPending>();
            return false;
        }
        self.place_frozen_player(entity, controller, free_body_min);
        true
    }

    fn place_frozen_player(
        &mut self,
        entity: Entity,
        mut controller: PlayerController,
        body_min: Vec3,
    ) {
        controller.body_min = body_min;
        controller.previous_body_min = controller.body_min;
        controller.velocity = Vec3::ZERO;
        controller.frozen = true;
        let eye = controller.body_min
            + Vec3::new(PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH);
        if let Some(mut stored) = self.world.get_mut::<PlayerController>(entity) {
            *stored = controller;
        }
        if let Some(mut previous) = self.world.get_mut::<PreviousTransform>(entity) {
            previous.position = eye;
        }
        if let Some(mut transform) = self.world.get_mut::<Transform>(entity) {
            transform.position = eye;
        }
    }

    fn advance_wind(&mut self, current_tick: u64, fixed_delta_seconds: f32) {
        let Some(focus) = self
            .player_entity
            .and_then(|entity| self.world.get::<Transform>(entity))
            .map(|transform| transform.position)
        else {
            return;
        };
        let total_ticks = self.world.resource::<WorldClock>().total_ticks(current_tick);
        let sources: Vec<WindSourceCandidate> = self
            .world
            .query::<(
                Entity,
                &WindSource,
                Option<&Transform>,
                Option<&VoxelPosition>,
            )>()
            .iter(&self.world)
            .filter_map(|(entity, source, transform, voxel)| {
                let position = transform.map(|transform| transform.position).or_else(|| {
                    voxel.map(|voxel| glam::IVec3::from_array(voxel.0).as_vec3() + 0.5)
                })?;
                Some(WindSourceCandidate {
                    entity_bits: entity.to_bits(),
                    position,
                    source: *source,
                })
            })
            .collect();
        let mirror_handle = self
            .world
            .get_resource::<MirrorHandle>()
            .map(|handle| Arc::clone(&handle.0));
        let change = self.world.resource_scope(|world, mut wind: Mut<WindState>| {
            let mut biomes = world.get_resource_mut::<crate::biome_lookup::BiomeLookup>();
            let mirror = mirror_handle.as_ref().map(|handle| handle.read());
            wind.advance(WindTick {
                tick: current_tick,
                total_ticks,
                focus,
                delta_seconds: fixed_delta_seconds,
                biomes: biomes.as_deref_mut(),
                mirror: mirror.as_deref(),
                sources,
            })
        });
        let Some(change) = change else {
            return;
        };
        let payload = vox_mod_abi::WindChangedMessage {
            velocity_x: change.velocity.x,
            velocity_z: change.velocity.y,
            speed: change.velocity.length(),
            sector: change.sector,
        };
        let mut bus = self.world.resource_mut::<DynamicMessageBus>();
        if let Some(handle) = bus.handle_by_name(vox_mod_abi::MESSAGE_WIND_CHANGED) {
            bus.push_current(handle, bytemuck::bytes_of(&payload));
        }
    }

    fn step_player_character_controller(&mut self, dt: f32, voxel_engine: &VoxelEngine) {
        let Some(entity) = self.player_entity else {
            return;
        };
        let Some(mut controller) = self.world.get::<PlayerController>(entity).copied() else {
            return;
        };
        controller.previous_body_min = controller.body_min;

        let half_extents = Vec3::new(PLAYER_HALF_WIDTH, PLAYER_SIZE[1] * 0.5, PLAYER_HALF_WIDTH);
        let desired_x = controller.desired_velocity_xz[0];
        let desired_z = controller.desired_velocity_xz[1];
        let margin = Vec3::splat(0.5);
        let check_min = controller.body_min
            + Vec3::new(
                (desired_x * dt).min(0.0),
                (controller.velocity.y * dt).min(-1.0),
                (desired_z * dt).min(0.0),
            )
            - margin;
        let check_max = controller.body_min
            + Vec3::from_array(PLAYER_SIZE)
            + Vec3::new(
                (desired_x * dt).max(0.0),
                (controller.velocity.y * dt).max(1.0),
                (desired_z * dt).max(0.0),
            )
            + margin;

        let (ready, missing_chunks) = {
            let mirror = voxel_engine.mirror().read();
            self.world
                .resource::<VoxelColliderCache>()
                .is_aabb_ready(&mirror, check_min, check_max)
        };

        if !ready {
            voxel_engine.request_physics_chunks(&missing_chunks);
            if controller.pending_jump {
                controller.pending_jump = false;
                self.world
                    .resource_mut::<GameplayState>()
                    .manager
                    .stats_jumps_rejected += 1;
            }
            controller.frozen = true;
            controller.velocity = Vec3::ZERO;
            if let Some(mut stored) = self.world.get_mut::<PlayerController>(entity) {
                *stored = controller;
            }
            self.world.entity_mut(entity).insert(FrozenInUnknownChunk);
            return;
        }

        if self.release_buried_player(entity, controller, &voxel_engine.mirror().read()) {
            return;
        }

        if controller.frozen {
            controller.frozen = false;
            self.world
                .entity_mut(entity)
                .remove::<FrozenInUnknownChunk>();
        }

        let mut jumping_this_step = false;
        if controller.pending_jump {
            controller.pending_jump = false;
            if controller.grounded {
                controller.velocity.y = (2.0 * (-PHYSICS_GRAVITY_Y) * JUMP_HEIGHT_VOXELS).sqrt();
                controller.grounded = false;
                jumping_this_step = true;
                let mut gameplay_state = self.world.resource_mut::<GameplayState>();
                gameplay_state.manager.stats_jumps += 1;
                controller.jump_tracking = true;
                controller.jump_base_y = controller.body_min.y;
                controller.jump_apex_y = controller.body_min.y;
                gameplay_state.manager.stats_jumps_logged = gameplay_state.manager.stats_jumps;
            } else {
                self.world
                    .resource_mut::<GameplayState>()
                    .manager
                    .stats_jumps_rejected += 1;
            }
        }

        let fluid_sample = self
            .world
            .get_resource::<FluidHandle>()
            .map(|handle| {
                let torso = [
                    (controller.body_min.x + 0.3).floor() as i32,
                    (controller.body_min.y + 0.8).floor() as i32,
                    (controller.body_min.z + 0.3).floor() as i32,
                ];
                handle.0.sample_at(torso)
            })
            .unwrap_or_default();
        let submerged = fluid_sample.fluid_id != 0 && fluid_sample.fill_fraction > 0.25;
        if submerged {
            controller.velocity.x = desired_x * 0.65 + fluid_sample.flow_xz[0] * 3.5;
            controller.velocity.z = desired_z * 0.65 + fluid_sample.flow_xz[1] * 3.5;
            if controller.space_pressed {
                controller.velocity.y = 4.5;
            } else {
                controller.velocity.y = (controller.velocity.y + PHYSICS_GRAVITY_Y * 0.25 * dt)
                    .max(PHYSICS_TERMINAL_VELOCITY_Y * 0.35);
            }
        } else {
            let push = self
                .world
                .resource::<WindState>()
                .player_push(controller.body_min + half_extents);
            controller.velocity.x = desired_x + push.x;
            controller.velocity.z = desired_z + push.y;
            controller.velocity.y =
                (controller.velocity.y + PHYSICS_GRAVITY_Y * dt).max(PHYSICS_TERMINAL_VELOCITY_Y);
        }

        let desired_translation = controller.velocity * dt;
        let center = controller.body_min + half_extents;
        let move_result = self.world.resource::<PhysicsWorld>().move_character_cuboid(
            dt,
            center,
            half_extents,
            desired_translation,
            jumping_this_step,
            None,
        );

        controller.body_min += move_result.translation;
        controller.grounded = move_result.grounded;
        if controller.grounded && controller.velocity.y < 0.0 {
            controller.velocity.y = 0.0;
        } else if controller.velocity.y > 0.0
            && move_result.translation.y < desired_translation.y - 1e-4
        {
            controller.velocity.y = 0.0;
        }

        if controller.jump_tracking {
            controller.jump_apex_y = controller.jump_apex_y.max(controller.body_min.y);
            if controller.grounded {
                controller.jump_tracking = false;
            }
        }

        let prev_eye = controller.previous_body_min
            + Vec3::new(PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH);
        let curr_eye = controller.body_min
            + Vec3::new(PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH);
        if let Some(mut stored) = self.world.get_mut::<PlayerController>(entity) {
            *stored = controller;
        }
        if let Some(mut previous) = self.world.get_mut::<PreviousTransform>(entity) {
            previous.position = prev_eye;
        }
        if let Some(mut transform) = self.world.get_mut::<Transform>(entity) {
            transform.position = curr_eye;
        }
    }
}

fn body_overlaps_solid(body_min: Vec3, mut is_solid: impl FnMut([i32; 3]) -> bool) -> bool {
    let inset = Vec3::splat(BURIED_BODY_OVERLAP_INSET);
    let first = (body_min + inset).floor().as_ivec3();
    let last = (body_min + Vec3::from_array(PLAYER_SIZE) - inset)
        .floor()
        .as_ivec3();
    (first.x..=last.x)
        .any(|x| (first.y..=last.y).any(|y| (first.z..=last.z).any(|z| is_solid([x, y, z]))))
}

fn raise_out_of_solid(mut body_min: Vec3, mut is_solid: impl FnMut([i32; 3]) -> bool) -> Vec3 {
    for _ in 0..BURIED_BODY_MAX_LIFT_PER_STEP {
        if !body_overlaps_solid(body_min, &mut is_solid) {
            break;
        }
        body_min.y = body_min.y.floor() + 1.0;
    }
    body_min
}

fn on_spawn_mob_action(
    _event: On<SpawnMobAction>,
    input: Res<InputState>,
    render_pose: Res<InterpolatedRenderPose>,
    gameplay_state: Res<GameplayState>,
    catalog: Res<MobSpeciesCatalog>,
    mirror_handle: Option<Res<MirrorHandle>>,
    mut spawner: ResMut<MobSpawnerState>,
    mut commands: bevy_ecs::prelude::Commands,
    existing_mobs: Query<Entity, With<MobSpeciesId>>,
) {
    if input.ui_capture_keyboard {
        return;
    }
    if existing_mobs.iter().count() >= crate::voxel_types::MAX_MOB_PROXY_INSTANCES {
        return;
    }
    let selected_species_id = gameplay_state.manager.selected_mob_species;
    let Some(spec) = catalog
        .get(selected_species_id)
        .or_else(|| catalog.get(MOB_SPECIES_HERBIVORE_ID))
    else {
        return;
    };

    let target = gameplay_state.manager.target;
    let spawn_position = if target.result == PhysicsRayResult::Hit {
        Vec3::new(
            (target.voxel[0] + target.normal[0]) as f32 + 0.5,
            (target.voxel[1] + target.normal[1]) as f32 + spec.half_extents.y + 0.05,
            (target.voxel[2] + target.normal[2]) as f32 + 0.5,
        )
    } else {
        let forward_xz = Vec3::new(render_pose.direction.x, 0.0, render_pose.direction.z)
            .normalize_or_zero();
        let offset = if forward_xz.length_squared() > 1e-4 {
            forward_xz * 3.5
        } else {
            Vec3::new(0.0, 0.0, 3.5)
        };
        let candidate = render_pose.position + offset;
        let ground_y = mirror_handle.and_then(|handle| {
            let world_x = candidate.x.floor() as i32;
            let world_z = candidate.z.floor() as i32;
            let base_y = render_pose.position.y.floor() as i32 + 8;
            handle.0.read().column_ground(world_x, world_z, base_y)
        });
        let spawn_y = ground_y
            .map(|y| y as f32 + 1.0 + spec.half_extents.y)
            .unwrap_or(render_pose.position.y);
        Vec3::new(candidate.x, spawn_y, candidate.z)
    };

    let to_player = render_pose.position - spawn_position;
    let yaw_radians = to_player.x.atan2(to_player.z);
    let phase = spawner.next_phase % 6;
    spawner.next_phase = spawner.next_phase.wrapping_add(1);
    let vitals = MobVitals {
        hunger: 0.35 + (phase as f32) * 0.07,
        ai_phase: phase,
        ..Default::default()
    };
    spawn_mob_with_commands(
        &mut commands,
        MobSpawnRequest {
            species_id: spec.id,
            position: spawn_position,
            yaw_radians,
            vitals,
            age_seconds: None,
            mother: None,
            cause: vox_mod_abi::MOB_SPAWN_CAUSE_PLAYER,
        },
    );
}

fn on_jump_action(
    event: On<JumpAction>,
    input: Res<InputState>,
    mut players: Query<&mut PlayerController, With<PlayerTag>>,
) {
    let Ok(mut player) = players.single_mut() else {
        return;
    };
    if event.pressed == player.space_pressed {
        return;
    }
    player.space_pressed = event.pressed;
    if event.pressed && !input.ui_capture_keyboard {
        player.pending_jump = true;
    }
}

fn on_mouse_button_action(
    event: On<MouseButtonAction>,
    input: Res<InputState>,
    mut pending: ResMut<PendingWorldCommands>,
) {
    if !event.pressed || input.ui_capture_mouse {
        return;
    }
    pending.mouse_press_requests.push(event.button);
}

fn on_teleport_action(
    event: On<TeleportAction>,
    mut commands: bevy_ecs::prelude::Commands,
    mut players: Query<
        (
            &mut PlayerController,
            &mut Transform,
            &mut PreviousTransform,
            &mut CameraRig,
        ),
        With<PlayerTag>,
    >,
) {
    let Ok((mut player, mut transform, mut previous_transform, mut camera_rig)) =
        players.single_mut()
    else {
        return;
    };
    let body_min = Vec3::new(
        event.position.x - PLAYER_HALF_WIDTH,
        event.position.y - PLAYER_EYE_HEIGHT,
        event.position.z - PLAYER_HALF_WIDTH,
    );
    player.body_min = body_min;
    player.previous_body_min = body_min;
    player.velocity = Vec3::ZERO;
    player.grounded = false;
    player.frozen = true;
    player.jump_tracking = false;
    transform.position = event.position;
    previous_transform.position = event.position;
    camera_rig.camera.position = event.position;
    camera_rig.camera.target = camera_rig.camera.position + camera_rig.camera.direction;
    commands.insert_resource(PlayerUnstuckPending);
}

fn on_look_at_action(
    event: On<LookAtAction>,
    mut players: Query<(&mut CameraRig, &mut Transform), With<PlayerTag>>,
) {
    let Ok((mut camera_rig, mut transform)) = players.single_mut() else {
        return;
    };
    camera_rig.camera.look_at(event.target);
    transform.rotation = camera_rig.camera.rotation;
}

fn on_voxel_edit_action(event: On<VoxelEditAction>, mut pending: ResMut<PendingWorldCommands>) {
    pending.push_block_edit(
        event.world_voxel,
        event.block_id,
        vox_mod_abi::EDIT_CAUSE_PLAYER,
    );
}

fn apply_pending_radial_impulses(world: &mut World, impulses: &[PendingRadialImpulse]) {
    if impulses.is_empty() {
        return;
    }
    let _zone = vox_tracy::zone_span("apply_radial_impulses");
    for impulse in impulses {
        if impulse.radius <= 0.0 {
            continue;
        }
        let center = Vec3::from_array(impulse.center);
        let radius_sq = impulse.radius * impulse.radius;
        let mut query = world.query::<(
            &Transform,
            Option<&mut Velocity>,
            Option<&mut crate::mob::MobLocomotion>,
            Option<&mut MobVitals>,
            Option<&mut crate::mob_components::MobLifecycle>,
        )>();
        for (transform, velocity, locomotion, vitals, lifecycle) in query.iter_mut(world) {
            let delta = transform.position - center;
            let distance_sq = delta.length_squared();
            if distance_sq > radius_sq {
                continue;
            }
            let distance = distance_sq.sqrt();
            let falloff = (1.0 - distance / impulse.radius).clamp(0.0, 1.0);
            let direction = if distance > 1e-4 {
                delta / distance
            } else {
                Vec3::Y
            };
            let push = direction * (impulse.impulse * falloff);
            if let Some(mut vel) = velocity {
                vel.linear += push;
            }
            if let Some(mut loco) = locomotion {
                loco.velocity[0] += push.x;
                loco.velocity[1] += push.y;
                loco.velocity[2] += push.z;
            }
            if impulse.damage > 0.0
                && let Some(mut mob_vitals) = vitals
            {
                crate::mob_lifecycle::damage_mob(
                    &mut mob_vitals,
                    lifecycle.map(|lifecycle| lifecycle.into_inner()),
                    impulse.damage * falloff,
                    impulse.cause,
                    0,
                );
            }
        }
    }
}

fn apply_pending_nav_commands(
    world: &mut World,
    voxel_engine: &VoxelEngine,
    requests: &[PendingNavRequest],
    reservations: &[PendingNavReservation],
    releases: &[u64],
) {
    if requests.is_empty() && reservations.is_empty() && releases.is_empty() {
        return;
    }
    let current_tick = world.resource::<SimulationClock>().tick;
    if !releases.is_empty() {
        let mut table = world.resource_mut::<VoxelReservationTable>();
        for &bits in releases {
            if let Some(entity) = Entity::try_from_bits(bits) {
                table.release_owner(entity);
            }
        }
    }
    if !reservations.is_empty() {
        let mut table = world.resource_mut::<VoxelReservationTable>();
        for item in reservations {
            if let Some(entity) = Entity::try_from_bits(item.entity_bits) {
                let _ = table.try_reserve(item.voxel, entity, current_tick, item.ttl_ticks);
            }
        }
    }
    if !requests.is_empty() {
        let mirror = voxel_engine.mirror().read();
        for request in requests {
            let Some(entity) = Entity::try_from_bits(request.entity_bits) else {
                continue;
            };
            let Some(transform) = world.get::<Transform>(entity).copied() else {
                continue;
            };
            let half_height = world
                .get::<crate::mob::MobLocomotion>(entity)
                .map_or(0.55, |loco| loco.half_extents[1]);
            let feet_voxel = [
                transform.position.x.floor() as i32,
                (transform.position.y - half_height + 0.05).floor() as i32,
                transform.position.z.floor() as i32,
            ];
            let clearance = crate::mob_nav::clearance_height_from_half_extents(half_height);
            let window = crate::mob_nav::LocalNavWindow::capture(
                &mirror,
                feet_voxel,
                crate::mob_nav::NAV_WINDOW_RADIUS_XZ,
                crate::mob_nav::NAV_WINDOW_RADIUS_Y,
            );
            world.resource_mut::<MobPathfinderQueue>().enqueue(
                entity,
                feet_voxel,
                request.goal,
                request.max_step_up,
                request.max_safe_drop,
                clearance,
                window,
            );
            if let Some(mut nav) = world.get_mut::<crate::mob::MobNavigation>(entity) {
                nav.pending_goal = Some(request.goal);
                nav.path_status = crate::mob::PathStatus::Pending;
            }
        }
    }
}

pub fn emit_neighbor_changed_for_edit(
    world: &mut World,
    world_voxel: [i32; 3],
    old_block_id: u32,
    new_block_id: u32,
    cause: u8,
) {
    let neighbor_handle = world
        .get_resource::<DynamicMessageBus>()
        .and_then(|bus| bus.handle_by_name(vox_mod_abi::MESSAGE_NEIGHBOR_CHANGED));
    let Some(neighbor_handle) = neighbor_handle else {
        return;
    };
    let has_routes = world
        .get_resource::<EventRouter>()
        .is_some_and(|router| router.has_routes_for_message(neighbor_handle));
    if !has_routes {
        return;
    }
    let Some(mirror_handle) = world.get_resource::<MirrorHandle>().cloned() else {
        return;
    };
    if let Some(mut tracker) = world.get_resource_mut::<NeighborCascadeTracker>() {
        if tracker.depth_this_tick >= MAX_NEIGHBOR_CASCADE_DEPTH {
            tracker
                .deferred_changes
                .push((world_voxel, old_block_id, new_block_id, cause));
            return;
        }
        tracker.depth_this_tick += 1;
    }

    let _zone = vox_tracy::zone_span("neighbor_changed_emit");
    let mut payloads = Vec::with_capacity(6);
    {
        let mirror = mirror_handle.0.read();
        for offset in crate::voxel_types::NEIGHBOR_OFFSETS {
            let neighbor_coord = [
                world_voxel[0] + offset[0],
                world_voxel[1] + offset[1],
                world_voxel[2] + offset[2],
            ];
            let Some(sample) = mirror.voxel_get(neighbor_coord) else {
                continue;
            };
            if sample.block_id == 0 {
                continue;
            }
            payloads.push(vox_mod_abi::NeighborChangedMessage {
                x: neighbor_coord[0],
                y: neighbor_coord[1],
                z: neighbor_coord[2],
                block_id: u32::from(sample.block_id),
                source_dx: (-offset[0]) as i8,
                source_dy: (-offset[1]) as i8,
                source_dz: (-offset[2]) as i8,
                cause,
                source_old_block_id: old_block_id,
                source_new_block_id: new_block_id,
                reserved: 0,
            });
        }
    }
    if payloads.is_empty() {
        return;
    }
    let mut bus = world.resource_mut::<DynamicMessageBus>();
    for payload in payloads {
        bus.push_current(neighbor_handle, bytemuck::bytes_of(&payload));
    }
}

fn hotbar_slot_for_key(key_code: i32) -> Option<usize> {
    match key_code {
        49..=57 => Some((key_code - 49) as usize),
        48 => Some(9),
        321..=329 => Some((key_code - 321) as usize),
        320 => Some(9),
        _ => None,
    }
}

fn on_cycle_selected_block(
    event: On<CycleSelectedBlockAction>,
    input: Res<InputState>,
    mut pending: ResMut<PendingWorldCommands>,
) {
    if event.from_mouse_wheel && input.ui_capture_mouse {
        return;
    }
    if !event.from_mouse_wheel && input.ui_capture_keyboard {
        return;
    }
    pending.cycle_block_delta += event.delta;
}

fn camera_look_system(
    input: Res<InputState>,
    mut mouse_reader: MessageReader<MouseDelta>,
    mut query: Query<(&mut CameraRig, &mut Transform), With<PlayerTag>>,
) {
    let mut total_delta_x = 0.0f32;
    let mut total_delta_y = 0.0f32;
    for delta in mouse_reader.read() {
        total_delta_x += delta.delta_x;
        total_delta_y += delta.delta_y;
    }
    if input.ui_capture_mouse || (total_delta_x == 0.0 && total_delta_y == 0.0) {
        return;
    }
    let Ok((mut camera_rig, mut transform)) = query.single_mut() else {
        return;
    };
    camera_rig.camera.rotate(Vec3::new(
        total_delta_y * PLAYER_MOUSE_SENSITIVITY,
        total_delta_x * PLAYER_MOUSE_SENSITIVITY,
        0.0,
    ));
    transform.rotation = camera_rig.camera.rotation;
}

fn player_movement_system(
    input: Res<InputState>,
    mut query: Query<(&mut PlayerController, &CameraRig, &mut Velocity), With<PlayerTag>>,
) {
    let Ok((mut player, camera_rig, mut velocity)) = query.single_mut() else {
        return;
    };
    if input.ui_capture_keyboard {
        velocity.linear.x = 0.0;
        velocity.linear.z = 0.0;
        player.desired_velocity_xz = [0.0, 0.0];
        return;
    }

    let mut speed = PLAYER_WALK_SPEED;
    if input.is_pressed(GLFW_KEY_LEFT_SHIFT) {
        speed *= PLAYER_SPRINT_FACTOR;
    }

    let mut forward_input = 0.0f32;
    let mut right_input = 0.0f32;
    if input.is_pressed(GLFW_KEY_W) {
        forward_input += 1.0;
    }
    if input.is_pressed(GLFW_KEY_S) {
        forward_input -= 1.0;
    }
    if input.is_pressed(GLFW_KEY_D) {
        right_input += 1.0;
    }
    if input.is_pressed(GLFW_KEY_A) {
        right_input -= 1.0;
    }

    if forward_input != 0.0 && right_input != 0.0 {
        forward_input *= 0.70710678;
        right_input *= 0.70710678;
    }

    let radians_yaw = camera_rig.camera.rotation.y.to_radians();
    let forward_vector = Vec3::new(radians_yaw.cos(), 0.0, radians_yaw.sin());
    let right_vector = Vec3::new(-radians_yaw.sin(), 0.0, radians_yaw.cos());
    let wish_direction = forward_vector * forward_input + right_vector * right_input;
    velocity.linear.x = wish_direction.x * speed;
    velocity.linear.z = wish_direction.z * speed;
    player.desired_velocity_xz = [velocity.linear.x, velocity.linear.z];
}

fn consume_collision_events_system(
    mut collision_reader: MessageReader<GameCollisionEvent>,
    mut gameplay: ResMut<GameplayState>,
) {
    for _event in collision_reader.read() {
        gameplay.manager.stats_collision_events += 1;
    }
}

fn sync_camera_rig_system(
    fixed_time: Res<FixedTimeAccumulator>,
    mut query: Query<(&PreviousTransform, &Transform, &mut CameraRig), With<PlayerTag>>,
) {
    let Ok((previous, current, mut camera_rig)) = query.single_mut() else {
        return;
    };
    let alpha = fixed_time.render_alpha.clamp(0.0, 1.0);
    let eye_position = previous.position.lerp(current.position, alpha);
    camera_rig.camera.position = eye_position;
    camera_rig.camera.target = camera_rig.camera.position + camera_rig.camera.direction;
}

fn extract_render_pose_system(
    gameplay: Res<GameplayState>,
    query: Query<&CameraRig, With<MainCamera>>,
    mut render_pose: ResMut<InterpolatedRenderPose>,
) {
    let _zone = vox_tracy::zone_span("ecs_extract_render");
    let Ok(camera_rig) = query.single() else {
        return;
    };
    render_pose.position = camera_rig.camera.position;
    render_pose.rotation = camera_rig.camera.rotation;
    render_pose.direction = camera_rig.camera.direction;
    render_pose.view_projection = camera_rig.camera.view_projection();
    render_pose.selected_block = gameplay.manager.selected_block;
}

fn publish_structure_lifecycle_message(
    world: &mut World,
    message_name: &str,
    instance: StructureInstanceRef,
) {
    let payload = vox_mod_abi::StructureLifecycleMessage {
        structure_id: instance.structure_id,
        instance_index: instance.instance_index,
        instance_generation: instance.instance_generation,
        rotation_yaw: instance.rotation_yaw,
        anchor_x: instance.anchor[0],
        anchor_y: instance.anchor[1],
        anchor_z: instance.anchor[2],
        reserved: 0,
    };
    let mut bus = world.resource_mut::<DynamicMessageBus>();
    if let Some(handle) = bus.handle_by_name(message_name) {
        bus.push_current(handle, bytemuck::bytes_of(&payload));
    }
}

fn publish_structure_voxel_message(
    world: &mut World,
    message_name: &str,
    instance: StructureInstanceRef,
    world_voxel: [i32; 3],
    old_block_id: u32,
    new_block_id: u32,
) {
    let payload = vox_mod_abi::StructureVoxelEventMessage {
        structure_id: instance.structure_id,
        instance_index: instance.instance_index,
        instance_generation: instance.instance_generation,
        rotation_yaw: instance.rotation_yaw,
        anchor_x: instance.anchor[0],
        anchor_y: instance.anchor[1],
        anchor_z: instance.anchor[2],
        voxel_x: world_voxel[0],
        voxel_y: world_voxel[1],
        voxel_z: world_voxel[2],
        old_block_id,
        new_block_id,
    };
    let mut bus = world.resource_mut::<DynamicMessageBus>();
    if let Some(handle) = bus.handle_by_name(message_name) {
        bus.push_current(handle, bytemuck::bytes_of(&payload));
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use crate::events::{KeyPayload, MouseMovePayload, Vec3fPayload, Vec3iPayload};

    use super::*;

    fn spawn_test_player(ecs: &mut EcsWorld, position: Vec3) -> Entity {
        let config = Config::default();
        let camera = Camera::create(
            position,
            Vec3::new(0.0, -90.0, 0.0),
            45.0,
            1280,
            720,
            &config,
        );
        let entity = ecs
            .world
            .spawn((
                PlayerTag,
                MainCamera,
                PlayerController {
                    body_min: position
                        - Vec3::new(PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH),
                    previous_body_min: position
                        - Vec3::new(PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH),
                    velocity: Vec3::ZERO,
                    desired_velocity_xz: [0.0, 0.0],
                    grounded: true,
                    frozen: false,
                    pending_jump: false,
                    space_pressed: false,
                    jump_tracking: false,
                    jump_base_y: 0.0,
                    jump_apex_y: 0.0,
                },
                Transform {
                    position: camera.position,
                    rotation: camera.rotation,
                },
                PreviousTransform {
                    position: camera.position,
                    rotation: camera.rotation,
                },
                Velocity::default(),
                CameraRig { camera },
            ))
            .id();
        ecs.player_entity = Some(entity);
        entity
    }

    #[test]
    fn test_fixed_time_accumulator_steps_and_alpha() {
        let mut accumulator = FixedTimeAccumulator::default();
        assert_eq!(accumulator.advance(0.008), 0);
        assert!(accumulator.render_alpha > 0.4 && accumulator.render_alpha < 0.6);

        let steps = accumulator.advance(1.0);
        assert_eq!(steps, ECS_MAX_FIXED_STEPS_PER_FRAME);
        assert!(accumulator.render_alpha >= 0.0 && accumulator.render_alpha < 1.0);
    }

    #[test]
    fn test_ecs_messages_mouse_delta_rotation_and_camera_look() {
        let mut ecs = EcsWorld::new();
        spawn_test_player(&mut ecs, Vec3::new(0.0, 40.0, 0.0));

        ecs.world
            .resource_mut::<Messages<MouseDelta>>()
            .write(MouseDelta {
                delta_x: 100.0,
                delta_y: 50.0,
            });
        ecs.pre_fixed_schedule.run(&mut ecs.world);
        ecs.post_fixed_schedule.run(&mut ecs.world);
        let pose_after_move = ecs.render_pose();
        assert!(pose_after_move.rotation.x > 0.0);
        assert!(pose_after_move.rotation.y > -90.0);

        ecs.world.resource_mut::<Messages<MouseDelta>>().update();
        ecs.world.resource_mut::<Messages<MouseDelta>>().update();
        ecs.pre_fixed_schedule.run(&mut ecs.world);
        ecs.post_fixed_schedule.run(&mut ecs.world);
        let pose_after_rotate = ecs.render_pose();
        assert_eq!(pose_after_move.rotation, pose_after_rotate.rotation);
    }

    #[test]
    fn test_ecs_look_at_turns_walking_direction() {
        let mut ecs = EcsWorld::new();
        let player_entity = spawn_test_player(&mut ecs, Vec3::new(0.0, 40.0, 0.0));

        ecs.world.trigger(LookAtAction {
            target: Vec3::new(10.0, 40.0, 0.0),
        });
        ecs.world
            .resource_mut::<InputState>()
            .pressed_keys
            .insert(GLFW_KEY_W);
        ecs.pre_fixed_schedule.run(&mut ecs.world);

        let velocity = ecs.world.get::<Velocity>(player_entity).unwrap();
        assert!(velocity.linear.x > 0.0);
        assert!(velocity.linear.z.abs() < 1e-4);
        let transform = ecs.world.get::<Transform>(player_entity).unwrap();
        assert!(transform.rotation.y.abs() < 1e-4);
    }

    #[test]
    fn test_ecs_escape_f11_f12_and_pre_fixed_movement() {
        let mut ecs = EcsWorld::new();
        let player_entity = spawn_test_player(&mut ecs, Vec3::new(0.0, 40.0, 0.0));
        let mut events = EventBus::new(false, None, false, PathBuf::from("."));

        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_ESCAPE,
                scancode: 0,
                duration: -1.0,
            }),
        );
        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_F11,
                scancode: 0,
                duration: -1.0,
            }),
        );
        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_F12,
                scancode: 0,
                duration: -1.0,
            }),
        );
        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_W,
                scancode: 0,
                duration: -1.0,
            }),
        );

        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_F1,
                scancode: 0,
                duration: -1.0,
            }),
        );
        let actions = ecs.ingest_event_bus(&mut events, false, false);
        assert!(actions.toggle_ui_mode);
        assert!(actions.toggle_metrics);
        assert!(!actions.should_exit);
        assert!(actions.toggle_fullscreen);
        assert!(actions.cycle_gi_debug_view);

        ecs.pre_fixed_schedule.run(&mut ecs.world);
        let controller = ecs.world.get::<PlayerController>(player_entity).unwrap();
        let speed_squared = controller.desired_velocity_xz[0] * controller.desired_velocity_xz[0]
            + controller.desired_velocity_xz[1] * controller.desired_velocity_xz[1];
        assert!(speed_squared > 1.0);
    }

    #[test]
    fn test_ecs_ingest_event_bus_and_observers() {
        let mut ecs = EcsWorld::new();
        spawn_test_player(&mut ecs, Vec3::new(0.0, 40.0, 0.0));
        let mut events = EventBus::new(false, None, false, PathBuf::from("."));

        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_W,
                scancode: 0,
                duration: -1.0,
            }),
        );
        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_SPACE,
                scancode: 0,
                duration: -1.0,
            }),
        );
        events.push_now(
            EventType::MouseMove,
            EventPayload::MouseMove(MouseMovePayload { dx: 10.0, dy: 5.0 }),
        );
        events.push_now(
            EventType::TeleportTo,
            EventPayload::Vec3f(Vec3fPayload {
                vector: [10.0, 50.0, 20.0],
            }),
        );
        events.push_now(
            EventType::AddBlock,
            EventPayload::Vec3i(Vec3iPayload {
                vector: [1, 2, 3],
                block_id: 3,
            }),
        );
        events.push_now(
            EventType::RemoveBlock,
            EventPayload::Vec3i(Vec3iPayload {
                vector: [4, 5, 6],
                block_id: 0,
            }),
        );

        let _actions = ecs.ingest_event_bus(&mut events, false, false);
        assert!(ecs.world.resource::<InputState>().is_pressed(GLFW_KEY_W));

        let player_entity = ecs.player_entity.unwrap();
        assert!(
            ecs.world
                .get::<PlayerController>(player_entity)
                .unwrap()
                .pending_jump
        );
        let pending = ecs.world.resource::<PendingWorldCommands>();
        assert_eq!(pending.block_edit_requests.len(), 2);

        ecs.world
            .get_mut::<PlayerController>(player_entity)
            .unwrap()
            .pending_jump = false;
        events.push_now(
            EventType::KeyRelease,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_SPACE,
                scancode: 0,
                duration: -1.0,
            }),
        );
        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_SPACE,
                scancode: 0,
                duration: -1.0,
            }),
        );
        let _actions_ui = ecs.ingest_event_bus(&mut events, true, true);
        assert!(
            !ecs.world
                .get::<PlayerController>(player_entity)
                .unwrap()
                .pending_jump
        );
    }

    #[test]
    fn test_tab_toggles_selector_even_when_ui_captures_keyboard() {
        let mut ecs = EcsWorld::new();
        let mut events = EventBus::new(false, None, false, PathBuf::from("."));

        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_TAB,
                scancode: 0,
                duration: -1.0,
            }),
        );
        let actions_open = ecs.ingest_event_bus(&mut events, false, false);
        assert!(actions_open.toggle_selector_modal);

        events.push_now(
            EventType::KeyPress,
            EventPayload::Key(KeyPayload {
                key: GLFW_KEY_TAB,
                scancode: 0,
                duration: -1.0,
            }),
        );
        let actions_close = ecs.ingest_event_bus(&mut events, true, true);
        assert!(actions_close.toggle_selector_modal);
    }

    #[test]
    fn test_player_movement_zeroed_when_ui_captures_keyboard() {
        let mut ecs = EcsWorld::new();
        let player_entity = spawn_test_player(&mut ecs, Vec3::new(0.0, 40.0, 0.0));
        {
            let mut input = ecs.world.resource_mut::<InputState>();
            input.pressed_keys.insert(GLFW_KEY_W);
            input.ui_capture_keyboard = true;
        }
        ecs.pre_fixed_schedule.run(&mut ecs.world);
        let controller = ecs.world.get::<PlayerController>(player_entity).unwrap();
        assert_eq!(controller.desired_velocity_xz, [0.0, 0.0]);
    }

    #[test]
    fn test_set_selected_block_ignores_air_and_updates_pose() {
        let mut ecs = EcsWorld::new();
        ecs.set_selected_block(7);
        assert_eq!(ecs.selected_block(), 7);
        assert_eq!(ecs.render_pose().selected_block, 7);
        ecs.set_selected_block(0);
        assert_eq!(ecs.selected_block(), 7);
    }

    #[test]
    fn test_selected_mob_species_updates_gameplay_state() {
        let mut ecs = EcsWorld::new();
        let mut assets = VoxelAssets::default();
        assets.mob_species.push(vox_vpack::VpackMobSpecies {
            species_name: "core:herbivore_pilot".to_owned(),
            json_source: r#"{"rig":"herbivore_pilot"}"#.to_owned(),
        });
        assets.mob_species.push(vox_vpack::VpackMobSpecies {
            species_name: "core:morcego".to_owned(),
            json_source: r#"{"rig":"morcego"}"#.to_owned(),
        });
        ecs.configure_mob_species(&assets);
        assert_eq!(ecs.mob_species_catalog().species().len(), 2);
        ecs.set_selected_mob_species(1);
        assert_eq!(ecs.selected_mob_species(), 1);
        ecs.set_selected_mob_species(99);
        assert_eq!(ecs.selected_mob_species(), 1);
        ecs.world.trigger(SpawnMobAction);
        ecs.world.flush();
        let mut mob_query = ecs.world.query::<&MobSpeciesId>();
        let spawned: Vec<u16> = mob_query.iter(&ecs.world).map(|id| id.0).collect();
        assert_eq!(spawned, vec![1]);
    }

    #[test]
    fn neighbor_changed_emits_directions_fast_paths_and_defers_past_cascade_limit() {
        let mut ecs = EcsWorld::new();
        let mirror = Arc::new(parking_lot::RwLock::new(crate::voxel_mirror::MirrorManager::new(4, 2)));
        {
            let mut guard = mirror.write();
            let page_idx = guard.acquire_page([0, 0, 0]).unwrap();
            guard.fill_empty(page_idx, &[false, true, true]);
            guard.journal_apply([0, 0, 0], [5, 5, 5], 1, &[false, true, true]);
            guard.journal_apply([0, 0, 0], [5, 6, 5], 2, &[false, true, true]);
            guard.journal_apply([0, 0, 0], [6, 5, 5], 2, &[false, true, true]);
        }
        ecs.world.insert_resource(MirrorHandle(mirror));

        emit_neighbor_changed_for_edit(&mut ecs.world, [5, 5, 5], 1, 0, vox_mod_abi::EDIT_CAUSE_PLAYER);
        assert!(ecs.world.resource::<DynamicMessageBus>().is_current_empty());

        let neighbor_global = ecs
            .world
            .resource::<DynamicMessageBus>()
            .handle_by_name(vox_mod_abi::MESSAGE_NEIGHBOR_CHANGED)
            .unwrap();
        let mut local_to_global = HashMap::new();
        local_to_global.insert(1, neighbor_global);
        ecs.world.resource_scope(|world, mut router: Mut<EventRouter>| {
            let bus = world.resource::<DynamicMessageBus>();
            router.register_system_routes(
                bus,
                vec![(1, neighbor_global)],
                &local_to_global,
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
                vox_mod_abi::EVENT_ROUTE_FLAG_REACTIVE_ONLY,
                Some(&[vox_mod_abi::EventRouteRule {
                    message_handle: 1,
                    match_kind: vox_mod_abi::EVENT_MATCH_FIELD_U32,
                    field_offset: 12,
                    match_value: 2,
                }]),
            );
        });

        for _ in 0..MAX_NEIGHBOR_CASCADE_DEPTH {
            emit_neighbor_changed_for_edit(
                &mut ecs.world,
                [5, 5, 5],
                1,
                0,
                vox_mod_abi::EDIT_CAUSE_PLAYER,
            );
        }
        assert_eq!(
            ecs.world.resource::<DynamicMessageBus>().current_len(),
            (MAX_NEIGHBOR_CASCADE_DEPTH as usize) * 2
        );
        emit_neighbor_changed_for_edit(
            &mut ecs.world,
            [5, 5, 5],
            1,
            0,
            vox_mod_abi::EDIT_CAUSE_PLAYER,
        );
        assert_eq!(
            ecs.world
                .resource::<NeighborCascadeTracker>()
                .deferred_changes
                .len(),
            1
        );
    }

    #[test]
    fn save_player_overlap_ignores_floor_contact_and_detects_burial() {
        let floor = |voxel: [i32; 3]| voxel[1] < 10;
        assert!(!body_overlaps_solid(Vec3::new(0.2, 10.0, 0.2), floor));
        assert!(!body_overlaps_solid(Vec3::new(0.2, 9.99, 0.2), floor));
        assert!(body_overlaps_solid(Vec3::new(0.2, 9.0, 0.2), floor));
        let ceiling = |voxel: [i32; 3]| voxel == [0, 11, 0];
        assert!(body_overlaps_solid(Vec3::new(0.2, 10.0, 0.2), ceiling));
    }

    #[test]
    fn buried_body_rises_to_the_first_gap_that_fits() {
        let ground_with_gaps = |voxel: [i32; 3]| voxel[1] < 20 && ![8, 12, 13].contains(&voxel[1]);
        let raised = raise_out_of_solid(Vec3::new(0.2, 5.4, 0.2), ground_with_gaps);
        assert_eq!(raised, Vec3::new(0.2, 12.0, 0.2));
        let free = Vec3::new(0.2, 20.5, 0.2);
        assert_eq!(raise_out_of_solid(free, ground_with_gaps), free);
    }

    fn mirror_with_rock_below(ground_y: i32) -> MirrorManager {
        let mut mirror = MirrorManager::new(8, 2);
        for chunk_y in 0..3 {
            let page_index = mirror.acquire_page([0, chunk_y, 0]).unwrap();
            mirror.fill_empty(page_index, &[false, true]);
            let solid_layers = (ground_y - chunk_y * 32).clamp(0, 32) as u32;
            let column = ((1u64 << solid_layers) - 1) as u32;
            mirror.pool[page_index].solid.fill(column);
        }
        mirror
    }

    fn release_steps_after_teleport(ecs: &mut EcsWorld, mirror: &MirrorManager, eye: Vec3) -> u32 {
        let entity = ecs.player_entity.unwrap();
        ecs.world.trigger(TeleportAction { position: eye });
        ecs.world.flush();
        let mut steps = 0;
        loop {
            let controller = *ecs.world.get::<PlayerController>(entity).unwrap();
            if !ecs.release_buried_player(entity, controller, mirror) {
                return steps;
            }
            steps += 1;
            assert!(steps < 10, "o jogador nao saiu da rocha");
        }
    }

    #[test]
    fn teleport_into_rock_places_the_player_on_the_ground() {
        let mut ecs = EcsWorld::new();
        let entity = spawn_test_player(&mut ecs, Vec3::new(4.5, 90.0, 4.5));
        let mirror = mirror_with_rock_below(70);

        let steps = release_steps_after_teleport(&mut ecs, &mirror, Vec3::new(4.5, 12.0, 4.5));
        assert_eq!(steps, 2);
        let controller = *ecs.world.get::<PlayerController>(entity).unwrap();
        assert_eq!(controller.body_min.y, 70.0);
        assert_eq!(controller.previous_body_min, controller.body_min);
        let eye_y = ecs.world.get::<Transform>(entity).unwrap().position.y;
        assert!((eye_y - 70.0 - PLAYER_EYE_HEIGHT).abs() < 1e-4);
        assert!(!ecs.world.contains_resource::<PlayerUnstuckPending>());
    }

    #[test]
    fn teleport_into_open_space_keeps_the_requested_position() {
        let mut ecs = EcsWorld::new();
        let entity = spawn_test_player(&mut ecs, Vec3::new(4.5, 90.0, 4.5));
        let mirror = mirror_with_rock_below(70);
        let eye = Vec3::new(4.5, 80.0, 4.5);

        assert_eq!(release_steps_after_teleport(&mut ecs, &mirror, eye), 0);
        assert_eq!(ecs.world.get::<Transform>(entity).unwrap().position, eye);
        assert!(!ecs.world.contains_resource::<PlayerUnstuckPending>());
    }

    #[test]
    fn benchmark_replay_teleports_stay_above_the_ground() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let pack_path = root.join("bin/game.vpack");
        if !pack_path.exists() {
            return;
        }
        let assets = VoxelAssets::load(&pack_path).expect("game.vpack");
        let mut lookup = crate::biome_lookup::BiomeLookup::from_assets(&assets, None);
        let replay = std::fs::read_to_string(
            root.join(".agents/skills/vox-performance-analysis/resources/benchmark_replay.jsonl"),
        )
        .expect("benchmark_replay.jsonl");
        let mut buried = Vec::new();
        for line in replay.lines().filter(|line| line.contains("TeleportTo")) {
            let event: serde_json::Value = serde_json::from_str(line).unwrap();
            let position: [f32; 3] = serde_json::from_value(event["position"].clone()).unwrap();
            let column = lookup
                .column_info(position[0].floor() as i32, position[2].floor() as i32)
                .expect("coluna");
            if position[1] - PLAYER_EYE_HEIGHT < column.height as f32 + 1.0 {
                buried.push((position, column.height));
            }
        }
        assert!(buried.is_empty(), "teleportes dentro da rocha: {buried:?}");
    }
}

impl EcsWorld {
    pub fn sample_camera_fluid_state(&self, time_seconds: f32, sea_level: f32) -> [f32; 4] {
        let Some(fluid_handle) = self.world.get_resource::<FluidHandle>() else {
            return [0.0, 0.0, time_seconds, sea_level];
        };
        let Some(player_entity) = self.player_entity else {
            return [0.0, 0.0, time_seconds, sea_level];
        };
        let Some(controller) = self.world.get::<PlayerController>(player_entity) else {
            return [0.0, 0.0, time_seconds, sea_level];
        };
        let eye_voxel = [
            (controller.body_min.x + PLAYER_HALF_WIDTH).floor() as i32,
            (controller.body_min.y + PLAYER_EYE_HEIGHT).floor() as i32,
            (controller.body_min.z + PLAYER_HALF_WIDTH).floor() as i32,
        ];
        let sample = fluid_handle.0.sample_at(eye_voxel);
        [sample.fluid_id as f32, sample.fill_fraction, time_seconds, sea_level]
    }
}
