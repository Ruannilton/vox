use std::collections::HashMap;
use std::sync::Arc;

use bevy_ecs::prelude::{Resource, World};
use bytemuck::{Pod, Zeroable};
use vox_vpack::particles::{ParticleCatalog, ParticleEmitter};

use crate::ecs::Transform;
use crate::mob::{MobSpeciesCatalog, MobSpeciesId};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_mirror::{MirrorChunkPage, MirrorManager, MirrorPageState};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};

pub(crate) const PARTICLE_SPAWNS_PER_FRAME: usize = 1024;
pub(crate) const PARTICLE_SPAWNS_PER_MODULE_TICK: u32 = 256;
const BLOCK_SOURCE_LIMIT: usize = 512;
const EMISSION_DISTANCE: f32 = 48.0;
const EMISSION_CHUNK_RADIUS: i32 = 2;
const CHUNK_SCANS_PER_FRAME: usize = 2;
const NEAREST_REFRESH_SECONDS: f32 = 0.25;
const RANDOM_INITIAL_STATE: u32 = 0x6D2B_79F5;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct ParticleSpawn {
    pub(crate) position: [f32; 3],
    pub(crate) effect: u32,
    pub(crate) velocity: [f32; 3],
    pub(crate) seed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ParticleSpawnRequest {
    pub(crate) effect: u32,
    pub(crate) position: [f32; 3],
    pub(crate) velocity: [f32; 3],
    pub(crate) count: u32,
}

#[derive(Resource, Default)]
pub(crate) struct ParticleSpawnQueue(pub(crate) Vec<ParticleSpawnRequest>);

#[derive(Resource, Clone, Default)]
pub(crate) struct ParticleEffectLookup(pub(crate) Arc<ParticleCatalog>);

#[derive(Clone, Copy, Debug)]
pub(crate) struct EmissionFrame {
    pub(crate) camera_position: [f32; 3],
    pub(crate) day_fraction: f32,
    pub(crate) delta_seconds: f32,
    pub(crate) rate_scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BlockSource {
    voxel: [i32; 3],
    block_id: u16,
}

struct ChunkSources {
    revision: (u32, u32),
    sources: Vec<BlockSource>,
}

struct EmissionRandom(u32);

pub(crate) struct WorldParticleEmitters {
    chunks: HashMap<ChunkCoordinate, ChunkSources>,
    nearest: Vec<BlockSource>,
    seconds_until_refresh: f32,
    random: EmissionRandom,
}

impl ParticleSpawnQueue {
    pub(crate) fn push_requests(&mut self, requests: &mut Vec<ParticleSpawnRequest>) {
        let room = PARTICLE_SPAWNS_PER_FRAME.saturating_sub(self.0.len());
        requests.truncate(room);
        self.0.append(requests);
    }
}

impl Default for WorldParticleEmitters {
    fn default() -> Self {
        Self {
            chunks: HashMap::new(),
            nearest: Vec::new(),
            seconds_until_refresh: 0.0,
            random: EmissionRandom(RANDOM_INITIAL_STATE),
        }
    }
}

impl WorldParticleEmitters {
    pub(crate) fn reset(&mut self) {
        self.chunks.clear();
        self.nearest.clear();
        self.seconds_until_refresh = 0.0;
    }

    pub(crate) fn collect(
        &mut self,
        world: &mut World,
        mirror: &parking_lot::RwLock<MirrorManager>,
        assets: &VoxelAssets,
        frame: &EmissionFrame,
    ) -> Vec<ParticleSpawn> {
        let _zone = vox_tracy::zone_span("particle_emitters");
        let mut spawns = Vec::new();
        self.collect_requests(world, frame, &mut spawns);
        self.collect_mobs(world, assets, frame, &mut spawns);
        if !assets.block_particle_emitters.is_empty() {
            self.scan_changed_chunks(&mirror.read(), &assets.block_particle_emitters, frame);
            self.refresh_nearest(frame);
            self.emit_from_blocks(&assets.block_particle_emitters, frame, &mut spawns);
        }
        spawns.truncate(PARTICLE_SPAWNS_PER_FRAME);
        spawns
    }

    fn collect_requests(
        &mut self,
        world: &mut World,
        frame: &EmissionFrame,
        spawns: &mut Vec<ParticleSpawn>,
    ) {
        let Some(mut queue) = world.get_resource_mut::<ParticleSpawnQueue>() else {
            return;
        };
        for request in std::mem::take(&mut queue.0) {
            if distance_squared(request.position, frame.camera_position)
                > EMISSION_DISTANCE * EMISSION_DISTANCE
            {
                continue;
            }
            for _ in 0..request.count {
                spawns.push(ParticleSpawn {
                    position: request.position,
                    effect: request.effect,
                    velocity: request.velocity,
                    seed: self.random.next_bits(),
                });
            }
        }
    }

    fn collect_mobs(
        &mut self,
        world: &mut World,
        assets: &VoxelAssets,
        frame: &EmissionFrame,
        spawns: &mut Vec<ParticleSpawn>,
    ) {
        if assets.mob_particle_emitters.is_empty() {
            return;
        }
        let mob_positions: Vec<(u16, [f32; 3])> = world
            .query::<(&MobSpeciesId, &Transform)>()
            .iter(world)
            .map(|(species, transform)| (species.0, transform.position.to_array()))
            .filter(|(_, position)| {
                distance_squared(*position, frame.camera_position)
                    <= EMISSION_DISTANCE * EMISSION_DISTANCE
            })
            .collect();
        let Some(catalog) = world.get_resource::<MobSpeciesCatalog>() else {
            return;
        };
        for (species_id, position) in mob_positions {
            let emitters = catalog
                .get(species_id)
                .and_then(|species| assets.mob_particle_emitters.get(&species.name));
            for emitter in emitters.into_iter().flatten() {
                self.emit(emitter, position, frame, spawns);
            }
        }
    }

    fn scan_changed_chunks(
        &mut self,
        mirror: &MirrorManager,
        emitters: &HashMap<u16, Vec<ParticleEmitter>>,
        frame: &EmissionFrame,
    ) {
        let center = frame
            .camera_position
            .map(|axis| (axis.floor() as i32).div_euclid(CHUNK_SIZE));
        self.chunks.retain(|coordinate, _| {
            (0..3).all(|axis| (coordinate[axis] - center[axis]).abs() <= EMISSION_CHUNK_RADIUS)
                && mirror.pages.contains_key(coordinate)
        });
        let mut changed: Vec<ChunkCoordinate> = nearby_chunks(center)
            .filter(|coordinate| {
                materialized_page(mirror, *coordinate).is_some_and(|page| {
                    self.chunks
                        .get(coordinate)
                        .is_none_or(|known| known.revision != (page.generation, page.edit_seq))
                })
            })
            .collect();
        changed.sort_by_key(|coordinate| {
            (0..3)
                .map(|axis| (coordinate[axis] - center[axis]).pow(2))
                .sum::<i32>()
        });
        for coordinate in changed.into_iter().take(CHUNK_SCANS_PER_FRAME) {
            if let Some(page) = materialized_page(mirror, coordinate) {
                self.chunks.insert(
                    coordinate,
                    ChunkSources {
                        revision: (page.generation, page.edit_seq),
                        sources: scan_page(mirror, page, emitters),
                    },
                );
            }
        }
    }

    fn refresh_nearest(&mut self, frame: &EmissionFrame) {
        self.seconds_until_refresh -= frame.delta_seconds;
        if self.seconds_until_refresh > 0.0 {
            return;
        }
        self.seconds_until_refresh = NEAREST_REFRESH_SECONDS;
        let distance_to_camera =
            |source: &BlockSource| distance_squared(voxel_center(source.voxel), frame.camera_position);
        self.nearest.clear();
        self.nearest.extend(
            self.chunks
                .values()
                .flat_map(|chunk| &chunk.sources)
                .filter(|source| {
                    distance_to_camera(source) <= EMISSION_DISTANCE * EMISSION_DISTANCE
                }),
        );
        if self.nearest.len() > BLOCK_SOURCE_LIMIT {
            self.nearest
                .select_nth_unstable_by(BLOCK_SOURCE_LIMIT, |first, second| {
                    distance_to_camera(first).total_cmp(&distance_to_camera(second))
                });
            self.nearest.truncate(BLOCK_SOURCE_LIMIT);
        }
    }

    fn emit_from_blocks(
        &mut self,
        emitters: &HashMap<u16, Vec<ParticleEmitter>>,
        frame: &EmissionFrame,
        spawns: &mut Vec<ParticleSpawn>,
    ) {
        let nearest = std::mem::take(&mut self.nearest);
        for source in &nearest {
            for emitter in emitters.get(&source.block_id).into_iter().flatten() {
                self.emit(emitter, voxel_center(source.voxel), frame, spawns);
            }
        }
        self.nearest = nearest;
    }

    fn emit(
        &mut self,
        emitter: &ParticleEmitter,
        origin: [f32; 3],
        frame: &EmissionFrame,
        spawns: &mut Vec<ParticleSpawn>,
    ) {
        if emitter.rate <= 0.0 || !emitter.is_active(frame.day_fraction) {
            return;
        }
        let expected = emitter.rate * frame.rate_scale * frame.delta_seconds;
        let count = (expected + self.random.next_fraction()).floor() as usize;
        for _ in 0..count {
            let position = std::array::from_fn(|axis| {
                origin[axis]
                    + emitter.offset[axis]
                    + (self.random.next_fraction() - 0.5) * emitter.area[axis]
            });
            spawns.push(ParticleSpawn {
                position,
                effect: emitter.effect,
                velocity: [0.0; 3],
                seed: self.random.next_bits(),
            });
        }
    }
}

impl ParticleSpawnRequest {
    pub(crate) fn accepted_count(queue: &[Self], requested: u32) -> u32 {
        let queued: u32 = queue.iter().map(|request| request.count).sum();
        requested.min(PARTICLE_SPAWNS_PER_MODULE_TICK.saturating_sub(queued))
    }
}

impl EmissionRandom {
    fn next_bits(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn next_fraction(&mut self) -> f32 {
        (self.next_bits() >> 8) as f32 / 16_777_216.0
    }
}

fn nearby_chunks(center: ChunkCoordinate) -> impl Iterator<Item = ChunkCoordinate> {
    let range = -EMISSION_CHUNK_RADIUS..=EMISSION_CHUNK_RADIUS;
    range.clone().flat_map(move |step_x| {
        let range_z = range.clone();
        range.clone().flat_map(move |step_y| {
            range_z
                .clone()
                .map(move |step_z| [center[0] + step_x, center[1] + step_y, center[2] + step_z])
        })
    })
}

fn materialized_page(
    mirror: &MirrorManager,
    coordinate: ChunkCoordinate,
) -> Option<&MirrorChunkPage> {
    mirror
        .pages
        .get(&coordinate)
        .and_then(|index| mirror.pool.get(*index))
        .filter(|page| page.state == MirrorPageState::Materialized)
}

fn scan_page(
    mirror: &MirrorManager,
    page: &MirrorChunkPage,
    emitters: &HashMap<u16, Vec<ParticleEmitter>>,
) -> Vec<BlockSource> {
    let _zone = vox_tracy::zone_span("particle_block_scan");
    let highest_id = emitters.keys().copied().max().unwrap_or(0);
    let mut emits = vec![false; usize::from(highest_id) + 1];
    for block_id in emitters.keys() {
        emits[usize::from(*block_id)] = true;
    }
    page.ids
        .iter()
        .enumerate()
        .filter(|(_, block_id)| emits.get(usize::from(**block_id)).copied().unwrap_or(false))
        .map(|(index, block_id)| BlockSource {
            voxel: world_voxel_from_index(page.coord, index as i32),
            block_id: *block_id,
        })
        .filter(|source| {
            emitters
                .get(&source.block_id)
                .into_iter()
                .flatten()
                .any(|emitter| emitter_has_room(mirror, source.voxel, emitter))
        })
        .collect()
}

fn emitter_has_room(mirror: &MirrorManager, voxel: [i32; 3], emitter: &ParticleEmitter) -> bool {
    let center = voxel_center(voxel);
    let exit_voxel: [i32; 3] =
        std::array::from_fn(|axis| (center[axis] + emitter.offset[axis]).floor() as i32);
    emitter.rate > 0.0
        && (exit_voxel == voxel
            || mirror
                .voxel_get(exit_voxel)
                .is_none_or(|sample| !sample.solid))
}

fn world_voxel_from_index(chunk: ChunkCoordinate, index: i32) -> [i32; 3] {
    let local = [
        index / (CHUNK_SIZE * CHUNK_SIZE),
        index % CHUNK_SIZE,
        (index / CHUNK_SIZE) % CHUNK_SIZE,
    ];
    std::array::from_fn(|axis| chunk[axis] * CHUNK_SIZE + local[axis])
}

fn voxel_center(voxel: [i32; 3]) -> [f32; 3] {
    voxel.map(|axis| axis as f32 + 0.5)
}

fn distance_squared(first: [f32; 3], second: [f32; 3]) -> f32 {
    (0..3).map(|axis| (first[axis] - second[axis]).powi(2)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_mirror::{mirror_chunk_and_local, mirror_index_from_local};

    const EMITTING_BLOCK: u16 = 3;

    fn emitter(rate: f32, offset: [f32; 3]) -> ParticleEmitter {
        ParticleEmitter {
            effect: 0,
            density: 0.0,
            rate,
            offset,
            area: [1.0; 3],
            time_of_day: None,
        }
    }

    fn frame(delta_seconds: f32) -> EmissionFrame {
        EmissionFrame {
            camera_position: [16.0; 3],
            day_fraction: 0.5,
            delta_seconds,
            rate_scale: 1.0,
        }
    }

    fn mirror_with_blocks(blocks: &[([i32; 3], u16)]) -> MirrorManager {
        let mut mirror = MirrorManager::new(1, 1);
        let page_index = mirror.acquire_page([0; 3]).expect("pagina livre");
        mirror.fill_empty(page_index, &[false, true, true, true]);
        for (voxel, block_id) in blocks {
            mirror.journal_apply([0; 3], *voxel, u32::from(*block_id), &[false, true, true, true]);
        }
        mirror
    }

    #[test]
    fn particle_emitters_index_matches_the_mirror_layout() {
        for voxel in [[0, 0, 0], [31, 2, 17], [5, 31, 0]] {
            let (chunk, local) = mirror_chunk_and_local(voxel);
            let index = mirror_index_from_local(local) as i32;
            assert_eq!(world_voxel_from_index(chunk, index), voxel);
        }
    }

    #[test]
    fn particle_emitters_skip_blocks_without_room() {
        let mirror = mirror_with_blocks(&[
            ([4, 10, 4], EMITTING_BLOCK),
            ([8, 10, 8], EMITTING_BLOCK),
            ([8, 9, 8], 1),
        ]);
        let emitters = HashMap::from([(EMITTING_BLOCK, vec![emitter(1.0, [0.0, -0.7, 0.0])])]);
        let mut world_emitters = WorldParticleEmitters::default();
        world_emitters.scan_changed_chunks(&mirror, &emitters, &frame(0.1));
        world_emitters.refresh_nearest(&frame(0.1));
        assert_eq!(
            world_emitters.nearest,
            [BlockSource {
                voxel: [4, 10, 4],
                block_id: EMITTING_BLOCK,
            }]
        );
    }

    #[test]
    fn particle_emitters_limit_each_module() {
        let request = |count| ParticleSpawnRequest {
            effect: 0,
            position: [0.0; 3],
            velocity: [0.0; 3],
            count,
        };
        assert_eq!(ParticleSpawnRequest::accepted_count(&[], 1000), 256);
        assert_eq!(ParticleSpawnRequest::accepted_count(&[request(250)], 10), 6);
        assert_eq!(ParticleSpawnRequest::accepted_count(&[request(256)], 1), 0);
    }

    #[test]
    fn particle_emitters_follow_the_rate_and_the_hour() {
        let mut world_emitters = WorldParticleEmitters::default();
        let mut spawns = Vec::new();
        for _ in 0..2000 {
            world_emitters.emit(&emitter(5.0, [0.0; 3]), [0.0; 3], &frame(0.02), &mut spawns);
        }
        assert!((150..=250).contains(&spawns.len()), "{}", spawns.len());
        let night_only = ParticleEmitter {
            time_of_day: Some(vox_vpack::particles::DayRange { from: 0.8, to: 0.2 }),
            ..emitter(60.0, [0.0; 3])
        };
        spawns.clear();
        world_emitters.emit(&night_only, [0.0; 3], &frame(1.0), &mut spawns);
        assert!(spawns.is_empty());
    }
}
