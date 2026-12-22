use bevy_ecs::prelude::{Entity, Query, Res, ResMut, With};
use glam::Vec3;

use crate::ecs::{PendingWorldCommands, PlayerTag, Transform};
use crate::mob::{
    MOB_ACTION_FLEE, MOB_ACTION_GRAZE, MOB_ACTION_IDLE, MOB_ACTION_WANDER, MOB_STAGE_EXECUTING,
    MOB_STAGE_MOVING, MOB_STAGE_SEEKING, MobAnimationIntent, MobBrainState, MobHerbivoreAi,
    MobLocomotion, MobMovementConfig, MobNavigation, MobSpeciesCatalog, MobSpeciesId, MobVitals,
    PathStatus, VoxelReservationTable,
};
use crate::mob_nav::{
    LocalNavWindow, MobPathfinderQueue, NAV_WINDOW_RADIUS_XZ, NAV_WINDOW_RADIUS_Y,
};
use crate::tick_schedule::SimulationClock;
use crate::wasm_ecs_runtime::MirrorHandle;

const AI_PHASE_BUCKETS: u64 = 6;
const AI_DELTA_SECONDS: f32 = (3.0 * AI_PHASE_BUCKETS as f32) / 60.0;
const GRAZE_RESERVATION_TTL_TICKS: u64 = 180;
const WANDER_IDLE_DURATION_SECONDS: f32 = 2.0;

pub(crate) fn mob_utility_ai_system(
    clock: Res<SimulationClock>,
    catalog: Res<MobSpeciesCatalog>,
    mirror_handle: Option<Res<MirrorHandle>>,
    mut reservations: ResMut<VoxelReservationTable>,
    mut path_queue: ResMut<MobPathfinderQueue>,
    mut pending_world: ResMut<PendingWorldCommands>,
    player_query: Query<(Entity, &Transform), With<PlayerTag>>,
    mut mob_query: Query<(
        Entity,
        &MobSpeciesId,
        &MobHerbivoreAi,
        Option<&MobMovementConfig>,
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
        movement_config,
        transform,
        mut locomotion,
        mut vitals,
        mut brain,
        mut nav,
        mut anim_intent,
    ) in &mut mob_query
    {
        if locomotion.frozen != 0 {
            update_animation_intent(&mut anim_intent, &brain, &locomotion, 0.0, None);
            continue;
        }
        let Some(spec) = catalog.get(species_id) else {
            continue;
        };
        let walk_speed = movement_config
            .map(|cfg| cfg.walk_speed)
            .unwrap_or(spec.walk_speed);
        let flee_speed = movement_config
            .map(|cfg| cfg.flee_speed)
            .unwrap_or(spec.flee_speed);
        let max_step_up = movement_config
            .map(|cfg| cfg.max_step_up)
            .unwrap_or(spec.max_step_up);
        let max_safe_drop = movement_config
            .map(|cfg| cfg.max_safe_drop)
            .unwrap_or(spec.max_safe_drop);
        let speed_xz = (locomotion.velocity[0] * locomotion.velocity[0]
            + locomotion.velocity[2] * locomotion.velocity[2])
            .sqrt();
        let speed_ratio = (speed_xz / walk_speed.max(1e-3)).clamp(0.0, 2.0);
        let phase_due = (clock.tick / 3) % AI_PHASE_BUCKETS == (vitals.ai_phase as u64 % AI_PHASE_BUCKETS);

        if !phase_due {
            let look_target = if brain.active_action == MOB_ACTION_FLEE {
                player_info.map(|(_, pos)| pos)
            } else {
                None
            };
            update_animation_intent(&mut anim_intent, &brain, &locomotion, speed_ratio, look_target);
            continue;
        }

        vitals.hunger = (vitals.hunger + herbivore_ai.hunger_decay_per_second * AI_DELTA_SECONDS)
            .clamp(0.0, 1.0);
        let player_dist = player_info
            .map(|(_, pos)| transform.position.distance(pos))
            .unwrap_or(f32::MAX);
        if player_dist <= herbivore_ai.flee_trigger_distance {
            vitals.fear =
                (1.0 - (player_dist / herbivore_ai.flee_trigger_distance)).clamp(0.35, 1.0);
        } else if player_dist >= herbivore_ai.flee_safe_distance {
            vitals.fear = (vitals.fear - 0.35).clamp(0.0, 1.0);
        } else {
            vitals.fear = (vitals.fear - 0.1).clamp(0.0, 1.0);
        }

        let desired_action =
            select_utility_action(&vitals, &brain, herbivore_ai.hysteresis_bonus);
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
                if let Some((player_entity, player_pos)) = player_info {
                    brain.target_entity_bits = player_entity.to_bits();
                    let away = Vec3::new(
                        transform.position.x - player_pos.x,
                        0.0,
                        transform.position.z - player_pos.z,
                    );
                    let dir = away.normalize_or_zero();
                    locomotion.desired_velocity_xz = [dir.x * flee_speed, dir.z * flee_speed];
                    if dir.length_squared() > 1e-4 {
                        locomotion.yaw_radians = dir.x.atan2(dir.z);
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
                let edible_ids = if herbivore_ai.edible_tag_hash != 0 {
                    let resolved = catalog.blocks_with_tag_hash(herbivore_ai.edible_tag_hash);
                    if !resolved.is_empty() {
                        resolved
                    } else {
                        spec.edible_block_ids.as_slice()
                    }
                } else {
                    spec.edible_block_ids.as_slice()
                };
                match brain.sub_stage {
                    MOB_STAGE_SEEKING => {
                        let window = LocalNavWindow::capture(
                            &mirror,
                            feet_voxel,
                            herbivore_ai.perception_radius.min(NAV_WINDOW_RADIUS_XZ),
                            NAV_WINDOW_RADIUS_Y,
                        );
                        if let Some(target_ground) = window.find_nearest_edible(
                            feet_voxel,
                            edible_ids,
                            herbivore_ai.perception_radius,
                            2,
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
                            path_queue.enqueue(
                                entity,
                                feet_voxel,
                                goal,
                                max_step_up as i32,
                                max_safe_drop as i32,
                                2,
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
                                brain.action_timer = herbivore_ai.graze_duration_seconds;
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
                            if brain.has_target_voxel != 0
                                && herbivore_ai.grazed_replacement_block_id != 0
                            {
                                pending_world.block_edit_requests.push((
                                    brain.target_voxel,
                                    herbivore_ai.grazed_replacement_block_id,
                                ));
                            }
                            reservations.release_owner(entity);
                            vitals.hunger = (vitals.hunger - herbivore_ai.graze_satiety_gain)
                                .clamp(0.0, 1.0);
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
                    let goal = [feet_voxel[0] + offset_x, feet_voxel[1], feet_voxel[2] + offset_z];
                    let window = LocalNavWindow::capture(
                        &mirror,
                        feet_voxel,
                        NAV_WINDOW_RADIUS_XZ,
                        NAV_WINDOW_RADIUS_Y,
                    );
                    if window.is_standable(goal, 2) {
                        nav.pending_goal = Some(goal);
                        nav.path_status = PathStatus::Pending;
                        brain.sub_stage = MOB_STAGE_MOVING;
                        path_queue.enqueue(
                            entity,
                            feet_voxel,
                            goal,
                            max_step_up as i32,
                            max_safe_drop as i32,
                            2,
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
            player_info.map(|(_, pos)| pos)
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
    use super::*;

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
}
