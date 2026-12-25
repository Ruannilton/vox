use bevy_ecs::prelude::{Entity, Query, Res, ResMut, With};
use glam::Vec3;

use crate::ecs::{PendingWorldCommands, PlayerTag, Transform};
use crate::mob::{
    MOB_ACTION_FLEE, MOB_ACTION_GRAZE, MOB_ACTION_IDLE, MOB_ACTION_WANDER, MOB_STAGE_EXECUTING,
    MOB_STAGE_MOVING, MOB_STAGE_SEEKING, MobAnimationIntent, MobBrainOverride, MobBrainState,
    MobDiet, MobFear, MobGroundLocomotion, MobHerbivoreAi, MobLocomotion, MobMovementConfig,
    MobNavigation, MobPerception, MobSpeciesCatalog, MobSpeciesId, MobVitals, PathStatus,
    VoxelReservationTable,
};
use crate::mob_nav::{
    LocalNavWindow, MobPathfinderQueue, NAV_WINDOW_RADIUS_XZ, NAV_WINDOW_RADIUS_Y,
    clearance_height_from_half_extents, collect_avoid_block_ids, compute_context_flee_2d,
};
use crate::tick_schedule::SimulationClock;
use crate::wasm_ecs_runtime::{BlockTagLookup, MirrorHandle};

const AI_PHASE_BUCKETS: u64 = 6;
const AI_DELTA_SECONDS: f32 = (3.0 * AI_PHASE_BUCKETS as f32) / 60.0;
const GRAZE_RESERVATION_TTL_TICKS: u64 = 180;
const WANDER_IDLE_DURATION_SECONDS: f32 = 2.0;

#[allow(clippy::too_many_arguments)]
pub(crate) fn mob_utility_ai_system(
    clock: Res<SimulationClock>,
    catalog: Res<MobSpeciesCatalog>,
    mirror_handle: Option<Res<MirrorHandle>>,
    fluid_handle: Option<Res<crate::ecs::FluidHandle>>,
    block_tags: Option<Res<BlockTagLookup>>,
    mut reservations: ResMut<VoxelReservationTable>,
    mut path_queue: ResMut<MobPathfinderQueue>,
    mut pending_world: ResMut<PendingWorldCommands>,
    player_query: Query<(Entity, &Transform), With<PlayerTag>>,
    mut mob_query: Query<(
        Entity,
        &MobSpeciesId,
        Option<&MobHerbivoreAi>,
        Option<&MobDiet>,
        Option<&MobFear>,
        Option<&MobPerception>,
        Option<&MobGroundLocomotion>,
        Option<&MobMovementConfig>,
        Option<&mut MobBrainOverride>,
        &Transform,
        &mut MobLocomotion,
        &mut MobVitals,
        &mut MobBrainState,
        &mut MobNavigation,
        &mut MobAnimationIntent,
    )>,
) {
    let _zone = vox_tracy::zone_span("mob_utility_ai");
    reservations.prune_expired(clock.tick);
    let Some(mirror_handle) = mirror_handle else {
        return;
    };
    let player_info = player_query
        .iter()
        .next()
        .map(|(entity, transform)| (entity, transform.position));

    let mirror = mirror_handle.0.read();
    for (
        entity,
        &MobSpeciesId(species_id),
        herbivore_ai,
        diet_opt,
        fear_opt,
        perception_opt,
        ground_locomotion,
        movement_config,
        mut brain_override_opt,
        transform,
        mut locomotion,
        mut vitals,
        mut brain,
        mut nav,
        mut anim_intent,
    ) in &mut mob_query
    {
        if herbivore_ai.is_none()
            && diet_opt.is_none()
            && fear_opt.is_none()
            && brain_override_opt.is_none()
        {
            continue;
        }
        if locomotion.frozen != 0 {
            update_animation_intent(&mut anim_intent, &brain, &locomotion, 0.0, None);
            continue;
        }
        let Some(spec) = catalog.get(species_id) else {
            continue;
        };

        let walk_speed = ground_locomotion
            .map(|cfg| cfg.walk_speed)
            .or_else(|| movement_config.map(|cfg| cfg.walk_speed))
            .unwrap_or(spec.walk_speed);
        let flee_speed = ground_locomotion
            .map(|cfg| cfg.flee_speed)
            .or_else(|| movement_config.map(|cfg| cfg.flee_speed))
            .unwrap_or(spec.flee_speed);
        let max_step_up = ground_locomotion
            .map(|cfg| cfg.max_step_up)
            .or_else(|| movement_config.map(|cfg| cfg.max_step_up))
            .unwrap_or(spec.max_step_up);
        let max_safe_drop = ground_locomotion
            .map(|cfg| cfg.max_safe_drop)
            .or_else(|| movement_config.map(|cfg| cfg.max_safe_drop))
            .unwrap_or(spec.max_safe_drop);
        let clearance_height = clearance_height_from_half_extents(locomotion.half_extents[1]);
        let avoid_ids = collect_avoid_block_ids(ground_locomotion, block_tags.as_deref());

        let speed_xz = (locomotion.velocity[0] * locomotion.velocity[0]
            + locomotion.velocity[2] * locomotion.velocity[2])
            .sqrt();
        let speed_ratio = (speed_xz / walk_speed.max(1e-3)).clamp(0.0, 2.0);
        let phase_due =
            (clock.tick / 3) % AI_PHASE_BUCKETS == (vitals.ai_phase as u64 % AI_PHASE_BUCKETS);

        let mut override_action: Option<u8> = None;
        let mut override_target_pos: Option<Vec3> = None;
        if let Some(ref mut brain_override) = brain_override_opt
            && brain_override.active != 0
        {
            if brain_override.ttl_ticks > 0 {
                brain_override.ttl_ticks -= 1;
                override_action = Some(brain_override.override_action);
                if brain_override.has_target_pos != 0 {
                    override_target_pos = Some(Vec3::from_array(brain_override.target_pos));
                }
                if brain_override.ttl_ticks == 0 {
                    brain_override.active = 0;
                }
            } else {
                brain_override.active = 0;
            }
        }

        if !phase_due && override_action.is_none() {
            let look_target = if brain.active_action == MOB_ACTION_FLEE {
                perception_opt
                    .filter(|p| p.threat_kind != vox_mod_abi::THREAT_KIND_NONE)
                    .map(|p| Vec3::from_array(p.nearest_threat_pos))
                    .or_else(|| player_info.map(|(_, pos)| pos))
            } else {
                None
            };
            update_animation_intent(
                &mut anim_intent,
                &brain,
                &locomotion,
                speed_ratio,
                look_target,
            );
            continue;
        }

        let hunger_decay = diet_opt
            .map(|d| d.hunger_decay_per_second)
            .or_else(|| herbivore_ai.map(|ai| ai.hunger_decay_per_second))
            .unwrap_or(spec.hunger_decay_per_second);
        let hysteresis_bonus = diet_opt
            .map(|d| d.hysteresis_bonus)
            .or_else(|| herbivore_ai.map(|ai| ai.hysteresis_bonus))
            .unwrap_or(spec.hysteresis_bonus);
        let search_radius = diet_opt
            .map(|d| d.search_radius)
            .or_else(|| herbivore_ai.map(|ai| ai.perception_radius))
            .unwrap_or(spec.perception_radius);
        let graze_duration = diet_opt
            .map(|d| d.graze_duration_seconds)
            .or_else(|| herbivore_ai.map(|ai| ai.graze_duration_seconds))
            .unwrap_or(spec.graze_duration_seconds);
        let satiety_gain = diet_opt
            .map(|d| d.satiety_gain)
            .or_else(|| herbivore_ai.map(|ai| ai.graze_satiety_gain))
            .unwrap_or(spec.graze_satiety_gain);
        let grazed_replacement = diet_opt
            .map(|d| d.grazed_replacement_block_id)
            .or_else(|| herbivore_ai.map(|ai| ai.grazed_replacement_block_id))
            .unwrap_or(spec.grazed_replacement_block_id);
        let flee_trigger_distance = fear_opt
            .map(|f| f.trigger_distance)
            .or_else(|| herbivore_ai.map(|ai| ai.flee_trigger_distance))
            .unwrap_or(spec.flee_trigger_distance);
        let flee_safe_distance = fear_opt
            .map(|f| f.safe_distance)
            .or_else(|| herbivore_ai.map(|ai| ai.flee_safe_distance))
            .unwrap_or(spec.flee_safe_distance);

        vitals.hunger = (vitals.hunger + hunger_decay * AI_DELTA_SECONDS).clamp(0.0, 1.0);

        let (threat_dist, threat_pos_opt, threat_entity_bits) =
            if let Some(perception) = perception_opt {
                if perception.threat_kind != vox_mod_abi::THREAT_KIND_NONE {
                    (
                        perception.nearest_threat_dist,
                        Some(Vec3::from_array(perception.nearest_threat_pos)),
                        perception.nearest_threat_entity_bits,
                    )
                } else {
                    (f32::MAX, None, 0)
                }
            } else if let Some((player_entity, player_pos)) = player_info {
                (
                    transform.position.distance(player_pos),
                    Some(player_pos),
                    player_entity.to_bits(),
                )
            } else {
                (f32::MAX, None, 0)
            };

        if threat_dist <= flee_trigger_distance {
            vitals.fear =
                (1.0 - (threat_dist / flee_trigger_distance.max(1e-3))).clamp(0.35, 1.0);
        } else if threat_dist >= flee_safe_distance {
            vitals.fear = (vitals.fear - 0.35).clamp(0.0, 1.0);
        } else {
            vitals.fear = (vitals.fear - 0.1).clamp(0.0, 1.0);
        }

        let desired_action = override_action
            .unwrap_or_else(|| select_utility_action(&vitals, &brain, hysteresis_bonus));
        if desired_action != brain.active_action {
            if brain.active_action == MOB_ACTION_GRAZE {
                reservations.release_owner(entity);
            }
            path_queue.cancel_for(entity);
            nav.waypoints.clear();
            nav.current_waypoint = 0;
            nav.path_status = PathStatus::Idle;
            brain.active_action = desired_action;
            brain.sub_stage = MOB_STAGE_SEEKING;
            brain.action_timer = 0.0;
            brain.has_target_voxel = 0;
        }

        match brain.active_action {
            MOB_ACTION_FLEE => {
                let _flee_zone = vox_tracy::zone_span("mob_fear_flee");
                if let Some(threat_pos) = override_target_pos.or(threat_pos_opt) {
                    brain.target_entity_bits = threat_entity_bits;
                    let dir_xz = if locomotion.locomotion_mode
                        == vox_mod_abi::MOB_LOCOMOTION_MODE_AERIAL
                    {
                        let away = Vec3::new(
                            transform.position.x - threat_pos.x,
                            0.0,
                            transform.position.z - threat_pos.z,
                        )
                        .normalize_or_zero();
                        [away.x, away.z]
                    } else {
                        compute_context_flee_2d(
                            transform.position,
                            threat_pos,
                            &mirror,
                            max_safe_drop as i32,
                            &avoid_ids,
                            locomotion.half_extents[1],
                        )
                    };
                    locomotion.desired_velocity_xz =
                        [dir_xz[0] * flee_speed, dir_xz[1] * flee_speed];
                    if dir_xz[0] * dir_xz[0] + dir_xz[1] * dir_xz[1] > 1e-4 {
                        locomotion.yaw_radians = dir_xz[0].atan2(dir_xz[1]);
                    }
                    brain.sub_stage = MOB_STAGE_MOVING;
                }
            }
            MOB_ACTION_GRAZE => {
                let feet_voxel = [
                    transform.position.x.floor() as i32,
                    (transform.position.y - locomotion.half_extents[1] + 0.05).floor() as i32,
                    transform.position.z.floor() as i32,
                ];
                let edible_ids = resolve_edible_block_ids(
                    diet_opt,
                    herbivore_ai,
                    &catalog,
                    block_tags.as_deref(),
                    &spec.edible_block_ids,
                );
                match brain.sub_stage {
                    MOB_STAGE_SEEKING => {
                        let window = LocalNavWindow::capture_with_fluid(
                            &mirror,
                            fluid_handle.as_deref().map(|h| h.0.as_ref()),
                            feet_voxel,
                            search_radius.min(NAV_WINDOW_RADIUS_XZ),
                            NAV_WINDOW_RADIUS_Y,
                        );
                        if let Some(target_ground) = window.find_nearest_edible(
                            feet_voxel,
                            &edible_ids,
                            search_radius,
                            clearance_height,
                        ) && reservations.try_reserve(
                            target_ground,
                            entity,
                            clock.tick,
                            GRAZE_RESERVATION_TTL_TICKS,
                        ) {
                            let goal = [target_ground[0], target_ground[1] + 1, target_ground[2]];
                            brain.target_voxel = target_ground;
                            brain.has_target_voxel = 1;
                            brain.sub_stage = MOB_STAGE_MOVING;
                            nav.pending_goal = Some(goal);
                            nav.path_status = PathStatus::Pending;
                            path_queue.enqueue_with_avoid(
                                entity,
                                feet_voxel,
                                goal,
                                max_step_up as i32,
                                max_safe_drop as i32,
                                clearance_height,
                                avoid_ids.clone(),
                                window,
                            );
                        } else {
                            brain.active_action = MOB_ACTION_IDLE;
                            brain.sub_stage = MOB_STAGE_EXECUTING;
                            brain.action_timer = WANDER_IDLE_DURATION_SECONDS;
                        }
                    }
                    MOB_STAGE_MOVING => {
                        if brain.has_target_voxel != 0 {
                            let target = brain.target_voxel;
                            let dx = (target[0] as f32 + 0.5) - transform.position.x;
                            let dz = (target[2] as f32 + 0.5) - transform.position.z;
                            if dx * dx + dz * dz <= 1.25 {
                                locomotion.desired_velocity_xz = [0.0, 0.0];
                                brain.sub_stage = MOB_STAGE_EXECUTING;
                                brain.action_timer = graze_duration;
                            } else if nav.path_status == PathStatus::Unreachable {
                                reservations.release_owner(entity);
                                brain.has_target_voxel = 0;
                                brain.active_action = MOB_ACTION_IDLE;
                                brain.sub_stage = MOB_STAGE_EXECUTING;
                                brain.action_timer = 1.0;
                            }
                        }
                    }
                    _ => {
                        locomotion.desired_velocity_xz = [0.0, 0.0];
                        brain.action_timer -= AI_DELTA_SECONDS;
                        if brain.action_timer <= 0.0 {
                            if brain.has_target_voxel != 0 && grazed_replacement != 0 {
                                pending_world.push_block_edit(
                                    brain.target_voxel,
                                    grazed_replacement,
                                    vox_mod_abi::EDIT_CAUSE_MOB,
                                );
                            }
                            reservations.release_owner(entity);
                            vitals.hunger = (vitals.hunger - satiety_gain).clamp(0.0, 1.0);
                            brain.has_target_voxel = 0;
                            brain.active_action = MOB_ACTION_IDLE;
                            brain.sub_stage = MOB_STAGE_EXECUTING;
                            brain.action_timer = 1.0;
                        }
                    }
                }
            }
            MOB_ACTION_WANDER => {
                if nav.path_status == PathStatus::Idle && nav.replan_cooldown_ticks == 0 {
                    let seed = clock
                        .tick
                        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                        .wrapping_add(entity.to_bits());
                    let offset_x = ((seed & 7) as i32) - 3;
                    let offset_z = (((seed >> 3) & 7) as i32) - 3;
                    let feet_voxel = [
                        transform.position.x.floor() as i32,
                        (transform.position.y - locomotion.half_extents[1] + 0.05).floor() as i32,
                        transform.position.z.floor() as i32,
                    ];
                    let goal = [
                        feet_voxel[0] + offset_x,
                        feet_voxel[1],
                        feet_voxel[2] + offset_z,
                    ];
                    let window = LocalNavWindow::capture_with_fluid(
                        &mirror,
                        fluid_handle.as_deref().map(|h| h.0.as_ref()),
                        feet_voxel,
                        NAV_WINDOW_RADIUS_XZ,
                        NAV_WINDOW_RADIUS_Y,
                    );
                    if window.is_standable(goal, clearance_height) {
                        nav.pending_goal = Some(goal);
                        nav.path_status = PathStatus::Pending;
                        brain.sub_stage = MOB_STAGE_MOVING;
                        path_queue.enqueue_with_avoid(
                            entity,
                            feet_voxel,
                            goal,
                            max_step_up as i32,
                            max_safe_drop as i32,
                            clearance_height,
                            avoid_ids.clone(),
                            window,
                        );
                    }
                }
            }
            _ => {
                locomotion.desired_velocity_xz = [0.0, 0.0];
                brain.action_timer = (brain.action_timer - AI_DELTA_SECONDS).max(0.0);
            }
        }

        let look_target = if brain.active_action == MOB_ACTION_FLEE {
            override_target_pos.or(threat_pos_opt)
        } else if brain.has_target_voxel != 0 {
            Some(Vec3::new(
                brain.target_voxel[0] as f32 + 0.5,
                brain.target_voxel[1] as f32 + 0.5,
                brain.target_voxel[2] as f32 + 0.5,
            ))
        } else {
            None
        };
        update_animation_intent(&mut anim_intent, &brain, &locomotion, speed_ratio, look_target);
    }
}

pub fn select_utility_action(vitals: &MobVitals, brain: &MobBrainState, hysteresis: f32) -> u8 {
    let mut score_idle = 0.25f32;
    let mut score_wander = 0.30f32 + vitals.energy * 0.15;
    let mut score_graze = vitals.hunger * 1.1;
    let mut score_flee = if vitals.fear >= 0.35 {
        1.2 + vitals.fear
    } else {
        0.0
    };

    match brain.active_action {
        MOB_ACTION_IDLE => score_idle += hysteresis,
        MOB_ACTION_WANDER => score_wander += hysteresis,
        MOB_ACTION_GRAZE => score_graze += hysteresis,
        MOB_ACTION_FLEE => score_flee += hysteresis,
        _ => {}
    }

    let candidates = [
        (MOB_ACTION_FLEE, score_flee),
        (MOB_ACTION_GRAZE, score_graze),
        (MOB_ACTION_WANDER, score_wander),
        (MOB_ACTION_IDLE, score_idle),
    ];
    let mut best_action = MOB_ACTION_IDLE;
    let mut best_score = f32::NEG_INFINITY;
    for (action, score) in candidates {
        if score > best_score {
            best_score = score;
            best_action = action;
        }
    }
    best_action
}

fn resolve_edible_block_ids(
    diet_opt: Option<&MobDiet>,
    herbivore_ai: Option<&MobHerbivoreAi>,
    catalog: &MobSpeciesCatalog,
    block_tags: Option<&BlockTagLookup>,
    fallback_ids: &[u16],
) -> Vec<u16> {
    let mut result = Vec::new();
    if let Some(diet) = diet_opt {
        let count = (diet.edible_block_tag_count as usize).min(diet.edible_block_tag_hashes.len());
        for &hash in &diet.edible_block_tag_hashes[..count] {
            if hash == 0 {
                continue;
            }
            for &id in catalog.blocks_with_tag_hash(hash) {
                if !result.contains(&id) {
                    result.push(id);
                }
            }
            if let Some(tags) = block_tags
                && let Some(list) = tags.0.get(&hash)
            {
                for &id in list {
                    if id <= u16::MAX as u32 {
                        let id_u16 = id as u16;
                        if !result.contains(&id_u16) {
                            result.push(id_u16);
                        }
                    }
                }
            }
        }
    }
    if result.is_empty()
        && let Some(ai) = herbivore_ai
        && ai.edible_tag_hash != 0
    {
        for &id in catalog.blocks_with_tag_hash(ai.edible_tag_hash) {
            if !result.contains(&id) {
                result.push(id);
            }
        }
    }
    if result.is_empty() {
        result.extend_from_slice(fallback_ids);
    }
    result
}

fn update_animation_intent(
    intent: &mut MobAnimationIntent,
    brain: &MobBrainState,
    locomotion: &MobLocomotion,
    speed_ratio: f32,
    look_target: Option<Vec3>,
) {
    intent.action_id = brain.active_action;
    intent.sub_stage = brain.sub_stage;
    intent.grounded = locomotion.grounded;
    intent.frozen = locomotion.frozen;
    intent.speed_ratio = speed_ratio;
    if let Some(target) = look_target {
        intent.look_target = target.to_array();
        intent.has_look_target = 1;
    } else {
        intent.has_look_target = 0;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bevy_ecs::prelude::{Schedule, World};
    use parking_lot::RwLock;

    use super::*;
    use crate::mob::MOB_SPECIES_HERBIVORE_ID;
    use crate::voxel_mirror::{MirrorChunkPage, MirrorManager, MirrorPageState};

    #[test]
    fn utility_ai_applies_hysteresis_and_flee_overrides_graze() {
        let mut vitals = MobVitals {
            hunger: 0.45,
            fear: 0.0,
            energy: 0.5,
            ..Default::default()
        };
        let grazing_brain = MobBrainState {
            active_action: MOB_ACTION_GRAZE,
            hysteresis_bonus: 0.28,
            ..Default::default()
        };
        assert_eq!(
            select_utility_action(&vitals, &grazing_brain, 0.28),
            MOB_ACTION_GRAZE
        );

        vitals.fear = 0.7;
        assert_eq!(
            select_utility_action(&vitals, &grazing_brain, 0.28),
            MOB_ACTION_FLEE
        );
    }

    #[test]
    fn brain_override_forces_action_until_ttl_expires() {
        let mut world = World::new();
        world.insert_resource(SimulationClock {
            tick: 1,
            ..Default::default()
        });
        world.insert_resource(MobSpeciesCatalog::default());
        world.insert_resource(VoxelReservationTable::default());
        world.insert_resource(MobPathfinderQueue::default());
        world.insert_resource(PendingWorldCommands::default());

        let mut mirror = MirrorManager::new(4, 2);
        let idx = mirror.acquire_page([0, 0, 0]).unwrap();
        let page: &mut MirrorChunkPage = &mut mirror.pool[idx];
        page.state = MirrorPageState::Materialized;
        for x in 0..16 {
            for z in 0..16 {
                page.solid[z | (x << 5)] |= 1u32 << 4;
                page.ids[4 | (z << 5) | (x << 10)] = 1;
            }
        }
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));

        let mob = world
            .spawn((
                MobSpeciesId(MOB_SPECIES_HERBIVORE_ID),
                Transform {
                    position: Vec3::new(6.5, 5.55, 6.5),
                    ..Default::default()
                },
                MobLocomotion::default(),
                MobVitals {
                    ai_phase: 0,
                    ..Default::default()
                },
                MobBrainState::default(),
                MobNavigation::default(),
                MobAnimationIntent::default(),
                MobBrainOverride {
                    override_action: MOB_ACTION_FLEE,
                    override_priority: 10,
                    active: 1,
                    reserved: 0,
                    ttl_ticks: 1,
                    target_pos: [4.5, 5.55, 6.5],
                    has_target_pos: 1,
                    target_entity_bits: 0,
                },
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(mob_utility_ai_system);
        schedule.run(&mut world);

        assert_eq!(
            world.get::<MobBrainState>(mob).unwrap().active_action,
            MOB_ACTION_FLEE
        );
        assert!(world.get::<MobLocomotion>(mob).unwrap().desired_velocity_xz[0] > 0.5);
        assert_eq!(world.get::<MobBrainOverride>(mob).unwrap().active, 0);
    }
}
