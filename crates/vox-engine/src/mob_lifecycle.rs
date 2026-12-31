use std::collections::HashMap;

use bevy_ecs::prelude::{Commands, Component, Entity, Query, Res, ResMut, With, Without, World};
use bytemuck::Pod;
use glam::Vec3;
use serde_json::Value;
use vox_vpack::audio::AudioEventKind;

use crate::audio_events::{AudioRequest, AudioRequestQueue};
use crate::ecs::{FluidHandle, Transform};
use crate::growth_clock::hash_mix;
use crate::mob::{
    DormantEntityStore, MOB_ACTION_IDLE, MobAnimationIntent, MobBrainState, MobGroundLocomotion,
    MobLocomotion, MobMovementConfig, MobNavigation, MobSpawnRequest, MobSpawnerState,
    MobSpeciesCatalog, MobSpeciesId, MobVitals, PathStatus, VoxelReservationTable,
    spawn_mob_with_commands,
};
use crate::mob_components::MobLifecycle;
use crate::mob_nav::MobPathfinderQueue;
use crate::mob_render::MobRenderFrameData;
use crate::mob_spawning::find_open_position_near;
use crate::tick_schedule::{SimulationClock, TICKS_PER_SECOND};
use crate::wasm_ecs_runtime::{DynamicMessageBus, MirrorHandle, WasmFrameContext};

pub(crate) const MOB_ACTION_COUNT: usize = 11;
pub(crate) const MOB_DEATH_CLIP_KEY: &str = "death";

const DEATH_ANIMATION_MAX_SECONDS: f32 = 1.5;
const FAST_STEP_SECONDS: f32 = 3.0 / TICKS_PER_SECOND;
const DEFAULT_BABY_SCALE: f32 = 0.5;
const DEFAULT_REPRODUCTION_AREA_RADIUS: f32 = 48.0;
const REPRODUCTION_MAX_FEAR: f32 = 0.2;
const REPRODUCTION_HUNGER_COST: f32 = 0.35;
const LITTER_SEARCH_RADIUS: i32 = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MobLifecycleSpec {
    pub(crate) baby_scale: f32,
    pub(crate) adult_after_seconds: f32,
    pub(crate) max_age_seconds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MobReproductionSpec {
    pub(crate) min_satiety: f32,
    pub(crate) partner_radius: f32,
    pub(crate) cooldown_seconds: f32,
    pub(crate) litter_min: u32,
    pub(crate) litter_max: u32,
    pub(crate) max_per_area: usize,
    pub(crate) area_radius: f32,
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub(crate) struct MobDying;

#[derive(Component, Clone, Copy, Debug, Default)]
pub(crate) struct MobSenses {
    pub(crate) prey_entity_bits: u64,
    pub(crate) prey_position: Vec3,
    pub(crate) herd_center: Vec3,
    pub(crate) herd_size: u32,
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub(crate) struct MobActionMemory {
    pub(crate) steer_target: Option<Vec3>,
    pub(crate) planned_voxel: Option<[i32; 3]>,
    pub(crate) move_speed: f32,
    pub(crate) stalled_seconds: f32,
    pub(crate) best_distance: f32,
    pub(crate) blocked_until_tick: [u64; MOB_ACTION_COUNT],
    pub(crate) shore_target: Option<[i32; 3]>,
    pub(crate) next_shore_search_tick: u64,
    pub(crate) fright_position: Vec3,
    pub(crate) fright_entity_bits: u64,
    pub(crate) fright_until_tick: u64,
}

impl MobActionMemory {
    pub(crate) fn frighten(&mut self, position: Vec3, entity_bits: u64, until_tick: u64) {
        self.fright_position = position;
        self.fright_entity_bits = entity_bits;
        self.fright_until_tick = until_tick;
    }

    pub(crate) fn is_frightened(&self, tick: u64) -> bool {
        tick < self.fright_until_tick
    }
}

impl MobLifecycle {
    pub(crate) fn is_adult(&self) -> bool {
        self.lifecycle_flags & vox_mod_abi::LIFECYCLE_FLAG_ADULT != 0
    }

    pub(crate) fn has_state_to_save(&self) -> bool {
        self.adult_age_seconds > 0.0 || self.max_age_seconds > 0.0 || self.litter_cooldown_seconds > 0.0
    }

    pub(crate) fn record_damage(&mut self, cause: u32, author_bits: u64) {
        self.damage_cause = cause;
        self.damage_author_bits = author_bits;
    }
}

impl MobLifecycleSpec {
    pub(crate) fn from_species_json(value: &Value) -> Option<Self> {
        let lifecycle = value.get("lifecycle")?;
        Some(Self {
            baby_scale: json_f32(lifecycle, "baby_scale", DEFAULT_BABY_SCALE).clamp(0.1, 1.0),
            adult_after_seconds: json_f32(lifecycle, "adult_after_seconds", 0.0).max(0.0),
            max_age_seconds: json_f32(lifecycle, "max_age_seconds", 0.0).max(0.0),
        })
    }

    pub(crate) fn adult_component(spec: Option<&Self>, tick: u64) -> MobLifecycle {
        let Some(spec) = spec else {
            return MobLifecycle {
                last_update_tick: tick,
                ..Default::default()
            };
        };
        MobLifecycle {
            last_update_tick: tick,
            age_seconds: spec.adult_after_seconds,
            adult_age_seconds: spec.adult_after_seconds,
            max_age_seconds: spec.max_age_seconds,
            baby_scale: spec.baby_scale,
            ..Default::default()
        }
    }
}

impl MobReproductionSpec {
    pub(crate) fn from_species_json(value: &Value) -> Option<Self> {
        let reproduction = value.get("reproduction")?;
        let litter = reproduction.get("litter");
        let litter_size = |key: &str| {
            litter
                .and_then(|litter| litter.get(key))
                .and_then(Value::as_f64)
                .map_or(1, |size| size.max(1.0) as u32)
        };
        let litter_min = litter_size("min");
        Some(Self {
            min_satiety: json_f32(reproduction, "min_satiety", 0.6).clamp(0.0, 1.0),
            partner_radius: json_f32(reproduction, "partner_radius", 8.0).max(1.0),
            cooldown_seconds: json_f32(reproduction, "cooldown_seconds", 600.0).max(1.0),
            litter_min,
            litter_max: litter_size("max").max(litter_min),
            max_per_area: json_f32(reproduction, "max_per_area", 12.0).max(0.0) as usize,
            area_radius: json_f32(
                reproduction,
                "area_radius",
                DEFAULT_REPRODUCTION_AREA_RADIUS,
            )
            .max(1.0),
        })
    }
}

pub(crate) fn emit_mob_message<M: Pod>(world: &mut World, name: &str, message: &M) {
    if let Some(mut bus) = world.get_resource_mut::<DynamicMessageBus>() {
        push_mob_message(&mut bus, name, message);
    }
}

pub(crate) fn push_mob_message<M: Pod>(bus: &mut DynamicMessageBus, name: &str, message: &M) {
    if let Some(handle) = bus.handle_by_name(name) {
        bus.push_next(handle, bytemuck::bytes_of(message));
    }
}

pub(crate) fn damage_mob(
    vitals: &mut MobVitals,
    lifecycle: Option<&mut MobLifecycle>,
    damage: f32,
    cause: u32,
    author_bits: u64,
) {
    if damage <= 0.0 || vitals.health <= 0.0 {
        return;
    }
    vitals.health = (vitals.health - damage).max(0.0);
    if let Some(lifecycle) = lifecycle {
        lifecycle.record_damage(cause, author_bits);
    }
}

pub(crate) fn lifecycle_scale(lifecycle: &MobLifecycle) -> f32 {
    if lifecycle.is_adult() || lifecycle.adult_age_seconds <= 0.0 {
        return 1.0;
    }
    let growth = (lifecycle.age_seconds / lifecycle.adult_age_seconds).clamp(0.0, 1.0);
    lifecycle.baby_scale + (1.0 - lifecycle.baby_scale) * growth
}

pub(crate) fn apply_lifecycle_scale(world: &mut World, entity: Entity) -> f32 {
    let Some(&MobSpeciesId(species_id)) = world.get::<MobSpeciesId>(entity) else {
        return 0.0;
    };
    let adult_half_extents = adult_half_extents(
        world.get::<MobGroundLocomotion>(entity),
        world.get::<MobMovementConfig>(entity),
        world
            .get_resource::<MobSpeciesCatalog>()
            .and_then(|catalog| catalog.get(species_id))
            .map(|spec| spec.half_extents),
    );
    let Some(mut lifecycle) = world.get_mut::<MobLifecycle>(entity) else {
        return 0.0;
    };
    lifecycle.scale = lifecycle_scale(&lifecycle);
    let scale = lifecycle.scale;
    let Some(mut locomotion) = world.get_mut::<MobLocomotion>(entity) else {
        return 0.0;
    };
    let previous_half_height = locomotion.half_extents[1];
    if let Some(half_extents) = adult_half_extents {
        locomotion.half_extents = (half_extents * scale).to_array();
    }
    locomotion.half_extents[1] - previous_half_height
}

pub(crate) fn mob_death_system(
    mut commands: Commands,
    catalog: Res<MobSpeciesCatalog>,
    render_data: Option<Res<MobRenderFrameData>>,
    mut message_bus: Option<ResMut<DynamicMessageBus>>,
    mut audio_requests: Option<ResMut<AudioRequestQueue>>,
    mut reservations: ResMut<VoxelReservationTable>,
    mut path_queue: ResMut<MobPathfinderQueue>,
    mut alive_query: Query<
        (
            Entity,
            &MobSpeciesId,
            &Transform,
            &MobVitals,
            &mut MobLifecycle,
            &mut MobLocomotion,
            &mut MobNavigation,
            &mut MobBrainState,
            &mut MobAnimationIntent,
        ),
        Without<MobDying>,
    >,
    mut dying_query: Query<(Entity, &mut MobLifecycle), With<MobDying>>,
) {
    let _zone = vox_tracy::zone_span("mob_death");
    for (entity, mut lifecycle) in &mut dying_query {
        lifecycle.death_timer_seconds -= FAST_STEP_SECONDS;
        if lifecycle.death_timer_seconds <= 0.0 {
            commands.entity(entity).despawn();
        }
    }
    for (
        entity,
        &MobSpeciesId(species_id),
        transform,
        vitals,
        mut lifecycle,
        mut locomotion,
        mut navigation,
        mut brain,
        mut animation_intent,
    ) in &mut alive_query
    {
        if vitals.health > 0.0 {
            continue;
        }
        reservations.release_owner(entity);
        path_queue.cancel_for(entity);
        navigation.waypoints.clear();
        navigation.path_status = PathStatus::Idle;
        locomotion.desired_velocity_xz = [0.0, 0.0];
        brain.active_action = MOB_ACTION_IDLE;
        animation_intent.speed_ratio = 0.0;
        animation_intent.has_look_target = 0;
        lifecycle.lifecycle_flags |= vox_mod_abi::LIFECYCLE_FLAG_DYING;
        lifecycle.death_timer_seconds =
            death_animation_seconds(&catalog, render_data.as_deref(), species_id);
        let cause = match lifecycle.damage_cause {
            vox_mod_abi::MOB_DEATH_CAUSE_UNKNOWN => vox_mod_abi::MOB_DEATH_CAUSE_SCRIPT,
            cause => cause,
        };
        if let Some(bus) = message_bus.as_deref_mut() {
            push_mob_message(
                bus,
                vox_mod_abi::MESSAGE_MOB_DIED,
                &vox_mod_abi::MobDiedMessage {
                    entity_bits: entity.to_bits(),
                    author_entity_bits: lifecycle.damage_author_bits,
                    position: transform.position.to_array(),
                    species_id: u32::from(species_id),
                    cause,
                    reserved: 0,
                },
            );
        }
        if let Some(audio_requests) = audio_requests.as_deref_mut() {
            audio_requests.push(AudioRequest::event(
                AudioEventKind::MobDeath,
                u32::from(species_id),
                transform.position,
                1.0,
            ));
        }
        if lifecycle.death_timer_seconds > 0.0 {
            commands.entity(entity).insert(MobDying);
        } else {
            commands.entity(entity).despawn();
        }
    }
}

pub(crate) fn mob_growth_system(
    clock: Res<SimulationClock>,
    catalog: Res<MobSpeciesCatalog>,
    mut message_bus: Option<ResMut<DynamicMessageBus>>,
    mut query: Query<
        (
            Entity,
            &MobSpeciesId,
            &mut Transform,
            &mut MobLifecycle,
            &mut MobLocomotion,
            &mut MobVitals,
            Option<&MobGroundLocomotion>,
            Option<&MobMovementConfig>,
        ),
        Without<MobDying>,
    >,
) {
    let _zone = vox_tracy::zone_span("mob_growth");
    for (
        entity,
        &MobSpeciesId(species_id),
        mut transform,
        mut lifecycle,
        mut locomotion,
        mut vitals,
        ground_locomotion,
        movement_config,
    ) in &mut query
    {
        let elapsed_ticks = clock.tick.saturating_sub(lifecycle.last_update_tick);
        lifecycle.last_update_tick = clock.tick;
        let elapsed_seconds = elapsed_ticks as f32 / TICKS_PER_SECOND;
        lifecycle.litter_cooldown_seconds =
            (lifecycle.litter_cooldown_seconds - elapsed_seconds).max(0.0);
        if vitals.health > 0.0 {
            lifecycle.record_damage(vox_mod_abi::MOB_DEATH_CAUSE_UNKNOWN, 0);
        }
        if lifecycle.adult_age_seconds <= 0.0 && lifecycle.max_age_seconds <= 0.0 {
            lifecycle.lifecycle_flags |= vox_mod_abi::LIFECYCLE_FLAG_ADULT;
            continue;
        }
        lifecycle.age_seconds += elapsed_seconds;
        if lifecycle.max_age_seconds > 0.0 && lifecycle.age_seconds >= lifecycle.max_age_seconds {
            let remaining_health = vitals.health;
            damage_mob(
                &mut vitals,
                Some(&mut lifecycle),
                remaining_health,
                vox_mod_abi::MOB_DEATH_CAUSE_AGE,
                0,
            );
            continue;
        }
        if lifecycle.is_adult() {
            continue;
        }
        if lifecycle.age_seconds >= lifecycle.adult_age_seconds {
            lifecycle.lifecycle_flags |= vox_mod_abi::LIFECYCLE_FLAG_ADULT;
            lifecycle.mother_entity_bits = 0;
            if let Some(bus) = message_bus.as_deref_mut() {
                push_mob_message(
                    bus,
                    vox_mod_abi::MESSAGE_MOB_GREW_UP,
                    &vox_mod_abi::MobGrewUpMessage {
                        entity_bits: entity.to_bits(),
                        position: transform.position.to_array(),
                        species_id: u32::from(species_id),
                    },
                );
            }
        }
        lifecycle.scale = lifecycle_scale(&lifecycle);
        if let Some(half_extents) = adult_half_extents(
            ground_locomotion,
            movement_config,
            catalog.get(species_id).map(|spec| spec.half_extents),
        ) {
            let scaled = half_extents * lifecycle.scale;
            transform.position.y += scaled.y - locomotion.half_extents[1];
            locomotion.half_extents = scaled.to_array();
        }
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct MobReproductionResources<'w> {
    clock: Res<'w, SimulationClock>,
    catalog: Res<'w, MobSpeciesCatalog>,
    spawner: Res<'w, MobSpawnerState>,
    dormant: Res<'w, DormantEntityStore>,
    frame_context: Option<Res<'w, WasmFrameContext>>,
    mirror_handle: Option<Res<'w, MirrorHandle>>,
    fluid_handle: Option<Res<'w, FluidHandle>>,
}

pub(crate) fn mob_reproduction_system(
    mut commands: Commands,
    resources: MobReproductionResources<'_>,
    mut query: Query<
        (
            Entity,
            &MobSpeciesId,
            &Transform,
            &mut MobVitals,
            &mut MobLifecycle,
        ),
        Without<MobDying>,
    >,
) {
    let MobReproductionResources {
        clock,
        catalog,
        spawner,
        dormant,
        frame_context,
        mirror_handle,
        fluid_handle,
    } = resources;
    if !catalog
        .species()
        .iter()
        .any(|spec| spec.reproduction.is_some())
    {
        return;
    }
    let _zone = vox_tracy::zone_span("mob_reproduction");
    let Some(mirror_handle) = mirror_handle else {
        return;
    };
    let world_seed = frame_context.map_or(0, |context| context.world_seed);
    let mut positions_by_species: HashMap<u16, Vec<Vec3>> = HashMap::new();
    let mut willing_by_species: HashMap<u16, Vec<(Entity, Vec3)>> = HashMap::new();
    let mut active_mobs = 0;
    for (entity, &MobSpeciesId(species_id), transform, vitals, lifecycle) in &query {
        active_mobs += 1;
        let Some(reproduction) = catalog
            .get(species_id)
            .and_then(|spec| spec.reproduction.as_ref())
        else {
            continue;
        };
        positions_by_species
            .entry(species_id)
            .or_default()
            .push(transform.position);
        if is_willing_to_reproduce(vitals, lifecycle, reproduction) {
            willing_by_species
                .entry(species_id)
                .or_default()
                .push((entity, transform.position));
        }
    }

    let mirror = mirror_handle.0.read();
    let fluid = fluid_handle.as_deref().map(|handle| handle.0.as_ref());
    let mut species_ids: Vec<u16> = willing_by_species.keys().copied().collect();
    species_ids.sort_unstable();
    for species_id in species_ids {
        let Some(spec) = catalog.get(species_id) else {
            continue;
        };
        let Some(reproduction) = spec.reproduction else {
            continue;
        };
        let mut willing = willing_by_species.remove(&species_id).unwrap_or_default();
        willing.sort_unstable_by_key(|(entity, _)| entity.to_bits());
        while let Some((mother, mother_position)) = willing.pop() {
            let Some(partner_index) =
                nearest_partner(&willing, mother_position, reproduction.partner_radius)
            else {
                continue;
            };
            let positions = positions_by_species.entry(species_id).or_default();
            let area_population = positions
                .iter()
                .filter(|position| {
                    position.distance(mother_position) <= reproduction.area_radius
                })
                .count()
                + dormant.count_species_near(
                    species_id,
                    mother_position,
                    reproduction.area_radius,
                );
            let area_room = reproduction.max_per_area.saturating_sub(area_population);
            let world_room = spawner.max_active.saturating_sub(active_mobs);
            let seed = hash_mix(hash_mix(world_seed, clock.tick), mother.to_bits());
            let litter_span = u64::from(reproduction.litter_max - reproduction.litter_min + 1);
            let litter_size = (reproduction.litter_min + (seed % litter_span) as u32) as usize;
            let litter_size = litter_size.min(area_room).min(world_room);
            let mut births = 0;
            for baby_index in 0..litter_size {
                let baby_seed = hash_mix(seed, baby_index as u64 + 1);
                let baby_half_height =
                    spec.half_extents.y * spec.lifecycle.map_or(1.0, |lifecycle| lifecycle.baby_scale);
                let Some(feet_voxel) = find_open_position_near(
                    spec,
                    &mirror,
                    fluid,
                    (mother_position - Vec3::Y * (spec.half_extents.y - 0.05))
                        .floor()
                        .as_ivec3()
                        .to_array(),
                    LITTER_SEARCH_RADIUS,
                    baby_seed,
                ) else {
                    continue;
                };
                let position = Vec3::new(
                    feet_voxel[0] as f32 + 0.5,
                    feet_voxel[1] as f32 + spec.half_extents.y,
                    feet_voxel[2] as f32 + 0.5,
                );
                spawn_mob_with_commands(
                    &mut commands,
                    MobSpawnRequest {
                        species_id,
                        position,
                        yaw_radians: (baby_seed & 0xFFFF) as f32 / 65536.0 * std::f32::consts::TAU,
                        vitals: MobVitals {
                            ai_phase: (baby_seed % 6) as u16,
                            ..Default::default()
                        },
                        age_seconds: Some(0.0),
                        mother: Some(mother),
                        cause: vox_mod_abi::MOB_SPAWN_CAUSE_LITTER,
                    },
                );
                positions.push(position - Vec3::Y * (spec.half_extents.y - baby_half_height));
                births += 1;
                active_mobs += 1;
            }
            if births == 0 {
                continue;
            }
            let (partner, _) = willing.remove(partner_index);
            for parent in [mother, partner] {
                if let Ok((_, _, _, mut vitals, mut lifecycle)) = query.get_mut(parent) {
                    vitals.hunger = (vitals.hunger + REPRODUCTION_HUNGER_COST).min(1.0);
                    lifecycle.litter_cooldown_seconds = reproduction.cooldown_seconds;
                }
            }
        }
    }
}

fn json_f32(value: &Value, key: &str, default: f32) -> f32 {
    value
        .get(key)
        .and_then(Value::as_f64)
        .map_or(default, |number| number as f32)
}

fn adult_half_extents(
    ground_locomotion: Option<&MobGroundLocomotion>,
    movement_config: Option<&MobMovementConfig>,
    species_half_extents: Option<Vec3>,
) -> Option<Vec3> {
    ground_locomotion
        .map(|ground| Vec3::from_array(ground.half_extents))
        .or_else(|| movement_config.map(|config| Vec3::from_array(config.half_extents)))
        .or(species_half_extents)
}

fn death_animation_seconds(
    catalog: &MobSpeciesCatalog,
    render_data: Option<&MobRenderFrameData>,
    species_id: u16,
) -> f32 {
    let clip_seconds = catalog.get(species_id).and_then(|spec| {
        let atlas = &render_data?.atlas;
        let archetype = atlas
            .archetypes
            .get(atlas.archetype_id(&spec.rig_name)? as usize)?;
        let clip_name = spec
            .animation_clips
            .get(MOB_DEATH_CLIP_KEY)
            .map_or(MOB_DEATH_CLIP_KEY, String::as_str);
        let clip_index = archetype.find_clip_index(clip_name)?;
        Some(archetype.clips.get(clip_index as usize)?.duration)
    });
    clip_seconds.map_or(0.0, |seconds| seconds.min(DEATH_ANIMATION_MAX_SECONDS))
}

fn is_willing_to_reproduce(
    vitals: &MobVitals,
    lifecycle: &MobLifecycle,
    reproduction: &MobReproductionSpec,
) -> bool {
    lifecycle.is_adult()
        && vitals.health > 0.0
        && lifecycle.litter_cooldown_seconds <= 0.0
        && 1.0 - vitals.hunger >= reproduction.min_satiety
        && vitals.fear < REPRODUCTION_MAX_FEAR
}

fn nearest_partner(
    willing: &[(Entity, Vec3)],
    mother_position: Vec3,
    partner_radius: f32,
) -> Option<usize> {
    willing
        .iter()
        .enumerate()
        .map(|(index, (_, position))| (index, position.distance_squared(mother_position)))
        .filter(|(_, distance_squared)| *distance_squared <= partner_radius * partner_radius)
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bevy_ecs::prelude::Schedule;
    use parking_lot::RwLock;

    use super::*;
    use crate::mob::{MOB_SPECIES_HERBIVORE_ID, spawn_mob};
    use crate::voxel_mirror::{MirrorManager, MirrorPageState};

    const FLOOR_Y: usize = 4;

    fn flat_mirror() -> MirrorManager {
        let mut mirror = MirrorManager::new(4, 2);
        let page_index = mirror.acquire_page([0, 0, 0]).unwrap();
        let page = &mut mirror.pool[page_index];
        page.state = MirrorPageState::Materialized;
        for x in 0..32 {
            for z in 0..32 {
                page.solid[z | (x << 5)] |= 1u32 << FLOOR_Y;
                page.ids[FLOOR_Y | (z << 5) | (x << 10)] = 1;
            }
        }
        mirror
    }

    fn mob_world(max_per_area: usize) -> World {
        let mut world = World::new();
        let mut catalog = MobSpeciesCatalog::default();
        let spec = catalog.species_mut(MOB_SPECIES_HERBIVORE_ID);
        spec.lifecycle = Some(MobLifecycleSpec {
            baby_scale: 0.5,
            adult_after_seconds: 100.0,
            max_age_seconds: 1000.0,
        });
        spec.reproduction = Some(MobReproductionSpec {
            min_satiety: 0.6,
            partner_radius: 8.0,
            cooldown_seconds: 300.0,
            litter_min: 2,
            litter_max: 2,
            max_per_area,
            area_radius: 32.0,
        });
        world.insert_resource(catalog);
        world.insert_resource(SimulationClock::default());
        world.insert_resource(DynamicMessageBus::default());
        world.insert_resource(VoxelReservationTable::default());
        world.insert_resource(MobPathfinderQueue::default());
        world.insert_resource(DormantEntityStore::default());
        world.insert_resource(MobSpawnerState {
            enabled: true,
            max_active: 64,
            next_phase: 0,
            seeded_once: false,
        });
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(flat_mirror()))));
        world
    }

    fn spawn_at(world: &mut World, x: f32, z: f32, age_seconds: Option<f32>) -> Entity {
        spawn_mob(
            world,
            MobSpawnRequest {
                species_id: MOB_SPECIES_HERBIVORE_ID,
                position: Vec3::new(x, FLOOR_Y as f32 + 1.55, z),
                yaw_radians: 0.0,
                vitals: MobVitals {
                    hunger: 0.0,
                    ..Default::default()
                },
                age_seconds,
                mother: None,
                cause: vox_mod_abi::MOB_SPAWN_CAUSE_NATURAL,
            },
        )
        .unwrap()
    }

    fn messages<M: Pod>(world: &mut World, name: &str) -> Vec<M> {
        let mut bus = world.resource_mut::<DynamicMessageBus>();
        bus.rotate_frame();
        let handle = bus.handle_by_name(name).unwrap();
        bus.iter_current_for_handle(handle)
            .into_iter()
            .map(bytemuck::pod_read_unaligned)
            .collect()
    }

    fn mob_count(world: &mut World) -> usize {
        world.query::<&MobSpeciesId>().iter(world).count()
    }

    #[test]
    fn mob_without_health_dies_once_and_reports_the_author() {
        let mut world = mob_world(8);
        let hunter = spawn_at(&mut world, 4.5, 4.5, None);
        let prey = spawn_at(&mut world, 6.5, 4.5, None);
        messages::<vox_mod_abi::MobDiedMessage>(&mut world, vox_mod_abi::MESSAGE_MOB_DIED);
        let mut vitals = *world.get::<MobVitals>(prey).unwrap();
        damage_mob(
            &mut vitals,
            world
                .get_mut::<MobLifecycle>(prey)
                .map(|lifecycle| lifecycle.into_inner()),
            2.0,
            vox_mod_abi::MOB_DEATH_CAUSE_PREDATION,
            hunter.to_bits(),
        );
        world.entity_mut(prey).insert(vitals);
        let mut schedule = Schedule::default();
        schedule.add_systems(mob_death_system);
        schedule.run(&mut world);
        schedule.run(&mut world);
        let deaths =
            messages::<vox_mod_abi::MobDiedMessage>(&mut world, vox_mod_abi::MESSAGE_MOB_DIED);
        assert_eq!(deaths.len(), 1);
        assert_eq!(deaths[0].entity_bits, prey.to_bits());
        assert_eq!(deaths[0].author_entity_bits, hunter.to_bits());
        assert_eq!(deaths[0].cause, vox_mod_abi::MOB_DEATH_CAUSE_PREDATION);
        assert!(world.get_entity(prey).is_err());
        assert!(world.get_entity(hunter).is_ok());
    }

    #[test]
    fn baby_grows_keeps_its_feet_on_the_floor_and_dies_of_old_age() {
        let mut world = mob_world(8);
        let baby = spawn_at(&mut world, 4.5, 4.5, Some(0.0));
        let feet = |world: &World| {
            world.get::<Transform>(baby).unwrap().position.y
                - world.get::<MobLocomotion>(baby).unwrap().half_extents[1]
        };
        let floor = feet(&world);
        assert_eq!(world.get::<MobLifecycle>(baby).unwrap().scale, 0.5);
        let mut schedule = Schedule::default();
        schedule.add_systems(mob_growth_system);
        let mut advance = |world: &mut World, seconds: f32| {
            world.resource_mut::<SimulationClock>().tick += (seconds * TICKS_PER_SECOND) as u64;
            schedule.run(world);
        };
        advance(&mut world, 50.0);
        assert!((world.get::<MobLifecycle>(baby).unwrap().scale - 0.75).abs() < 0.01);
        assert!((feet(&world) - floor).abs() < 1e-3);
        advance(&mut world, 60.0);
        let lifecycle = *world.get::<MobLifecycle>(baby).unwrap();
        assert!(lifecycle.is_adult());
        assert_eq!(lifecycle.scale, 1.0);
        assert!((feet(&world) - floor).abs() < 1e-3);
        advance(&mut world, 900.0);
        assert_eq!(world.get::<MobVitals>(baby).unwrap().health, 0.0);
        assert_eq!(
            world.get::<MobLifecycle>(baby).unwrap().damage_cause,
            vox_mod_abi::MOB_DEATH_CAUSE_AGE
        );
    }

    #[test]
    fn fed_pair_has_one_litter_and_waits_before_the_next() {
        let mut world = mob_world(8);
        let mother = spawn_at(&mut world, 14.5, 14.5, None);
        spawn_at(&mut world, 17.5, 14.5, None);
        let mut schedule = Schedule::default();
        schedule.add_systems(mob_reproduction_system);
        schedule.run(&mut world);
        assert_eq!(mob_count(&mut world), 4);
        schedule.run(&mut world);
        assert_eq!(mob_count(&mut world), 4);
        let babies = world
            .query::<&MobLifecycle>()
            .iter(&world)
            .filter(|lifecycle| !lifecycle.is_adult())
            .count();
        assert_eq!(babies, 2);
        assert!(world.get::<MobVitals>(mother).unwrap().hunger > 0.0);
    }

    #[test]
    fn litter_respects_the_area_limit_hunger_and_distance() {
        let run_reproduction = |world: &mut World| {
            let mut schedule = Schedule::default();
            schedule.add_systems(mob_reproduction_system);
            schedule.run(world);
        };

        let mut crowded = mob_world(3);
        spawn_at(&mut crowded, 14.5, 14.5, None);
        spawn_at(&mut crowded, 17.5, 14.5, None);
        run_reproduction(&mut crowded);
        assert_eq!(mob_count(&mut crowded), 3);

        let mut distant = mob_world(8);
        spawn_at(&mut distant, 4.5, 14.5, None);
        spawn_at(&mut distant, 24.5, 14.5, None);
        run_reproduction(&mut distant);
        assert_eq!(mob_count(&mut distant), 2);

        let mut hungry = mob_world(8);
        spawn_at(&mut hungry, 14.5, 14.5, None);
        let partner = spawn_at(&mut hungry, 17.5, 14.5, None);
        hungry.get_mut::<MobVitals>(partner).unwrap().hunger = 0.9;
        run_reproduction(&mut hungry);
        assert_eq!(mob_count(&mut hungry), 2);
    }
}
