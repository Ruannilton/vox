use std::collections::HashMap;
use std::f32::consts::TAU;

use bevy_ecs::prelude::{Commands, Component, Entity, Query, Res, ResMut, World};
use vox_mod_abi::{
    EDIT_CAUSE_SCRIPT, FUEL_BURNER_FLAG_ACTIVE, FUEL_BURNER_FLAG_DESPAWN_ON_EMPTY,
    FUEL_BURNER_FLAG_DIM_LIGHT, LIGHT_ANIM_DAY_NIGHT, LIGHT_ANIM_FLICKER, LIGHT_ANIM_PULSE,
    LIGHT_ANIM_STEADY, LIGHT_ANIM_STROBE,
};

use crate::ecs::{MAX_NEIGHBOR_CASCADE_DEPTH, NeighborCascadeTracker, PendingWorldCommands};
use crate::stateful_voxel::{DynamicVoxelLight, LastSimulatedTick, VoxelBlockId, VoxelPosition};
use crate::tick_schedule::SimulationClock;
use crate::world_clock::WorldClock;
use crate::voxel_types::NEIGHBOR_OFFSETS;
use crate::wasm_ecs_runtime::{BlockTagLookup, MirrorHandle};
use crate::world_conditions::{SupportLostAction, WorldConditionCatalog};

const TICKS_PER_SECOND: f32 = 60.0;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct FuelBurner {
    pub remaining_seconds: f32,
    pub max_seconds: f32,
    pub low_fuel_threshold: f32,
    pub depleted_block_id: u32,
    pub burn_rate: f32,
    // bit 0 = active | bit 1 = despawn_on_empty | bit 2 = dim_light
    pub flags: u32,
}

impl Default for FuelBurner {
    fn default() -> Self {
        Self {
            remaining_seconds: 120.0,
            max_seconds: 120.0,
            low_fuel_threshold: 20.0,
            depleted_block_id: 0,
            burn_rate: 1.0,
            flags: FUEL_BURNER_FLAG_ACTIVE
                | FUEL_BURNER_FLAG_DESPAWN_ON_EMPTY
                | FUEL_BURNER_FLAG_DIM_LIGHT,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct LightAnimator {
    pub profile: u8,
    pub reserved: [u8; 3],
    pub base_intensity: f32,
    pub base_range: f32,
    pub amplitude: f32,
    pub frequency_hz: f32,
    pub phase_offset: f32,
}

impl Default for LightAnimator {
    fn default() -> Self {
        Self {
            profile: LIGHT_ANIM_FLICKER,
            reserved: [0; 3],
            base_intensity: 1.0,
            base_range: 1.0,
            amplitude: 0.12,
            frequency_hz: 3.0,
            phase_offset: 0.0,
        }
    }
}

const _: () = assert!(
    std::mem::size_of::<FuelBurner>() == std::mem::size_of::<vox_mod_abi::AbiFuelBurner>()
);
const _: () = assert!(
    std::mem::align_of::<FuelBurner>() == std::mem::align_of::<vox_mod_abi::AbiFuelBurner>()
);
const _: () = assert!(
    std::mem::size_of::<LightAnimator>() == std::mem::size_of::<vox_mod_abi::AbiLightAnimator>()
);
const _: () = assert!(
    std::mem::align_of::<LightAnimator>() == std::mem::align_of::<vox_mod_abi::AbiLightAnimator>()
);

pub(crate) fn evaluate_neighbor_support_collapse(
    world: &mut World,
    edited_voxel: [i32; 3],
    _cause: u8,
) {
    let has_support = world
        .get_resource::<WorldConditionCatalog>()
        .is_some_and(WorldConditionCatalog::has_any_support_rules);
    if !has_support {
        return;
    }
    if let Some(tracker) = world.get_resource::<NeighborCascadeTracker>()
        && tracker.depth_this_tick >= MAX_NEIGHBOR_CASCADE_DEPTH
    {
        return;
    }

    let _zone = vox_tracy::zone_span("neighbor_support_check");
    let mut collapses = Vec::new();
    {
        let Some(mirror_handle) = world.get_resource::<MirrorHandle>() else {
            return;
        };
        let Some(catalog) = world.get_resource::<WorldConditionCatalog>() else {
            return;
        };
        let empty_tags = HashMap::new();
        let block_tags = world
            .get_resource::<BlockTagLookup>()
            .map_or(&empty_tags, |lookup| lookup.0.as_ref());
        let mirror = mirror_handle.0.read();
        for offset in NEIGHBOR_OFFSETS {
            let neighbor = [
                edited_voxel[0] + offset[0],
                edited_voxel[1] + offset[1],
                edited_voxel[2] + offset[2],
            ];
            let Some(sample) = mirror.voxel_get(neighbor) else {
                continue;
            };
            let block_id = u32::from(sample.block_id);
            if block_id == 0 {
                continue;
            }
            if let Some(action) = catalog.check_support(block_id, neighbor, &mirror, block_tags) {
                let replacement = match action {
                    SupportLostAction::Break => 0,
                    SupportLostAction::Replace(id) => id,
                };
                collapses.push((neighbor, replacement));
            }
        }
    }
    if collapses.is_empty() {
        return;
    }
    let mut pending = world.resource_mut::<PendingWorldCommands>();
    for (coord, replacement) in collapses {
        pending.push_block_edit(coord, replacement, vox_mod_abi::EDIT_CAUSE_SUPPORT_COLLAPSE);
    }
}

pub(crate) fn fuel_burner_tick_system(
    mut commands: Commands,
    clock: Res<SimulationClock>,
    mut pending_world: ResMut<PendingWorldCommands>,
    mut query: Query<(
        Entity,
        &VoxelPosition,
        &VoxelBlockId,
        &mut LastSimulatedTick,
        &mut FuelBurner,
        Option<&mut DynamicVoxelLight>,
    )>,
) {
    let _zone = vox_tracy::zone_span("fuel_burner_tick");
    let current_tick = clock.tick;
    for (entity, &VoxelPosition(coord), &VoxelBlockId(block_id), mut last_tick, mut burner, light_opt) in
        &mut query
    {
        if (burner.flags & FUEL_BURNER_FLAG_ACTIVE) == 0 {
            last_tick.0 = current_tick;
            continue;
        }
        let elapsed_ticks = current_tick.saturating_sub(last_tick.0);
        if elapsed_ticks == 0 {
            continue;
        }
        last_tick.0 = current_tick;

        let elapsed_seconds = (elapsed_ticks as f32 / TICKS_PER_SECOND) * burner.burn_rate.max(0.0);
        burner.remaining_seconds = (burner.remaining_seconds - elapsed_seconds).max(0.0);

        if burner.remaining_seconds <= 0.0 {
            burner.flags &= !FUEL_BURNER_FLAG_ACTIVE;
            if let Some(mut light) = light_opt {
                light.active = 0;
                light.intensity_scale = 0.0;
                light.range_scale = 0.0;
                light.flicker_boost = 0.0;
            }
            if burner.depleted_block_id != block_id {
                pending_world.push_block_edit(coord, burner.depleted_block_id, EDIT_CAUSE_SCRIPT);
            }
            if (burner.flags & FUEL_BURNER_FLAG_DESPAWN_ON_EMPTY) != 0 {
                commands.entity(entity).despawn();
            }
            continue;
        }

        if (burner.flags & FUEL_BURNER_FLAG_DIM_LIGHT) != 0
            && let Some(mut light) = light_opt
            && burner.low_fuel_threshold > 0.0
        {
            if burner.remaining_seconds <= burner.low_fuel_threshold {
                let ratio = (burner.remaining_seconds / burner.low_fuel_threshold).clamp(0.15, 1.0);
                light.intensity_scale = ratio;
                light.range_scale = 0.5 + 0.5 * ratio;
                light.flicker_boost = (1.0 - ratio) * 0.35;
                light.active = 1;
            } else {
                light.intensity_scale = 1.0;
                light.range_scale = 1.0;
                light.flicker_boost = 0.0;
                light.active = 1;
            }
        }
    }
}

pub(crate) fn light_animator_system(
    clock: Res<SimulationClock>,
    world_clock: Option<Res<WorldClock>>,
    mut query: Query<(
        &VoxelPosition,
        &LightAnimator,
        &mut DynamicVoxelLight,
        Option<&FuelBurner>,
    )>,
) {
    let _zone = vox_tracy::zone_span("light_animator_tick");
    let time_seconds = clock.tick as f32 / TICKS_PER_SECOND;
    let day_fraction = world_clock
        .as_deref()
        .copied()
        .unwrap_or_default()
        .day_fraction(clock.tick);
    for (&VoxelPosition(coord), animator, mut light, burner_opt) in &mut query {
        if light.active == 0 {
            continue;
        }
        let fuel_scale = burner_opt.map_or(1.0, |burner| {
            if (burner.flags & FUEL_BURNER_FLAG_DIM_LIGHT) != 0
                && burner.low_fuel_threshold > 0.0
                && burner.remaining_seconds <= burner.low_fuel_threshold
            {
                (burner.remaining_seconds / burner.low_fuel_threshold).clamp(0.15, 1.0)
            } else {
                1.0
            }
        });
        let phase = if animator.phase_offset != 0.0 {
            animator.phase_offset
        } else {
            ((hash_coord(coord) & 0xFFFF) as f32) * (TAU / 65536.0)
        };
        let mod_factor = match animator.profile {
            LIGHT_ANIM_STEADY => 1.0,
            LIGHT_ANIM_FLICKER => {
                let hz = animator.frequency_hz.max(0.5);
                let wave = (time_seconds * hz * TAU + phase).sin() * 0.65
                    + (time_seconds * hz * 2.31 * TAU + phase * 1.7).sin() * 0.35;
                (1.0 + wave * animator.amplitude.clamp(0.0, 0.8)).max(0.1)
            }
            LIGHT_ANIM_PULSE => {
                let hz = animator.frequency_hz.max(0.1);
                let wave = (time_seconds * hz * TAU + phase).sin();
                (1.0 + wave * animator.amplitude.clamp(0.0, 0.9)).max(0.05)
            }
            LIGHT_ANIM_STROBE => {
                let hz = animator.frequency_hz.max(0.5);
                let duty = (time_seconds * hz + phase / TAU).fract();
                if duty < 0.5 {
                    1.0
                } else {
                    (1.0 - animator.amplitude.clamp(0.0, 1.0)).max(0.0)
                }
            }
            LIGHT_ANIM_DAY_NIGHT => {
                let sun_angle = (day_fraction - 0.25) * TAU;
                let cycle = (sun_angle + phase).sin();
                let night_factor = (0.5 - 0.5 * cycle).clamp(0.0, 1.0);
                (1.0 - animator.amplitude.clamp(0.0, 1.0)) + animator.amplitude.clamp(0.0, 1.0) * night_factor
            }
            _ => 1.0,
        };
        light.intensity_scale = (animator.base_intensity * fuel_scale * mod_factor).max(0.0);
        light.range_scale = (animator.base_range * (0.5 + 0.5 * fuel_scale)).max(0.0);
    }
}

fn hash_coord(coord: [i32; 3]) -> u32 {
    let mut state = (coord[0] as u32).wrapping_mul(0x9E37_79B1);
    state ^= (coord[1] as u32).wrapping_mul(0x85EB_CA77);
    state ^= (coord[2] as u32).wrapping_mul(0xC2B2_AE3D);
    state ^ (state >> 16)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use bevy_ecs::prelude::Schedule;
    use parking_lot::RwLock;

    use super::*;
    use crate::voxel_mirror::MirrorManager;
    use crate::world_conditions::{CompiledBlockRules, WorldCondition};

    #[test]
    fn breaking_soil_queues_support_collapse_for_plant_above() {
        let mut world = World::new();
        world.insert_resource(PendingWorldCommands::default());
        world.insert_resource(NeighborCascadeTracker::default());

        let solid_table = [false, true, false];
        let mirror = Arc::new(RwLock::new(MirrorManager::new(4, 2)));
        {
            let mut guard = mirror.write();
            let idx = guard.acquire_page([0, 0, 0]).unwrap();
            guard.fill_empty(idx, &solid_table);
            guard.journal_apply([0, 0, 0], [5, 5, 5], 0, &solid_table);
            guard.journal_apply([0, 0, 0], [5, 6, 5], 2, &solid_table);
        }
        world.insert_resource(MirrorHandle(mirror));

        let soil_hash = vox_mod_abi::fnv1a_64_hash(b"soil");
        let mut block_tags = HashMap::new();
        block_tags.insert(soil_hash, vec![1]);
        world.insert_resource(BlockTagLookup(Arc::new(block_tags)));

        let mut catalog = WorldConditionCatalog::default();
        let cond_id = catalog.register_condition(WorldCondition::BlockAtOffset {
            offset: [0, -1, 0],
            block_id: None,
            tag_hash: Some(soil_hash),
        });
        catalog.set_block_rules(
            2,
            CompiledBlockRules {
                support_condition_id: Some(cond_id),
                support_lost_action: SupportLostAction::Break,
                ..Default::default()
            },
        );
        world.insert_resource(catalog);

        evaluate_neighbor_support_collapse(&mut world, [5, 5, 5], vox_mod_abi::EDIT_CAUSE_PLAYER);
        let pending = world.resource::<PendingWorldCommands>();
        assert_eq!(pending.block_edit_requests, vec![([5, 6, 5], 0)]);
        assert_eq!(
            pending.block_edit_causes.get(&[5, 6, 5]).copied(),
            Some(vox_mod_abi::EDIT_CAUSE_SUPPORT_COLLAPSE)
        );
    }

    #[test]
    fn fuel_burner_dims_catches_up_and_replaces_block_on_depletion() {
        let mut world = World::new();
        world.insert_resource(SimulationClock {
            tick: 600,
            ..Default::default()
        });
        world.insert_resource(PendingWorldCommands::default());

        let torch = world
            .spawn((
                VoxelPosition([1, 2, 3]),
                VoxelBlockId(10),
                LastSimulatedTick(0),
                FuelBurner {
                    remaining_seconds: 15.0,
                    max_seconds: 20.0,
                    low_fuel_threshold: 10.0,
                    depleted_block_id: 11,
                    burn_rate: 1.0,
                    flags: FUEL_BURNER_FLAG_ACTIVE
                        | FUEL_BURNER_FLAG_DESPAWN_ON_EMPTY
                        | FUEL_BURNER_FLAG_DIM_LIGHT,
                },
                DynamicVoxelLight {
                    intensity_scale: 1.0,
                    range_scale: 1.0,
                    flicker_boost: 0.0,
                    active: 1,
                },
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(fuel_burner_tick_system);
        schedule.run(&mut world);

        let burner = world.get::<FuelBurner>(torch).unwrap();
        assert!((burner.remaining_seconds - 5.0).abs() < 1e-4);
        let light = world.get::<DynamicVoxelLight>(torch).unwrap();
        assert!((light.intensity_scale - 0.5).abs() < 1e-4);
        assert!(light.flicker_boost > 0.1);

        world.resource_mut::<SimulationClock>().tick = 1200;
        schedule.run(&mut world);
        assert!(world.get_entity(torch).is_err());
        assert_eq!(
            world.resource::<PendingWorldCommands>().block_edit_requests,
            vec![([1, 2, 3], 11)]
        );
    }

    #[test]
    fn light_animator_updates_all_profiles() {
        let mut world = World::new();
        world.insert_resource(SimulationClock {
            tick: 15,
            ..Default::default()
        });
        let profiles = [
            LIGHT_ANIM_STEADY,
            LIGHT_ANIM_FLICKER,
            LIGHT_ANIM_PULSE,
            LIGHT_ANIM_STROBE,
            LIGHT_ANIM_DAY_NIGHT,
        ];
        let mut entities = Vec::new();
        for (idx, profile) in profiles.iter().enumerate() {
            entities.push(
                world
                    .spawn((
                        VoxelPosition([idx as i32, 0, 0]),
                        LightAnimator {
                            profile: *profile,
                            reserved: [0; 3],
                            base_intensity: 1.0,
                            base_range: 1.0,
                            amplitude: 0.4,
                            frequency_hz: 2.0,
                            phase_offset: 0.5,
                        },
                        DynamicVoxelLight {
                            intensity_scale: 0.0,
                            range_scale: 0.0,
                            flicker_boost: 0.0,
                            active: 1,
                        },
                    ))
                    .id(),
            );
        }

        let mut schedule = Schedule::default();
        schedule.add_systems(light_animator_system);
        schedule.run(&mut world);

        assert!((world.get::<DynamicVoxelLight>(entities[0]).unwrap().intensity_scale - 1.0).abs() < 1e-5);
        for entity in entities {
            assert!(world.get::<DynamicVoxelLight>(entity).unwrap().intensity_scale > 0.0);
        }
    }

    #[test]
    fn time_of_day_light_animator_tracks_world_clock() {
        let mut world = World::new();
        world.insert_resource(SimulationClock {
            tick: 0,
            ..Default::default()
        });
        world.insert_resource(WorldClock::from_settings(20, Some(0.0), None, false));
        let lamp = world
            .spawn((
                VoxelPosition([0, 0, 0]),
                LightAnimator {
                    profile: LIGHT_ANIM_DAY_NIGHT,
                    reserved: [0; 3],
                    base_intensity: 1.0,
                    base_range: 1.0,
                    amplitude: 1.0,
                    frequency_hz: 1.0,
                    phase_offset: 0.0,
                },
                DynamicVoxelLight {
                    intensity_scale: 0.0,
                    range_scale: 1.0,
                    flicker_boost: 0.0,
                    active: 1,
                },
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(light_animator_system);
        schedule.run(&mut world);
        let midnight_intensity = world.get::<DynamicVoxelLight>(lamp).unwrap().intensity_scale;

        world.resource_mut::<WorldClock>().fixed_fraction = Some(0.5);
        schedule.run(&mut world);
        let noon_intensity = world.get::<DynamicVoxelLight>(lamp).unwrap().intensity_scale;

        assert!(midnight_intensity > 0.9, "midnight={midnight_intensity}");
        assert!(noon_intensity < 0.1, "noon={noon_intensity}");
    }
}
