use std::collections::{HashSet, VecDeque};

use bevy_ecs::prelude::{Commands, Component, Entity, Query, Res, ResMut, Resource};
use vox_mod_abi::{
    EDIT_CAUSE_EXPLOSION, EXPLOSIVE_FUSE_FLAG_ARMED, EXPLOSIVE_FUSE_FLAG_BREAK_BLOCKS,
};

use crate::ecs::{PendingRadialImpulse, PendingWorldCommands};
use crate::stateful_voxel::VoxelPosition;
use crate::tick_schedule::SimulationClock;
use crate::voxel_engine::chunk_coordinate_from_world;
use crate::voxel_mirror::{MirrorManager, MirrorPageState};
use crate::world_conditions::WorldConditionCatalog;

pub const MAX_EXPLOSION_EDITS_PER_TICK: usize = 512;
const MIN_EXPLOSION_RAYS: usize = 32;
const MAX_EXPLOSION_RAYS: usize = 384;
const RAY_STEP: f32 = 0.5;
const GOLDEN_ANGLE_RAD: f32 = 2.399_963_1;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct ExplosiveFuse {
    pub remaining_ticks: u32,
    pub power: f32,
    pub radius: f32,
    pub knockback_impulse: f32,
    pub entity_damage: f32,
    pub fire_chance: f32,
    pub chain_delay_ticks: u32,
    // bit 0 = armed | bit 1 = break_blocks
    pub flags: u32,
}

const _: () = assert!(
    std::mem::size_of::<ExplosiveFuse>() == std::mem::size_of::<vox_mod_abi::AbiExplosiveFuse>()
);
const _: () = assert!(
    std::mem::align_of::<ExplosiveFuse>() == std::mem::align_of::<vox_mod_abi::AbiExplosiveFuse>()
);

#[derive(Clone, Copy, Debug)]
pub struct ExplosionRequest {
    pub center: [i32; 3],
    pub power: f32,
    pub radius: f32,
    pub knockback_impulse: f32,
    pub entity_damage: f32,
    pub delay_ticks: u32,
    pub break_blocks: bool,
}

impl Default for ExplosionRequest {
    fn default() -> Self {
        Self {
            center: [0; 3],
            power: 4.0,
            radius: 4.0,
            knockback_impulse: 12.0,
            entity_damage: 20.0,
            delay_ticks: 0,
            break_blocks: true,
        }
    }
}

#[derive(Resource, Default, Debug)]
pub struct ExplosionWavefrontQueue {
    delayed_requests: Vec<ExplosionRequest>,
    pending_edits: VecDeque<[i32; 3]>,
    pending_edit_set: HashSet<[i32; 3]>,
}

impl ExplosionWavefrontQueue {
    pub fn enqueue_detonation(&mut self, request: ExplosionRequest) {
        if request.radius <= 0.0 || request.power <= 0.0 {
            return;
        }
        self.delayed_requests.push(request);
    }

    pub fn pending_edit_count(&self) -> usize {
        self.pending_edits.len()
    }

    pub fn delayed_request_count(&self) -> usize {
        self.delayed_requests.len()
    }

    pub fn drain_edits_budget(&mut self, budget: usize) -> Vec<[i32; 3]> {
        let count = budget.min(self.pending_edits.len());
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            if let Some(coord) = self.pending_edits.pop_front() {
                self.pending_edit_set.remove(&coord);
                out.push(coord);
            }
        }
        out
    }

    fn queue_edit(&mut self, coord: [i32; 3]) {
        if self.pending_edit_set.insert(coord) {
            self.pending_edits.push_back(coord);
        }
    }
}

pub fn trace_explosion_raymarch(
    request: ExplosionRequest,
    seed: u64,
    mirror: &MirrorManager,
    conditions: &WorldConditionCatalog,
) -> (Vec<[i32; 3]>, Vec<ExplosionRequest>) {
    let radius = request.radius.clamp(0.5, 24.0);
    let ray_count = (((radius * radius * 6.0).ceil() as usize)).clamp(MIN_EXPLOSION_RAYS, MAX_EXPLOSION_RAYS);
    let origin = [
        request.center[0] as f32 + 0.5,
        request.center[1] as f32 + 0.5,
        request.center[2] as f32 + 0.5,
    ];
    let mut broken_set = HashSet::new();
    let mut chain_set = HashSet::new();
    let mut broken: Vec<(f32, [i32; 3])> = Vec::new();
    let mut chained: Vec<ExplosionRequest> = Vec::new();

    if !request.break_blocks {
        return (Vec::new(), Vec::new());
    }

    for ray_index in 0..ray_count {
        let t = (ray_index as f32 + 0.5) / ray_count as f32;
        let y = 1.0 - 2.0 * t;
        let radial = (1.0 - y * y).max(0.0).sqrt();
        let theta = GOLDEN_ANGLE_RAD * ray_index as f32;
        let dir = [theta.cos() * radial, y, theta.sin() * radial];

        let det_hash = hash_ray(seed, request.center, ray_index as u32);
        let mut energy = request.power * (0.7 + 0.6 * det_hash);
        let mut dist = 0.0f32;
        while energy > 0.0 && dist <= radius {
            let voxel = [
                (origin[0] + dir[0] * dist).floor() as i32,
                (origin[1] + dir[1] * dist).floor() as i32,
                (origin[2] + dir[2] * dist).floor() as i32,
            ];
            let chunk = chunk_coordinate_from_world([
                voxel[0] as f32,
                voxel[1] as f32,
                voxel[2] as f32,
            ]);
            let Some(&page_idx) = mirror.pages.get(&chunk) else {
                break;
            };
            if mirror.pool[page_idx].state != MirrorPageState::Materialized {
                break;
            }
            let Some(sample) = mirror.voxel_get(voxel) else {
                break;
            };
            if sample.block_id != 0 {
                let block_id = u32::from(sample.block_id);
                let resistance = conditions.blast_resistance(block_id);
                energy -= 0.25 + resistance * 0.35;
                if energy > 0.0 && voxel != request.center {
                    if let Some(rules) = conditions.block_rules(block_id)
                        && let Some(explosive) = rules.explosive
                        && explosive.chain_delay_ticks > 0
                    {
                        if chain_set.insert(voxel) {
                            chained.push(ExplosionRequest {
                                center: voxel,
                                power: explosive.power,
                                radius: explosive.radius,
                                knockback_impulse: explosive.knockback_impulse,
                                entity_damage: explosive.entity_damage,
                                delay_ticks: explosive.chain_delay_ticks,
                                break_blocks: true,
                            });
                        }
                    } else if broken_set.insert(voxel) {
                        broken.push((dist, voxel));
                    }
                }
            } else {
                energy -= 0.25;
            }
            dist += RAY_STEP;
        }
    }

    broken.sort_by(|left, right| left.0.total_cmp(&right.0));
    let sorted_coords = broken.into_iter().map(|(_, coord)| coord).collect();
    (sorted_coords, chained)
}

pub(crate) fn explosion_wavefront_system(
    mut commands: Commands,
    clock: Res<SimulationClock>,
    conditions: Res<WorldConditionCatalog>,
    mirror_handle: Option<Res<crate::wasm_ecs_runtime::MirrorHandle>>,
    mut queue: ResMut<ExplosionWavefrontQueue>,
    mut pending_world: ResMut<PendingWorldCommands>,
    mut fuse_query: Query<(Entity, &VoxelPosition, &mut ExplosiveFuse)>,
) {
    let _zone = vox_tracy::zone_span("explosion_wavefront");

    for (entity, &VoxelPosition(coord), mut fuse) in &mut fuse_query {
        if (fuse.flags & EXPLOSIVE_FUSE_FLAG_ARMED) == 0 {
            continue;
        }
        if fuse.remaining_ticks > 0 {
            fuse.remaining_ticks -= 1;
        }
        if fuse.remaining_ticks == 0 {
            queue.enqueue_detonation(ExplosionRequest {
                center: coord,
                power: fuse.power,
                radius: fuse.radius,
                knockback_impulse: fuse.knockback_impulse,
                entity_damage: fuse.entity_damage,
                delay_ticks: 0,
                break_blocks: (fuse.flags & EXPLOSIVE_FUSE_FLAG_BREAK_BLOCKS) != 0,
            });
            pending_world.push_block_edit(coord, 0, EDIT_CAUSE_EXPLOSION);
            commands.entity(entity).despawn();
        }
    }

    let mut ready = Vec::new();
    let mut still_waiting = Vec::new();
    for mut req in std::mem::take(&mut queue.delayed_requests) {
        if req.delay_ticks == 0 {
            ready.push(req);
        } else {
            req.delay_ticks -= 1;
            still_waiting.push(req);
        }
    }
    queue.delayed_requests = still_waiting;

    if !ready.is_empty()
        && let Some(mirror_handle) = mirror_handle
    {
        let mirror = mirror_handle.0.read();
        for req in ready {
            pending_world.radial_impulses.push(PendingRadialImpulse {
                center: [
                    req.center[0] as f32 + 0.5,
                    req.center[1] as f32 + 0.5,
                    req.center[2] as f32 + 0.5,
                ],
                radius: req.radius,
                impulse: req.knockback_impulse,
                damage: req.entity_damage,
                cause: vox_mod_abi::MOB_DEATH_CAUSE_EXPLOSION,
            });
            let (broken, chained) = trace_explosion_raymarch(req, clock.tick, &mirror, &conditions);
            if req.break_blocks {
                queue.queue_edit(req.center);
            }
            for coord in broken {
                queue.queue_edit(coord);
            }
            for chain_req in chained {
                queue.delayed_requests.push(chain_req);
            }
        }
    }

    let drained = queue.drain_edits_budget(MAX_EXPLOSION_EDITS_PER_TICK);
    for coord in drained {
        pending_world.push_block_edit(coord, 0, EDIT_CAUSE_EXPLOSION);
    }
}

fn hash_ray(seed: u64, center: [i32; 3], ray_index: u32) -> f32 {
    let mut state = seed
        ^ ((center[0] as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        ^ ((center[1] as u32 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        ^ ((center[2] as u32 as u64).wrapping_mul(0x94D0_49BB_1331_11EB))
        ^ (ray_index as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^= state >> 31;
    ((state >> 40) as f32) / ((1u32 << 24) as f32)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bevy_ecs::prelude::{Schedule, World};
    use parking_lot::RwLock;

    use super::*;
    use crate::voxel_mirror::MirrorChunkPage;
    use crate::world_conditions::{CompiledBlockRules, ExplosivePreset};

    fn make_solid_mirror() -> MirrorManager {
        let mut mirror = MirrorManager::new(4, 2);
        let idx = mirror.acquire_page([0, 0, 0]).unwrap();
        let page: &mut MirrorChunkPage = &mut mirror.pool[idx];
        page.state = MirrorPageState::Materialized;
        for x in 0..16 {
            for y in 0..16 {
                for z in 0..16 {
                    page.solid[z | (x << 5)] |= 1u32 << y;
                    page.ids[y | (z << 5) | (x << 10)] = 1;
                }
            }
        }
        mirror
    }

    #[test]
    fn explosion_respects_blast_resistance_and_chains_explosive_blocks() {
        let mut mirror = make_solid_mirror();
        let idx = *mirror.pages.get(&[0, 0, 0]).unwrap();
        mirror.pool[idx].ids[8 | (8 << 5) | (9 << 10)] = 2;
        mirror.pool[idx].ids[8 | (8 << 5) | (7 << 10)] = 3;

        let mut conditions = WorldConditionCatalog::default();
        conditions.set_block_rules(
            1,
            CompiledBlockRules {
                blast_resistance: 0.5,
                ..Default::default()
            },
        );
        conditions.set_block_rules(
            2,
            CompiledBlockRules {
                blast_resistance: 100.0,
                ..Default::default()
            },
        );
        conditions.set_block_rules(
            3,
            CompiledBlockRules {
                blast_resistance: 0.5,
                explosive: Some(ExplosivePreset {
                    chain_delay_ticks: 12,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );

        let req = ExplosionRequest {
            center: [8, 8, 8],
            power: 4.0,
            radius: 4.0,
            ..Default::default()
        };
        let (broken, chained) = trace_explosion_raymarch(req, 42, &mirror, &conditions);
        assert!(!broken.is_empty());
        assert!(!broken.contains(&[9, 8, 8]));
        assert!(!broken.contains(&[10, 8, 8]));
        assert_eq!(chained.len(), 1);
        assert_eq!(chained[0].center, [7, 8, 8]);
        assert_eq!(chained[0].delay_ticks, 12);
    }

    #[test]
    fn explosion_wavefront_caps_edits_per_tick_and_emits_radial_impulse() {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        world.insert_resource(WorldConditionCatalog::default());
        world.insert_resource(PendingWorldCommands::default());
        world.insert_resource(crate::wasm_ecs_runtime::MirrorHandle(Arc::new(RwLock::new(
            make_solid_mirror(),
        ))));

        let mut queue = ExplosionWavefrontQueue::default();
        for i in 0..(MAX_EXPLOSION_EDITS_PER_TICK + 100) {
            queue.queue_edit([i as i32 % 32, (i / 32) as i32, 0]);
        }
        queue.enqueue_detonation(ExplosionRequest {
            center: [8, 8, 8],
            power: 2.0,
            radius: 3.0,
            knockback_impulse: 9.0,
            entity_damage: 15.0,
            delay_ticks: 0,
            break_blocks: false,
        });
        world.insert_resource(queue);

        let mut schedule = Schedule::default();
        schedule.add_systems(explosion_wavefront_system);
        schedule.run(&mut world);

        let pending = world.resource::<PendingWorldCommands>();
        assert_eq!(pending.block_edit_requests.len(), MAX_EXPLOSION_EDITS_PER_TICK);
        assert_eq!(pending.radial_impulses.len(), 1);
        assert_eq!(
            world.resource::<ExplosionWavefrontQueue>().pending_edit_count(),
            100
        );
    }
}
