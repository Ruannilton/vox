mod actions;
mod choice;
mod needs;
mod travel;

use bevy_ecs::prelude::{Entity, Has, Local, Query, Res, ResMut, Resource, With, Without};
use glam::Vec3;
use vox_vpack::audio::AudioEventKind;

use crate::audio_events::{AudioRequest, AudioRequestQueue};
use crate::ecs::{FluidHandle, PendingWorldCommands, PlayerTag, Transform};
use crate::mob::{
    MOB_ACTION_FLEE, MobAnimationIntent, MobBrainOverride, MobBrainState, MobDiet, MobFear,
    MobGroundLocomotion, MobHerbivoreAi, MobLocomotion, MobMovementConfig, MobNavigation,
    MobPerception, MobSpeciesCatalog, MobSpeciesId, MobVitals, VoxelReservationTable,
};
use crate::mob_ai::actions::{
    ACTION_TABLE, ActionContext, ActionTargets, FeedingProfile, MovementProfile,
};
use crate::mob_ai::choice::{ChoiceInputs, choose_action};
use crate::mob_ai::needs::{is_sleep_time, update_needs};
use crate::mob_components::{
    MobAquaticLocomotion, MobHerd, MobHome, MobLifecycle, MobNeeds, MobPredation,
};
use crate::mob_lifecycle::{
    MobActionMemory, MobDying, MobSenses, damage_mob, push_mob_message,
};
use crate::mob_nav::{
    MobPathfinderQueue, clearance_height_from_half_extents, collect_avoid_block_ids,
};
use crate::tick_schedule::{SimulationClock, TICKS_PER_SECOND};
use crate::wasm_ecs_runtime::{BlockTagLookup, DynamicMessageBus, MirrorHandle};
use crate::world_clock::WorldClock;

const AI_PHASE_BUCKETS: u64 = 6;
const FAST_STEP_SECONDS: f32 = 3.0 / TICKS_PER_SECOND;
const AI_DELTA_SECONDS: f32 = FAST_STEP_SECONDS * AI_PHASE_BUCKETS as f32;
const MOB_UTILITY_AI_BUDGET_MICROSECONDS: u64 = 1500;
const FRIGHT_FEAR: f32 = 0.8;
const ATTACK_FRIGHT_TICKS: u64 = 180;

#[derive(Clone, Copy, Debug)]
pub(crate) struct MobAttack {
    pub(crate) attacker: Entity,
    pub(crate) target_entity_bits: u64,
    pub(crate) damage: f32,
    pub(crate) satiety_gain: f32,
}

#[derive(Resource, Default, Debug)]
pub(crate) struct MobAttackQueue {
    attacks: Vec<MobAttack>,
}

#[derive(Clone, Copy, Debug, Default)]
struct ActiveOverride {
    action: Option<u8>,
    target_position: Option<Vec3>,
    target_entity_bits: u64,
}

#[derive(Clone, Copy, Debug)]
struct ThreatInfo {
    distance: f32,
    position: Option<Vec3>,
    entity_bits: u64,
}

impl MobAttackQueue {
    pub(crate) fn push(&mut self, attack: MobAttack) {
        self.attacks.push(attack);
    }
}

type UtilityAiReadTuple = (
    Option<&'static MobHerbivoreAi>,
    Option<&'static MobDiet>,
    Option<&'static MobFear>,
    Option<&'static MobPerception>,
    Option<&'static MobGroundLocomotion>,
    Option<&'static MobMovementConfig>,
    Option<&'static MobSenses>,
    Option<&'static MobLifecycle>,
    Option<&'static MobHerd>,
    Option<&'static MobHome>,
    Option<&'static MobAquaticLocomotion>,
);

type UtilityAiOptMutTuple = (
    Option<&'static mut MobBrainOverride>,
    Option<&'static mut MobPredation>,
    Option<&'static mut MobNeeds>,
    Option<&'static mut MobActionMemory>,
);

type UtilityAiMutTuple = (
    &'static mut MobLocomotion,
    &'static mut MobVitals,
    &'static mut MobBrainState,
    &'static mut MobNavigation,
    &'static mut MobAnimationIntent,
);

type UtilityAiMobQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static MobSpeciesId,
        &'static Transform,
        UtilityAiReadTuple,
        UtilityAiOptMutTuple,
        UtilityAiMutTuple,
    ),
    Without<MobDying>,
>;

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct UtilityAiResources<'w> {
    clock: Res<'w, SimulationClock>,
    world_clock: Option<Res<'w, WorldClock>>,
    catalog: Res<'w, MobSpeciesCatalog>,
    mirror_handle: Option<Res<'w, MirrorHandle>>,
    fluid_handle: Option<Res<'w, FluidHandle>>,
    block_tags: Option<Res<'w, BlockTagLookup>>,
    reservations: ResMut<'w, VoxelReservationTable>,
    path_queue: ResMut<'w, MobPathfinderQueue>,
    pending_world: ResMut<'w, PendingWorldCommands>,
    attacks: ResMut<'w, MobAttackQueue>,
}

pub(crate) fn mob_utility_ai_system(
    mut budget_cursor: Local<usize>,
    resources: UtilityAiResources<'_>,
    player_query: Query<(Entity, &Transform), With<PlayerTag>>,
    position_query: Query<(&Transform, Has<MobDying>)>,
    mut mob_query: UtilityAiMobQuery<'_, '_>,
) {
    let UtilityAiResources {
        clock,
        world_clock,
        catalog,
        mirror_handle,
        fluid_handle,
        block_tags,
        mut reservations,
        mut path_queue,
        mut pending_world,
        mut attacks,
    } = resources;
    let _zone = vox_tracy::zone_span("mob_utility_ai");
    reservations.prune_expired(clock.tick);
    let Some(mirror_handle) = mirror_handle else {
        return;
    };
    let player_info = player_query
        .iter()
        .next()
        .map(|(entity, transform)| (entity, transform.position));
    let day_fraction = world_clock.map_or(0.5, |world_clock| world_clock.day_fraction(clock.tick));
    let mirror = mirror_handle.0.read();
    let ai_start_time = std::time::Instant::now();
    let start_index = *budget_cursor;
    let mut processed_decisions = 0usize;
    let mut mob_index = 0usize;
    let mut budget_hit = false;

    for (
        entity,
        &MobSpeciesId(species_id),
        transform,
        (
            herbivore_ai,
            diet,
            fear,
            perception,
            ground_locomotion,
            movement_config,
            senses,
            lifecycle,
            herd,
            home,
            aquatic,
        ),
        (mut brain_override, mut predation, mut needs, mut stored_memory),
        (mut locomotion, mut vitals, mut brain, mut navigation, mut animation_intent),
    ) in &mut mob_query
    {
        let current_index = mob_index;
        mob_index += 1;
        if current_index < start_index {
            continue;
        }
        if processed_decisions > 0
            && ai_start_time.elapsed().as_micros() as u64 >= MOB_UTILITY_AI_BUDGET_MICROSECONDS
        {
            *budget_cursor = current_index;
            budget_hit = true;
            break;
        }
        let has_behavior = herbivore_ai.is_some()
            || diet.is_some()
            || fear.is_some()
            || brain_override.is_some()
            || predation.is_some()
            || needs.is_some()
            || herd.is_some()
            || aquatic.is_some();
        if !has_behavior {
            continue;
        }
        if locomotion.frozen != 0 {
            update_animation_intent(&mut animation_intent, &brain, &locomotion, 0.0, None);
            continue;
        }
        let Some(spec) = catalog.get(species_id) else {
            continue;
        };
        let movement = MovementProfile {
            walk_speed: aquatic
                .filter(|_| ground_locomotion.is_none())
                .map(|config| config.swim_speed)
                .or_else(|| ground_locomotion.map(|config| config.walk_speed))
                .or_else(|| movement_config.map(|config| config.walk_speed))
                .unwrap_or(spec.walk_speed),
            flee_speed: aquatic
                .filter(|_| ground_locomotion.is_none())
                .map(|config| config.flee_speed)
                .or_else(|| ground_locomotion.map(|config| config.flee_speed))
                .or_else(|| movement_config.map(|config| config.flee_speed))
                .unwrap_or(spec.flee_speed),
            max_step_up: ground_locomotion
                .map(|config| config.max_step_up)
                .or_else(|| movement_config.map(|config| config.max_step_up))
                .unwrap_or(spec.max_step_up),
            max_safe_drop: ground_locomotion
                .map(|config| config.max_safe_drop)
                .or_else(|| movement_config.map(|config| config.max_safe_drop))
                .unwrap_or(spec.max_safe_drop),
            clearance_height: clearance_height_from_half_extents(locomotion.half_extents[1]),
            avoid_block_ids: collect_avoid_block_ids(ground_locomotion, block_tags.as_deref()),
        };
        let speed_ratio = (locomotion.velocity[0].hypot(locomotion.velocity[2])
            / movement.walk_speed.max(1e-3))
        .clamp(0.0, 2.0);
        let phase_due = (clock.tick / 3) % AI_PHASE_BUCKETS
            == (u64::from(vitals.ai_phase) % AI_PHASE_BUCKETS);
        let active_override = brain_override
            .as_deref_mut()
            .map_or(ActiveOverride::default(), consume_override);

        let mut fallback_memory = MobActionMemory::default();
        let memory = stored_memory
            .as_deref_mut()
            .unwrap_or(&mut fallback_memory);
        if let Some(predation) = predation.as_deref_mut() {
            predation.attack_cooldown_seconds =
                (predation.attack_cooldown_seconds - FAST_STEP_SECONDS).max(0.0);
        }
        let threat = nearest_threat(
            perception,
            memory,
            clock.tick,
            transform.position,
            player_info,
        );

        if !phase_due && active_override.action.is_none() {
            let look_target = threat
                .position
                .filter(|_| brain.active_action == MOB_ACTION_FLEE);
            update_animation_intent(
                &mut animation_intent,
                &brain,
                &locomotion,
                speed_ratio,
                look_target,
            );
            continue;
        }
        let delta_seconds = if phase_due {
            AI_DELTA_SECONDS
        } else {
            FAST_STEP_SECONDS
        };

        let hunger_decay = diet
            .map(|diet| diet.hunger_decay_per_second)
            .or_else(|| herbivore_ai.map(|ai| ai.hunger_decay_per_second))
            .unwrap_or(spec.hunger_decay_per_second);
        let hysteresis = diet
            .map(|diet| diet.hysteresis_bonus)
            .or_else(|| herbivore_ai.map(|ai| ai.hysteresis_bonus))
            .unwrap_or(spec.hysteresis_bonus);
        let feeding = FeedingProfile {
            search_radius: diet
                .map(|diet| diet.search_radius)
                .or_else(|| herbivore_ai.map(|ai| ai.perception_radius))
                .unwrap_or(spec.perception_radius),
            graze_duration: diet
                .map(|diet| diet.graze_duration_seconds)
                .or_else(|| herbivore_ai.map(|ai| ai.graze_duration_seconds))
                .unwrap_or(spec.graze_duration_seconds),
            satiety_gain: diet
                .map(|diet| diet.satiety_gain)
                .or_else(|| herbivore_ai.map(|ai| ai.graze_satiety_gain))
                .unwrap_or(spec.graze_satiety_gain),
            grazed_replacement: diet
                .map(|diet| diet.grazed_replacement_block_id)
                .or_else(|| herbivore_ai.map(|ai| ai.grazed_replacement_block_id))
                .unwrap_or(spec.grazed_replacement_block_id),
        };
        let trigger_distance = fear
            .map(|fear| fear.trigger_distance)
            .or_else(|| herbivore_ai.map(|ai| ai.flee_trigger_distance))
            .unwrap_or(spec.flee_trigger_distance);
        let safe_distance = fear
            .map(|fear| fear.safe_distance)
            .or_else(|| herbivore_ai.map(|ai| ai.flee_safe_distance))
            .unwrap_or(spec.flee_safe_distance);

        vitals.hunger = (vitals.hunger + hunger_decay * delta_seconds).clamp(0.0, 1.0);
        update_fear(
            &mut vitals,
            threat.distance,
            trigger_distance,
            safe_distance,
            memory.is_frightened(clock.tick),
        );
        let senses = senses.copied().unwrap_or_default();
        let is_swimming = aquatic.is_some_and(|aquatic| {
            aquatic.aquatic_flags & vox_mod_abi::AQUATIC_FLAG_IN_WATER != 0
        });
        if let Some(needs) = needs.as_deref_mut() {
            update_needs(
                needs,
                &mut vitals,
                &brain,
                senses.herd_size > 0,
                is_swimming,
                delta_seconds,
            );
        }
        let mother_entity_bits = lifecycle
            .filter(|lifecycle| !lifecycle.is_adult())
            .map_or(0, |lifecycle| lifecycle.mother_entity_bits);
        let mother_position = Entity::try_from_bits(mother_entity_bits)
            .and_then(|mother| position_query.get(mother).ok())
            .filter(|(_, is_dying)| !is_dying)
            .map(|(mother_transform, _)| mother_transform.position);

        let desired_action = active_override.action.unwrap_or_else(|| {
            choose_action(&ChoiceInputs {
                hunger: vitals.hunger,
                fear: vitals.fear,
                energy: vitals.energy,
                active_action: brain.active_action,
                hysteresis,
                can_graze: herbivore_ai.is_some()
                    || diet.is_some()
                    || (predation.is_none() && aquatic.is_none()),
                prey_distance: predation
                    .as_deref()
                    .filter(|_| senses.prey_entity_bits != 0)
                    .map(|_| transform.position.distance(senses.prey_position)),
                attack_reach: predation
                    .as_deref()
                    .map_or(0.0, |predation| predation.attack_reach),
                thirst: needs
                    .as_deref()
                    .filter(|needs| needs.needs_flags & vox_mod_abi::NEEDS_FLAG_THIRST != 0)
                    .map(|needs| needs.thirst),
                sleepiness: needs
                    .as_deref()
                    .filter(|needs| needs.needs_flags & vox_mod_abi::NEEDS_FLAG_SLEEP != 0)
                    .map(|needs| needs.sleepiness),
                is_sleep_time: needs
                    .as_deref()
                    .is_some_and(|needs| is_sleep_time(needs, day_fraction)),
                home_distance: home.filter(|home| returns_home_to_sleep(home)).map(|home| {
                    transform
                        .position
                        .distance(Vec3::from_array(home.home_position))
                }),
                home_radius: home.map_or(0.0, |home| home.home_radius),
                mother_distance: mother_position
                    .map(|position| transform.position.distance(position)),
                herd_distance: herd
                    .filter(|_| senses.herd_size > 0)
                    .map(|_| transform.position.distance(senses.herd_center)),
                herd_radius: herd.map_or(1.0, |herd| herd.herd_radius),
                herd_cohesion: herd.map_or(0.0, |herd| herd.cohesion),
                loneliness: needs.as_deref().map_or(0.0, |needs| needs.loneliness),
                blocked_actions: memory
                    .blocked_until_tick
                    .map(|blocked_until| blocked_until > clock.tick),
            })
        });

        let mut context = ActionContext {
            entity,
            position: transform.position,
            tick: clock.tick,
            delta_seconds,
            mirror: &mirror,
            fluid: fluid_handle.as_deref().map(|handle| handle.0.as_ref()),
            catalog: &catalog,
            block_tags: block_tags.as_deref(),
            movement: &movement,
            feeding,
            targets: ActionTargets {
                forced_position: active_override.target_position,
                forced_entity_bits: active_override.target_entity_bits,
                threat_position: threat.position,
                threat_entity_bits: threat.entity_bits,
                mother_entity_bits,
            },
            diet,
            herbivore_ai,
            fallback_edible_ids: &spec.edible_block_ids,
            senses,
            home,
            predation: predation.as_deref_mut(),
            needs: needs.as_deref_mut(),
            memory,
            locomotion: &mut locomotion,
            vitals: &mut vitals,
            brain: &mut brain,
            navigation: &mut navigation,
            reservations: &mut reservations,
            path_queue: &mut path_queue,
            pending_world: &mut pending_world,
            attacks: &mut attacks,
            living_position: &|entity_bits| {
                let (transform, is_dying) = position_query
                    .get(Entity::try_from_bits(entity_bits)?)
                    .ok()?;
                (!is_dying).then_some(transform.position)
            },
        };
        if desired_action != context.brain.active_action {
            context.begin_action(desired_action);
        }
        let handler = ACTION_TABLE
            .get(context.brain.active_action as usize)
            .copied()
            .unwrap_or(ACTION_TABLE[0]);
        handler(&mut context);

        let look_target = if brain.active_action == MOB_ACTION_FLEE {
            active_override.target_position.or(threat.position)
        } else {
            (brain.has_target_voxel != 0)
                .then(|| Vec3::from_array(brain.target_voxel.map(|axis| axis as f32 + 0.5)))
        };
        update_animation_intent(
            &mut animation_intent,
            &brain,
            &locomotion,
            speed_ratio,
            look_target,
        );
        processed_decisions += 1;
    }
    if !budget_hit {
        *budget_cursor = 0;
    }
}

type AttackResolutionMobQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static MobSpeciesId,
        &'static Transform,
        &'static mut MobVitals,
        Option<&'static mut MobLifecycle>,
        Option<&'static mut MobActionMemory>,
    ),
    Without<MobDying>,
>;

pub(crate) fn mob_attack_resolution_system(
    clock: Res<SimulationClock>,
    mut attacks: ResMut<MobAttackQueue>,
    mut message_bus: Option<ResMut<DynamicMessageBus>>,
    mut audio_requests: Option<ResMut<AudioRequestQueue>>,
    mut mob_query: AttackResolutionMobQuery<'_, '_>,
) {
    if attacks.attacks.is_empty() {
        return;
    }
    let _zone = vox_tracy::zone_span("mob_attack_resolution");
    for attack in std::mem::take(&mut attacks.attacks) {
        let Ok((attacker_species, attacker_transform, _, _, _)) = mob_query.get(attack.attacker)
        else {
            continue;
        };
        let attacker_species_id = u32::from(attacker_species.0);
        let attacker_position = attacker_transform.position;
        let Some(target) = Entity::try_from_bits(attack.target_entity_bits) else {
            continue;
        };
        let Ok((target_species, transform, mut vitals, lifecycle, memory)) =
            mob_query.get_mut(target)
        else {
            continue;
        };
        if vitals.health <= 0.0 {
            continue;
        }
        damage_mob(
            &mut vitals,
            lifecycle.map(|lifecycle| lifecycle.into_inner()),
            attack.damage,
            vox_mod_abi::MOB_DEATH_CAUSE_PREDATION,
            attack.attacker.to_bits(),
        );
        vitals.fear = vitals.fear.max(FRIGHT_FEAR);
        if let Some(mut memory) = memory {
            memory.frighten(
                attacker_position,
                attack.attacker.to_bits(),
                clock.tick + ATTACK_FRIGHT_TICKS,
            );
        }
        let has_killed = vitals.health <= 0.0;
        if let Some(audio_requests) = audio_requests.as_deref_mut() {
            audio_requests.push(AudioRequest::event(
                AudioEventKind::MobAttack,
                attacker_species_id,
                attacker_position,
                1.0,
            ));
        }
        if let Some(bus) = message_bus.as_deref_mut() {
            push_mob_message(
                bus,
                vox_mod_abi::MESSAGE_MOB_ATTACKED,
                &vox_mod_abi::MobAttackedMessage {
                    attacker_entity_bits: attack.attacker.to_bits(),
                    target_entity_bits: attack.target_entity_bits,
                    position: transform.position.to_array(),
                    damage: attack.damage,
                    attacker_species_id,
                    target_species_id: u32::from(target_species.0),
                },
            );
        }
        if has_killed
            && let Ok((_, _, mut attacker_vitals, _, _)) = mob_query.get_mut(attack.attacker)
        {
            attacker_vitals.hunger =
                (attacker_vitals.hunger - attack.satiety_gain).clamp(0.0, 1.0);
        }
    }
}

fn consume_override(brain_override: &mut MobBrainOverride) -> ActiveOverride {
    if brain_override.active == 0 {
        return ActiveOverride::default();
    }
    if brain_override.ttl_ticks == 0 {
        brain_override.active = 0;
        return ActiveOverride::default();
    }
    brain_override.ttl_ticks -= 1;
    if brain_override.ttl_ticks == 0 {
        brain_override.active = 0;
    }
    ActiveOverride {
        action: Some(brain_override.override_action),
        target_position: (brain_override.has_target_pos != 0)
            .then(|| Vec3::from_array(brain_override.target_pos)),
        target_entity_bits: brain_override.target_entity_bits,
    }
}

fn returns_home_to_sleep(home: &MobHome) -> bool {
    let required_flags = vox_mod_abi::HOME_FLAG_IS_SET | vox_mod_abi::HOME_FLAG_RETURN_TO_SLEEP;
    home.home_flags & required_flags == required_flags
}

fn nearest_threat(
    perception: Option<&MobPerception>,
    memory: &MobActionMemory,
    tick: u64,
    position: Vec3,
    player_info: Option<(Entity, Vec3)>,
) -> ThreatInfo {
    let perceived = match (perception, player_info) {
        (Some(perception), _) if perception.threat_kind != vox_mod_abi::THREAT_KIND_NONE => {
            Some(ThreatInfo {
                distance: perception.nearest_threat_dist,
                position: Some(Vec3::from_array(perception.nearest_threat_pos)),
                entity_bits: perception.nearest_threat_entity_bits,
            })
        }
        (None, Some((player_entity, player_position))) => Some(ThreatInfo {
            distance: position.distance(player_position),
            position: Some(player_position),
            entity_bits: player_entity.to_bits(),
        }),
        _ => None,
    };
    if memory.is_frightened(tick) {
        let fright_distance = position.distance(memory.fright_position);
        if perceived.is_none_or(|threat| fright_distance < threat.distance) {
            return ThreatInfo {
                distance: fright_distance,
                position: Some(memory.fright_position),
                entity_bits: memory.fright_entity_bits,
            };
        }
    }
    perceived.unwrap_or(ThreatInfo {
        distance: f32::MAX,
        position: None,
        entity_bits: 0,
    })
}

fn update_fear(
    vitals: &mut MobVitals,
    threat_distance: f32,
    trigger_distance: f32,
    safe_distance: f32,
    is_frightened: bool,
) {
    if is_frightened {
        vitals.fear = vitals.fear.max(FRIGHT_FEAR);
    } else if threat_distance <= trigger_distance {
        vitals.fear = (1.0 - threat_distance / trigger_distance.max(1e-3)).clamp(0.35, 1.0);
    } else if threat_distance >= safe_distance {
        vitals.fear = (vitals.fear - 0.35).clamp(0.0, 1.0);
    } else {
        vitals.fear = (vitals.fear - 0.1).clamp(0.0, 1.0);
    }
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
        world.insert_resource(MobAttackQueue::default());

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

    #[test]
    fn killing_attack_feeds_the_hunter_and_frightens_a_survivor() {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        let mut spawn = |position: Vec3, vitals: MobVitals| {
            world
                .spawn((
                    MobSpeciesId(MOB_SPECIES_HERBIVORE_ID),
                    Transform {
                        position,
                        ..Default::default()
                    },
                    vitals,
                    MobLifecycle::default(),
                    MobActionMemory::default(),
                ))
                .id()
        };
        let hunter = spawn(
            Vec3::ZERO,
            MobVitals {
                hunger: 0.9,
                ..Default::default()
            },
        );
        let prey = spawn(
            Vec3::X,
            MobVitals {
                health: 1.0,
                ..Default::default()
            },
        );
        let mut queue = MobAttackQueue::default();
        let attack = MobAttack {
            attacker: hunter,
            target_entity_bits: prey.to_bits(),
            damage: 0.6,
            satiety_gain: 0.7,
        };
        queue.push(attack);
        world.insert_resource(queue);
        let mut schedule = Schedule::default();
        schedule.add_systems(mob_attack_resolution_system);
        schedule.run(&mut world);
        assert!((world.get::<MobVitals>(prey).unwrap().health - 0.4).abs() < 1e-5);
        assert_eq!(world.get::<MobVitals>(hunter).unwrap().hunger, 0.9);
        assert!(world.get::<MobActionMemory>(prey).unwrap().is_frightened(1));

        world.resource_mut::<MobAttackQueue>().push(attack);
        schedule.run(&mut world);
        assert_eq!(world.get::<MobVitals>(prey).unwrap().health, 0.0);
        assert!((world.get::<MobVitals>(hunter).unwrap().hunger - 0.2).abs() < 1e-5);
        assert_eq!(
            world.get::<MobLifecycle>(prey).unwrap().damage_author_bits,
            hunter.to_bits()
        );
    }
}
