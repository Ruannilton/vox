use bevy_ecs::prelude::{Entity, Query, Res, Without};
use glam::Vec3;
use vox_mod_abi::{
    AQUATIC_FLAG_AMPHIBIOUS, AQUATIC_FLAG_IN_WATER, AQUATIC_FLAG_STRANDED,
    MOB_LOCOMOTION_MODE_AMPHIBIOUS, MOB_LOCOMOTION_MODE_AQUATIC, MOB_LOCOMOTION_MODE_GROUND,
};

use crate::ecs::{FluidHandle, Transform};
use crate::growth_clock::hash_mix;
use crate::mob::{
    MOB_ACTION_CHASE, MOB_ACTION_FLEE, MOB_ACTION_IDLE, MOB_ACTION_SLEEP, MOB_ACTION_WANDER,
    MobBrainState, MobLocomotion, MobVitals, is_swimmable,
};
use crate::mob_aerial::compute_3d_whisker_avoidance;
use crate::mob_components::{MobAquaticLocomotion, MobLifecycle};
use crate::mob_lifecycle::{MobActionMemory, MobDying, damage_mob};
use crate::mob_nav::{LocalNavWindow, clearance_height_from_half_extents};
use crate::tick_schedule::{SimulationClock, TICKS_PER_SECOND};
use crate::voxel_fluid_worker::FluidBridge;
use crate::voxel_mirror::MirrorManager;
use crate::wasm_ecs_runtime::MirrorHandle;

const FAST_STEP_SECONDS: f32 = 3.0 / TICKS_PER_SECOND;
const ENTER_WATER_SUBMERSION: f32 = 0.5;
const LEAVE_WATER_SUBMERSION: f32 = 0.25;
const COLUMN_SCAN_RANGE: i32 = 16;
const BOTTOM_CLEARANCE: f32 = 0.25;
const SURFACE_CLEARANCE: f32 = 0.1;
const VERTICAL_RESPONSE: f32 = 1.6;
const DEPTH_VARIATION_RADIANS_PER_TICK: f32 = 0.004;
const WANDER_RADIANS_PER_TICK: f32 = 0.008;
const WANDER_SPEED_FACTOR: f32 = 0.55;
const WATER_FLOW_FACTOR: f32 = 0.35;
const HEADING_ATTEMPTS: i32 = 8;
const STRANDED_AFTER_SECONDS: f32 = 1.0;
const STRANDED_DAMAGE_PER_SECOND: f32 = 0.1;
const FLOP_PERIOD_TICKS: u64 = 42;
const FLOP_SPEED: f32 = 1.2;
const SHORE_SEARCH_PERIOD_TICKS: u64 = 60;
const SHORE_SEARCH_RADIUS_XZ: i32 = 12;
const SHORE_SEARCH_RADIUS_Y: i32 = 5;
const SHORE_JUMP_DISTANCE: f32 = 1.4;
const SHORE_SWIM_SPEED: f32 = 2.4;
const FLOATING_SUBMERSION: f32 = 0.3;
const AMPHIBIAN_PREFERENCE_PERIOD_TICKS: u64 = 60 * 45;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BodyWater {
    pub(crate) submersion: f32,
    pub(crate) flow_xz: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct WaterColumn {
    surface_y: f32,
    bottom_y: f32,
}

impl WaterColumn {
    fn height(&self) -> f32 {
        (self.surface_y - self.bottom_y).max(0.0)
    }
}

pub(crate) fn sample_body_water(
    fluid: &FluidBridge,
    position: Vec3,
    half_extents: Vec3,
) -> BodyWater {
    let body_bottom = position.y - half_extents.y;
    let body_top = position.y + half_extents.y;
    let world_x = position.x.floor() as i32;
    let world_z = position.z.floor() as i32;
    let mut body_water = BodyWater::default();
    let mut submerged_height = 0.0;
    for world_y in body_bottom.floor() as i32..=body_top.floor() as i32 {
        let sample = fluid.sample_at([world_x, world_y, world_z]);
        if sample.fluid_id == 0 || sample.mass == 0 {
            continue;
        }
        let water_top = world_y as f32 + sample.fill_fraction;
        let overlap = water_top.min(body_top) - (world_y as f32).max(body_bottom);
        if overlap <= 0.0 {
            continue;
        }
        if submerged_height == 0.0 {
            body_water.flow_xz = sample.flow_xz;
        }
        submerged_height += overlap;
    }
    body_water.submersion = (submerged_height / (half_extents.y * 2.0).max(1e-3)).clamp(0.0, 1.0);
    body_water
}

type AquaticMobQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Transform,
        &'static MobBrainState,
        &'static mut MobLocomotion,
        &'static mut MobAquaticLocomotion,
        &'static mut MobVitals,
        Option<&'static mut MobLifecycle>,
        &'static mut MobActionMemory,
    ),
    Without<MobDying>,
>;

pub(crate) fn mob_aquatic_locomotion_system(
    clock: Res<SimulationClock>,
    mirror_handle: Option<Res<MirrorHandle>>,
    fluid_handle: Option<Res<FluidHandle>>,
    mut query: AquaticMobQuery<'_, '_>,
) {
    let _zone = vox_tracy::zone_span("mob_aquatic_locomotion");
    let (Some(mirror_handle), Some(fluid_handle)) = (mirror_handle, fluid_handle) else {
        return;
    };
    let mirror = mirror_handle.0.read();
    let fluid = fluid_handle.0.as_ref();
    for (
        entity,
        transform,
        brain,
        mut locomotion,
        mut aquatic,
        mut vitals,
        lifecycle,
        mut memory,
    ) in &mut query
    {
        let position = transform.position;
        if locomotion.frozen != 0 || !fluid.is_water_known(voxel_of(position)) {
            locomotion.velocity = [0.0; 3];
            continue;
        }
        let body_water =
            sample_body_water(fluid, position, Vec3::from_array(locomotion.half_extents));
        let was_in_water = aquatic.aquatic_flags & AQUATIC_FLAG_IN_WATER != 0;
        let is_in_water = body_water.submersion
            >= if was_in_water {
                LEAVE_WATER_SUBMERSION
            } else {
                ENTER_WATER_SUBMERSION
            };
        let is_amphibious = aquatic.aquatic_flags & AQUATIC_FLAG_AMPHIBIOUS != 0;
        let is_relaxed = matches!(brain.active_action, MOB_ACTION_IDLE | MOB_ACTION_WANDER);
        let prefers_land = is_amphibious
            && (clock.tick / AMPHIBIAN_PREFERENCE_PERIOD_TICKS + entity.to_bits()) % 2 == 0;
        if !is_in_water {
            aquatic.aquatic_flags &= !AQUATIC_FLAG_IN_WATER;
            locomotion.locomotion_mode = MOB_LOCOMOTION_MODE_AMPHIBIOUS;
            if is_amphibious {
                if is_relaxed && !prefers_land {
                    move_toward_water(
                        &mirror, fluid, entity, clock.tick, position, &mut locomotion, &mut memory,
                    );
                }
                continue;
            }
            aquatic.out_of_water_seconds += FAST_STEP_SECONDS;
            if aquatic.out_of_water_seconds >= STRANDED_AFTER_SECONDS {
                aquatic.aquatic_flags |= AQUATIC_FLAG_STRANDED;
            }
            move_toward_water(
                &mirror, fluid, entity, clock.tick, position, &mut locomotion, &mut memory,
            );
            if (clock.tick + entity.to_bits()) % FLOP_PERIOD_TICKS < 3 {
                locomotion.jump_requested = 1;
            }
            if aquatic.out_of_water_seconds > aquatic.max_out_of_water_seconds {
                damage_mob(
                    &mut vitals,
                    lifecycle.map(|lifecycle| lifecycle.into_inner()),
                    STRANDED_DAMAGE_PER_SECOND * FAST_STEP_SECONDS,
                    vox_mod_abi::MOB_DEATH_CAUSE_STRANDED,
                    0,
                );
            }
            continue;
        }

        aquatic.aquatic_flags |= AQUATIC_FLAG_IN_WATER;
        aquatic.aquatic_flags &= !AQUATIC_FLAG_STRANDED;
        aquatic.out_of_water_seconds = 0.0;
        if is_relaxed
            && prefers_land
            && let Some(shore) =
                shore_target(&mirror, fluid, entity, clock.tick, position, &locomotion, &mut memory)
        {
            locomotion.locomotion_mode = MOB_LOCOMOTION_MODE_AMPHIBIOUS;
            swim_to_shore(position, shore, &mut locomotion);
            continue;
        }
        locomotion.locomotion_mode = MOB_LOCOMOTION_MODE_AQUATIC;
        let desired = swim_velocity(
            &mirror, fluid, entity, clock.tick, position, brain, &locomotion, &mut aquatic, &memory,
        ) + Vec3::new(body_water.flow_xz[0], 0.0, body_water.flow_xz[1]) * WATER_FLOW_FACTOR;
        let velocity = keep_inside_water(
            fluid,
            position,
            Vec3::from_array(locomotion.half_extents),
            desired,
        );
        locomotion.velocity = velocity.to_array();
        if velocity.x * velocity.x + velocity.z * velocity.z > 1e-2 {
            locomotion.yaw_radians = velocity.x.atan2(velocity.z);
        }
    }
}

type ShoreSeekMobQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Transform,
        &'static MobBrainState,
        &'static mut MobLocomotion,
        &'static mut MobActionMemory,
    ),
    (Without<MobDying>, Without<MobAquaticLocomotion>),
>;

pub(crate) fn mob_shore_seek_system(
    clock: Res<SimulationClock>,
    mirror_handle: Option<Res<MirrorHandle>>,
    fluid_handle: Option<Res<FluidHandle>>,
    mut query: ShoreSeekMobQuery<'_, '_>,
) {
    let _zone = vox_tracy::zone_span("mob_shore_seek");
    let (Some(mirror_handle), Some(fluid_handle)) = (mirror_handle, fluid_handle) else {
        return;
    };
    let mirror = mirror_handle.0.read();
    let fluid = fluid_handle.0.as_ref();
    for (entity, transform, brain, mut locomotion, mut memory) in &mut query {
        if locomotion.frozen != 0 || locomotion.locomotion_mode != MOB_LOCOMOTION_MODE_GROUND {
            continue;
        }
        let position = transform.position;
        let half_extents = Vec3::from_array(locomotion.half_extents);
        let body_water = sample_body_water(fluid, position, half_extents);
        if body_water.submersion < FLOATING_SUBMERSION || locomotion.grounded != 0 {
            continue;
        }
        let has_no_direction = locomotion.desired_velocity_xz == [0.0, 0.0];
        let is_relaxed = matches!(
            brain.active_action,
            MOB_ACTION_IDLE | MOB_ACTION_WANDER | MOB_ACTION_SLEEP
        );
        if (is_relaxed || has_no_direction)
            && let Some(shore) =
                shore_target(&mirror, fluid, entity, clock.tick, position, &locomotion, &mut memory)
        {
            swim_to_shore(position, shore, &mut locomotion);
        } else if is_ledge_ahead(&mirror, position, half_extents, &locomotion) {
            locomotion.jump_requested = 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn swim_velocity(
    mirror: &MirrorManager,
    fluid: &FluidBridge,
    entity: Entity,
    tick: u64,
    position: Vec3,
    brain: &MobBrainState,
    locomotion: &MobLocomotion,
    aquatic: &mut MobAquaticLocomotion,
    memory: &MobActionMemory,
) -> Vec3 {
    let phase = (entity.to_bits() & 0xFF) as f32 * 0.37;
    let is_fleeing = brain.active_action == MOB_ACTION_FLEE;
    let desired = Vec3::new(
        locomotion.desired_velocity_xz[0],
        0.0,
        locomotion.desired_velocity_xz[1],
    );
    let speed = if is_fleeing {
        aquatic.flee_speed
    } else if brain.active_action == MOB_ACTION_CHASE && memory.move_speed > 0.0 {
        memory.move_speed
    } else {
        aquatic.swim_speed
    };
    let mut horizontal = if desired.length_squared() > 1e-4 {
        desired.normalize() * speed
    } else if brain.active_action == MOB_ACTION_WANDER {
        let angle = tick as f32 * WANDER_RADIANS_PER_TICK + phase;
        Vec3::new(angle.cos(), 0.0, angle.sin()) * speed * WANDER_SPEED_FACTOR
    } else {
        Vec3::ZERO
    };
    if memory.steer_target.is_none() && horizontal.length_squared() > 1e-4 {
        horizontal = heading_inside_water(
            fluid,
            position,
            horizontal,
            aquatic.obstacle_avoid_radius.max(1.0),
        );
    }

    let column = water_column(mirror, fluid, position);
    let middle_depth = 0.5 * (aquatic.min_depth + aquatic.max_depth.min(column.height()));
    let depth_span = 0.4 * (aquatic.max_depth.min(column.height()) - aquatic.min_depth).max(0.0);
    let variation = (tick as f32 * DEPTH_VARIATION_RADIANS_PER_TICK + phase).sin();
    let half_height = locomotion.half_extents[1];
    let lowest_y = column.bottom_y + half_height + BOTTOM_CLEARANCE;
    let highest_y = (column.surface_y - half_height - SURFACE_CLEARANCE).max(lowest_y);
    let desired_y = memory
        .steer_target
        .map_or(
            column.surface_y - (middle_depth + variation * depth_span),
            |target| target.y,
        )
        .clamp(lowest_y, highest_y);
    aquatic.target_depth = column.surface_y - desired_y;
    let vertical = ((desired_y - position.y) * VERTICAL_RESPONSE)
        .clamp(-aquatic.vertical_speed, aquatic.vertical_speed);
    let velocity = Vec3::new(horizontal.x, vertical, horizontal.z);
    let avoidance = compute_3d_whisker_avoidance(
        mirror,
        position,
        velocity,
        aquatic.obstacle_avoid_radius.clamp(0.75, 6.0),
    );
    let steered = velocity + avoidance * speed;
    let steered_horizontal = Vec3::new(steered.x, 0.0, steered.z).clamp_length_max(speed);
    Vec3::new(
        steered_horizontal.x,
        steered
            .y
            .clamp(-aquatic.vertical_speed, aquatic.vertical_speed),
        steered_horizontal.z,
    )
}

fn heading_inside_water(
    fluid: &FluidBridge,
    position: Vec3,
    horizontal: Vec3,
    probe_distance: f32,
) -> Vec3 {
    let speed = horizontal.length();
    let base_angle = horizontal.z.atan2(horizontal.x);
    let step = std::f32::consts::TAU / (HEADING_ATTEMPTS * 2) as f32;
    (0..=HEADING_ATTEMPTS)
        .flat_map(|attempt| [attempt, -attempt])
        .map(|attempt| {
            let angle = base_angle + attempt as f32 * step;
            Vec3::new(angle.cos(), 0.0, angle.sin())
        })
        .find(|direction| is_water_at(fluid, position + *direction * probe_distance))
        .map_or(Vec3::ZERO, |direction| direction * speed)
}

fn keep_inside_water(
    fluid: &FluidBridge,
    position: Vec3,
    half_extents: Vec3,
    desired: Vec3,
) -> Vec3 {
    let mut velocity = desired;
    for axis in 0..3 {
        if velocity[axis] == 0.0 {
            continue;
        }
        let mut probe = position;
        let margin = if axis == 1 { half_extents.y * 0.5 } else { half_extents[axis] };
        probe[axis] += velocity[axis] * FAST_STEP_SECONDS + margin * velocity[axis].signum();
        if !is_water_at(fluid, probe) {
            velocity[axis] = 0.0;
        }
    }
    if is_water_at(fluid, position + velocity * FAST_STEP_SECONDS) {
        velocity
    } else {
        Vec3::ZERO
    }
}

fn water_column(mirror: &MirrorManager, fluid: &FluidBridge, position: Vec3) -> WaterColumn {
    let [world_x, world_y, world_z] = voxel_of(position);
    let mut surface_y = world_y as f32 + 1.0;
    for offset in 0..COLUMN_SCAN_RANGE {
        let sample = fluid.sample_at([world_x, world_y + offset, world_z]);
        if sample.fluid_id == 0 || sample.mass == 0 {
            break;
        }
        surface_y = (world_y + offset) as f32 + sample.fill_fraction;
    }
    let bottom_y = (1..COLUMN_SCAN_RANGE)
        .map(|offset| world_y - offset)
        .find(|&floor_y| {
            mirror
                .voxel_get([world_x, floor_y, world_z])
                .is_none_or(|sample| sample.solid)
                || !is_swimmable(&fluid.sample_at([world_x, floor_y, world_z]))
        })
        .map_or((world_y - COLUMN_SCAN_RANGE) as f32, |floor_y| {
            floor_y as f32 + 1.0
        });
    WaterColumn {
        surface_y,
        bottom_y,
    }
}

fn shore_target(
    mirror: &MirrorManager,
    fluid: &FluidBridge,
    entity: Entity,
    tick: u64,
    position: Vec3,
    locomotion: &MobLocomotion,
    memory: &mut MobActionMemory,
) -> Option<[i32; 3]> {
    if tick >= memory.next_shore_search_tick {
        memory.next_shore_search_tick = next_search_tick(entity, tick);
        let window = search_window(mirror, fluid, position);
        memory.shore_target = window
            .find_nearest_shore(
                voxel_of(position),
                clearance_height_from_half_extents(locomotion.half_extents[1]),
            )
            .map(|spot| spot.standing_voxel);
    }
    memory.shore_target
}

fn move_toward_water(
    mirror: &MirrorManager,
    fluid: &FluidBridge,
    entity: Entity,
    tick: u64,
    position: Vec3,
    locomotion: &mut MobLocomotion,
    memory: &mut MobActionMemory,
) {
    if tick >= memory.next_shore_search_tick {
        memory.next_shore_search_tick = next_search_tick(entity, tick);
        memory.shore_target =
            search_window(mirror, fluid, position).find_nearest_water(voxel_of(position));
    }
    let Some(water_voxel) = memory.shore_target else {
        return;
    };
    let offset = voxel_center(water_voxel) - position;
    let direction = Vec3::new(offset.x, 0.0, offset.z).normalize_or_zero();
    locomotion.desired_velocity_xz = [direction.x * FLOP_SPEED, direction.z * FLOP_SPEED];
    if direction != Vec3::ZERO {
        locomotion.yaw_radians = direction.x.atan2(direction.z);
    }
}

fn swim_to_shore(position: Vec3, shore_voxel: [i32; 3], locomotion: &mut MobLocomotion) {
    let offset = voxel_center(shore_voxel) - position;
    let horizontal = Vec3::new(offset.x, 0.0, offset.z);
    let direction = horizontal.normalize_or_zero();
    locomotion.desired_velocity_xz = [direction.x * SHORE_SWIM_SPEED, direction.z * SHORE_SWIM_SPEED];
    if direction != Vec3::ZERO {
        locomotion.yaw_radians = direction.x.atan2(direction.z);
    }
    if horizontal.length() <= SHORE_JUMP_DISTANCE {
        locomotion.jump_requested = 1;
    }
}

fn is_ledge_ahead(
    mirror: &MirrorManager,
    position: Vec3,
    half_extents: Vec3,
    locomotion: &MobLocomotion,
) -> bool {
    let direction = Vec3::new(
        locomotion.desired_velocity_xz[0],
        0.0,
        locomotion.desired_velocity_xz[1],
    )
    .normalize_or_zero();
    if direction == Vec3::ZERO {
        return false;
    }
    let ahead = position + direction * (half_extents.x + 0.4);
    let ledge = voxel_of(ahead);
    let is_open = |voxel| mirror.voxel_get(voxel).is_some_and(|sample| !sample.solid);
    !is_open(ledge) && is_open([ledge[0], ledge[1] + 1, ledge[2]])
}

fn search_window(mirror: &MirrorManager, fluid: &FluidBridge, position: Vec3) -> LocalNavWindow {
    LocalNavWindow::capture_with_fluid(
        mirror,
        Some(fluid),
        voxel_of(position),
        SHORE_SEARCH_RADIUS_XZ,
        SHORE_SEARCH_RADIUS_Y,
    )
}

fn next_search_tick(entity: Entity, tick: u64) -> u64 {
    tick + SHORE_SEARCH_PERIOD_TICKS + hash_mix(entity.to_bits(), tick) % 15
}

fn is_water_at(fluid: &FluidBridge, position: Vec3) -> bool {
    is_swimmable(&fluid.sample_at(voxel_of(position)))
}

fn voxel_of(position: Vec3) -> [i32; 3] {
    position.floor().as_ivec3().to_array()
}

fn voxel_center(voxel: [i32; 3]) -> Vec3 {
    Vec3::from_array(voxel.map(|axis| axis as f32 + 0.5))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bevy_ecs::prelude::{Schedule, World};
    use parking_lot::RwLock;

    use super::*;
    use crate::voxel_mirror::MirrorPageState;

    const WATER_SURFACE_Y: u16 = 10;

    fn water_world() -> World {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        let mut mirror = MirrorManager::new(4, 2);
        let page_index = mirror.acquire_page([0, 0, 0]).unwrap();
        mirror.pool[page_index].state = MirrorPageState::Materialized;
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));
        let fluid = FluidBridge::new();
        fluid.publish_uniform_water(WATER_SURFACE_Y);
        world.insert_resource(FluidHandle(Arc::new(fluid)));
        world
    }

    fn spawn_fish(world: &mut World, position: Vec3) -> Entity {
        world
            .spawn((
                Transform {
                    position,
                    ..Default::default()
                },
                MobBrainState {
                    active_action: MOB_ACTION_WANDER,
                    ..Default::default()
                },
                MobLocomotion {
                    half_extents: [0.25, 0.2, 0.25],
                    ..Default::default()
                },
                MobAquaticLocomotion::default(),
                MobVitals::default(),
                MobLifecycle::default(),
                MobActionMemory::default(),
            ))
            .id()
    }

    #[test]
    fn body_water_measures_the_submerged_part() {
        let fluid = FluidBridge::new();
        fluid.publish_uniform_water(WATER_SURFACE_Y);
        let half_extents = Vec3::splat(0.5);
        let inside = sample_body_water(&fluid, Vec3::new(4.5, 5.5, 4.5), half_extents);
        let above = sample_body_water(&fluid, Vec3::new(4.5, 20.0, 4.5), half_extents);
        assert_eq!(inside.submersion, 1.0);
        assert_eq!(above.submersion, 0.0);
    }

    #[test]
    fn swimming_fish_never_aims_out_of_the_water() {
        let mut world = water_world();
        let fish = spawn_fish(&mut world, Vec3::new(8.5, 6.0, 8.5));
        let mut schedule = Schedule::default();
        schedule.add_systems(mob_aquatic_locomotion_system);
        for _ in 0..600 {
            world.resource_mut::<SimulationClock>().tick += 3;
            schedule.run(&mut world);
            let velocity = Vec3::from_array(world.get::<MobLocomotion>(fish).unwrap().velocity);
            let mut transform = world.get_mut::<Transform>(fish).unwrap();
            transform.position += velocity * FAST_STEP_SECONDS;
            assert!(transform.position.y < f32::from(WATER_SURFACE_Y) + 1.0);
        }
        let locomotion = world.get::<MobLocomotion>(fish).unwrap();
        assert_eq!(locomotion.locomotion_mode, MOB_LOCOMOTION_MODE_AQUATIC);
        assert_eq!(world.get::<MobVitals>(fish).unwrap().health, 1.0);
    }

    #[test]
    fn stranded_fish_falls_flops_and_dies_after_the_limit() {
        let mut world = water_world();
        let fish = spawn_fish(&mut world, Vec3::new(8.5, 25.0, 8.5));
        let mut schedule = Schedule::default();
        schedule.add_systems(mob_aquatic_locomotion_system);
        for _ in 0..200 {
            schedule.run(&mut world);
        }
        assert_eq!(world.get::<MobVitals>(fish).unwrap().health, 1.0);
        assert_eq!(
            world.get::<MobLocomotion>(fish).unwrap().locomotion_mode,
            MOB_LOCOMOTION_MODE_AMPHIBIOUS
        );
        for _ in 0..300 {
            schedule.run(&mut world);
        }
        assert_eq!(world.get::<MobVitals>(fish).unwrap().health, 0.0);
        assert_eq!(
            world.get::<MobLifecycle>(fish).unwrap().damage_cause,
            vox_mod_abi::MOB_DEATH_CAUSE_STRANDED
        );
    }
}
