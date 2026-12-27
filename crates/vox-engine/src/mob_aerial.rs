use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use bevy_ecs::prelude::{Entity, Query, Res, Without};
use glam::Vec3;
use vox_mod_abi::{
    AERIAL_FLAG_ALLOW_PERCH, AERIAL_FLAG_HOVER_IDLE, AERIAL_FLAG_IS_PERCHED,
    MOB_LOCOMOTION_MODE_AERIAL, THREAT_KIND_NONE,
};

use crate::ecs::Transform;
use crate::mob::{
    MOB_ACTION_FLEE, MOB_ACTION_IDLE, MobAerialLocomotion, MobBrainState, MobLocomotion,
    MobPerception,
};
use crate::mob_lifecycle::{MobActionMemory, MobDying};
use crate::tick_schedule::SimulationClock;
use crate::voxel_mirror::MirrorManager;
use crate::wasm_ecs_runtime::{BlockTagLookup, MirrorHandle};

const AERIAL_CARDINAL_3D: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];
const MAX_GROUND_SCAN_DEPTH: i32 = 32;
const FIXED_FAST_DELTA_SECONDS: f32 = 3.0 / 60.0;
const PERCH_DURATION_SECONDS: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AerialHeapEntry {
    f_score: i32,
    coord: [i32; 3],
}

impl Ord for AerialHeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f_score.cmp(&self.f_score)
    }
}

impl PartialOrd for AerialHeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub fn find_aerial_path_3d(
    mirror: &MirrorManager,
    start: [i32; 3],
    goal: [i32; 3],
    max_expansions: usize,
) -> Option<Vec<[i32; 3]>> {
    find_volumetric_path(start, goal, max_expansions, |voxel| {
        mirror.voxel_get(voxel).is_some_and(|sample| !sample.solid)
    })
}

pub(crate) fn find_volumetric_path(
    start: [i32; 3],
    goal: [i32; 3],
    max_expansions: usize,
    is_free: impl Fn([i32; 3]) -> bool,
) -> Option<Vec<[i32; 3]>> {
    if start == goal {
        return Some(vec![goal]);
    }
    let mut open = BinaryHeap::new();
    let mut came_from: HashMap<[i32; 3], [i32; 3]> = HashMap::new();
    let mut g_score: HashMap<[i32; 3], i32> = HashMap::new();
    g_score.insert(start, 0);
    open.push(AerialHeapEntry {
        f_score: manhattan_3d(start, goal),
        coord: start,
    });

    let mut expansions = 0usize;
    while let Some(current) = open.pop() {
        if current.coord == goal {
            let mut path = vec![current.coord];
            let mut cursor = current.coord;
            while let Some(&prev) = came_from.get(&cursor) {
                cursor = prev;
                path.push(cursor);
            }
            path.reverse();
            return Some(path);
        }
        if expansions >= max_expansions {
            return None;
        }
        expansions += 1;

        let current_g = *g_score.get(&current.coord).unwrap_or(&(i32::MAX / 4));
        for dir in AERIAL_CARDINAL_3D {
            let neighbor = [
                current.coord[0] + dir[0],
                current.coord[1] + dir[1],
                current.coord[2] + dir[2],
            ];
            if !is_free(neighbor) {
                continue;
            }
            let tentative_g = current_g + 1;
            if tentative_g < *g_score.get(&neighbor).unwrap_or(&(i32::MAX / 4)) {
                came_from.insert(neighbor, current.coord);
                g_score.insert(neighbor, tentative_g);
                open.push(AerialHeapEntry {
                    f_score: tentative_g + manhattan_3d(neighbor, goal),
                    coord: neighbor,
                });
            }
        }
    }
    None
}

pub(crate) fn mob_aerial_locomotion_system(
    clock: Res<SimulationClock>,
    mirror_handle: Option<Res<MirrorHandle>>,
    block_tags: Option<Res<BlockTagLookup>>,
    mut query: Query<
        (
            Entity,
            &Transform,
            &MobBrainState,
            &mut MobLocomotion,
            &mut MobAerialLocomotion,
            Option<&MobPerception>,
            Option<&MobActionMemory>,
        ),
        Without<MobDying>,
    >,
) {
    let _zone = vox_tracy::zone_span("mob_aerial_locomotion");
    let Some(mirror_handle) = mirror_handle else {
        return;
    };
    let mirror = mirror_handle.0.read();

    for (entity, transform, brain, mut locomotion, mut aerial, perception_opt, memory) in
        &mut query
    {
        locomotion.locomotion_mode = MOB_LOCOMOTION_MODE_AERIAL;
        if locomotion.frozen != 0 {
            locomotion.velocity = [0.0, 0.0, 0.0];
            continue;
        }

        let fleeing = brain.active_action == MOB_ACTION_FLEE
            || perception_opt.is_some_and(|p| p.threat_kind != THREAT_KIND_NONE);

        if (aerial.aerial_flags & AERIAL_FLAG_IS_PERCHED) != 0 {
            if fleeing || aerial.perch_timer <= 0.0 {
                aerial.aerial_flags &= !AERIAL_FLAG_IS_PERCHED;
                aerial.perch_timer = 0.0;
            } else {
                aerial.perch_timer = (aerial.perch_timer - FIXED_FAST_DELTA_SECONDS).max(0.0);
                locomotion.velocity = [0.0, 0.0, 0.0];
                locomotion.desired_velocity_xz = [0.0, 0.0];
                continue;
            }
        }

        if !fleeing
            && brain.active_action == MOB_ACTION_IDLE
            && (aerial.aerial_flags & AERIAL_FLAG_ALLOW_PERCH) != 0
            && can_perch_here(&mirror, block_tags.as_deref(), transform.position, &aerial)
        {
            aerial.aerial_flags |= AERIAL_FLAG_IS_PERCHED;
            aerial.perch_timer = PERCH_DURATION_SECONDS;
            locomotion.velocity = [0.0, 0.0, 0.0];
            locomotion.desired_velocity_xz = [0.0, 0.0];
            continue;
        }

        let speed = if fleeing {
            aerial.flee_speed.max(0.5)
        } else {
            aerial.cruise_speed.max(0.5)
        };

        let mut horizontal = Vec3::new(
            locomotion.desired_velocity_xz[0],
            0.0,
            locomotion.desired_velocity_xz[1],
        );
        if horizontal.length_squared() < 1e-4 {
            if brain.active_action == MOB_ACTION_IDLE
                && (aerial.aerial_flags & AERIAL_FLAG_HOVER_IDLE) != 0
            {
                horizontal = Vec3::ZERO;
            } else {
                let phase = (clock.tick as f32 * 0.02) + ((entity.to_bits() & 0xFF) as f32 * 0.17);
                horizontal = Vec3::new(phase.cos() * speed * 0.6, 0.0, phase.sin() * speed * 0.6);
            }
        } else {
            horizontal = horizontal.normalize_or_zero() * speed;
        }

        let ground_y = sample_ground_y(&mirror, transform.position);
        let target_agl = if fleeing {
            aerial.max_agl
        } else {
            0.5 * (aerial.min_agl + aerial.max_agl)
        };
        let desired_y = ground_y + target_agl.clamp(aerial.min_agl, aerial.max_agl.max(aerial.min_agl));
        aerial.target_altitude = desired_y;

        let desired_y = memory
            .and_then(|memory| memory.steer_target)
            .filter(|_| !fleeing)
            .map_or(desired_y, |target| target.y);
        let altitude_error = desired_y - transform.position.y;
        let mut velocity_y =
            (altitude_error * 1.6).clamp(-aerial.vertical_speed, aerial.vertical_speed);
        let mut velocity = Vec3::new(horizontal.x, velocity_y, horizontal.z);

        let avoid_radius = aerial.obstacle_avoid_radius.clamp(0.75, 6.0);
        let steer_push = compute_3d_whisker_avoidance(&mirror, transform.position, velocity, avoid_radius);
        velocity += steer_push * speed;
        velocity_y = velocity.y.clamp(-aerial.vertical_speed, aerial.vertical_speed);

        let horiz_out = Vec3::new(velocity.x, 0.0, velocity.z);
        let horiz_clamped = if horiz_out.length() > speed {
            horiz_out.normalize() * speed
        } else {
            horiz_out
        };

        locomotion.velocity = [horiz_clamped.x, velocity_y, horiz_clamped.z];
        locomotion.desired_velocity_xz = [horiz_clamped.x, horiz_clamped.z];
        if horiz_clamped.length_squared() > 1e-4 {
            locomotion.yaw_radians = horiz_clamped.x.atan2(horiz_clamped.z);
        }
    }
}

fn sample_ground_y(mirror: &MirrorManager, position: Vec3) -> f32 {
    let wx = position.x.floor() as i32;
    let wy = position.y.floor() as i32;
    let wz = position.z.floor() as i32;
    if let Some(ground) = mirror.column_ground(wx, wz, wy + 1) {
        return ground as f32 + 1.0;
    }
    for depth in 1..=MAX_GROUND_SCAN_DEPTH {
        if let Some(sample) = mirror.voxel_get([wx, wy - depth, wz])
            && sample.solid
        {
            return (wy - depth + 1) as f32;
        }
    }
    position.y - 4.0
}

pub(crate) fn compute_3d_whisker_avoidance(
    mirror: &MirrorManager,
    origin: Vec3,
    velocity: Vec3,
    avoid_radius: f32,
) -> Vec3 {
    let forward = if velocity.length_squared() > 1e-4 {
        velocity.normalize()
    } else {
        Vec3::Z
    };
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let up = if right.length_squared() > 1e-4 {
        right.cross(forward).normalize_or_zero()
    } else {
        Vec3::Y
    };

    let whiskers = [
        forward,
        (forward + right * 0.6).normalize_or_zero(),
        (forward - right * 0.6).normalize_or_zero(),
        (forward + up * 0.6).normalize_or_zero(),
        (forward - up * 0.6).normalize_or_zero(),
    ];

    let mut avoidance = Vec3::ZERO;
    for whisker in whiskers {
        let probe = origin + whisker * avoid_radius;
        let voxel = [
            probe.x.floor() as i32,
            probe.y.floor() as i32,
            probe.z.floor() as i32,
        ];
        if mirror.voxel_get(voxel).is_some_and(|sample| sample.solid) {
            avoidance -= whisker * 0.85;
        }
    }
    if avoidance.length_squared() > 1e-4 {
        avoidance.normalize()
    } else {
        Vec3::ZERO
    }
}

fn can_perch_here(
    mirror: &MirrorManager,
    block_tags: Option<&BlockTagLookup>,
    position: Vec3,
    aerial: &MobAerialLocomotion,
) -> bool {
    let count = (aerial.perch_block_tag_count as usize).min(aerial.perch_block_tag_hashes.len());
    if count == 0 {
        return false;
    }
    let Some(tags) = block_tags else {
        return false;
    };
    let below = [
        position.x.floor() as i32,
        position.y.floor() as i32 - 1,
        position.z.floor() as i32,
    ];
    let Some(sample) = mirror.voxel_get(below) else {
        return false;
    };
    let block_id = u32::from(sample.block_id);
    if block_id == 0 {
        return false;
    }
    aerial.perch_block_tag_hashes[..count].iter().any(|hash| {
        *hash != 0
            && tags
                .0
                .get(hash)
                .is_some_and(|list| list.binary_search(&block_id).is_ok())
    })
}

fn manhattan_3d(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bevy_ecs::prelude::{Schedule, World};
    use parking_lot::RwLock;

    use super::*;
    use crate::voxel_mirror::{MirrorChunkPage, MirrorPageState};

    fn make_flat_mirror() -> MirrorManager {
        let mut mirror = MirrorManager::new(4, 2);
        let idx = mirror.acquire_page([0, 0, 0]).unwrap();
        let page: &mut MirrorChunkPage = &mut mirror.pool[idx];
        page.state = MirrorPageState::Materialized;
        for x in 0..16 {
            for z in 0..16 {
                page.solid[z | (x << 5)] |= 1u32 << 2;
                page.ids[2 | (z << 5) | (x << 10)] = 1;
            }
        }
        mirror
    }

    #[test]
    fn aerial_mob_maintains_agl_and_avoids_solid_wall() {
        let mut mirror = make_flat_mirror();
        let idx = *mirror.pages.get(&[0, 0, 0]).unwrap();
        for y in 3..=10 {
            for z in 3..=9 {
                mirror.pool[idx].solid[z | (8 << 5)] |= 1u32 << y;
                mirror.pool[idx].ids[y | (z << 5) | (8 << 10)] = 1;
            }
        }

        let path = find_aerial_path_3d(&mirror, [6, 6, 6], [10, 6, 6], 512)
            .expect("3D A* deve contornar parede");
        assert_eq!(*path.last().unwrap(), [10, 6, 6]);
        assert!(!path.contains(&[8, 6, 6]));

        let mut world = World::new();
        world.insert_resource(SimulationClock {
            tick: 3,
            ..Default::default()
        });
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));

        let bat = world
            .spawn((
                Transform {
                    position: Vec3::new(6.0, 4.0, 6.0),
                    ..Default::default()
                },
                MobBrainState {
                    active_action: MOB_ACTION_IDLE,
                    ..Default::default()
                },
                MobLocomotion {
                    desired_velocity_xz: [3.5, 0.0],
                    locomotion_mode: MOB_LOCOMOTION_MODE_AERIAL,
                    ..Default::default()
                },
                MobAerialLocomotion {
                    min_agl: 4.0,
                    max_agl: 8.0,
                    vertical_speed: 2.5,
                    obstacle_avoid_radius: 2.5,
                    ..Default::default()
                },
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(mob_aerial_locomotion_system);
        schedule.run(&mut world);

        let loco = world.get::<MobLocomotion>(bat).unwrap();
        assert!(loco.velocity[1] > 0.5);
        assert!(loco.velocity[0] < 3.5);
    }

    #[test]
    fn aerial_mob_perches_and_takes_off_on_flee() {
        let mirror = make_flat_mirror();
        let branch_hash = vox_mod_abi::fnv1a_64_hash(b"branch");
        let mut tags_map = HashMap::new();
        tags_map.insert(branch_hash, vec![1u32]);

        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));
        world.insert_resource(BlockTagLookup(Arc::new(tags_map)));

        let bat = world
            .spawn((
                Transform {
                    position: Vec3::new(5.5, 3.5, 5.5),
                    ..Default::default()
                },
                MobBrainState {
                    active_action: MOB_ACTION_IDLE,
                    ..Default::default()
                },
                MobLocomotion::default(),
                MobAerialLocomotion {
                    perch_block_tag_hashes: [branch_hash, 0],
                    perch_block_tag_count: 1,
                    aerial_flags: AERIAL_FLAG_ALLOW_PERCH | AERIAL_FLAG_HOVER_IDLE,
                    ..Default::default()
                },
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(mob_aerial_locomotion_system);
        schedule.run(&mut world);
        assert_ne!(
            world.get::<MobAerialLocomotion>(bat).unwrap().aerial_flags & AERIAL_FLAG_IS_PERCHED,
            0
        );
        assert_eq!(world.get::<MobLocomotion>(bat).unwrap().velocity, [0.0, 0.0, 0.0]);

        world.get_mut::<MobBrainState>(bat).unwrap().active_action = MOB_ACTION_FLEE;
        schedule.run(&mut world);
        assert_eq!(
            world.get::<MobAerialLocomotion>(bat).unwrap().aerial_flags & AERIAL_FLAG_IS_PERCHED,
            0
        );
    }
}
