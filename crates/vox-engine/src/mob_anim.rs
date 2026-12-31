use bevy_ecs::prelude::{Component, Has, Query, Res, ResMut};
use glam::{Quat, Vec3};
use vox_vpack::audio::{AudioCatalog, AudioEventKind};
use vox_vpack::bbmodel::{
    AnimationLoopMode, MobAnimAudioMarker, ParsedAnimationClip, quat_from_euler_deg_xyz, quat_nlerp, sample_clip_time,
    sample_stop_motion_frame, sample_vec3_keyframes,
};

use crate::audio_events::{AudioCatalogHandle, AudioRequest, AudioRequestQueue, AudioTrigger};
use crate::ecs::{FixedTimeAccumulator, Transform};
use crate::mob::{
    MOB_ACTION_ATTACK, MOB_ACTION_CHASE, MOB_ACTION_DRINK, MOB_ACTION_FLEE, MOB_ACTION_GRAZE,
    MOB_ACTION_SLEEP, MOB_ACTION_WANDER, MOB_STAGE_EXECUTING, MobAnimationIntent, MobLocomotion,
    MobSpeciesCatalog, MobSpeciesId, MobSpeciesSpec,
};
use crate::mob_baker::BakedMobArchetype;
use crate::mob_components::MobAquaticLocomotion;
use crate::mob_lifecycle::{MOB_DEATH_CLIP_KEY, MobDying};
use crate::mob_render::MobRenderFrameData;
use crate::voxel_types::BoneTransform;

pub const MOB_ANIM_CROSSFADE_SECONDS: f32 = 0.18;
const MOVING_SPEED_RATIO: f32 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MobPoseContext {
    is_dying: bool,
    is_swimming: bool,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct MobAnimationState {
    pub active_clip_index: u16,
    pub previous_clip_index: u16,
    pub has_previous: bool,
    pub clip_time: f32,
    pub previous_clip_time: f32,
    pub blend_alpha: f32,
    pub playback_speed: f32,
    pub head_yaw_offset: f32,
    pub head_pitch_offset: f32,
    pub tail_spring_angle: f32,
    pub tail_spring_velocity: f32,
    pub last_yaw_radians: f32,
    pub step_ik_lift: f32,
    pub last_root_y: f32,
    pub packed_frames: [u32; 2],
}

impl Default for MobAnimationState {
    fn default() -> Self {
        Self {
            active_clip_index: 0,
            previous_clip_index: 0,
            has_previous: false,
            clip_time: 0.0,
            previous_clip_time: 0.0,
            blend_alpha: 1.0,
            playback_speed: 1.0,
            head_yaw_offset: 0.0,
            head_pitch_offset: 0.0,
            tail_spring_angle: 0.0,
            tail_spring_velocity: 0.0,
            last_yaw_radians: 0.0,
            step_ik_lift: 0.0,
            last_root_y: 0.0,
            packed_frames: [0, 0],
        }
    }
}

pub(crate) fn mob_animation_controller_system(
    fixed_time: Res<FixedTimeAccumulator>,
    catalog: Res<MobSpeciesCatalog>,
    frame_data: Res<MobRenderFrameData>,
    audio_catalog: Option<Res<AudioCatalogHandle>>,
    mut audio_requests: Option<ResMut<AudioRequestQueue>>,
    mut query: Query<(
        &MobSpeciesId,
        &Transform,
        &MobLocomotion,
        &MobAnimationIntent,
        &mut MobAnimationState,
        Option<&MobAquaticLocomotion>,
        Has<MobDying>,
    )>,
) {
    let _zone = vox_tracy::zone_span("mob_anim_control");
    let dt = fixed_time.fixed_delta_seconds.max(1e-4);

    for (species_id, transform, locomotion, intent, mut state, aquatic, is_dying) in &mut query {
        let Some(species) = catalog.get(species_id.0) else {
            continue;
        };
        let Some(archetype_id) = frame_data.atlas.archetype_id(&species.rig_name) else {
            continue;
        };
        let Some(archetype) = frame_data.atlas.archetypes.get(archetype_id as usize) else {
            continue;
        };

        let pose_context = MobPoseContext {
            is_dying,
            is_swimming: aquatic.is_some_and(|aquatic| {
                aquatic.aquatic_flags & vox_mod_abi::AQUATIC_FLAG_IN_WATER != 0
            }),
        };
        let clip_keys = clip_key_candidates(intent, pose_context);
        let (target_index, is_moving_clip) = clip_keys
            .iter()
            .find_map(|key| {
                let clip_index = archetype.find_clip_index(clip_name_for_key(species, key))?;
                Some((clip_index, matches!(*key, "walk" | "flee" | "run" | "swim")))
            })
            .unwrap_or((0, false));
        let has_changed_clip = target_index != state.active_clip_index;
        if has_changed_clip {
            state.previous_clip_index = state.active_clip_index;
            state.previous_clip_time = state.clip_time;
            state.active_clip_index = target_index;
            state.clip_time = 0.0;
            state.blend_alpha = 0.0;
            state.has_previous = true;
        }

        state.playback_speed = if is_moving_clip {
            intent.speed_ratio.clamp(0.5, 2.0)
        } else {
            1.0
        };

        if intent.frozen == 0 {
            let speed = state.playback_speed;
            let clip_start = state.clip_time;
            state.clip_time += dt * speed;
            if let Some(clip) = archetype.clips.get(target_index as usize)
                && let Some(audio_catalog) = audio_catalog.as_deref()
                && let Some(audio_requests) = audio_requests.as_deref_mut()
            {
                let species_target = u32::from(species_id.0);
                if has_changed_clip
                    && audio_catalog
                        .0
                        .resolve(AudioEventKind::MobAnimationStart.id(), species_target)
                        .is_some()
                {
                    audio_requests.push(AudioRequest::event(
                        AudioEventKind::MobAnimationStart,
                        species_target,
                        transform.position,
                        1.0,
                    ));
                }
                for marker in crossed_audio_markers(clip, clip_start, state.clip_time) {
                    audio_requests.push(AudioRequest {
                        trigger: marker_trigger(&audio_catalog.0, marker, species_target),
                        position: Some(transform.position.to_array()),
                        intensity: marker.intensity,
                    });
                }
            }
            state.previous_clip_time += dt;
            if state.has_previous {
                state.blend_alpha = (state.blend_alpha + dt / MOB_ANIM_CROSSFADE_SECONDS).min(1.0);
                if state.blend_alpha >= 1.0 {
                    state.has_previous = false;
                }
            }
        }

        let (target_yaw, target_pitch) = if intent.has_look_target != 0 {
            let delta = Vec3::from_array(intent.look_target) - transform.position;
            let horiz = (delta.x * delta.x + delta.z * delta.z).sqrt().max(1e-4);
            let world_yaw = delta.x.atan2(delta.z);
            let rel_yaw = wrap_angle(world_yaw - locomotion.yaw_radians).clamp(-0.85, 0.85);
            let rel_pitch = (-delta.y.atan2(horiz)).clamp(-0.55, 0.55);
            (rel_yaw, rel_pitch)
        } else {
            (0.0, 0.0)
        };
        let look_blend = (dt * 8.0).min(1.0);
        state.head_yaw_offset += (target_yaw - state.head_yaw_offset) * look_blend;
        state.head_pitch_offset += (target_pitch - state.head_pitch_offset) * look_blend;

        let yaw_rate = wrap_angle(locomotion.yaw_radians - state.last_yaw_radians) / dt;
        state.last_yaw_radians = locomotion.yaw_radians;
        let spring_accel = -36.0 * state.tail_spring_angle - 8.0 * state.tail_spring_velocity
            + yaw_rate * 0.25;
        state.tail_spring_velocity += spring_accel * dt;
        state.tail_spring_angle = (state.tail_spring_angle + state.tail_spring_velocity * dt)
            .clamp(-0.6, 0.6);

        let root_y = transform.position.y - locomotion.half_extents[1];
        let dy = root_y - state.last_root_y;
        state.last_root_y = root_y;
        if dy > 0.08 && dy < 1.5 {
            state.step_ik_lift = (state.step_ik_lift + dy).min(0.45);
        } else {
            state.step_ik_lift *= (1.0 - (dt * 10.0).min(1.0)).max(0.0);
        }

        let mut packed = [0u32; 2];
        if let Some(clip) = archetype.clips.get(state.active_clip_index as usize) {
            let t = sample_clip_time(clip, state.clip_time);
            for sm in &clip.stop_motion_tracks {
                if sm.slot_index < 8 {
                    let frame = sample_stop_motion_frame(sm, t) as u32;
                    let word = sm.slot_index / 4;
                    let shift = (sm.slot_index % 4) * 8;
                    packed[word] = (packed[word] & !(0xFFu32 << shift)) | (frame << shift);
                }
            }
        }
        state.packed_frames = packed;
    }
}

pub(crate) fn evaluate_archetype_pose(
    archetype: &BakedMobArchetype,
    state: &MobAnimationState,
    root_pos: Vec3,
    root_rot: Quat,
    root_scale: f32,
    out_poses: &mut Vec<BoneTransform>,
) {
    let bone_count = archetype.bones.len();
    let mut local_t: Vec<Vec3> = archetype
        .bones
        .iter()
        .map(|b| Vec3::from_array(b.rest_translation))
        .collect();
    let mut local_r: Vec<Quat> = archetype
        .bones
        .iter()
        .map(|b| Quat::from_array(b.rest_rotation_quat).normalize())
        .collect();
    let mut local_s: Vec<f32> = vec![1.0; bone_count];

    let active_clip = archetype.clips.get(state.active_clip_index as usize);
    let prev_clip = if state.has_previous && state.blend_alpha < 1.0 {
        archetype.clips.get(state.previous_clip_index as usize)
    } else {
        None
    };

    for idx in 0..bone_count {
        let (active_pos, active_rot, active_scale) =
            sample_bone_clip_delta(active_clip, idx, state.clip_time);
        let (pos_d, rot_d, scl_d) = if let Some(prev) = prev_clip {
            let (pp, pr, ps) = sample_bone_clip_delta(Some(prev), idx, state.previous_clip_time);
            let alpha = state.blend_alpha.clamp(0.0, 1.0);
            let blended_q = quat_nlerp(pr.to_array(), rot_d_arr(active_rot), alpha);
            (
                pp.lerp(active_pos, alpha),
                Quat::from_array(blended_q).normalize(),
                ps + (active_scale - ps) * alpha,
            )
        } else {
            (active_pos, active_rot, active_scale)
        };
        local_t[idx] += pos_d;
        local_r[idx] = (local_r[idx] * rot_d).normalize();
        local_s[idx] *= scl_d;

        if let Some(name) = archetype.bone_names.get(idx) {
            if name == "head" {
                let look = Quat::from_euler(
                    glam::EulerRot::YXZ,
                    state.head_yaw_offset,
                    state.head_pitch_offset,
                    0.0,
                );
                local_r[idx] = (local_r[idx] * look).normalize();
            } else if name == "tail" {
                let sway = Quat::from_rotation_y(state.tail_spring_angle);
                local_r[idx] = (local_r[idx] * sway).normalize();
            } else if (name == "leg_fl" || name == "leg_fr") && state.step_ik_lift > 0.01 {
                local_t[idx].y += state.step_ik_lift * 0.5;
            }
        }
    }

    let mut world_bones: Vec<(Vec3, Quat, f32)> = Vec::with_capacity(bone_count);
    for idx in 0..bone_count {
        let parent_index = archetype.bones[idx].parent_index;
        let (parent_t, parent_r, parent_s) = if parent_index >= 0 && (parent_index as usize) < idx {
            world_bones[parent_index as usize]
        } else {
            (root_pos, root_rot, root_scale)
        };
        let world_t = parent_t + parent_r * (local_t[idx] * parent_s);
        let world_r = (parent_r * local_r[idx]).normalize();
        let world_s = parent_s * local_s[idx];
        world_bones.push((world_t, world_r, world_s));
        out_poses.push(BoneTransform {
            rotation: world_r.to_array(),
            translation: world_t.to_array(),
            scale: world_s,
        });
    }
}

fn clip_key_candidates(
    intent: &MobAnimationIntent,
    context: MobPoseContext,
) -> &'static [&'static str] {
    if context.is_dying {
        return &[MOB_DEATH_CLIP_KEY, "idle"];
    }
    if context.is_swimming {
        return match intent.action_id {
            MOB_ACTION_FLEE | MOB_ACTION_CHASE => &["flee", "swim", "walk", "idle"],
            MOB_ACTION_ATTACK => &["attack", "swim", "walk", "idle"],
            _ => &["swim", "walk", "idle"],
        };
    }
    let is_executing = intent.sub_stage == MOB_STAGE_EXECUTING;
    match intent.action_id {
        MOB_ACTION_FLEE => &["flee", "idle"],
        MOB_ACTION_CHASE => &["run", "flee", "walk", "idle"],
        MOB_ACTION_ATTACK => &["attack", "graze", "idle"],
        MOB_ACTION_GRAZE if is_executing => &["graze", "idle"],
        MOB_ACTION_DRINK if is_executing => &["drink", "graze", "idle"],
        MOB_ACTION_SLEEP if is_executing => &["sleep", "idle"],
        MOB_ACTION_WANDER => &["walk", "idle"],
        _ if intent.speed_ratio > MOVING_SPEED_RATIO => &["walk", "idle"],
        _ => &["idle"],
    }
}

fn clip_name_for_key<'a>(species: &'a MobSpeciesSpec, key: &'a str) -> &'a str {
    match key {
        "idle" => &species.anim_idle,
        "walk" => &species.anim_walk,
        "graze" => &species.anim_graze,
        "flee" => &species.anim_flee,
        _ => species.animation_clips.get(key).map_or(key, String::as_str),
    }
}

fn rot_d_arr(q: Quat) -> [f32; 4] {
    q.to_array()
}

fn sample_bone_clip_delta(
    clip: Option<&ParsedAnimationClip>,
    bone_index: usize,
    raw_time: f32,
) -> (Vec3, Quat, f32) {
    let Some(anim) = clip else {
        return (Vec3::ZERO, Quat::IDENTITY, 1.0);
    };
    let t = sample_clip_time(anim, raw_time);
    for track in &anim.bone_tracks {
        if track.bone_index == bone_index {
            let pos = sample_vec3_keyframes(&track.positions, t, [0.0, 0.0, 0.0]);
            let rot_deg = sample_vec3_keyframes(&track.rotations_deg, t, [0.0, 0.0, 0.0]);
            let scl = sample_vec3_keyframes(&track.scales, t, [1.0, 1.0, 1.0]);
            let rot = Quat::from_array(quat_from_euler_deg_xyz(rot_deg)).normalize();
            return (Vec3::from_array(pos), rot, (scl[0] + scl[1] + scl[2]) / 3.0);
        }
    }
    (Vec3::ZERO, Quat::IDENTITY, 1.0)
}

fn crossed_audio_markers(
    clip: &ParsedAnimationClip,
    start_seconds: f32,
    end_seconds: f32,
) -> impl Iterator<Item = &MobAnimAudioMarker> {
    let is_looping = clip.loop_mode == AnimationLoopMode::Loop && clip.duration > 1.0e-5;
    clip.audio_markers.iter().filter(move |marker| {
        if !is_looping {
            return (start_seconds..end_seconds).contains(&marker.time_seconds);
        }
        let occurrences = |seconds: f32| {
            ((seconds - marker.time_seconds) / clip.duration)
                .ceil()
                .max(0.0)
        };
        occurrences(end_seconds) > occurrences(start_seconds)
    })
}

fn marker_trigger(
    catalog: &AudioCatalog,
    marker: &MobAnimAudioMarker,
    species_target: u32,
) -> AudioTrigger {
    if let Some(sound) = catalog.sound_index(&marker.event) {
        return AudioTrigger::Sound(sound);
    }
    AudioTrigger::Event {
        event: catalog
            .event_id(&marker.event)
            .unwrap_or_else(|| AudioEventKind::MobAnimationMarker.id()),
        target: species_target,
    }
}

fn wrap_angle(angle: f32) -> f32 {
    let two_pi = std::f32::consts::TAU;
    let mut a = (angle + std::f32::consts::PI) % two_pi;
    if a < 0.0 {
        a += two_pi;
    }
    a - std::f32::consts::PI
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mob_baker::BakedBoneRest;
    use crate::voxel_types::MobArchetypeGpu;
    use vox_vpack::bbmodel::{AnimationLoopMode, BoneAnimTrack, BoneKeyframe, StopMotionKeyframe, StopMotionTrack};

    fn clip_with_marker(loop_mode: AnimationLoopMode, time_seconds: f32) -> ParsedAnimationClip {
        ParsedAnimationClip {
            duration: 1.0,
            loop_mode,
            audio_markers: vec![MobAnimAudioMarker {
                time_seconds,
                event: "core:step".to_owned(),
                intensity: 1.0,
            }],
            ..ParsedAnimationClip::default()
        }
    }

    fn count_crossings(clip: &ParsedAnimationClip, ticks: u32) -> usize {
        (0..ticks)
            .map(|tick| {
                let start = tick as f32 / 16.0;
                crossed_audio_markers(clip, start, start + 1.0 / 16.0).count()
            })
            .sum()
    }

    #[test]
    fn audio_markers_fire_once_per_loop() {
        for time_seconds in [0.0, 0.25, 0.3, 0.99] {
            let clip = clip_with_marker(AnimationLoopMode::Loop, time_seconds);
            assert_eq!(count_crossings(&clip, 16), 1, "{time_seconds}");
            assert_eq!(count_crossings(&clip, 48), 3, "{time_seconds}");
        }
    }

    #[test]
    fn audio_markers_fire_once_when_the_clip_does_not_loop() {
        for loop_mode in [AnimationLoopMode::Once, AnimationLoopMode::Hold] {
            for time_seconds in [0.0, 0.5, 1.0] {
                let clip = clip_with_marker(loop_mode, time_seconds);
                assert_eq!(count_crossings(&clip, 64), 1, "{time_seconds}");
            }
        }
    }

    #[test]
    fn evaluates_crossfade_and_procedural_offsets() {
        let archetype = BakedMobArchetype {
            name: "test".to_owned(),
            gpu: MobArchetypeGpu::default(),
            bones: vec![
                BakedBoneRest {
                    parent_index: -1,
                    rest_translation: [0.0, 0.0, 0.0],
                    rest_rotation_quat: [0.0, 0.0, 0.0, 1.0],
                },
                BakedBoneRest {
                    parent_index: 0,
                    rest_translation: [0.0, 0.5, 0.0],
                    rest_rotation_quat: [0.0, 0.0, 0.0, 1.0],
                },
                BakedBoneRest {
                    parent_index: 0,
                    rest_translation: [0.0, 0.2, -0.4],
                    rest_rotation_quat: [0.0, 0.0, 0.0, 1.0],
                },
                BakedBoneRest {
                    parent_index: 0,
                    rest_translation: [-0.2, 0.0, 0.2],
                    rest_rotation_quat: [0.0, 0.0, 0.0, 1.0],
                },
            ],
            bone_names: vec![
                "body".to_owned(),
                "head".to_owned(),
                "tail".to_owned(),
                "leg_fl".to_owned(),
            ],
            clips: vec![
                ParsedAnimationClip {
                    name: "idle".to_owned(),
                    duration: 1.0,
                    loop_mode: AnimationLoopMode::Loop,
                    bone_tracks: vec![BoneAnimTrack {
                        bone_index: 0,
                        bone_name: "body".to_owned(),
                        rotations_deg: Vec::new(),
                        positions: vec![BoneKeyframe { time: 0.0, value: [0.0, 0.0, 0.0] }],
                        scales: Vec::new(),
                    }],
                    stop_motion_tracks: vec![StopMotionTrack {
                        slot_index: 0,
                        slot_name: "face".to_owned(),
                        fps: 8.0,
                        keyframes: vec![StopMotionKeyframe { time: 0.0, frame_index: 1 }],
                    }],
                    audio_markers: Vec::new(),
                },
                ParsedAnimationClip {
                    name: "walk".to_owned(),
                    duration: 1.0,
                    loop_mode: AnimationLoopMode::Loop,
                    bone_tracks: vec![BoneAnimTrack {
                        bone_index: 0,
                        bone_name: "body".to_owned(),
                        rotations_deg: Vec::new(),
                        positions: vec![BoneKeyframe { time: 0.0, value: [0.0, 0.2, 0.0] }],
                        scales: Vec::new(),
                    }],
                    stop_motion_tracks: Vec::new(),
                    audio_markers: Vec::new(),
                },
            ],
            bounds_radius: 1.0,
        };
        let state = MobAnimationState {
            active_clip_index: 1,
            previous_clip_index: 0,
            has_previous: true,
            blend_alpha: 0.5,
            head_yaw_offset: 0.25,
            tail_spring_angle: 0.15,
            step_ik_lift: 0.2,
            ..MobAnimationState::default()
        };
        let mut poses = Vec::new();
        evaluate_archetype_pose(&archetype, &state, Vec3::ZERO, Quat::IDENTITY, 1.0, &mut poses);
        assert_eq!(poses.len(), 4);
        assert!((poses[0].translation[1] - 0.1).abs() < 1e-4);
        assert!(poses[1].rotation[1].abs() > 0.05);
        assert!(poses[2].rotation[1].abs() > 0.05);
        assert!((poses[3].translation[1] - 0.2).abs() < 1e-4);
    }

    #[test]
    fn new_actions_fall_back_to_existing_clips() {
        let land = MobPoseContext {
            is_dying: false,
            is_swimming: false,
        };
        let intent = |action_id, sub_stage| MobAnimationIntent {
            action_id,
            sub_stage,
            ..Default::default()
        };
        assert_eq!(
            clip_key_candidates(&intent(MOB_ACTION_CHASE, 0), land),
            &["run", "flee", "walk", "idle"]
        );
        assert_eq!(
            clip_key_candidates(&intent(MOB_ACTION_DRINK, MOB_STAGE_EXECUTING), land)[1],
            "graze"
        );
        let dying = MobPoseContext {
            is_dying: true,
            is_swimming: true,
        };
        assert_eq!(
            clip_key_candidates(&intent(MOB_ACTION_FLEE, 0), dying)[0],
            MOB_DEATH_CLIP_KEY
        );
    }

    #[test]
    fn packs_stop_motion_slot_frames_into_two_u32_words() {
        let mut packed = [0u32; 2];
        for (slot_index, frame) in [(0usize, 3u32), (3usize, 7u32), (4usize, 5u32), (7usize, 9u32)] {
            let word = slot_index / 4;
            let shift = (slot_index % 4) * 8;
            packed[word] = (packed[word] & !(0xFFu32 << shift)) | (frame << shift);
        }
        assert_eq!(packed[0] & 0xFF, 3);
        assert_eq!((packed[0] >> 24) & 0xFF, 7);
        assert_eq!(packed[1] & 0xFF, 5);
        assert_eq!((packed[1] >> 24) & 0xFF, 9);
    }
}
