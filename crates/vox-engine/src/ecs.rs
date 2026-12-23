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
    DormantEntityStore, MOB_SPECIES_HERBIVORE_ID, MobRenderProxyBuffer, MobSpawnerState,
    MobSpeciesCatalog, MobSpeciesId, MobVitals, VoxelReservationTable, dehydrate_mobs_in_chunk,
    extract_mob_render_proxies_system, hydrate_mobs_in_chunk, mob_locomotion_system,
    mob_pilot_spawner_system, spawn_mob_with_commands,
};
use crate::mob_ai::mob_utility_ai_system;
use crate::mob_nav::{MobPathfinderQueue, mob_astar_step_system, mob_steering_system};
use crate::physics::{JUMP_HEIGHT_VOXELS, PhysicsRayResult};
use crate::physics_world::{
    FrozenInUnknownChunk, GameCollisionEvent, PHYSICS_GRAVITY_Y, PHYSICS_TERMINAL_VELOCITY_Y,
    PhysicsWorld, VOXEL_COLLIDER_REBUILD_BUDGET_PER_FRAME, VoxelColliderCache,
    on_remove_physics_handle, spawn_physics_bodies_system, step_physics_world_system,
    sync_ecs_to_physics_system, sync_physics_to_ecs_system,
};
use crate::player::{
    PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH, PLAYER_MOUSE_SENSITIVITY, PLAYER_SIZE,
    PLAYER_SPRINT_FACTOR, PLAYER_WALK_SPEED,
};
use crate::stateful_voxel::{
    DormantStructureStore, DormantVoxelStore, EntityPrefabsCatalog, ScannedPrefabChunks,
    StructureEntityIndex, VoxelEntityIndex, clear_voxel_entity_at, collect_active_voxel_lights,
    dehydrate_chunk, dehydrate_structure_entity, hydrate_chunk, on_add_voxel_position,
    on_remove_voxel_position, scan_chunk_block_prefabs, spawn_block_prefab_entity,
    spawn_or_hydrate_structure_entity,
};
use crate::tick_schedule::{FixedTickSet, SimulationClock, configure_fixed_tick_sets};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::{
    StructureInstanceRef, VoxelEngine, WorldLifecycleEvent, chunk_coordinate_from_world,
};
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_types::LightInstance;
use crate::wasm_ecs_runtime::{
    BlockNameLookup, BlockTagLookup, ComponentRegistry, DynamicMessageBus, EventRouter,
    MirrorHandle, StructureNameLookup, WasmEcsManager, WasmFrameContext, route_wasm_events_system,
};

pub const ECS_FIXED_DELTA_TIME: f32 = 1.0 / 60.0;
pub const ECS_MAX_FRAME_DELTA_TIME: f32 = 0.25;
pub const ECS_MAX_FIXED_STEPS_PER_FRAME: u32 = 5;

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

#[derive(Resource, Default, Debug)]
pub struct PendingWorldCommands {
    pub block_edit_requests: Vec<([i32; 3], u32)>,
    pub mouse_press_requests: Vec<i32>,
    pub cycle_block_delta: i32,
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
        world.insert_resource(GameplayState::default());
        world.insert_resource(PendingWorldCommands::default());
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
        world.insert_resource(MobPathfinderQueue::default());
        world.insert_resource(VoxelReservationTable::default());
        world.insert_resource(DormantEntityStore::default());
        world.insert_resource(MobRenderProxyBuffer::default());
        world.insert_resource(crate::mob_render::MobRenderFrameData::default());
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

        let mut fixed_schedule = Schedule::default();
        configure_fixed_tick_sets(&mut fixed_schedule);
        fixed_schedule.add_systems(
            (
                spawn_physics_bodies_system,
                sync_ecs_to_physics_system,
                step_physics_world_system,
                sync_physics_to_ecs_system,
                mob_locomotion_system,
                crate::mob_anim::mob_animation_controller_system,
            )
                .chain()
                .in_set(FixedTickSet::EveryTick),
        );
        fixed_schedule.add_systems(
            (mob_utility_ai_system, mob_astar_step_system, mob_steering_system)
                .chain()
                .in_set(FixedTickSet::Fast),
        );
        fixed_schedule.add_systems(mob_pilot_spawner_system.in_set(FixedTickSet::Slow));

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
        _voxel_engine: &VoxelEngine,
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
            view_projection: camera.get_view_projection(),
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

    pub fn trigger_cycle_selected_block(&mut self, delta: i32, from_mouse_wheel: bool) {
        self.world.trigger(CycleSelectedBlockAction {
            delta,
            from_mouse_wheel,
        });
    }

    pub fn load_wasm_mods(&mut self, voxel_engine: &VoxelEngine, assets: &VoxelAssets) {
        self.world
            .insert_resource(MirrorHandle(Arc::clone(voxel_engine.mirror())));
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
        let mut structure_map = HashMap::with_capacity(assets.structure_names.len());
        for (index, name) in assets.structure_names.iter().enumerate() {
            structure_map.insert(name.clone(), index as u32);
        }
        self.world
            .insert_resource(StructureNameLookup(Arc::new(structure_map)));
        self.world
            .insert_resource(EntityPrefabsCatalog::from_assets(assets));
        self.world.resource_mut::<WasmFrameContext>().world_seed =
            assets.biomes.globals.semente as u64;

        let mut manager = self
            .world
            .remove_resource::<WasmEcsManager>()
            .unwrap_or_default();
        for module in &assets.ecs_wasm_modules {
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

    pub fn shutdown_wasm_mods(&mut self) {
        let _ = self.world.remove_resource::<WasmEcsManager>();
        let _ = self.world.remove_resource::<MirrorHandle>();
        let _ = self.world.remove_resource::<BlockNameLookup>();
        let _ = self.world.remove_resource::<BlockTagLookup>();
        let _ = self.world.remove_resource::<StructureNameLookup>();
    }

    pub fn step_and_update(
        &mut self,
        frame_delta_seconds: f32,
        voxel_engine: &VoxelEngine,
        assets: &VoxelAssets,
    ) {
        if !self.world.contains_resource::<MirrorHandle>() {
            self.world
                .insert_resource(MirrorHandle(Arc::clone(voxel_engine.mirror())));
        }
        let camera_chunk = chunk_coordinate_from_world(self.render_pose().position.to_array());
        let rebuilt_chunks = {
            let mirror = voxel_engine.mirror().read();
            self.world
                .resource_scope(|world, mut cache: Mut<VoxelColliderCache>| {
                    let mut physics_world = world.resource_mut::<PhysicsWorld>();
                    cache.sync_from_mirror(
                        &mut physics_world,
                        &mirror,
                        camera_chunk,
                        VOXEL_COLLIDER_REBUILD_BUDGET_PER_FRAME,
                    )
                })
        };

        {
            let _sync_zone = vox_tracy::zone_span("ecs_stateful_sync");
            let mut lifecycle_events = Vec::new();
            voxel_engine.drain_lifecycle_events(&mut lifecycle_events);
            for event in lifecycle_events {
                match event {
                    WorldLifecycleEvent::VoxelEdited {
                        world_voxel,
                        old_block_id,
                        new_block_id,
                    } => {
                        clear_voxel_entity_at(&mut self.world, world_voxel);
                        if new_block_id != 0
                            && let Some(def) = assets.registry.get(new_block_id as usize)
                            && (def.flags & crate::voxel_types::BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY)
                                != 0
                        {
                            spawn_block_prefab_entity(
                                &mut self.world,
                                world_voxel,
                                new_block_id,
                                assets.block_prefabs(new_block_id),
                            );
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
                            reserved: 0,
                        };
                        let mut bus = self.world.resource_mut::<DynamicMessageBus>();
                        if let Some(handle) = bus.handle_by_name(msg_name) {
                            bus.push_current(handle, bytemuck::bytes_of(&payload));
                        }
                    }
                    WorldLifecycleEvent::StructureSpawned { instance } => {
                        spawn_or_hydrate_structure_entity(
                            &mut self.world,
                            instance,
                            assets.structure_prefabs(instance.structure_id),
                        );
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
                        dehydrate_chunk(&mut self.world, coordinate);
                        dehydrate_mobs_in_chunk(&mut self.world, coordinate);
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
                        hydrate_chunk(&mut self.world, coordinate);
                        scan_chunk_block_prefabs(&mut self.world, coordinate, assets);
                        hydrate_mobs_in_chunk(&mut self.world, coordinate);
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
                {
                    let mut frame_ctx = self.world.resource_mut::<WasmFrameContext>();
                    frame_ctx.dt = frame_delta_seconds;
                    frame_ctx.fixed_delta_seconds = fixed_dt;
                    frame_ctx.tick = current_tick;
                    frame_ctx.elapsed_seconds += fixed_dt as f64;
                }
                self.step_player_character_controller(fixed_dt, voxel_engine);
                self.fixed_schedule.run(&mut self.world);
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

        let pending = std::mem::take(&mut *self.world.resource_mut::<PendingWorldCommands>());
        for (world_voxel, block_id) in pending.block_edit_requests {
            voxel_engine.request_voxel_edit(world_voxel, block_id);
        }

        let player_body_min = self
            .player_entity
            .and_then(|entity| self.world.get::<PlayerController>(entity))
            .map(|controller| controller.body_min.to_array())
            .unwrap_or([0.0; 3]);
        {
            let mut gameplay_state = self.world.resource_mut::<GameplayState>();
            if pending.cycle_block_delta != 0 {
                gameplay_state
                    .manager
                    .cycle_selected_block(assets, pending.cycle_block_delta);
            }
            for button in pending.mouse_press_requests {
                gameplay_state.manager.mouse_press_at_body(
                    voxel_engine,
                    assets,
                    button,
                    player_body_min,
                    PLAYER_SIZE,
                );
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
        let mut gameplay_state = self.world.resource_mut::<GameplayState>();
        gameplay_state.manager.update_target(
            voxel_engine,
            voxel_gpu,
            frame_index,
            pose.position.to_array(),
            pose.direction.to_array(),
        );
    }

    pub fn resize_camera(&mut self, width: u32, height: u32, config: &Config) {
        if let Some(entity) = self.player_entity
            && let Some(mut camera_rig) = self.world.get_mut::<CameraRig>(entity)
        {
            camera_rig.camera.resize(width, height, config);
            let view_projection = camera_rig.camera.get_view_projection();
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
        self.world.insert_resource(catalog);
        self.world
            .insert_resource(EntityPrefabsCatalog::from_assets(assets));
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

    pub fn selected_block(&self) -> u32 {
        self.world
            .resource::<GameplayState>()
            .manager
            .selected_block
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

        controller.velocity.x = desired_x;
        controller.velocity.z = desired_z;
        controller.velocity.y =
            (controller.velocity.y + PHYSICS_GRAVITY_Y * dt).max(PHYSICS_TERMINAL_VELOCITY_Y);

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
    spawn_mob_with_commands(&mut commands, spec, spawn_position, yaw_radians, vitals);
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
}

fn on_look_at_action(event: On<LookAtAction>, mut players: Query<&mut CameraRig, With<PlayerTag>>) {
    let Ok(mut camera_rig) = players.single_mut() else {
        return;
    };
    camera_rig.camera.look_at(event.target);
}

fn on_voxel_edit_action(event: On<VoxelEditAction>, mut pending: ResMut<PendingWorldCommands>) {
    pending
        .block_edit_requests
        .push((event.world_voxel, event.block_id));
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
    render_pose.view_projection = camera_rig.camera.get_view_projection();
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
    use std::path::PathBuf;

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
        let mut mob_query = ecs.world.query::<&MobSpeciesId>();
        let spawned: Vec<u16> = mob_query.iter(&ecs.world).map(|id| id.0).collect();
        assert_eq!(spawned, vec![1]);
    }
}
