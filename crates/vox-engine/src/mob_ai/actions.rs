use bevy_ecs::prelude::Entity;
use glam::Vec3;

use crate::ecs::PendingWorldCommands;
use crate::mob::{
    MOB_ACTION_GRAZE, MOB_ACTION_IDLE, MOB_STAGE_EXECUTING,
    MOB_STAGE_MOVING, MOB_STAGE_SEEKING, MobBrainState, MobDiet, MobHerbivoreAi, MobLocomotion,
    MobNavigation, MobSpeciesCatalog, MobVitals, PathStatus, VoxelReservationTable,
};
use crate::mob_ai::travel::{TravelGoal, TravelState, moves_in_volume, stop_moving, travel_to};
use crate::mob_ai::{MobAttack, MobAttackQueue};
use crate::mob_components::{MobHome, MobNeeds, MobPredation};
use crate::mob_lifecycle::{MOB_ACTION_COUNT, MobActionMemory, MobSenses};
use crate::mob_nav::{
    LocalNavWindow, MobPathfinderQueue, NAV_WINDOW_RADIUS_XZ, NAV_WINDOW_RADIUS_Y,
    compute_context_flee_2d,
};
use crate::voxel_fluid_worker::FluidBridge;
use crate::voxel_mirror::MirrorManager;
use crate::wasm_ecs_runtime::BlockTagLookup;

const GRAZE_RESERVATION_TTL_TICKS: u64 = 180;
const GRAZE_RETRY_TICKS: u64 = 180;
const CHASE_RETRY_TICKS: u64 = 600;
const DRINK_RETRY_TICKS: u64 = 1200;
const SHELTER_RETRY_TICKS: u64 = 1800;
const FOLLOW_RETRY_TICKS: u64 = 300;
const TRAVEL_GIVE_UP_SECONDS: f32 = 6.0;
const FOLLOW_ARRIVAL_DISTANCE: f32 = 2.5;
const DRINK_ARRIVAL_DISTANCE: f32 = 0.8;
const GOTO_ARRIVAL_DISTANCE: f32 = 0.8;
const GRAZE_ARRIVAL_DISTANCE: f32 = 1.25;
const CHASE_REACH_FRACTION: f32 = 0.8;
const ATTACK_REACH_TOLERANCE: f32 = 1.25;
const SHELTER_SLEEP_PAUSE_SECONDS: f32 = 0.5;

pub(crate) type ActionHandler = fn(&mut ActionContext<'_>);

pub(crate) const ACTION_TABLE: [ActionHandler; MOB_ACTION_COUNT] = [
    idle, wander, graze, flee, chase, attack, follow, drink, sleep, go_to, shelter,
];

#[derive(Clone, Debug)]
pub(crate) struct MovementProfile {
    pub(crate) walk_speed: f32,
    pub(crate) flee_speed: f32,
    pub(crate) max_step_up: u8,
    pub(crate) max_safe_drop: u8,
    pub(crate) clearance_height: i32,
    pub(crate) avoid_block_ids: Vec<u16>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FeedingProfile {
    pub(crate) search_radius: i32,
    pub(crate) graze_duration: f32,
    pub(crate) satiety_gain: f32,
    pub(crate) grazed_replacement: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ActionTargets {
    pub(crate) forced_position: Option<Vec3>,
    pub(crate) forced_entity_bits: u64,
    pub(crate) threat_position: Option<Vec3>,
    pub(crate) threat_entity_bits: u64,
    pub(crate) mother_entity_bits: u64,
}

pub(crate) struct ActionContext<'a> {
    pub(crate) entity: Entity,
    pub(crate) position: Vec3,
    pub(crate) tick: u64,
    pub(crate) delta_seconds: f32,
    pub(crate) mirror: &'a MirrorManager,
    pub(crate) fluid: Option<&'a FluidBridge>,
    pub(crate) catalog: &'a MobSpeciesCatalog,
    pub(crate) block_tags: Option<&'a BlockTagLookup>,
    pub(crate) movement: &'a MovementProfile,
    pub(crate) feeding: FeedingProfile,
    pub(crate) targets: ActionTargets,
    pub(crate) diet: Option<&'a MobDiet>,
    pub(crate) herbivore_ai: Option<&'a MobHerbivoreAi>,
    pub(crate) fallback_edible_ids: &'a [u16],
    pub(crate) senses: MobSenses,
    pub(crate) home: Option<&'a MobHome>,
    pub(crate) predation: Option<&'a mut MobPredation>,
    pub(crate) needs: Option<&'a mut MobNeeds>,
    pub(crate) memory: &'a mut MobActionMemory,
    pub(crate) locomotion: &'a mut MobLocomotion,
    pub(crate) vitals: &'a mut MobVitals,
    pub(crate) brain: &'a mut MobBrainState,
    pub(crate) navigation: &'a mut MobNavigation,
    pub(crate) reservations: &'a mut VoxelReservationTable,
    pub(crate) path_queue: &'a mut MobPathfinderQueue,
    pub(crate) pending_world: &'a mut PendingWorldCommands,
    pub(crate) attacks: &'a mut MobAttackQueue,
    pub(crate) living_position: &'a dyn Fn(u64) -> Option<Vec3>,
}

impl ActionContext<'_> {
    pub(crate) fn feet_voxel(&self) -> [i32; 3] {
        [
            self.position.x.floor() as i32,
            (self.position.y - self.locomotion.half_extents[1] + 0.05).floor() as i32,
            self.position.z.floor() as i32,
        ]
    }

    pub(crate) fn begin_action(&mut self, action: u8) {
        if self.brain.active_action == MOB_ACTION_GRAZE {
            self.reservations.release_owner(self.entity);
        }
        stop_moving(self);
        self.navigation.pending_goal = None;
        self.brain.active_action = action;
        self.brain.sub_stage = MOB_STAGE_SEEKING;
        self.brain.action_timer = 0.0;
        self.brain.has_target_voxel = 0;
        self.memory.move_speed = 0.0;
        self.memory.stalled_seconds = 0.0;
        self.memory.best_distance = f32::MAX;
    }

    pub(crate) fn request_path(&mut self, goal: [i32; 3], window: LocalNavWindow) {
        self.navigation.pending_goal = Some(goal);
        self.navigation.path_status = PathStatus::Pending;
        self.path_queue.enqueue_with_avoid(
            self.entity,
            self.feet_voxel(),
            goal,
            i32::from(self.movement.max_step_up),
            i32::from(self.movement.max_safe_drop),
            self.movement.clearance_height,
            self.movement.avoid_block_ids.clone(),
            window,
        );
    }

    fn capture_window(&self, radius_xz: i32) -> LocalNavWindow {
        LocalNavWindow::capture_with_fluid(
            self.mirror,
            self.fluid,
            self.feet_voxel(),
            radius_xz.clamp(1, NAV_WINDOW_RADIUS_XZ),
            NAV_WINDOW_RADIUS_Y,
        )
    }

    fn rest(&mut self, seconds: f32) {
        self.begin_action(MOB_ACTION_IDLE);
        self.brain.sub_stage = MOB_STAGE_EXECUTING;
        self.brain.action_timer = seconds;
    }

    fn abandon(&mut self, retry_ticks: u64) {
        let action = self.brain.active_action as usize;
        if let Some(blocked_until) = self.memory.blocked_until_tick.get_mut(action) {
            *blocked_until = self.tick + retry_ticks;
        }
        self.rest(0.0);
    }

    fn hunt_target(&self) -> Option<(u64, Vec3)> {
        [self.targets.forced_entity_bits, self.senses.prey_entity_bits]
            .into_iter()
            .find_map(|entity_bits| Some((entity_bits, (self.living_position)(entity_bits)?)))
    }

    fn face(&mut self, target: Vec3) {
        let offset = target - self.position;
        if offset.x * offset.x + offset.z * offset.z > 1e-4 {
            self.locomotion.yaw_radians = offset.x.atan2(offset.z);
        }
    }
}

fn idle(context: &mut ActionContext<'_>) {
    context.locomotion.desired_velocity_xz = [0.0, 0.0];
    context.brain.action_timer = (context.brain.action_timer - context.delta_seconds).max(0.0);
}

fn wander(context: &mut ActionContext<'_>) {
    if context.locomotion.locomotion_mode == vox_mod_abi::MOB_LOCOMOTION_MODE_AQUATIC {
        context.brain.sub_stage = MOB_STAGE_MOVING;
        context.locomotion.desired_velocity_xz = [0.0, 0.0];
        return;
    }
    if context.navigation.path_status != PathStatus::Idle
        || context.navigation.replan_cooldown_ticks != 0
    {
        return;
    }
    let seed = context
        .tick
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(context.entity.to_bits());
    let feet_voxel = context.feet_voxel();
    let goal = [
        feet_voxel[0] + (seed & 7) as i32 - 3,
        feet_voxel[1],
        feet_voxel[2] + (seed >> 3 & 7) as i32 - 3,
    ];
    if crate::mob_nav::is_standable_in_mirror(
        context.mirror,
        goal,
        context.movement.clearance_height,
    ) {
        let window = context.capture_window(crate::mob_nav::WANDER_NAV_WINDOW_RADIUS_XZ);
        if window.is_standable(goal, context.movement.clearance_height) {
            context.brain.sub_stage = MOB_STAGE_MOVING;
            context.request_path(goal, window);
        }
    }
}

fn graze(context: &mut ActionContext<'_>) {
    match context.brain.sub_stage {
        MOB_STAGE_SEEKING => seek_food(context),
        MOB_STAGE_MOVING => approach_food(context),
        _ => eat(context),
    }
}

fn seek_food(context: &mut ActionContext<'_>) {
    let edible_ids = resolve_edible_block_ids(
        context.diet,
        context.herbivore_ai,
        context.catalog,
        context.block_tags,
        context.fallback_edible_ids,
    );
    let search_radius = context.feeding.search_radius;
    let window = context.capture_window(search_radius);
    let target_ground = window.find_nearest_edible(
        context.feet_voxel(),
        &edible_ids,
        search_radius,
        context.movement.clearance_height,
    );
    let reserved_ground = target_ground.filter(|&ground| {
        context.reservations.try_reserve(
            ground,
            context.entity,
            context.tick,
            GRAZE_RESERVATION_TTL_TICKS,
        )
    });
    let Some(ground) = reserved_ground else {
        context.abandon(GRAZE_RETRY_TICKS);
        return;
    };
    context.brain.target_voxel = ground;
    context.brain.has_target_voxel = 1;
    context.brain.sub_stage = MOB_STAGE_MOVING;
    if !moves_in_volume(context.locomotion) {
        context.request_path([ground[0], ground[1] + 1, ground[2]], window);
    }
}

fn approach_food(context: &mut ActionContext<'_>) {
    if context.brain.has_target_voxel == 0 {
        return;
    }
    let ground = context.brain.target_voxel;
    let target = Vec3::new(
        ground[0] as f32 + 0.5,
        ground[1] as f32 + 1.0 + context.locomotion.half_extents[1],
        ground[2] as f32 + 0.5,
    );
    if moves_in_volume(context.locomotion) {
        let state = travel_to(
            context,
            TravelGoal {
                position: target,
                arrival_distance: GRAZE_ARRIVAL_DISTANCE,
                speed: context.movement.walk_speed,
                give_up_seconds: TRAVEL_GIVE_UP_SECONDS,
            },
        );
        match state {
            TravelState::Arrived => start_executing(context, context.feeding.graze_duration),
            TravelState::Failed => context.abandon(GRAZE_RETRY_TICKS),
            TravelState::Moving => {}
        }
        return;
    }
    let offset = target - context.position;
    if offset.x * offset.x + offset.z * offset.z <= GRAZE_ARRIVAL_DISTANCE {
        start_executing(context, context.feeding.graze_duration);
    } else if context.navigation.path_status == PathStatus::Unreachable {
        context.rest(1.0);
    }
}

fn eat(context: &mut ActionContext<'_>) {
    context.locomotion.desired_velocity_xz = [0.0, 0.0];
    context.brain.action_timer -= context.delta_seconds;
    if context.brain.action_timer > 0.0 {
        return;
    }
    if context.brain.has_target_voxel != 0 && context.feeding.grazed_replacement != 0 {
        context.pending_world.push_block_edit(
            context.brain.target_voxel,
            context.feeding.grazed_replacement,
            vox_mod_abi::EDIT_CAUSE_MOB,
        );
    }
    context.vitals.hunger = (context.vitals.hunger - context.feeding.satiety_gain).clamp(0.0, 1.0);
    context.rest(1.0);
}

fn flee(context: &mut ActionContext<'_>) {
    let _zone = vox_tracy::zone_span("mob_fear_flee");
    let Some(threat_position) = context
        .targets
        .forced_position
        .or(context.targets.threat_position)
    else {
        return;
    };
    context.brain.target_entity_bits = context.targets.threat_entity_bits;
    let direction = if moves_in_volume(context.locomotion) {
        let away = Vec3::new(
            context.position.x - threat_position.x,
            0.0,
            context.position.z - threat_position.z,
        )
        .normalize_or_zero();
        [away.x, away.z]
    } else {
        compute_context_flee_2d(
            context.position,
            threat_position,
            context.mirror,
            i32::from(context.movement.max_safe_drop),
            &context.movement.avoid_block_ids,
            context.locomotion.half_extents[1],
        )
    };
    context.locomotion.desired_velocity_xz =
        direction.map(|axis| axis * context.movement.flee_speed);
    if direction[0] * direction[0] + direction[1] * direction[1] > 1e-4 {
        context.locomotion.yaw_radians = direction[0].atan2(direction[1]);
    }
    context.brain.sub_stage = MOB_STAGE_MOVING;
}

fn chase(context: &mut ActionContext<'_>) {
    let Some((prey_entity_bits, prey_position)) = context.hunt_target() else {
        context.abandon(0);
        return;
    };
    let (hunt_speed, attack_reach, give_up_seconds) = context.predation.as_deref().map_or(
        (
            context.movement.flee_speed,
            FOLLOW_ARRIVAL_DISTANCE,
            TRAVEL_GIVE_UP_SECONDS,
        ),
        |predation| {
            (
                predation.hunt_speed,
                predation.attack_reach,
                predation.give_up_seconds,
            )
        },
    );
    context.brain.target_entity_bits = prey_entity_bits;
    context.brain.sub_stage = MOB_STAGE_MOVING;
    let state = travel_to(
        context,
        TravelGoal {
            position: prey_position,
            arrival_distance: attack_reach * CHASE_REACH_FRACTION,
            speed: hunt_speed,
            give_up_seconds,
        },
    );
    if state == TravelState::Failed {
        context.abandon(CHASE_RETRY_TICKS);
    }
}

fn attack(context: &mut ActionContext<'_>) {
    let Some((prey_entity_bits, prey_position)) = context.hunt_target() else {
        context.abandon(0);
        return;
    };
    context.locomotion.desired_velocity_xz = [0.0, 0.0];
    context.face(prey_position);
    context.brain.target_entity_bits = prey_entity_bits;
    context.brain.sub_stage = MOB_STAGE_EXECUTING;
    let distance = context.position.distance(prey_position);
    let entity = context.entity;
    let Some(predation) = context.predation.as_deref_mut() else {
        return;
    };
    if predation.attack_cooldown_seconds > 0.0
        || distance > predation.attack_reach * ATTACK_REACH_TOLERANCE
    {
        return;
    }
    predation.attack_cooldown_seconds = predation.attack_interval_seconds;
    context.attacks.push(MobAttack {
        attacker: entity,
        target_entity_bits: prey_entity_bits,
        damage: predation.attack_damage,
        satiety_gain: predation.satiety_gain,
    });
}

fn follow(context: &mut ActionContext<'_>) {
    let mother_position = (context.living_position)(context.targets.mother_entity_bits);
    let forced_position = (context.living_position)(context.targets.forced_entity_bits);
    let is_mother = forced_position.is_none() && mother_position.is_some();
    let Some(target) = forced_position.or(mother_position).or_else(|| {
        (context.senses.herd_size > 0).then_some(context.senses.herd_center)
    }) else {
        context.abandon(0);
        return;
    };
    context.brain.sub_stage = MOB_STAGE_MOVING;
    let speed = if is_mother {
        0.5 * (context.movement.walk_speed + context.movement.flee_speed)
    } else {
        context.movement.walk_speed
    };
    let state = travel_to(
        context,
        TravelGoal {
            position: target,
            arrival_distance: FOLLOW_ARRIVAL_DISTANCE,
            speed,
            give_up_seconds: TRAVEL_GIVE_UP_SECONDS,
        },
    );
    match state {
        TravelState::Arrived => context.rest(1.0),
        TravelState::Failed => context.abandon(FOLLOW_RETRY_TICKS),
        TravelState::Moving => {}
    }
}

fn drink(context: &mut ActionContext<'_>) {
    match context.brain.sub_stage {
        MOB_STAGE_SEEKING => {
            let search_radius = context
                .needs
                .as_deref()
                .map_or(NAV_WINDOW_RADIUS_XZ, |needs| needs.water_search_radius as i32)
                .clamp(1, NAV_WINDOW_RADIUS_XZ);
            let window = context.capture_window(search_radius);
            let shore = window.find_nearest_shore(
                context.feet_voxel(),
                context.movement.clearance_height,
            );
            let Some(shore) = shore else {
                context.abandon(DRINK_RETRY_TICKS);
                return;
            };
            context.brain.target_voxel = shore.water_voxel;
            context.brain.has_target_voxel = 1;
            context.brain.sub_stage = MOB_STAGE_MOVING;
            context.memory.shore_target = Some(shore.standing_voxel);
        }
        MOB_STAGE_MOVING => {
            let Some(standing_voxel) = context.memory.shore_target else {
                context.abandon(0);
                return;
            };
            let state = travel_to(
                context,
                TravelGoal {
                    position: Vec3::from_array(standing_voxel.map(|axis| axis as f32 + 0.5)),
                    arrival_distance: DRINK_ARRIVAL_DISTANCE,
                    speed: context.movement.walk_speed,
                    give_up_seconds: TRAVEL_GIVE_UP_SECONDS,
                },
            );
            match state {
                TravelState::Arrived => {
                    let water_voxel = context.brain.target_voxel;
                    context.face(Vec3::from_array(water_voxel.map(|axis| axis as f32 + 0.5)));
                    let seconds = context
                        .needs
                        .as_deref()
                        .map_or(1.0, |needs| needs.drink_seconds);
                    start_executing(context, seconds);
                }
                TravelState::Failed => context.abandon(DRINK_RETRY_TICKS),
                TravelState::Moving => {}
            }
        }
        _ => {
            context.locomotion.desired_velocity_xz = [0.0, 0.0];
            context.brain.action_timer -= context.delta_seconds;
            if context.brain.action_timer <= 0.0 {
                if let Some(needs) = context.needs.as_deref_mut() {
                    needs.thirst = 0.0;
                }
                context.rest(1.0);
            }
        }
    }
}

fn sleep(context: &mut ActionContext<'_>) {
    context.locomotion.desired_velocity_xz = [0.0, 0.0];
    context.brain.sub_stage = MOB_STAGE_EXECUTING;
}

fn go_to(context: &mut ActionContext<'_>) {
    let Some(target) = context.targets.forced_position else {
        context.abandon(0);
        return;
    };
    context.brain.sub_stage = MOB_STAGE_MOVING;
    let state = travel_to(
        context,
        TravelGoal {
            position: target,
            arrival_distance: GOTO_ARRIVAL_DISTANCE,
            speed: context.movement.walk_speed,
            give_up_seconds: TRAVEL_GIVE_UP_SECONDS,
        },
    );
    if state != TravelState::Moving {
        context.brain.sub_stage = MOB_STAGE_EXECUTING;
    }
}

fn shelter(context: &mut ActionContext<'_>) {
    let Some(home) = context
        .home
        .filter(|home| home.home_flags & vox_mod_abi::HOME_FLAG_IS_SET != 0)
    else {
        context.abandon(SHELTER_RETRY_TICKS);
        return;
    };
    context.brain.sub_stage = MOB_STAGE_MOVING;
    let state = travel_to(
        context,
        TravelGoal {
            position: Vec3::from_array(home.home_position),
            arrival_distance: (home.home_radius * 0.5).max(1.0),
            speed: context.movement.walk_speed,
            give_up_seconds: TRAVEL_GIVE_UP_SECONDS,
        },
    );
    match state {
        TravelState::Arrived => {
            context.rest(SHELTER_SLEEP_PAUSE_SECONDS);
        }
        TravelState::Failed => context.abandon(SHELTER_RETRY_TICKS),
        TravelState::Moving => {}
    }
}

fn start_executing(context: &mut ActionContext<'_>, seconds: f32) {
    stop_moving(context);
    context.brain.sub_stage = MOB_STAGE_EXECUTING;
    context.brain.action_timer = seconds;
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
