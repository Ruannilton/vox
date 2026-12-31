use std::collections::HashMap;
use std::sync::Arc;

use bevy_ecs::prelude::{Entity, Has, Mut, Resource, World};
use glam::{IVec3, Vec3};
use vox_mod_abi::{
    MOB_ACTION_CHASE, MOB_ACTION_DRINK, MOB_ACTION_FLEE, MOB_ACTION_GRAZE, MOB_ACTION_IDLE,
    MOB_ACTION_SLEEP,
};
use vox_vpack::audio::{AUDIO_ANY_TARGET, AudioCatalog, AudioEventId, AudioEventKind};

use crate::ecs::{FluidHandle, PlayerController, Transform};
use crate::mob::{MobBrainState, MobLocomotion, MobSpeciesId, MobVitals};
use crate::mob_lifecycle::MobDying;
use crate::player::{PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH};
use crate::voxel_mirror::MirrorManager;
use crate::wasm_ecs_runtime::MirrorHandle;

pub(crate) const AUDIO_REQUESTS_PER_FRAME: usize = 1024;
const AUDIO_REQUESTS_PER_MODULE_TICK: usize = 32;
const AUDIO_REQUESTS_PER_MODULE_REGION: usize = 8;
const MODULE_REGION_BLOCKS: f32 = 16.0;
const PLAYER_STRIDE_BLOCKS: f32 = 1.6;
const MOB_STRIDE_BLOCKS: f32 = 1.2;
const TELEPORT_DISTANCE: f32 = 8.0;
const LANDING_SPEED: f32 = 4.0;
const LANDING_FULL_SPEED: f32 = 14.0;
const FOOT_PROBE_DEPTH: f32 = 0.1;
const FOOT_WATER_HEIGHT: f32 = 0.3;
const MOB_AUDIBLE_DISTANCE: f32 = 48.0;
const MOB_SCAN_SECONDS: f32 = 0.05;
const MOB_HURT_THRESHOLD: f32 = 0.5;
const MOB_AMBIENT_SECONDS: [f32; 2] = [8.0, 26.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AudioTrigger {
    Event { event: AudioEventId, target: u32 },
    Sound(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AudioRequest {
    pub(crate) trigger: AudioTrigger,
    pub(crate) position: Option<[f32; 3]>,
    pub(crate) intensity: f32,
}

#[derive(Resource, Default)]
pub(crate) struct AudioRequestQueue {
    requests: Vec<AudioRequest>,
    dropped: u64,
}

#[derive(Resource, Clone, Default)]
pub(crate) struct AudioCatalogHandle(pub(crate) Arc<AudioCatalog>);

#[derive(Resource, Default)]
pub(crate) struct AudioActorTracker {
    player: PlayerTrack,
    mobs: HashMap<Entity, MobTrack>,
    seconds_until_mob_scan: f32,
}

#[derive(Default)]
struct PlayerTrack {
    previous_position: Option<Vec3>,
    traveled: f32,
    airborne_speed: f32,
    grounded: bool,
    feet_fluid: u32,
    eye_fluid: u32,
}

struct MobTrack {
    action: u8,
    health: f32,
    position: Vec3,
    traveled: f32,
    ambient_seconds: f32,
    ambient_count: u32,
    is_seen: bool,
}

#[derive(Clone, Copy)]
struct PlayerSample {
    position: Vec3,
    fall_speed: f32,
    grounded: bool,
    ground_block: Option<u32>,
    feet_fluid: u32,
    eye_fluid: u32,
}

#[derive(Clone, Copy)]
struct MobSample {
    species: u32,
    action: u8,
    health: f32,
    position: Vec3,
    grounded: bool,
    is_dying: bool,
}

impl AudioRequest {
    pub(crate) fn event(kind: AudioEventKind, target: u32, position: Vec3, intensity: f32) -> Self {
        Self {
            trigger: AudioTrigger::Event {
                event: kind.id(),
                target,
            },
            position: Some(position.to_array()),
            intensity,
        }
    }
}

impl AudioRequestQueue {
    pub(crate) fn push(&mut self, request: AudioRequest) {
        if self.requests.len() < AUDIO_REQUESTS_PER_FRAME {
            self.requests.push(request);
        } else {
            self.dropped += 1;
        }
    }

    pub(crate) fn push_requests(&mut self, requests: &mut Vec<AudioRequest>) {
        for request in requests.drain(..) {
            self.push(request);
        }
    }

    pub(crate) fn take(&mut self) -> Vec<AudioRequest> {
        std::mem::take(&mut self.requests)
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped
    }
}

impl PlayerTrack {
    fn advance(&mut self, sample: PlayerSample, queue: &mut AudioRequestQueue) {
        let feet = sample.position;
        let moved = self
            .previous_position
            .replace(feet)
            .map_or(Vec3::ZERO, |previous| feet - previous);
        if moved.length() > TELEPORT_DISTANCE {
            self.traveled = 0.0;
            self.airborne_speed = 0.0;
            self.grounded = sample.grounded;
            self.feet_fluid = sample.feet_fluid;
            self.eye_fluid = sample.eye_fluid;
            return;
        }
        self.advance_fluid(sample, queue);
        if !sample.grounded {
            self.airborne_speed = self.airborne_speed.max(sample.fall_speed);
        } else {
            self.traveled += Vec3::new(moved.x, 0.0, moved.z).length();
            let has_landed = !self.grounded && self.airborne_speed >= LANDING_SPEED;
            if (has_landed || self.traveled >= PLAYER_STRIDE_BLOCKS)
                && let Some(block) = sample.ground_block
            {
                let intensity = if has_landed {
                    1.0 + (self.airborne_speed / LANDING_FULL_SPEED).min(1.0)
                } else {
                    1.0
                };
                queue.push(AudioRequest::event(
                    AudioEventKind::BlockStep,
                    block,
                    feet,
                    intensity,
                ));
                self.traveled = 0.0;
            }
            self.airborne_speed = 0.0;
        }
        self.grounded = sample.grounded;
    }

    fn advance_fluid(&mut self, sample: PlayerSample, queue: &mut AudioRequestQueue) {
        let feet = sample.position;
        let speed_share = (sample.fall_speed / LANDING_FULL_SPEED).clamp(0.0, 1.0);
        let head = feet + Vec3::Y * PLAYER_EYE_HEIGHT;
        for (previous, current, position, entering, leaving) in [
            (
                self.feet_fluid,
                sample.feet_fluid,
                feet,
                AudioEventKind::FluidEnter,
                AudioEventKind::FluidExit,
            ),
            (
                self.eye_fluid,
                sample.eye_fluid,
                head,
                AudioEventKind::FluidSubmerge,
                AudioEventKind::FluidEmerge,
            ),
        ] {
            if previous == current {
                continue;
            }
            if previous == 0 {
                queue.push(AudioRequest::event(
                    entering,
                    current,
                    position,
                    0.5 + speed_share,
                ));
            } else if current == 0 {
                queue.push(AudioRequest::event(leaving, previous, position, 0.7));
            }
        }
        self.feet_fluid = sample.feet_fluid;
        self.eye_fluid = sample.eye_fluid;
    }
}

impl MobTrack {
    fn new(entity: Entity, sample: MobSample) -> Self {
        Self {
            action: sample.action,
            health: sample.health,
            position: sample.position,
            traveled: 0.0,
            ambient_seconds: ambient_interval(entity, 0),
            ambient_count: 0,
            is_seen: true,
        }
    }

    fn advance(
        &mut self,
        entity: Entity,
        sample: MobSample,
        elapsed_seconds: f32,
        queue: &mut AudioRequestQueue,
    ) {
        self.is_seen = true;
        let mut emit = |kind: AudioEventKind| {
            queue.push(AudioRequest::event(
                kind,
                sample.species,
                sample.position,
                1.0,
            ));
        };
        if !sample.is_dying {
            if self.health - sample.health >= MOB_HURT_THRESHOLD {
                emit(AudioEventKind::MobHurt);
            }
            if self.action != sample.action
                && let Some(kind) = action_event(sample.action)
            {
                emit(kind);
            }
            let moved = sample.position - self.position;
            if sample.grounded && moved.length() < TELEPORT_DISTANCE {
                self.traveled += Vec3::new(moved.x, 0.0, moved.z).length();
                if self.traveled >= MOB_STRIDE_BLOCKS {
                    self.traveled = 0.0;
                    emit(AudioEventKind::MobWalk);
                }
            }
            self.ambient_seconds -= elapsed_seconds;
            if self.ambient_seconds <= 0.0 {
                self.ambient_count += 1;
                self.ambient_seconds = ambient_interval(entity, self.ambient_count);
                if sample.action != MOB_ACTION_SLEEP {
                    emit(AudioEventKind::MobAmbient);
                }
            }
        }
        self.action = sample.action;
        self.health = sample.health;
        self.position = sample.position;
    }
}

pub(crate) fn block_edit_request(
    world_voxel: [i32; 3],
    old_block_id: u32,
    new_block_id: u32,
    cause: u8,
) -> Option<AudioRequest> {
    let is_audible = matches!(
        cause,
        vox_mod_abi::EDIT_CAUSE_PLAYER
            | vox_mod_abi::EDIT_CAUSE_MOB
            | vox_mod_abi::EDIT_CAUSE_EXPLOSION
            | vox_mod_abi::EDIT_CAUSE_SCRIPT
            | vox_mod_abi::EDIT_CAUSE_SUPPORT_COLLAPSE
    );
    if !is_audible || old_block_id == new_block_id {
        return None;
    }
    let (kind, target) = if cause == vox_mod_abi::EDIT_CAUSE_SUPPORT_COLLAPSE {
        (AudioEventKind::BlockCollapse, old_block_id)
    } else if new_block_id == 0 {
        (AudioEventKind::BlockBreak, old_block_id)
    } else {
        (AudioEventKind::BlockPlace, new_block_id)
    };
    (target != 0).then(|| AudioRequest::event(kind, target, voxel_center(world_voxel), 1.0))
}

pub(crate) fn push_audio_request(world: &mut World, request: AudioRequest) {
    if let Some(mut queue) = world.get_resource_mut::<AudioRequestQueue>() {
        queue.push(request);
    }
}

pub(crate) fn push_block_hit(world: &mut World, world_voxel: [i32; 3]) {
    let block = world
        .get_resource::<MirrorHandle>()
        .and_then(|handle| handle.0.read().voxel_get(world_voxel))
        .map_or(0, |sample| u32::from(sample.block_id));
    if block != 0 {
        push_audio_request(
            world,
            AudioRequest::event(
                AudioEventKind::BlockHit,
                block,
                voxel_center(world_voxel),
                1.0,
            ),
        );
    }
}

pub(crate) fn queue_module_sound(
    queued: &mut Vec<AudioRequest>,
    trigger: AudioTrigger,
    position: [f32; 3],
    intensity: f32,
) -> bool {
    if !intensity.is_finite() || intensity <= 0.0 || position.iter().any(|axis| !axis.is_finite()) {
        return false;
    }
    let region_of =
        |position: [f32; 3]| (Vec3::from_array(position) / MODULE_REGION_BLOCKS).floor();
    let region = region_of(position);
    let in_region = queued
        .iter()
        .filter(|request| {
            request
                .position
                .is_some_and(|other| region_of(other) == region)
        })
        .count();
    if queued.len() >= AUDIO_REQUESTS_PER_MODULE_TICK
        || in_region >= AUDIO_REQUESTS_PER_MODULE_REGION
    {
        return false;
    }
    queued.push(AudioRequest {
        trigger,
        position: Some(position),
        intensity: intensity.min(1.0),
    });
    true
}

pub(crate) fn push_ui_action(world: &mut World) {
    push_audio_request(
        world,
        AudioRequest {
            trigger: AudioTrigger::Event {
                event: AudioEventKind::UiAction.id(),
                target: AUDIO_ANY_TARGET,
            },
            position: None,
            intensity: 1.0,
        },
    );
}

pub(crate) fn track_audio_actors(
    world: &mut World,
    player: Option<Entity>,
    frame_delta_seconds: f32,
) {
    let _zone = vox_tracy::zone_span("audio_actors");
    if !world.contains_resource::<AudioActorTracker>()
        || !world.contains_resource::<AudioRequestQueue>()
    {
        return;
    }
    world.resource_scope(|world, mut tracker: Mut<AudioActorTracker>| {
        world.resource_scope(|world, mut queue: Mut<AudioRequestQueue>| {
            let Some(sample) = player.and_then(|entity| sample_player(world, entity)) else {
                return;
            };
            tracker.player.advance(sample, &mut queue);
            tracker.seconds_until_mob_scan -= frame_delta_seconds;
            if tracker.seconds_until_mob_scan <= 0.0 {
                let elapsed_seconds = MOB_SCAN_SECONDS - tracker.seconds_until_mob_scan;
                tracker.seconds_until_mob_scan = MOB_SCAN_SECONDS;
                track_mobs(
                    world,
                    &mut tracker.mobs,
                    sample.position,
                    elapsed_seconds,
                    &mut queue,
                );
            }
        });
    });
}

pub(crate) fn voxel_center(world_voxel: [i32; 3]) -> Vec3 {
    IVec3::from_array(world_voxel).as_vec3() + 0.5
}

fn sample_player(world: &World, player: Entity) -> Option<PlayerSample> {
    let controller = world.get::<PlayerController>(player)?;
    if controller.frozen {
        return None;
    }
    let feet = controller.body_min + Vec3::new(PLAYER_HALF_WIDTH, 0.0, PLAYER_HALF_WIDTH);
    let fluid_at = |height: f32| {
        world.get_resource::<FluidHandle>().map_or(0, |handle| {
            let voxel = (feet + Vec3::Y * height).floor().as_ivec3().to_array();
            u32::from(handle.0.sample_at(voxel).fluid_id)
        })
    };
    let ground_block = controller.grounded.then(|| {
        let mirror = world.get_resource::<MirrorHandle>()?;
        ground_block_below(&mirror.0.read(), feet)
    });
    Some(PlayerSample {
        position: feet,
        fall_speed: -controller.velocity.y,
        grounded: controller.grounded,
        ground_block: ground_block.flatten(),
        feet_fluid: fluid_at(FOOT_WATER_HEIGHT),
        eye_fluid: fluid_at(PLAYER_EYE_HEIGHT),
    })
}

fn ground_block_below(mirror: &MirrorManager, feet: Vec3) -> Option<u32> {
    let height = feet.y - FOOT_PROBE_DEPTH;
    [
        [0.0, 0.0],
        [PLAYER_HALF_WIDTH, 0.0],
        [-PLAYER_HALF_WIDTH, 0.0],
        [0.0, PLAYER_HALF_WIDTH],
        [0.0, -PLAYER_HALF_WIDTH],
    ]
    .into_iter()
    .find_map(|[offset_x, offset_z]| {
        let voxel = Vec3::new(feet.x + offset_x, height, feet.z + offset_z)
            .floor()
            .as_ivec3()
            .to_array();
        mirror
            .voxel_get(voxel)
            .filter(|sample| sample.solid)
            .map(|sample| u32::from(sample.block_id))
    })
}

fn track_mobs(
    world: &mut World,
    tracks: &mut HashMap<Entity, MobTrack>,
    listener: Vec3,
    elapsed_seconds: f32,
    queue: &mut AudioRequestQueue,
) {
    for track in tracks.values_mut() {
        track.is_seen = false;
    }
    let mut query = world.query::<(
        Entity,
        &MobSpeciesId,
        &Transform,
        &MobLocomotion,
        &MobBrainState,
        &MobVitals,
        Has<MobDying>,
    )>();
    for (entity, species, transform, locomotion, brain, vitals, is_dying) in query.iter(world) {
        if transform.position.distance_squared(listener)
            > MOB_AUDIBLE_DISTANCE * MOB_AUDIBLE_DISTANCE
        {
            continue;
        }
        let sample = MobSample {
            species: u32::from(species.0),
            action: brain.active_action,
            health: vitals.health,
            position: transform.position,
            grounded: locomotion.grounded != 0,
            is_dying,
        };
        if let Some(track) = tracks.get_mut(&entity) {
            track.advance(entity, sample, elapsed_seconds, queue);
        } else {
            tracks.insert(entity, MobTrack::new(entity, sample));
        }
    }
    tracks.retain(|_, track| track.is_seen);
}

fn action_event(action: u8) -> Option<AudioEventKind> {
    match action {
        MOB_ACTION_IDLE => Some(AudioEventKind::MobIdle),
        MOB_ACTION_GRAZE => Some(AudioEventKind::MobGraze),
        MOB_ACTION_FLEE => Some(AudioEventKind::MobFlee),
        MOB_ACTION_CHASE => Some(AudioEventKind::MobChase),
        MOB_ACTION_DRINK => Some(AudioEventKind::MobDrink),
        MOB_ACTION_SLEEP => Some(AudioEventKind::MobSleep),
        _ => None,
    }
}

fn ambient_interval(entity: Entity, count: u32) -> f32 {
    let mut bits = entity.to_bits() ^ (u64::from(count) << 40) ^ 0x9E37_79B9_7F4A_7C15;
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    let share = (bits >> 40) as f32 / (1u64 << 24) as f32;
    MOB_AMBIENT_SECONDS[0] + (MOB_AMBIENT_SECONDS[1] - MOB_AMBIENT_SECONDS[0]) * share
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(queue: &mut AudioRequestQueue) -> Vec<(AudioEventKind, u32)> {
        queue
            .take()
            .into_iter()
            .filter_map(|request| match request.trigger {
                AudioTrigger::Event { event, target } => AudioEventKind::ALL
                    .into_iter()
                    .find(|kind| kind.id() == event)
                    .map(|kind| (kind, target)),
                AudioTrigger::Sound(_) => None,
            })
            .collect()
    }

    fn player_at(position: Vec3) -> PlayerSample {
        PlayerSample {
            position,
            fall_speed: 0.0,
            grounded: true,
            ground_block: Some(7),
            feet_fluid: 0,
            eye_fluid: 0,
        }
    }

    #[test]
    fn audio_events_follow_the_cause_of_the_edit() {
        let event_of = |old, new, cause| {
            block_edit_request([0, 0, 0], old, new, cause).map(|request| request.trigger)
        };
        let expected = |kind: AudioEventKind, target| {
            Some(AudioTrigger::Event {
                event: kind.id(),
                target,
            })
        };
        assert_eq!(
            event_of(5, 0, vox_mod_abi::EDIT_CAUSE_PLAYER),
            expected(AudioEventKind::BlockBreak, 5)
        );
        assert_eq!(
            event_of(0, 6, vox_mod_abi::EDIT_CAUSE_PLAYER),
            expected(AudioEventKind::BlockPlace, 6)
        );
        assert_eq!(
            event_of(5, 0, vox_mod_abi::EDIT_CAUSE_SUPPORT_COLLAPSE),
            expected(AudioEventKind::BlockCollapse, 5)
        );
        assert_eq!(event_of(0, 6, vox_mod_abi::EDIT_CAUSE_GROWTH), None);
        assert_eq!(event_of(0, 6, vox_mod_abi::EDIT_CAUSE_TICKER), None);
    }

    #[test]
    fn audio_events_step_by_distance_and_not_by_tick() {
        let mut track = PlayerTrack::default();
        let mut queue = AudioRequestQueue::default();
        track.advance(player_at(Vec3::ZERO), &mut queue);
        for _ in 0..100 {
            track.advance(player_at(Vec3::ZERO), &mut queue);
        }
        assert!(kinds(&mut queue).is_empty());
        for step in 1..=50 {
            track.advance(player_at(Vec3::X * step as f32 * 0.1), &mut queue);
        }
        let steps = kinds(&mut queue);
        assert!((2..=3).contains(&steps.len()));
        assert!(
            steps
                .iter()
                .all(|step| *step == (AudioEventKind::BlockStep, 7))
        );
        track.advance(player_at(Vec3::X * 500.0), &mut queue);
        assert!(kinds(&mut queue).is_empty());
    }

    #[test]
    fn audio_events_landing_plays_once() {
        let mut track = PlayerTrack::default();
        let mut queue = AudioRequestQueue::default();
        let falling = PlayerSample {
            grounded: false,
            fall_speed: 12.0,
            ground_block: None,
            ..player_at(Vec3::Y)
        };
        track.advance(falling, &mut queue);
        track.advance(player_at(Vec3::ZERO), &mut queue);
        track.advance(player_at(Vec3::ZERO), &mut queue);
        assert_eq!(kinds(&mut queue), [(AudioEventKind::BlockStep, 7)]);
    }

    #[test]
    fn audio_events_dive_emits_each_transition_once() {
        let mut track = PlayerTrack::default();
        let mut queue = AudioRequestQueue::default();
        let wet = |feet_fluid, eye_fluid| PlayerSample {
            feet_fluid,
            eye_fluid,
            ..player_at(Vec3::ZERO)
        };
        for (feet, eye) in [(0, 0), (1, 0), (1, 1), (1, 1), (1, 0), (0, 0)] {
            track.advance(wet(feet, eye), &mut queue);
        }
        assert_eq!(
            kinds(&mut queue),
            [
                (AudioEventKind::FluidEnter, 1),
                (AudioEventKind::FluidSubmerge, 1),
                (AudioEventKind::FluidEmerge, 1),
                (AudioEventKind::FluidExit, 1),
            ]
        );
    }

    #[test]
    fn audio_events_mob_emits_on_action_change_and_damage() {
        let entity = Entity::from_bits(1);
        let sample = MobSample {
            species: 3,
            action: MOB_ACTION_IDLE,
            health: 10.0,
            position: Vec3::ZERO,
            grounded: true,
            is_dying: false,
        };
        let mut track = MobTrack::new(entity, sample);
        let mut queue = AudioRequestQueue::default();
        track.advance(entity, sample, 0.05, &mut queue);
        assert!(kinds(&mut queue).is_empty());
        let hurt = MobSample {
            action: MOB_ACTION_FLEE,
            health: 6.0,
            ..sample
        };
        track.advance(entity, hurt, 0.05, &mut queue);
        track.advance(entity, hurt, 0.05, &mut queue);
        assert_eq!(
            kinds(&mut queue),
            [(AudioEventKind::MobHurt, 3), (AudioEventKind::MobFlee, 3)]
        );
    }

    #[test]
    fn audio_events_queue_is_bounded() {
        let mut queue = AudioRequestQueue::default();
        for _ in 0..AUDIO_REQUESTS_PER_FRAME + 5 {
            queue.push(AudioRequest::event(
                AudioEventKind::BlockBreak,
                1,
                Vec3::ZERO,
                1.0,
            ));
        }
        assert_eq!(queue.dropped(), 5);
        assert_eq!(queue.take().len(), AUDIO_REQUESTS_PER_FRAME);
    }
}
