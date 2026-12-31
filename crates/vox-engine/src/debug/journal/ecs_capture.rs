use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::{Entity, World};
use bevy_ecs::world::EntityRef;
use vox_journal::{
    ElementKind, JournalChange, JournalFields, JournalSource, JournalValue, JournalWriter,
    SubjectId, SubjectKind,
};

use crate::block_behaviors::{FuelBurner, LightAnimator};
use crate::camera::Camera;
use crate::ecs::{
    CameraRig, FixedTimeAccumulator, GameplayState, InputState, MainCamera, PlayerController,
    PlayerTag, PreviousTransform, Transform, Velocity,
};
use crate::events::{Event, EventPayload};
use crate::mob::{
    MobAerialLocomotion, MobAnimationIntent, MobBrainOverride, MobBrainState, MobDiet, MobFear,
    MobGroundLocomotion, MobHerbivoreAi, MobLocomotion, MobMovementConfig, MobNavigation,
    MobPerception, MobSpawnerState, MobSpeciesId, MobVitals,
};
use crate::mob_anim::MobAnimationState;
use crate::mob_components::{
    MobAquaticLocomotion, MobHerd, MobHome, MobLifecycle, MobNeeds, MobPredation,
};
use crate::physics::PhysicsRayHit;
use crate::physics_world::{FrozenInUnknownChunk, PhysicsHandle, RigidBodyDesc};
use crate::stateful_voxel::{
    DynamicVoxelLight, LastSimulatedTick, StructureInstance, VoxelBlockId, VoxelChunk,
    VoxelPosition,
};
use crate::voxel_engine::{StructureInstanceRef, WorldLifecycleEvent};
use crate::voxel_explosion::ExplosiveFuse;
use crate::voxel_mirror::mirror_chunk_and_local;
use crate::voxel_types::ChunkCoordinate;
use crate::audio_zones::AudioTriggerVolume;
use crate::wind::{WindResistance, WindSource};
use crate::wasm_ecs_runtime::{ComponentRegistry, RegisteredComponent};

use super::fields::{field, journal_struct, linear_array, text_fields};

const PLAYER_SUBJECT_NAME: &str = "player";
const GAME_SUBJECT_NAME: &str = "game";
const STRUCTURE_ENTITY_PREFIX: &str = "entity.";

#[derive(Default)]
pub(crate) struct EcsMemory {
    subjects: HashMap<Entity, TrackedSubject>,
}

struct TrackedSubject {
    subject: SubjectId,
    prefixes: Vec<String>,
}

struct ComponentSnapshot {
    prefix: String,
    fields: JournalFields,
}

pub(crate) fn chunk_subject(coordinate: ChunkCoordinate) -> SubjectId {
    SubjectId::new(
        SubjectKind::Chunk,
        format!("{}_{}_{}", coordinate[0], coordinate[1], coordinate[2]),
    )
}

pub(crate) fn structure_subject(instance_index: u32, instance_generation: u32) -> SubjectId {
    SubjectId::new(
        SubjectKind::Structure,
        format!("structure_{instance_index}_{instance_generation}"),
    )
}

pub(crate) fn cause_name(cause: u8) -> &'static str {
    match cause {
        vox_mod_abi::EDIT_CAUSE_PLAYER => "player",
        vox_mod_abi::EDIT_CAUSE_MOB => "mob",
        vox_mod_abi::EDIT_CAUSE_EXPLOSION => "explosion",
        vox_mod_abi::EDIT_CAUSE_GROWTH => "growth",
        vox_mod_abi::EDIT_CAUSE_SPREAD => "spread",
        vox_mod_abi::EDIT_CAUSE_SUPPORT_COLLAPSE => "support_collapse",
        vox_mod_abi::EDIT_CAUSE_STRUCTURE => "structure",
        vox_mod_abi::EDIT_CAUSE_SCRIPT => "script",
        vox_mod_abi::EDIT_CAUSE_TICKER => "ticker",
        _ => "unknown",
    }
}

pub(crate) fn capture_fixed_tick(world: &mut World) {
    let Some(session) = super::active() else {
        return;
    };
    let mut memory = session.ecs_memory.lock();
    capture_world(world, &session.writer, &mut memory, session.current_tick());
}

pub(crate) fn record_input_event(event: &Event) {
    let Some(session) = super::active() else {
        return;
    };
    write_input_event(&session.writer, session.current_tick(), event);
}

pub(crate) fn record_lifecycle_event(event: &WorldLifecycleEvent) {
    let Some(session) = super::active() else {
        return;
    };
    write_lifecycle_event(&session.writer, session.current_tick(), event);
}

fn capture_world(world: &mut World, writer: &JournalWriter, memory: &mut EcsMemory, tick: u64) {
    let _zone = vox_tracy::zone_span("journal_ecs");
    let mod_components: Vec<RegisteredComponent> = world
        .get_resource::<ComponentRegistry>()
        .map(|registry| registry.non_native_components().cloned().collect())
        .unwrap_or_default();

    let mut seen = HashSet::new();
    let mut query = world.query::<EntityRef>();
    for entity_reference in query.iter(world) {
        let snapshots = component_snapshots(entity_reference, &mod_components);
        if snapshots.is_empty() {
            continue;
        }
        let entity = entity_reference.id();
        seen.insert(entity);
        let subject = entity_subject(entity_reference);
        let field_prefix = if subject.kind == SubjectKind::Structure {
            STRUCTURE_ENTITY_PREFIX
        } else {
            ""
        };

        if let Some(previous) = memory.subjects.get(&entity) {
            if previous.subject != subject {
                forget_subject(writer, tick, &previous.subject);
            } else {
                for prefix in &previous.prefixes {
                    if !snapshots.iter().any(|snapshot| snapshot.prefix == *prefix) {
                        writer.submit(
                            subject.clone(),
                            JournalSource::Main,
                            tick,
                            JournalChange::ClearFields {
                                prefix: Cow::Owned(format!("{field_prefix}{prefix}")),
                            },
                        );
                    }
                }
            }
        }

        let mut prefixes = Vec::with_capacity(snapshots.len());
        let mut fields = JournalFields::new();
        for snapshot in snapshots {
            prefixes.push(snapshot.prefix);
            for (name, value) in snapshot.fields {
                let name = if field_prefix.is_empty() {
                    name
                } else {
                    Cow::Owned(format!("{field_prefix}{name}"))
                };
                fields.push((name, value));
            }
        }
        writer.submit(
            subject.clone(),
            JournalSource::Main,
            tick,
            JournalChange::Update(fields),
        );
        memory
            .subjects
            .insert(entity, TrackedSubject { subject, prefixes });
    }

    memory.subjects.retain(|entity, tracked| {
        let alive = seen.contains(entity);
        if !alive {
            forget_subject(writer, tick, &tracked.subject);
        }
        alive
    });

    writer.submit(
        SubjectId::new(SubjectKind::Game, GAME_SUBJECT_NAME),
        JournalSource::Main,
        tick,
        JournalChange::Update(game_fields(world)),
    );
}

fn forget_subject(writer: &JournalWriter, tick: u64, subject: &SubjectId) {
    let change = if subject.kind == SubjectKind::Structure {
        JournalChange::ClearFields {
            prefix: Cow::Borrowed(STRUCTURE_ENTITY_PREFIX),
        }
    } else {
        JournalChange::Removed
    };
    writer.submit(subject.clone(), JournalSource::Main, tick, change);
}

fn entity_subject(entity_reference: EntityRef) -> SubjectId {
    let entity = entity_reference.id();
    if entity_reference.contains::<PlayerTag>() {
        return SubjectId::new(SubjectKind::Player, PLAYER_SUBJECT_NAME);
    }
    if let Some(instance) = entity_reference.get::<StructureInstance>() {
        return structure_subject(instance.instance_index, instance.instance_generation);
    }
    let (kind, label) = if entity_reference.contains::<MobSpeciesId>() {
        (SubjectKind::Mob, "mob")
    } else {
        (SubjectKind::Entity, "entity")
    };
    SubjectId::new(
        kind,
        format!(
            "{label}_{}_{}",
            entity.index_u32(),
            entity.generation().to_bits()
        ),
    )
}

fn component_snapshots(
    entity_reference: EntityRef,
    mod_components: &[RegisteredComponent],
) -> Vec<ComponentSnapshot> {
    let mut snapshots = Vec::new();
    let mut push = |prefix: &str, fields: JournalFields| {
        snapshots.push(ComponentSnapshot {
            prefix: format!("{prefix}."),
            fields,
        });
    };

    macro_rules! component {
        ($prefix:literal, $type:ident { $($member:ident),+ $(,)? }) => {
            if let Some(component) = entity_reference.get::<$type>() {
                let mut fields = JournalFields::new();
                journal_struct!(fields, $prefix, component, $type { $($member),+ });
                push($prefix, fields);
            }
        };
    }

    macro_rules! value_component {
        ($prefix:literal, $type:ident) => {
            if let Some($type(value)) = entity_reference.get::<$type>() {
                push($prefix, vec![field(concat!($prefix, ".value"), value)]);
            }
        };
    }

    macro_rules! tag_component {
        ($prefix:literal, $type:ident) => {
            if entity_reference.contains::<$type>() {
                push($prefix, vec![field(concat!($prefix, ".present"), &true)]);
            }
        };
    }

    tag_component!("player_tag", PlayerTag);
    tag_component!("main_camera", MainCamera);
    tag_component!("frozen_in_unknown_chunk", FrozenInUnknownChunk);
    component!("transform", Transform { position, rotation });
    component!(
        "previous_transform",
        PreviousTransform { position, rotation }
    );
    component!("velocity", Velocity { linear });
    component!(
        "player_controller",
        PlayerController {
            body_min,
            previous_body_min,
            velocity,
            desired_velocity_xz,
            grounded,
            frozen,
            pending_jump,
            space_pressed,
            jump_tracking,
            jump_base_y,
            jump_apex_y,
        }
    );
    if let Some(rig) = entity_reference.get::<CameraRig>() {
        let mut fields = JournalFields::new();
        journal_struct!(
            fields,
            "camera",
            &rig.camera,
            Camera {
                position,
                rotation,
                fov,
                target,
                direction,
                up,
                right,
                projection,
            }
        );
        push("camera", fields);
    }
    if let Some(MobSpeciesId(species)) = entity_reference.get::<MobSpeciesId>() {
        push("species", vec![field("species.id", species)]);
    }
    component!(
        "mob_locomotion",
        MobLocomotion {
            desired_velocity_xz,
            velocity,
            yaw_radians,
            max_step_up,
            min_step_width,
            snap_to_ground,
            half_extents,
            grounded,
            frozen,
            jump_requested,
            locomotion_mode,
        }
    );
    component!(
        "mob_movement_config",
        MobMovementConfig {
            walk_speed,
            flee_speed,
            half_extents,
            max_step_up,
            max_safe_drop,
            reserved,
        }
    );
    component!(
        "mob_herbivore_ai",
        MobHerbivoreAi {
            edible_tag_hash,
            perception_radius,
            flee_trigger_distance,
            flee_safe_distance,
            hysteresis_bonus,
            hunger_decay_per_second,
            graze_duration_seconds,
            graze_satiety_gain,
            grazed_replacement_block_id,
        }
    );
    component!(
        "mob_vitals",
        MobVitals {
            health,
            hunger,
            fear,
            energy,
            ai_phase,
            reserved,
        }
    );
    component!(
        "mob_brain_state",
        MobBrainState {
            active_action,
            sub_stage,
            reserved,
            action_timer,
            hysteresis_bonus,
            target_voxel,
            has_target_voxel,
            pad_target,
            target_entity_bits,
        }
    );
    if let Some(navigation) = entity_reference.get::<MobNavigation>() {
        let MobNavigation {
            waypoints,
            current_waypoint,
            path_status,
            pending_goal,
            replan_cooldown_ticks,
            edge_blocked_ticks,
        } = navigation;
        push(
            "mob_navigation",
            vec![
                (
                    Cow::Borrowed("mob_navigation.waypoints"),
                    linear_array(
                        ElementKind::I32,
                        3,
                        bytemuck::cast_slice(waypoints.as_slice()),
                    ),
                ),
                field("mob_navigation.current_waypoint", current_waypoint),
                field("mob_navigation.path_status", path_status),
                field("mob_navigation.pending_goal", pending_goal),
                field(
                    "mob_navigation.replan_cooldown_ticks",
                    replan_cooldown_ticks,
                ),
                field("mob_navigation.edge_blocked_ticks", edge_blocked_ticks),
            ],
        );
    }
    component!(
        "mob_perception",
        MobPerception {
            vision_radius,
            hearing_radius,
            block_scan_radius,
            fov_cos,
            require_los,
            reserved,
            nearest_threat_pos,
            nearest_threat_dist,
            threat_kind,
            reserved2,
            nearest_threat_entity_bits,
        }
    );
    component!(
        "mob_diet",
        MobDiet {
            edible_block_tag_hashes,
            edible_block_tag_count,
            search_radius,
            hunger_decay_per_second,
            graze_duration_seconds,
            satiety_gain,
            grazed_replacement_block_id,
            hysteresis_bonus,
            reserved,
        }
    );
    component!(
        "mob_fear",
        MobFear {
            fear_mob_tag_hashes,
            fear_block_tag_hashes,
            fear_mob_tag_count,
            fear_block_tag_count,
            trigger_distance,
            safe_distance,
            fear_flags,
            reserved,
        }
    );
    component!(
        "mob_ground_locomotion",
        MobGroundLocomotion {
            avoid_block_tag_hashes,
            avoid_block_tag_count,
            walk_speed,
            flee_speed,
            half_extents,
            max_step_up,
            max_safe_drop,
            reserved,
        }
    );
    component!(
        "mob_aerial_locomotion",
        MobAerialLocomotion {
            perch_block_tag_hashes,
            perch_block_tag_count,
            cruise_speed,
            flee_speed,
            min_agl,
            max_agl,
            vertical_speed,
            obstacle_avoid_radius,
            perch_chance,
            perch_timer,
            aerial_flags,
            target_altitude,
            reserved,
        }
    );
    component!(
        "mob_brain_override",
        MobBrainOverride {
            override_action,
            override_priority,
            active,
            reserved,
            ttl_ticks,
            target_pos,
            has_target_pos,
            target_entity_bits,
        }
    );
    component!(
        "mob_lifecycle",
        MobLifecycle {
            mother_entity_bits,
            damage_author_bits,
            last_update_tick,
            age_seconds,
            adult_age_seconds,
            max_age_seconds,
            baby_scale,
            scale,
            litter_cooldown_seconds,
            death_timer_seconds,
            lifecycle_flags,
            damage_cause,
            reserved,
        }
    );
    component!(
        "mob_predation",
        MobPredation {
            prey_mob_tag_hashes,
            prey_mob_tag_count,
            hunt_speed,
            attack_reach,
            attack_damage,
            attack_interval_seconds,
            satiety_gain,
            give_up_seconds,
            attack_cooldown_seconds,
        }
    );
    component!(
        "mob_herd",
        MobHerd {
            companion_mob_tag_hash,
            herd_radius,
            cohesion,
            alert_radius,
            alert_max_hops,
            alert_timer_seconds,
            alert_hops,
            alert_position,
            reserved,
        }
    );
    component!(
        "mob_needs",
        MobNeeds {
            thirst,
            sleepiness,
            loneliness,
            thirst_per_second,
            sleepiness_per_second,
            loneliness_per_second,
            drink_seconds,
            water_search_radius,
            sleep_start_day_fraction,
            sleep_end_day_fraction,
            needs_flags,
            reserved,
        }
    );
    component!(
        "mob_home",
        MobHome {
            home_position,
            home_radius,
            home_flags,
            reserved,
        }
    );
    component!(
        "mob_aquatic_locomotion",
        MobAquaticLocomotion {
            swim_speed,
            flee_speed,
            vertical_speed,
            min_depth,
            max_depth,
            buoyancy,
            obstacle_avoid_radius,
            max_out_of_water_seconds,
            out_of_water_seconds,
            target_depth,
            aquatic_flags,
            reserved,
        }
    );
    component!(
        "mob_animation_intent",
        MobAnimationIntent {
            action_id,
            sub_stage,
            grounded,
            frozen,
            speed_ratio,
            look_target,
            has_look_target,
        }
    );
    component!(
        "mob_animation_state",
        MobAnimationState {
            active_clip_index,
            previous_clip_index,
            has_previous,
            clip_time,
            previous_clip_time,
            blend_alpha,
            playback_speed,
            head_yaw_offset,
            head_pitch_offset,
            tail_spring_angle,
            tail_spring_velocity,
            last_yaw_radians,
            step_ik_lift,
            last_root_y,
            packed_frames,
        }
    );
    component!(
        "fuel_burner",
        FuelBurner {
            remaining_seconds,
            max_seconds,
            low_fuel_threshold,
            depleted_block_id,
            burn_rate,
            flags,
        }
    );
    component!(
        "light_animator",
        LightAnimator {
            profile,
            reserved,
            base_intensity,
            base_range,
            amplitude,
            frequency_hz,
            phase_offset,
        }
    );
    component!(
        "audio_trigger_box",
        AudioTriggerVolume {
            minimum,
            maximum,
            fade_blocks,
            zone_id,
            enter_sound_id,
            exit_sound_id,
            priority,
        }
    );
    component!(
        "wind_source",
        WindSource {
            direction,
            range,
            radius,
            strength,
            flags,
        }
    );
    component!("wind_resistance", WindResistance { resistance });
    component!(
        "explosive_fuse",
        ExplosiveFuse {
            remaining_ticks,
            power,
            radius,
            knockback_impulse,
            entity_damage,
            fire_chance,
            chain_delay_ticks,
            flags,
        }
    );
    component!(
        "dynamic_voxel_light",
        DynamicVoxelLight {
            intensity_scale,
            range_scale,
            flicker_boost,
            active,
        }
    );
    value_component!("voxel_position", VoxelPosition);
    value_component!("voxel_chunk", VoxelChunk);
    value_component!("voxel_block_id", VoxelBlockId);
    value_component!("last_simulated_tick", LastSimulatedTick);
    component!(
        "structure_instance",
        StructureInstance {
            structure_id,
            instance_index,
            instance_generation,
            rotation_yaw,
            anchor,
        }
    );
    component!(
        "rigid_body",
        RigidBodyDesc {
            kind,
            half_extents,
            enable_ccd,
            active_collision_events,
        }
    );
    if let Some(handle) = entity_reference.get::<PhysicsHandle>() {
        let (body_index, body_generation) = handle.body_handle.into_raw_parts();
        let (collider_index, collider_generation) = handle.collider_handle.into_raw_parts();
        push(
            "physics_handle",
            vec![
                field("physics_handle.body_index", &body_index),
                field("physics_handle.body_generation", &body_generation),
                field("physics_handle.collider_index", &collider_index),
                field("physics_handle.collider_generation", &collider_generation),
            ],
        );
    }

    for registered in mod_components {
        let Ok(pointer) = entity_reference.get_by_id(registered.component_id) else {
            continue;
        };
        let prefix = format!("mod.{}", registered.name);
        let entry = if registered.is_zst {
            (
                Cow::Owned(format!("{prefix}.present")),
                JournalValue::Bool(true),
            )
        } else {
            let bytes =
                unsafe { std::slice::from_raw_parts(pointer.as_ptr(), registered.layout.size()) };
            (
                Cow::Owned(format!("{prefix}.bytes")),
                linear_array(ElementKind::U8, 1, bytes),
            )
        };
        push(&prefix, vec![entry]);
    }

    snapshots
}

fn game_fields(world: &World) -> JournalFields {
    let mut fields = JournalFields::new();
    if let Some(gameplay) = world.get_resource::<GameplayState>() {
        let manager = &gameplay.manager;
        journal_struct!(
            fields,
            "target",
            &manager.target,
            PhysicsRayHit {
                result,
                voxel,
                block_id,
                distance,
                normal,
                unknown_chunk,
            }
        );
        fields.extend([
            field("gameplay.selected_block", &manager.selected_block),
            field(
                "gameplay.selected_mob_species",
                &manager.selected_mob_species,
            ),
            field(
                "gameplay.last_placement_allowed",
                &manager.last_placement_allowed,
            ),
            field("gameplay.stats_target_hit", &manager.stats_target_hit),
            field("gameplay.stats_target_miss", &manager.stats_target_miss),
            field(
                "gameplay.stats_target_unknown",
                &manager.stats_target_unknown,
            ),
            field("gameplay.stats_edits", &manager.stats_edits),
            field("gameplay.stats_noop", &manager.stats_noop),
            field("gameplay.stats_jumps", &manager.stats_jumps),
            field(
                "gameplay.stats_jumps_rejected",
                &manager.stats_jumps_rejected,
            ),
            field("gameplay.stats_jumps_logged", &manager.stats_jumps_logged),
            field(
                "gameplay.stats_collision_events",
                &manager.stats_collision_events,
            ),
        ]);
    }
    if let Some(input) = world.get_resource::<InputState>() {
        let mut keys: Vec<i32> = input.pressed_keys.iter().copied().collect();
        keys.sort_unstable();
        fields.push((
            Cow::Borrowed("input.pressed_keys"),
            linear_array(ElementKind::I32, 1, bytemuck::cast_slice(&keys)),
        ));
        fields.push(field("input.ui_capture_mouse", &input.ui_capture_mouse));
        fields.push(field(
            "input.ui_capture_keyboard",
            &input.ui_capture_keyboard,
        ));
    }
    if let Some(spawner) = world.get_resource::<MobSpawnerState>() {
        journal_struct!(
            fields,
            "mob_spawner",
            spawner,
            MobSpawnerState {
                enabled,
                max_active,
                next_phase,
                seeded_once,
            }
        );
    }
    if let Some(accumulator) = world.get_resource::<FixedTimeAccumulator>() {
        journal_struct!(
            fields,
            "fixed_time",
            accumulator,
            FixedTimeAccumulator {
                accumulator_seconds,
                fixed_delta_seconds,
                last_frame_delta_seconds,
                steps_this_frame,
                render_alpha,
            }
        );
    }
    fields
}

fn write_input_event(writer: &JournalWriter, tick: u64, event: &Event) {
    let _zone = vox_tracy::zone_span("journal_events");
    let mut fields = vec![field("timestamp_seconds", &event.timestamp_seconds)];
    match event.payload {
        EventPayload::Key(key) => fields.push(field("key", &key.key)),
        EventPayload::MouseMove(motion) => {
            fields.push(field("delta_x", &motion.dx));
            fields.push(field("delta_y", &motion.dy));
        }
        EventPayload::MouseButton(button) => {
            fields.push(field("button", &button.button));
            fields.push(field("press", &button.press));
        }
        EventPayload::Vec3f(payload) => fields.push(field("vector", &payload.vector)),
        EventPayload::Vec3i(payload) => {
            fields.push(field("vector", &payload.vector));
            fields.push(field("block_id", &payload.block_id));
        }
        EventPayload::Wait(payload) => fields.push(field("seconds", &payload.seconds)),
        EventPayload::Marker(payload) => fields.push(field("name", &payload.as_str())),
        EventPayload::Empty => {}
    }
    writer.submit(
        SubjectId::new(SubjectKind::Game, GAME_SUBJECT_NAME),
        JournalSource::Main,
        tick,
        JournalChange::Event {
            name: Cow::Owned(format!("input_{:?}", event.event_type)),
            fields,
        },
    );
}

fn write_lifecycle_event(writer: &JournalWriter, tick: u64, event: &WorldLifecycleEvent) {
    let _zone = vox_tracy::zone_span("journal_events");
    let submit = |subject: SubjectId, name: &'static str, fields: JournalFields| {
        writer.submit(
            subject,
            JournalSource::Main,
            tick,
            JournalChange::Event {
                name: Cow::Borrowed(name),
                fields,
            },
        );
    };
    let structure = |instance: StructureInstanceRef| {
        structure_subject(instance.instance_index, instance.instance_generation)
    };
    let instance_fields = |instance: StructureInstanceRef| {
        vec![
            field("structure_id", &instance.structure_id),
            field("anchor", &instance.anchor),
            field("rotation_yaw", &instance.rotation_yaw),
        ]
    };
    let voxel_fields = |world_voxel: [i32; 3], old_block_id: u32, new_block_id: u32| {
        vec![
            field("world_voxel", &world_voxel),
            field("old_block_id", &old_block_id),
            field("new_block_id", &new_block_id),
        ]
    };
    match *event {
        WorldLifecycleEvent::VoxelEdited {
            world_voxel,
            old_block_id,
            new_block_id,
            cause,
        } => {
            let mut fields = voxel_fields(world_voxel, old_block_id, new_block_id);
            fields.extend(text_fields([(
                "cause".to_owned(),
                cause_name(cause).to_owned(),
            )]));
            submit(
                chunk_subject(mirror_chunk_and_local(world_voxel).0),
                "voxel_edited",
                fields,
            );
        }
        WorldLifecycleEvent::StructureSpawned { instance } => submit(
            structure(instance),
            "structure_spawned",
            instance_fields(instance),
        ),
        WorldLifecycleEvent::StructureUnloaded { instance } => submit(
            structure(instance),
            "structure_unloaded",
            instance_fields(instance),
        ),
        WorldLifecycleEvent::StructureVoxelBroken {
            instance,
            world_voxel,
            old_block_id,
            new_block_id,
        } => {
            let fields = voxel_fields(world_voxel, old_block_id, new_block_id);
            submit(
                structure(instance),
                "structure_voxel_broken",
                fields.clone(),
            );
            submit(
                chunk_subject(mirror_chunk_and_local(world_voxel).0),
                "structure_voxel_broken",
                fields,
            );
        }
        WorldLifecycleEvent::StructureVoxelReplaced {
            instance,
            world_voxel,
            old_block_id,
            new_block_id,
        } => {
            let fields = voxel_fields(world_voxel, old_block_id, new_block_id);
            submit(
                structure(instance),
                "structure_voxel_replaced",
                fields.clone(),
            );
            submit(
                chunk_subject(mirror_chunk_and_local(world_voxel).0),
                "structure_voxel_replaced",
                fields,
            );
        }
        WorldLifecycleEvent::ChunkLoaded { coordinate } => submit(
            chunk_subject(coordinate),
            "lifecycle_chunk_loaded",
            JournalFields::new(),
        ),
        WorldLifecycleEvent::ChunkUnloaded { coordinate } => submit(
            chunk_subject(coordinate),
            "lifecycle_chunk_unloaded",
            JournalFields::new(),
        ),
        WorldLifecycleEvent::VoxelEditRefused {
            world_voxel,
            attempted_block_id,
            cause,
        } => {
            let mut fields = voxel_fields(world_voxel, 0, attempted_block_id);
            fields.extend(text_fields([(
                "cause".to_owned(),
                cause_name(cause).to_owned(),
            )]));
            submit(
                chunk_subject(mirror_chunk_and_local(world_voxel).0),
                "voxel_edit_refused",
                fields,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::Mut;
    use bevy_ecs::ptr::OwningPtr;
    use glam::Vec3;

    use super::*;
    use crate::debug::journal::test_support::{Recording, event_names, state};
    use crate::ecs::EcsWorld;
    use crate::events::{EventType, KeyPayload};

    #[test]
    fn player_moves_and_mob_changes_and_leaves() {
        let mut ecs = EcsWorld::new();
        let registered = ecs
            .world
            .resource_scope(|world, mut registry: Mut<ComponentRegistry>| {
                registry
                    .register_or_resolve(world, "test:counter", 4, 4)
                    .expect("componente de mod")
            });
        let player = ecs
            .world
            .spawn((
                PlayerTag,
                Transform {
                    position: Vec3::new(1.0, 2.0, 3.0),
                    rotation: Vec3::ZERO,
                },
            ))
            .id();
        let mob = ecs
            .world
            .spawn((
                MobSpeciesId(2),
                MobVitals {
                    health: 10.0,
                    hunger: 0.0,
                    fear: 0.0,
                    energy: 1.0,
                    ai_phase: 0,
                    reserved: 0,
                },
                MobNavigation {
                    waypoints: vec![[1, 2, 3], [4, 5, 6]],
                    ..MobNavigation::default()
                },
                FrozenInUnknownChunk,
            ))
            .id();
        OwningPtr::make(7u32, |pointer| unsafe {
            ecs.world
                .entity_mut(mob)
                .insert_by_id(registered.component_id, pointer);
        });

        let recording = Recording::start("ecs");
        let mut memory = EcsMemory::default();
        capture_world(&mut ecs.world, &recording.writer, &mut memory, 1);

        ecs.world
            .get_mut::<Transform>(player)
            .expect("transformacao")
            .position = Vec3::new(5.0, 2.0, 3.0);
        ecs.world.get_mut::<MobVitals>(mob).expect("vitais").health = 4.0;
        ecs.world.entity_mut(mob).remove::<FrozenInUnknownChunk>();
        ecs.world
            .get_mut::<MobNavigation>(mob)
            .expect("navegacao")
            .waypoints = vec![[9, 8, 7]];
        ecs.world
            .resource_mut::<InputState>()
            .pressed_keys
            .extend([87, 32]);
        capture_world(&mut ecs.world, &recording.writer, &mut memory, 2);

        ecs.world.resource_mut::<InputState>().pressed_keys.clear();
        ecs.world.despawn(mob);
        capture_world(&mut ecs.world, &recording.writer, &mut memory, 3);

        let reader = recording.reader();
        let player_subject = SubjectId::new(SubjectKind::Player, PLAYER_SUBJECT_NAME);
        let mob_subject = reader
            .subjects()
            .into_iter()
            .find(|subject| subject.kind == SubjectKind::Mob)
            .expect("sujeito do mob");

        let before = state(&reader, &player_subject, 1).expect("jogador no tick 1");
        let after = state(&reader, &player_subject, 2).expect("jogador no tick 2");
        assert_eq!(
            before["transform.position"],
            JournalValue::FloatVector([1.0, 2.0, 3.0])
        );
        assert_eq!(
            after["transform.position"],
            JournalValue::FloatVector([5.0, 2.0, 3.0])
        );

        let first = state(&reader, &mob_subject, 1).expect("mob no tick 1");
        assert_eq!(first["mob_vitals.health"], JournalValue::Float(10.0));
        assert!(first.contains_key("frozen_in_unknown_chunk.present"));
        assert!(matches!(
            &first["mod.test:counter.bytes"],
            JournalValue::Array(array) if array.bytes == 7u32.to_le_bytes()
        ));
        assert!(matches!(
            &first["mob_navigation.waypoints"],
            JournalValue::Array(array) if array.bytes.len() == 24
        ));
        let second = state(&reader, &mob_subject, 2).expect("mob no tick 2");
        assert_eq!(second["mob_vitals.health"], JournalValue::Float(4.0));
        assert!(!second.contains_key("frozen_in_unknown_chunk.present"));
        assert!(matches!(
            &second["mob_navigation.waypoints"],
            JournalValue::Array(array)
                if array.bytes == bytemuck::cast_slice::<[i32; 3], u8>(&[[9, 8, 7]])
        ));
        assert_eq!(state(&reader, &mob_subject, 3), None);

        let game = SubjectId::new(SubjectKind::Game, GAME_SUBJECT_NAME);
        let game_state = state(&reader, &game, 3).expect("jogo");
        assert_eq!(
            game_state["gameplay.selected_block"],
            JournalValue::Unsigned(0)
        );
        let pressed = |tick: u64| match &state(&reader, &game, tick).expect("jogo")["input.pressed_keys"]
        {
            JournalValue::Array(array) => array.bytes.clone(),
            other => panic!("esperado array, veio {other:?}"),
        };
        assert_eq!(pressed(2), bytemuck::cast_slice::<i32, u8>(&[32, 87]));
        assert!(pressed(3).is_empty());
    }

    #[test]
    fn structure_entity_keeps_registry_fields_when_it_leaves() {
        let mut ecs = EcsWorld::new();
        let entity = ecs
            .world
            .spawn(StructureInstance {
                structure_id: 3,
                instance_index: 4,
                instance_generation: 5,
                rotation_yaw: 0,
                anchor: [0, 0, 0],
            })
            .id();
        let recording = Recording::start("structure_entity");
        let subject = structure_subject(4, 5);
        recording.writer.submit(
            subject.clone(),
            JournalSource::VoxelWorker,
            1,
            JournalChange::Update(vec![field("header.active", &true)]),
        );
        let mut memory = EcsMemory::default();
        capture_world(&mut ecs.world, &recording.writer, &mut memory, 1);
        ecs.world.despawn(entity);
        capture_world(&mut ecs.world, &recording.writer, &mut memory, 2);

        let reader = recording.reader();
        let first = state(&reader, &subject, 1).expect("estrutura no tick 1");
        assert!(first.contains_key("entity.structure_instance.anchor"));
        let second = state(&reader, &subject, 2).expect("estrutura no tick 2");
        assert_eq!(second.len(), 1);
        assert!(second.contains_key("header.active"));
    }

    #[test]
    fn events_go_to_game_and_chunk_subjects() {
        let recording = Recording::start("events");
        write_input_event(
            &recording.writer,
            1,
            &Event {
                timestamp_seconds: 0.5,
                event_type: EventType::KeyPress,
                payload: EventPayload::Key(KeyPayload {
                    key: 87,
                    scancode: 0,
                    duration: 0.0,
                }),
            },
        );
        write_lifecycle_event(
            &recording.writer,
            1,
            &WorldLifecycleEvent::VoxelEdited {
                world_voxel: [33, -1, 0],
                old_block_id: 1,
                new_block_id: 0,
                cause: vox_mod_abi::EDIT_CAUSE_PLAYER,
            },
        );
        let reader = recording.reader();
        let game = SubjectId::new(SubjectKind::Game, GAME_SUBJECT_NAME);
        assert_eq!(event_names(&reader, &game), vec!["input_KeyPress"]);
        assert_eq!(
            event_names(&reader, &chunk_subject([1, -1, 0])),
            vec!["voxel_edited"]
        );
    }
}
