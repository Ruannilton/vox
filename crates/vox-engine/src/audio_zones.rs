use std::collections::HashMap;

use bevy_ecs::prelude::Component;
use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec3};
use vox_vpack::audio::{AudioCatalog, AudioTriggerBox, AudioZone, ZoneBlend};
use vox_vpack::structure_rotate_local_coordinate;

const EXIT_MARGIN_BLOCKS: f32 = 1.5;
const UNDERGROUND_ENTER_DEPTH: f32 = 8.0;
const UNDERGROUND_EXIT_DEPTH: f32 = 4.0;
const UNDERGROUND_ENTER_SKY: f32 = 0.15;
const UNDERGROUND_EXIT_SKY: f32 = 0.35;
const MINIMUM_FADE_SECONDS: f32 = 0.05;
const SILENT_LEVEL: f32 = 1.0e-3;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct AudioTriggerVolume {
    pub(crate) minimum: [f32; 3],
    pub(crate) maximum: [f32; 3],
    pub(crate) fade_blocks: f32,
    pub(crate) zone_id: u32,
    pub(crate) enter_sound_id: u32,
    pub(crate) exit_sound_id: u32,
    pub(crate) priority: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ZoneVolume {
    pub(crate) min: Vec3,
    pub(crate) max: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StructureVolume {
    pub(crate) definition_index: u32,
    pub(crate) bounds: ZoneVolume,
    pub(crate) anchor: [i32; 3],
    pub(crate) rotation_yaw: u32,
    pub(crate) size: [u32; 3],
    pub(crate) anchor_offset: [i32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DynamicTrigger {
    pub(crate) entity_bits: u64,
    pub(crate) volume: ZoneVolume,
    pub(crate) zone: Option<u32>,
    pub(crate) on_enter: Option<u32>,
    pub(crate) on_exit: Option<u32>,
    pub(crate) priority: i32,
    pub(crate) fade_blocks: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ZoneSurroundings {
    pub(crate) position: Vec3,
    pub(crate) surface_biome: Option<u32>,
    pub(crate) cave_biome: Option<u32>,
    pub(crate) depth: f32,
    pub(crate) sky_fraction: Option<f32>,
    pub(crate) is_underwater: bool,
    pub(crate) day_fraction: f32,
    pub(crate) structures: Vec<StructureVolume>,
    pub(crate) triggers: Vec<DynamicTrigger>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ZoneTransition {
    pub(crate) has_entered: bool,
    pub(crate) zone: Option<u32>,
    pub(crate) sound: Option<u32>,
    pub(crate) priority: i32,
    pub(crate) entity_bits: u64,
}

const _: () =
    assert!(size_of::<AudioTriggerVolume>() == size_of::<vox_mod_abi::AbiAudioTriggerBox>());

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PresenceKey {
    World(u32),
    StructureZone(u32, [i32; 3]),
    TriggerBox([i32; 3], u32, u32),
    Entity(u64),
}

#[derive(Clone, Copy, Debug)]
struct Presence {
    zone: Option<u32>,
    on_enter: Option<u32>,
    on_exit: Option<u32>,
    priority: i32,
    entity_bits: u64,
    weight: f32,
    is_inside: bool,
}

#[derive(Clone, Copy, Debug)]
struct Candidate {
    key: PresenceKey,
    distance: f32,
    fade_blocks: f32,
    presence: Presence,
}

#[derive(Default)]
pub(crate) struct ZoneTracker {
    presences: HashMap<PresenceKey, Presence>,
    levels: Vec<f32>,
    is_underground: bool,
}

impl ZoneVolume {
    pub(crate) fn from_voxels(min: [i32; 3], max: [i32; 3]) -> Self {
        Self {
            min: IVec3::from_array(min).as_vec3(),
            max: (IVec3::from_array(max) + IVec3::ONE).as_vec3(),
        }
    }

    fn distance(&self, position: Vec3) -> f32 {
        (self.min - position)
            .max(position - self.max)
            .max(Vec3::ZERO)
            .length()
    }
}

impl StructureVolume {
    pub(crate) fn trigger_volume(&self, trigger: &AudioTriggerBox) -> ZoneVolume {
        let corners = [trigger.min, trigger.max].map(|corner| {
            let local = std::array::from_fn(|axis| {
                corner[axis].clamp(0, self.size[axis].max(1) as i32 - 1) as u32
            });
            let rotated = structure_rotate_local_coordinate(local, self.size, self.rotation_yaw);
            IVec3::from_array(std::array::from_fn(|axis| {
                self.anchor[axis] + self.anchor_offset[axis] + rotated[axis] as i32
            }))
        });
        ZoneVolume::from_voxels(
            corners[0].min(corners[1]).to_array(),
            corners[0].max(corners[1]).to_array(),
        )
    }
}

impl ZoneTracker {
    pub(crate) fn levels(&self) -> &[f32] {
        &self.levels
    }

    pub(crate) fn is_underground(&self) -> bool {
        self.is_underground
    }

    pub(crate) fn active_zones(&self) -> Vec<u32> {
        let mut zones: Vec<u32> = (0u32..)
            .zip(&self.levels)
            .filter(|(_, level)| **level > SILENT_LEVEL)
            .map(|(zone, _)| zone)
            .collect();
        zones.sort_by(|left, right| {
            self.levels[*right as usize].total_cmp(&self.levels[*left as usize])
        });
        zones
    }

    pub(crate) fn update(
        &mut self,
        catalog: &AudioCatalog,
        surroundings: &ZoneSurroundings,
        delta_seconds: f32,
    ) -> Vec<ZoneTransition> {
        let _zone = vox_tracy::zone_span("audio_zones");
        self.advance_underground(surroundings);
        self.levels.resize(catalog.zones.len(), 0.0);
        let candidates = collect_candidates(catalog, surroundings, self.is_underground);
        let transitions = self.advance_presences(&candidates);
        let targets = self.target_levels(catalog);
        for ((level, target), zone) in self.levels.iter_mut().zip(targets).zip(&catalog.zones) {
            let step = delta_seconds / zone.fade_seconds.max(MINIMUM_FADE_SECONDS);
            *level += (target - *level).clamp(-step, step);
        }
        transitions
    }

    fn advance_underground(&mut self, surroundings: &ZoneSurroundings) {
        let (depth, sky) = if self.is_underground {
            (UNDERGROUND_EXIT_DEPTH, UNDERGROUND_EXIT_SKY)
        } else {
            (UNDERGROUND_ENTER_DEPTH, UNDERGROUND_ENTER_SKY)
        };
        self.is_underground =
            surroundings.depth >= depth && surroundings.sky_fraction.is_none_or(|open| open <= sky);
    }

    fn advance_presences(&mut self, candidates: &[Candidate]) -> Vec<ZoneTransition> {
        let mut transitions = Vec::new();
        let mut presences = HashMap::with_capacity(candidates.len());
        for candidate in candidates {
            let was_inside = self
                .presences
                .get(&candidate.key)
                .is_some_and(|known| known.is_inside);
            let margin = if was_inside { EXIT_MARGIN_BLOCKS } else { 0.0 };
            let is_inside = candidate.distance <= margin;
            let weight = if is_inside {
                1.0
            } else if candidate.fade_blocks > 0.0 {
                (1.0 - candidate.distance / candidate.fade_blocks).max(0.0)
            } else {
                0.0
            };
            if is_inside && !was_inside {
                transitions.push(candidate.presence.transition(true));
            } else if was_inside && !is_inside {
                transitions.push(candidate.presence.transition(false));
            }
            if weight > 0.0 {
                presences.insert(
                    candidate.key,
                    Presence {
                        weight,
                        is_inside,
                        ..candidate.presence
                    },
                );
            }
        }
        for (key, presence) in &self.presences {
            if presence.is_inside && !candidates.iter().any(|candidate| candidate.key == *key) {
                transitions.push(presence.transition(false));
            }
        }
        self.presences = presences;
        transitions
    }

    fn target_levels(&self, catalog: &AudioCatalog) -> Vec<f32> {
        let mut targets = vec![0.0f32; catalog.zones.len()];
        let mut stack: Vec<(i32, u32, f32)> = self
            .presences
            .values()
            .filter_map(|presence| Some((presence.priority, presence.zone?, presence.weight)))
            .collect();
        stack.sort_by_key(|(priority, zone, _)| (std::cmp::Reverse(*priority), *zone));
        let mut remaining = 1.0f32;
        for group in stack.chunk_by(|left, right| left.0 == right.0) {
            let mut covered = 0.0f32;
            for &(_, zone, weight) in group {
                let target = &mut targets[zone as usize];
                *target = target.max(weight * remaining);
                if catalog.zones[zone as usize].blend == ZoneBlend::Replace {
                    covered = covered.max(weight);
                }
            }
            remaining *= 1.0 - covered;
        }
        targets
    }
}

impl Presence {
    fn of_zone(zone_index: u32, zone: &AudioZone) -> Self {
        Self {
            zone: Some(zone_index),
            on_enter: zone.on_enter,
            on_exit: zone.on_exit,
            priority: zone.priority,
            entity_bits: 0,
            weight: 0.0,
            is_inside: false,
        }
    }

    fn transition(&self, has_entered: bool) -> ZoneTransition {
        ZoneTransition {
            has_entered,
            zone: self.zone,
            sound: if has_entered {
                self.on_enter
            } else {
                self.on_exit
            },
            priority: self.priority,
            entity_bits: self.entity_bits,
        }
    }
}

fn collect_candidates(
    catalog: &AudioCatalog,
    surroundings: &ZoneSurroundings,
    is_underground: bool,
) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    for (zone_index, zone) in (0u32..).zip(&catalog.zones) {
        if zone.trigger_only || !matches_world(zone, surroundings, is_underground) {
            continue;
        }
        let presence = Presence::of_zone(zone_index, zone);
        if zone.structures.is_empty() {
            candidates.push(Candidate {
                key: PresenceKey::World(zone_index),
                distance: 0.0,
                fade_blocks: 0.0,
                presence,
            });
            continue;
        }
        for structure in &surroundings.structures {
            if zone.structures.contains(&structure.definition_index) {
                candidates.push(Candidate {
                    key: PresenceKey::StructureZone(zone_index, structure.anchor),
                    distance: structure.bounds.distance(surroundings.position),
                    fade_blocks: zone.fade_blocks,
                    presence,
                });
            }
        }
    }
    for structure in &surroundings.structures {
        let Some(boxes) = catalog.trigger_boxes.get(&structure.definition_index) else {
            continue;
        };
        for (box_index, trigger) in (0u32..).zip(boxes) {
            candidates.push(Candidate {
                key: PresenceKey::TriggerBox(
                    structure.anchor,
                    structure.definition_index,
                    box_index,
                ),
                distance: structure
                    .trigger_volume(trigger)
                    .distance(surroundings.position),
                fade_blocks: trigger.fade_blocks,
                presence: trigger_presence(
                    catalog,
                    trigger.zone,
                    [trigger.on_enter, trigger.on_exit],
                    trigger.priority,
                    0,
                ),
            });
        }
    }
    for trigger in &surroundings.triggers {
        candidates.push(Candidate {
            key: PresenceKey::Entity(trigger.entity_bits),
            distance: trigger.volume.distance(surroundings.position),
            fade_blocks: trigger.fade_blocks,
            presence: trigger_presence(
                catalog,
                trigger.zone,
                [trigger.on_enter, trigger.on_exit],
                trigger.priority,
                trigger.entity_bits,
            ),
        });
    }
    candidates
}

fn trigger_presence(
    catalog: &AudioCatalog,
    zone: Option<u32>,
    [on_enter, on_exit]: [Option<u32>; 2],
    priority: i32,
    entity_bits: u64,
) -> Presence {
    let known_zone = zone.and_then(|index| catalog.zones.get(index as usize));
    Presence {
        zone: zone.filter(|_| known_zone.is_some()),
        on_enter: on_enter.or_else(|| known_zone?.on_enter),
        on_exit: on_exit.or_else(|| known_zone?.on_exit),
        priority,
        entity_bits,
        weight: 0.0,
        is_inside: false,
    }
}

fn matches_world(zone: &AudioZone, surroundings: &ZoneSurroundings, is_underground: bool) -> bool {
    let biome = if is_underground {
        surroundings.cave_biome
    } else {
        surroundings.surface_biome
    };
    (zone.biomes.is_empty() || biome.is_some_and(|biome| zone.biomes.contains(&biome)))
        && zone
            .underground
            .is_none_or(|wanted| wanted == is_underground)
        && zone
            .underwater
            .is_none_or(|wanted| wanted == surroundings.is_underwater)
        && zone
            .time_of_day
            .is_none_or(|range| range.contains(surroundings.day_fraction))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_vpack::audio::{AudioNames, AudioSources};

    fn catalog(zones: &[(&str, &str)], structure_properties: &[(&str, &str)]) -> AudioCatalog {
        let owned = |entries: &[(&str, &str)]| -> Vec<(String, String)> {
            entries
                .iter()
                .map(|(name, json)| ((*name).to_owned(), (*json).to_owned()))
                .collect()
        };
        let zones = owned(zones);
        let structure_properties = owned(structure_properties);
        let patches = owned(&[("t:wind", r#"{"kind":"noise","lowpass_hz":500}"#)]);
        AudioCatalog::compile(
            &AudioSources {
                events: &[],
                materials: &[],
                patches: &patches,
                zones: &zones,
                asset_names: &[],
                structure_properties: &structure_properties,
            },
            &AudioNames {
                blocks: &["core:air".to_owned()],
                block_tags: &[],
                mobs: &[],
                fluids: &[],
                biomes: &["t:plains".to_owned(), "t:cave".to_owned()],
                structures: &["t:dungeon".to_owned()],
            },
        )
        .expect("catalogo de teste")
    }

    fn dungeon(rotation_yaw: u32) -> StructureVolume {
        StructureVolume {
            definition_index: 0,
            bounds: ZoneVolume::from_voxels([0, 0, 0], [9, 9, 9]),
            anchor: [0; 3],
            rotation_yaw,
            size: [10, 10, 10],
            anchor_offset: [0; 3],
        }
    }

    fn surroundings(position: Vec3) -> ZoneSurroundings {
        ZoneSurroundings {
            position,
            surface_biome: Some(0),
            cave_biome: Some(1),
            structures: vec![dungeon(0)],
            ..ZoneSurroundings::default()
        }
    }

    #[test]
    fn audio_zones_replace_hides_lower_priority_and_add_does_not() {
        let catalog = catalog(
            &[
                (
                    "t:plains",
                    r#"{"match":{"biomes":["t:plains"]},"fade_seconds":0.1,"layers":[{"patch":"t:wind"}]}"#,
                ),
                (
                    "t:day",
                    r#"{"match":{"underwater":false},"blend":"add","priority":5,"fade_seconds":0.1,"layers":[{"patch":"t:wind"}]}"#,
                ),
                (
                    "t:dungeon",
                    r#"{"match":{"structures":["t:dungeon"]},"priority":10,"fade_seconds":0.1,"fade_blocks":4,"layers":[{"patch":"t:wind"}]}"#,
                ),
            ],
            &[],
        );
        let plains = catalog.zone_index("t:plains").unwrap() as usize;
        let day = catalog.zone_index("t:day").unwrap() as usize;
        let inside = catalog.zone_index("t:dungeon").unwrap() as usize;
        let mut tracker = ZoneTracker::default();
        tracker.update(&catalog, &surroundings(Vec3::new(50.0, 1.0, 1.0)), 1.0);
        assert_eq!(tracker.levels()[plains], 1.0);
        assert_eq!(tracker.levels()[day], 1.0);
        tracker.update(&catalog, &surroundings(Vec3::new(12.0, 1.0, 1.0)), 1.0);
        assert!((tracker.levels()[inside] - 0.5).abs() < 1.0e-5);
        assert!((tracker.levels()[plains] - 0.5).abs() < 1.0e-5);
        tracker.update(&catalog, &surroundings(Vec3::splat(5.0)), 1.0);
        assert_eq!(tracker.levels()[inside], 1.0);
        assert_eq!(tracker.levels()[plains], 0.0);
    }

    #[test]
    fn audio_zones_border_does_not_retrigger() {
        let catalog = catalog(
            &[(
                "t:dungeon",
                r#"{"match":{"structures":["t:dungeon"]},"layers":[{"patch":"t:wind"}]}"#,
            )],
            &[],
        );
        let mut tracker = ZoneTracker::default();
        let mut transitions = Vec::new();
        for step in 0..40 {
            let x = if step % 2 == 0 { 9.9 } else { 10.4 };
            transitions.extend(tracker.update(
                &catalog,
                &surroundings(Vec3::new(x, 5.0, 5.0)),
                0.05,
            ));
        }
        assert_eq!(transitions.len(), 1);
        assert!(transitions[0].has_entered);
        let left = tracker.update(&catalog, &surroundings(Vec3::new(12.0, 5.0, 5.0)), 0.05);
        assert_eq!(left.len(), 1);
        assert!(!left[0].has_entered);
    }

    #[test]
    fn audio_zones_overlapping_trigger_boxes_enter_and_leave_apart() {
        let catalog = catalog(
            &[(
                "t:room",
                r#"{"match":{"trigger_only":true},"layers":[{"patch":"t:wind"}]}"#,
            )],
            &[(
                "t:dungeon",
                r#"{"trigger_boxes":[{"min":[0,0,0],"max":[5,9,9],"zone":"t:room","priority":1},{"min":[4,0,0],"max":[9,9,9],"zone":"t:room","priority":2}]}"#,
            )],
        );
        let mut tracker = ZoneTracker::default();
        let mut count = |x: f32| {
            tracker
                .update(&catalog, &surroundings(Vec3::new(x, 5.0, 5.0)), 0.05)
                .iter()
                .map(|transition| (transition.has_entered, transition.priority))
                .collect::<Vec<_>>()
        };
        assert_eq!(count(1.0), [(true, 1)]);
        assert_eq!(count(5.0), [(true, 2)]);
        assert_eq!(count(8.5), [(false, 1)]);
        assert_eq!(count(60.0), [(false, 2)]);
    }

    #[test]
    fn audio_zones_trigger_box_follows_the_structure_rotation() {
        let trigger = AudioTriggerBox {
            min: [0, 0, 0],
            max: [1, 2, 3],
            zone: None,
            on_enter: None,
            on_exit: None,
            priority: 0,
            fade_blocks: 0.0,
        };
        assert_eq!(
            dungeon(2).trigger_volume(&trigger),
            ZoneVolume::from_voxels([8, 0, 6], [9, 2, 9])
        );
    }

    #[test]
    fn audio_zones_underground_needs_depth_and_closed_sky() {
        let catalog = catalog(
            &[(
                "t:cave",
                r#"{"match":{"underground":true,"biomes":["t:cave"]},"layers":[{"patch":"t:wind"}]}"#,
            )],
            &[],
        );
        let mut tracker = ZoneTracker::default();
        let mut at = |depth, sky_fraction| {
            let place = ZoneSurroundings {
                depth,
                sky_fraction,
                ..surroundings(Vec3::splat(100.0))
            };
            tracker.update(&catalog, &place, 0.05);
            tracker.is_underground()
        };
        assert!(!at(20.0, Some(0.6)));
        assert!(!at(6.0, Some(0.0)));
        assert!(at(9.0, Some(0.0)));
        assert!(at(5.0, None));
        assert!(!at(3.0, Some(0.0)));
    }
}
