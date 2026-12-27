use glam::Vec3;

use crate::mob::{MobLocomotion, PathStatus, is_swimmable};
use crate::mob_aerial::find_volumetric_path;
use crate::mob_ai::actions::ActionContext;
use crate::mob_nav::{LocalNavWindow, NAV_WINDOW_RADIUS_XZ, NAV_WINDOW_RADIUS_Y};

const TRAVEL_MAX_STAGE_DISTANCE: i32 = 12;
const TRAVEL_REPLAN_DISTANCE: i32 = 2;
const TRAVEL_GOAL_SEARCH_RADIUS: i32 = 3;
const TRAVEL_PROGRESS_DISTANCE: f32 = 0.5;
const VOLUMETRIC_MAX_EXPANSIONS: usize = 400;
const VOLUMETRIC_WAYPOINT_LOOKAHEAD: usize = 3;
const VOLUMETRIC_RAY_STEP: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TravelState {
    Arrived,
    Moving,
    Failed,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TravelGoal {
    pub(crate) position: Vec3,
    pub(crate) arrival_distance: f32,
    pub(crate) speed: f32,
    pub(crate) give_up_seconds: f32,
}

pub(crate) fn moves_in_volume(locomotion: &MobLocomotion) -> bool {
    matches!(
        locomotion.locomotion_mode,
        vox_mod_abi::MOB_LOCOMOTION_MODE_AERIAL | vox_mod_abi::MOB_LOCOMOTION_MODE_AQUATIC
    )
}

pub(crate) fn travel_to(context: &mut ActionContext<'_>, goal: TravelGoal) -> TravelState {
    let is_volumetric = moves_in_volume(context.locomotion);
    let offset = goal.position - context.position;
    let distance = if is_volumetric {
        offset.length()
    } else {
        Vec3::new(offset.x, 0.0, offset.z).length()
    };
    if distance <= goal.arrival_distance {
        stop_moving(context);
        return TravelState::Arrived;
    }
    context.memory.move_speed = goal.speed;
    if distance < context.memory.best_distance - TRAVEL_PROGRESS_DISTANCE {
        context.memory.best_distance = distance;
        context.memory.stalled_seconds = 0.0;
    } else {
        context.memory.stalled_seconds += context.delta_seconds;
        if context.memory.stalled_seconds >= goal.give_up_seconds {
            stop_moving(context);
            return TravelState::Failed;
        }
    }
    if is_volumetric {
        steer_in_volume(context, goal);
    } else {
        plan_ground_path(context, goal);
    }
    TravelState::Moving
}

pub(crate) fn stop_moving(context: &mut ActionContext<'_>) {
    context.locomotion.desired_velocity_xz = [0.0, 0.0];
    context.memory.steer_target = None;
    context.memory.planned_voxel = None;
    context.path_queue.cancel_for(context.entity);
    context.navigation.waypoints.clear();
    context.navigation.current_waypoint = 0;
    context.navigation.path_status = PathStatus::Idle;
}

fn plan_ground_path(context: &mut ActionContext<'_>, goal: TravelGoal) {
    if context.navigation.path_status == PathStatus::Unreachable {
        context.navigation.path_status = PathStatus::Idle;
        context.memory.planned_voxel = None;
        return;
    }
    let goal_voxel = goal.position.floor().as_ivec3().to_array();
    let is_plan_current = context
        .memory
        .planned_voxel
        .is_some_and(|planned| chebyshev(planned, goal_voxel) < TRAVEL_REPLAN_DISTANCE);
    if context.navigation.path_status == PathStatus::Pending
        || context.navigation.replan_cooldown_ticks > 0
        || (is_plan_current && context.navigation.path_status == PathStatus::Ready)
    {
        return;
    }
    let feet_voxel = context.feet_voxel();
    let offset = [0, 2].map(|axis| goal_voxel[axis] - feet_voxel[axis]);
    let reach = offset[0].abs().max(offset[1].abs());
    let stage_voxel = if reach > TRAVEL_MAX_STAGE_DISTANCE {
        [
            feet_voxel[0] + offset[0] * TRAVEL_MAX_STAGE_DISTANCE / reach,
            feet_voxel[1],
            feet_voxel[2] + offset[1] * TRAVEL_MAX_STAGE_DISTANCE / reach,
        ]
    } else {
        goal_voxel
    };
    let window_radius =
        (reach.min(TRAVEL_MAX_STAGE_DISTANCE) + TRAVEL_GOAL_SEARCH_RADIUS + 1)
            .min(NAV_WINDOW_RADIUS_XZ);
    let window = LocalNavWindow::capture_with_fluid(
        context.mirror,
        context.fluid,
        feet_voxel,
        window_radius,
        NAV_WINDOW_RADIUS_Y,
    );
    let Some(target_voxel) = window.find_nearest_standable(
        stage_voxel,
        TRAVEL_GOAL_SEARCH_RADIUS,
        context.movement.clearance_height,
    ) else {
        context.navigation.replan_cooldown_ticks = 10;
        return;
    };
    if target_voxel == feet_voxel {
        context.navigation.replan_cooldown_ticks = 10;
        context.memory.planned_voxel = Some(goal_voxel);
        return;
    }
    context.memory.planned_voxel = Some(goal_voxel);
    context.request_path(target_voxel, window);
}

fn steer_in_volume(context: &mut ActionContext<'_>, goal: TravelGoal) {
    let is_aquatic =
        context.locomotion.locomotion_mode == vox_mod_abi::MOB_LOCOMOTION_MODE_AQUATIC;
    let mirror = context.mirror;
    let fluid = context.fluid;
    let is_free = |voxel: [i32; 3]| {
        mirror.voxel_get(voxel).is_some_and(|sample| !sample.solid)
            && (!is_aquatic
                || fluid.is_some_and(|fluid| is_swimmable(&fluid.sample_at(voxel))))
    };
    let origin = context.position;
    let target = if is_straight_line_free(origin, goal.position, is_free) {
        goal.position
    } else {
        find_volumetric_path(
            origin.floor().as_ivec3().to_array(),
            goal.position.floor().as_ivec3().to_array(),
            VOLUMETRIC_MAX_EXPANSIONS,
            is_free,
        )
        .and_then(|path| {
            path.get(VOLUMETRIC_WAYPOINT_LOOKAHEAD.min(path.len().saturating_sub(1)))
                .map(|waypoint| Vec3::from_array(waypoint.map(|axis| axis as f32 + 0.5)))
        })
        .unwrap_or(goal.position)
    };
    context.memory.steer_target = Some(target);
    let direction = Vec3::new(target.x - origin.x, 0.0, target.z - origin.z).normalize_or_zero();
    context.locomotion.desired_velocity_xz = [direction.x * goal.speed, direction.z * goal.speed];
}

fn is_straight_line_free(
    origin: Vec3,
    target: Vec3,
    is_free: impl Fn([i32; 3]) -> bool,
) -> bool {
    let offset = target - origin;
    let steps = (offset.length() / VOLUMETRIC_RAY_STEP).ceil().max(1.0) as i32;
    (1..=steps).all(|step| {
        let position = origin + offset * (step as f32 / steps as f32);
        is_free(position.floor().as_ivec3().to_array())
    })
}

fn chebyshev(left: [i32; 3], right: [i32; 3]) -> i32 {
    (0..3)
        .map(|axis| (left[axis] - right[axis]).abs())
        .max()
        .unwrap_or(0)
}
