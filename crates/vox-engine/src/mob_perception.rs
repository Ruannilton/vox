use bevy_ecs::prelude::{Entity, Query, Res, With};
use glam::Vec3;
use vox_mod_abi::{
    FEAR_FLAG_BLOCKS, FEAR_FLAG_MOBS, FEAR_FLAG_PLAYER, SPATIAL_FILTER_MOB_SPECIES,
    SPATIAL_FILTER_MOB_TAG, THREAT_KIND_BLOCK,
    THREAT_KIND_MOB, THREAT_KIND_NONE, THREAT_KIND_PLAYER,
};

use crate::ecs::{PlayerTag, Transform};
use crate::mob::{MobFear, MobPerception, MobSpeciesId, MobVitals};
use crate::mob_components::{MobHerd, MobPredation};
use crate::mob_lifecycle::MobSenses;
use crate::spatial_index::{SpatialEntityFilter, SpatialEntityGrid};
use crate::tick_schedule::SimulationClock;
use crate::voxel_mirror::MirrorManager;
use crate::wasm_ecs_runtime::{BlockTagLookup, MirrorHandle, raycast_mirror_dda};

const PERCEPTION_PHASE_BUCKETS: u64 = 6;
const MAX_BLOCK_SCAN_RADIUS: i32 = 8;
const BLOCK_SCAN_MIN_Y: i32 = -2;
const BLOCK_SCAN_MAX_Y: i32 = 3;
const PREY_CANDIDATES: usize = 4;
const HERD_CANDIDATES: usize = 9;
const HERD_SEARCH_FACTOR: f32 = 2.0;

pub(crate) fn mob_perception_system(
    clock: Res<SimulationClock>,
    spatial_grid: Res<SpatialEntityGrid>,
    mirror_handle: Option<Res<MirrorHandle>>,
    block_tags: Option<Res<BlockTagLookup>>,
    player_query: Query<(Entity, &Transform), With<PlayerTag>>,
    mut mob_query: Query<(
        Entity,
        &Transform,
        &MobVitals,
        &mut MobPerception,
        Option<&MobFear>,
        (
            Option<&MobSpeciesId>,
            Option<&MobPredation>,
            Option<&MobHerd>,
            Option<&mut MobSenses>,
        ),
    )>,
) {
    let _zone = vox_tracy::zone_span("mob_perception");
    let player_info = player_query
        .iter()
        .next()
        .map(|(entity, transform)| (entity, transform.position));
    let mirror_guard = mirror_handle.as_ref().map(|handle| handle.0.read());
    let mirror_ref = mirror_guard.as_deref();

    for (entity, transform, vitals, mut perception, fear_opt, social) in &mut mob_query {
        let phase_due =
            (clock.tick / 3) % PERCEPTION_PHASE_BUCKETS == (vitals.ai_phase as u64 % PERCEPTION_PHASE_BUCKETS);
        if !phase_due {
            continue;
        }

        let detect_radius = perception.vision_radius.max(perception.hearing_radius).max(0.0);
        let fear_flags = fear_opt.map_or(FEAR_FLAG_PLAYER, |fear| fear.fear_flags);
        let require_los = perception.require_los != 0;

        let mut best_dist = f32::MAX;
        let mut best_pos = [0.0f32; 3];
        let mut best_kind = THREAT_KIND_NONE;
        let mut best_entity_bits = 0u64;

        if (fear_flags & FEAR_FLAG_PLAYER) != 0
            && let Some((player_entity, player_pos)) = player_info
        {
            let distance = transform.position.distance(player_pos);
            if distance <= detect_radius
                && distance < best_dist
                && (!require_los
                    || mirror_ref.is_none_or(|mirror| {
                        has_line_of_sight(mirror, transform.position, player_pos)
                    }))
            {
                best_dist = distance;
                best_pos = player_pos.to_array();
                best_kind = THREAT_KIND_PLAYER;
                best_entity_bits = player_entity.to_bits();
            }
        }

        if (fear_flags & FEAR_FLAG_MOBS) != 0
            && let Some(fear) = fear_opt
        {
            let tag_count = (fear.fear_mob_tag_count as usize).min(fear.fear_mob_tag_hashes.len());
            for &tag_hash in &fear.fear_mob_tag_hashes[..tag_count] {
                if tag_hash == 0 {
                    continue;
                }
                let hits = spatial_grid.query_sphere(
                    transform.position,
                    detect_radius.min(best_dist),
                    SpatialEntityFilter {
                        kind: SPATIAL_FILTER_MOB_TAG,
                        value: tag_hash,
                    },
                    4,
                );
                for hit in hits {
                    if hit.entity_bits == entity.to_bits() {
                        continue;
                    }
                    let distance = hit.distance_sq.sqrt();
                    if distance >= best_dist {
                        continue;
                    }
                    let target_pos = Vec3::from_array(hit.position);
                    if require_los
                        && mirror_ref.is_some_and(|mirror| {
                            !has_line_of_sight(mirror, transform.position, target_pos)
                        })
                    {
                        continue;
                    }
                    best_dist = distance;
                    best_pos = hit.position;
                    best_kind = THREAT_KIND_MOB;
                    best_entity_bits = hit.entity_bits;
                }
            }
        }

        if (fear_flags & FEAR_FLAG_BLOCKS) != 0
            && let (Some(fear), Some(mirror), Some(tags)) = (fear_opt, mirror_ref, block_tags.as_deref())
        {
            let tag_count =
                (fear.fear_block_tag_count as usize).min(fear.fear_block_tag_hashes.len());
            if tag_count > 0 {
                let scan_radius = perception.block_scan_radius.clamp(1, MAX_BLOCK_SCAN_RADIUS);
                let origin_voxel = [
                    transform.position.x.floor() as i32,
                    transform.position.y.floor() as i32,
                    transform.position.z.floor() as i32,
                ];
                if let Some((block_pos, block_dist)) = find_nearest_threat_block(
                    mirror,
                    &tags.0,
                    &fear.fear_block_tag_hashes[..tag_count],
                    origin_voxel,
                    transform.position,
                    scan_radius,
                    best_dist,
                ) {
                    best_dist = block_dist;
                    best_pos = block_pos.to_array();
                    best_kind = THREAT_KIND_BLOCK;
                    best_entity_bits = 0;
                }
            }
        }

        perception.nearest_threat_pos = best_pos;
        perception.nearest_threat_dist = best_dist;
        perception.threat_kind = best_kind;
        perception.nearest_threat_entity_bits = best_entity_bits;

        let (species_id, predation, herd, senses) = social;
        if let Some(mut senses) = senses {
            *senses = MobSenses::default();
            if let Some(predation) = predation {
                sense_prey(
                    &mut senses,
                    &spatial_grid,
                    mirror_ref.filter(|_| require_los),
                    entity,
                    transform.position,
                    predation,
                    detect_radius,
                );
            }
            if let Some(herd) = herd {
                sense_herd(
                    &mut senses,
                    &spatial_grid,
                    entity,
                    transform.position,
                    herd,
                    species_id.map_or(0, |species_id| species_id.0),
                );
            }
        }
    }
}

pub(crate) fn companion_filter(herd: &MobHerd, species_id: u16) -> SpatialEntityFilter {
    if herd.companion_mob_tag_hash != 0 {
        SpatialEntityFilter {
            kind: SPATIAL_FILTER_MOB_TAG,
            value: herd.companion_mob_tag_hash,
        }
    } else {
        SpatialEntityFilter {
            kind: SPATIAL_FILTER_MOB_SPECIES,
            value: u64::from(species_id),
        }
    }
}

fn sense_prey(
    senses: &mut MobSenses,
    spatial_grid: &SpatialEntityGrid,
    occluding_mirror: Option<&MirrorManager>,
    entity: Entity,
    position: Vec3,
    predation: &MobPredation,
    detect_radius: f32,
) {
    let tag_count =
        (predation.prey_mob_tag_count as usize).min(predation.prey_mob_tag_hashes.len());
    let nearest = predation.prey_mob_tag_hashes[..tag_count]
        .iter()
        .filter(|&&tag_hash| tag_hash != 0)
        .flat_map(|&tag_hash| {
            spatial_grid.query_sphere(
                position,
                detect_radius,
                SpatialEntityFilter {
                    kind: SPATIAL_FILTER_MOB_TAG,
                    value: tag_hash,
                },
                PREY_CANDIDATES,
            )
        })
        .filter(|hit| {
            hit.entity_bits != entity.to_bits()
                && occluding_mirror.is_none_or(|mirror| {
                    has_line_of_sight(mirror, position, Vec3::from_array(hit.position))
                })
        })
        .min_by(|left, right| {
            left.distance_sq
                .total_cmp(&right.distance_sq)
                .then_with(|| left.entity_bits.cmp(&right.entity_bits))
        });
    if let Some(prey) = nearest {
        senses.prey_entity_bits = prey.entity_bits;
        senses.prey_position = Vec3::from_array(prey.position);
    }
}

fn sense_herd(
    senses: &mut MobSenses,
    spatial_grid: &SpatialEntityGrid,
    entity: Entity,
    position: Vec3,
    herd: &MobHerd,
    species_id: u16,
) {
    let companions = spatial_grid.query_sphere(
        position,
        herd.herd_radius * HERD_SEARCH_FACTOR,
        companion_filter(herd, species_id),
        HERD_CANDIDATES,
    );
    let mut position_sum = Vec3::ZERO;
    for companion in companions {
        if companion.entity_bits == entity.to_bits() {
            continue;
        }
        position_sum += Vec3::from_array(companion.position);
        senses.herd_size += 1;
    }
    if senses.herd_size > 0 {
        senses.herd_center = position_sum / senses.herd_size as f32;
    }
}

fn has_line_of_sight(mirror: &MirrorManager, origin: Vec3, target: Vec3) -> bool {
    let delta = target - origin;
    let distance = delta.length();
    if distance <= 0.1 {
        return true;
    }
    let direction = (delta / distance).to_array();
    let Some(hit) = raycast_mirror_dda(mirror, origin.to_array(), direction, distance) else {
        return true;
    };
    let hit_center = Vec3::new(
        hit.voxel[0] as f32 + 0.5,
        hit.voxel[1] as f32 + 0.5,
        hit.voxel[2] as f32 + 0.5,
    );
    let target_voxel = [
        target.x.floor() as i32,
        target.y.floor() as i32,
        target.z.floor() as i32,
    ];
    hit.voxel == target_voxel || origin.distance(hit_center) >= distance - 0.5
}

fn find_nearest_threat_block(
    mirror: &MirrorManager,
    block_tags: &std::collections::HashMap<u64, Vec<u32>>,
    tag_hashes: &[u64],
    origin_voxel: [i32; 3],
    origin_world: Vec3,
    scan_radius: i32,
    max_dist: f32,
) -> Option<(Vec3, f32)> {
    let mut best: Option<(Vec3, f32)> = None;
    let mut best_dist = max_dist;
    for dx in -scan_radius..=scan_radius {
        for dz in -scan_radius..=scan_radius {
            for dy in BLOCK_SCAN_MIN_Y..=BLOCK_SCAN_MAX_Y {
                let coord = [
                    origin_voxel[0] + dx,
                    origin_voxel[1] + dy,
                    origin_voxel[2] + dz,
                ];
                let Some(sample) = mirror.voxel_get(coord) else {
                    continue;
                };
                if sample.block_id == 0 {
                    continue;
                }
                let block_id = u32::from(sample.block_id);
                let is_threat = tag_hashes.iter().any(|hash| {
                    *hash != 0
                        && block_tags
                            .get(hash)
                            .is_some_and(|list| list.binary_search(&block_id).is_ok())
                });
                if !is_threat {
                    continue;
                }
                let center = Vec3::new(
                    coord[0] as f32 + 0.5,
                    coord[1] as f32 + 0.5,
                    coord[2] as f32 + 0.5,
                );
                let dist = origin_world.distance(center);
                if dist < best_dist {
                    best_dist = dist;
                    best = Some((center, dist));
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use bevy_ecs::prelude::{Schedule, World};
    use parking_lot::RwLock;

    use super::*;
    use crate::spatial_index::SpatialEntityEntry;
    use crate::voxel_mirror::{MirrorChunkPage, MirrorManager, MirrorPageState};

    fn make_mirror_with_blocks(blocks: &[([i32; 3], u16)]) -> Arc<RwLock<MirrorManager>> {
        let mut mirror = MirrorManager::new(4, 2);
        let page_idx = mirror.acquire_page([0, 0, 0]).unwrap();
        let page: &mut MirrorChunkPage = &mut mirror.pool[page_idx];
        page.state = MirrorPageState::Materialized;
        for &([x, y, z], block_id) in blocks {
            let ux = x as usize;
            let uy = y as usize;
            let uz = z as usize;
            page.solid[uz | (ux << 5)] |= 1u32 << uy;
            page.ids[uy | (uz << 5) | (ux << 10)] = block_id;
        }
        Arc::new(RwLock::new(mirror))
    }

    #[test]
    fn perception_detects_player_mob_tag_and_block_tag() {
        let mut world = World::new();
        world.insert_resource(SimulationClock {
            tick: 0,
            ..Default::default()
        });

        let predator_hash = vox_mod_abi::fnv1a_64_hash(b"predator");
        let hazard_hash = vox_mod_abi::fnv1a_64_hash(b"hazard");

        let mut grid = SpatialEntityGrid::default();
        let mut mob_tags = HashMap::new();
        mob_tags.insert(predator_hash, vec![2u16]);
        grid.set_mob_tag_members(mob_tags);

        let predator = world.spawn_empty().id();
        grid.insert(SpatialEntityEntry {
            entity: predator,
            position: Vec3::new(6.0, 2.0, 4.0),
            species_id: Some(2),
            is_player: false,
        });
        world.insert_resource(grid);

        let mut block_tags_map = HashMap::new();
        block_tags_map.insert(hazard_hash, vec![7u32]);
        world.insert_resource(BlockTagLookup(Arc::new(block_tags_map)));
        world.insert_resource(MirrorHandle(make_mirror_with_blocks(&[([5, 2, 4], 7)])));

        let player = world
            .spawn((
                PlayerTag,
                Transform {
                    position: Vec3::new(12.0, 2.0, 4.0),
                    ..Default::default()
                },
            ))
            .id();

        let prey = world
            .spawn((
                Transform {
                    position: Vec3::new(4.0, 2.0, 4.0),
                    ..Default::default()
                },
                MobVitals {
                    ai_phase: 0,
                    ..Default::default()
                },
                MobPerception {
                    vision_radius: 12.0,
                    hearing_radius: 4.0,
                    block_scan_radius: 4,
                    require_los: 0,
                    ..Default::default()
                },
                MobFear {
                    fear_mob_tag_hashes: [predator_hash, 0, 0, 0],
                    fear_block_tag_hashes: [hazard_hash, 0, 0, 0],
                    fear_mob_tag_count: 1,
                    fear_block_tag_count: 1,
                    trigger_distance: 8.0,
                    safe_distance: 12.0,
                    fear_flags: FEAR_FLAG_PLAYER | FEAR_FLAG_MOBS | FEAR_FLAG_BLOCKS,
                    reserved: 0,
                },
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(mob_perception_system);
        schedule.run(&mut world);

        let perception = world.get::<MobPerception>(prey).unwrap();
        assert_eq!(perception.threat_kind, THREAT_KIND_BLOCK);
        assert!(perception.nearest_threat_dist < 2.0);

        world.get_mut::<MobFear>(prey).unwrap().fear_flags = FEAR_FLAG_PLAYER | FEAR_FLAG_MOBS;
        schedule.run(&mut world);
        let perception = world.get::<MobPerception>(prey).unwrap();
        assert_eq!(perception.threat_kind, THREAT_KIND_MOB);
        assert_eq!(perception.nearest_threat_entity_bits, predator.to_bits());

        world.get_mut::<MobFear>(prey).unwrap().fear_flags = FEAR_FLAG_PLAYER;
        schedule.run(&mut world);
        let perception = world.get::<MobPerception>(prey).unwrap();
        assert_eq!(perception.threat_kind, THREAT_KIND_PLAYER);
        assert_eq!(perception.nearest_threat_entity_bits, player.to_bits());
    }

    #[test]
    fn perception_respects_line_of_sight_wall_occlusion() {
        let mut world = World::new();
        world.insert_resource(SimulationClock {
            tick: 0,
            ..Default::default()
        });
        world.insert_resource(SpatialEntityGrid::default());
        world.insert_resource(MirrorHandle(make_mirror_with_blocks(&[([6, 2, 4], 1)])));

        world.spawn((
            PlayerTag,
            Transform {
                position: Vec3::new(9.0, 2.0, 4.0),
                ..Default::default()
            },
        ));
        let mob = world
            .spawn((
                Transform {
                    position: Vec3::new(4.0, 2.0, 4.0),
                    ..Default::default()
                },
                MobVitals {
                    ai_phase: 0,
                    ..Default::default()
                },
                MobPerception {
                    vision_radius: 12.0,
                    hearing_radius: 2.0,
                    block_scan_radius: 4,
                    require_los: 1,
                    ..Default::default()
                },
                MobFear {
                    fear_flags: FEAR_FLAG_PLAYER,
                    ..Default::default()
                },
            ))
            .id();

        let mut schedule = Schedule::default();
        schedule.add_systems(mob_perception_system);
        schedule.run(&mut world);
        assert_eq!(
            world.get::<MobPerception>(mob).unwrap().threat_kind,
            THREAT_KIND_NONE
        );

        world.get_mut::<MobPerception>(mob).unwrap().require_los = 0;
        schedule.run(&mut world);
        assert_eq!(
            world.get::<MobPerception>(mob).unwrap().threat_kind,
            THREAT_KIND_PLAYER
        );
    }
}
