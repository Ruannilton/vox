use std::collections::HashMap;

use crate::chunk_ticker::{DEFAULT_TICKER_RADIUS_CHUNKS, MAX_TICKER_CHUNKS_PER_TICK};
use crate::tick_schedule::TICKS_PER_SECOND;
use crate::voxel_mirror::{MIRROR_HEIGHT_EMPTY, MirrorChunkPage, MirrorManager, MirrorPageState};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};

pub(crate) const MAX_GROWTH_FIRINGS_PER_RUN: usize = 256;
const MAX_CHUNK_INDEX_BUILDS_PER_RUN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GrowthTarget {
    Voxel { block_id: u32 },
    Surface { block_id: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GrowthFiring {
    pub(crate) target: GrowthTarget,
    pub(crate) rule_index: usize,
    pub(crate) world_voxel: [i32; 3],
    pub(crate) rng_seed: u64,
}

#[derive(Debug)]
pub(crate) struct GrowthRules {
    pub(crate) voxel_means_by_block: HashMap<u32, Vec<f32>>,
    pub(crate) surface_rules: Vec<SurfaceGrowthRule>,
}

#[derive(Debug)]
pub(crate) struct SurfaceGrowthRule {
    pub(crate) base_block_ids: Vec<u32>,
    pub(crate) mean_interval_seconds: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GrowthMoment {
    pub(crate) world_seed: u64,
    pub(crate) tick: u64,
    pub(crate) player_chunk: ChunkCoordinate,
}

#[derive(Default, Debug)]
pub(crate) struct GrowthClock {
    visit_queue: Vec<ChunkCoordinate>,
    last_visit_tick: HashMap<ChunkCoordinate, u64>,
    chunk_indexes: HashMap<ChunkCoordinate, ChunkGrowthIndex>,
}

#[derive(Debug)]
struct ChunkGrowthIndex {
    page_version: PageVersion,
    voxels_by_block: Vec<(u32, Vec<u16>)>,
    columns_by_block: Vec<(u32, Vec<u16>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageVersion {
    page_index: usize,
    generation: u32,
    edit_seq: u32,
}

pub(crate) fn hash_mix(a: u64, b: u64) -> u64 {
    let mut state = a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^ (state >> 31)
}

pub(crate) fn firing_probability(elapsed_ticks: u64, mean_interval_seconds: f32) -> f64 {
    if mean_interval_seconds <= 0.0 {
        return 1.0;
    }
    let mean_interval_ticks = f64::from(mean_interval_seconds) * f64::from(TICKS_PER_SECOND);
    -(-(elapsed_ticks as f64) / mean_interval_ticks).exp_m1()
}

pub(crate) fn should_fire(
    rng_seed: u64,
    salt: u64,
    elapsed_ticks: u64,
    mean_interval_seconds: f32,
) -> bool {
    unit_sample(hash_mix(rng_seed, salt)) < firing_probability(elapsed_ticks, mean_interval_seconds)
}

pub(crate) fn chunk_in_growth_radius(coord: ChunkCoordinate, player_chunk: ChunkCoordinate) -> bool {
    let radius = i64::from(DEFAULT_TICKER_RADIUS_CHUNKS);
    let distance_squared: i64 = coord
        .iter()
        .zip(player_chunk)
        .map(|(&axis, player_axis)| (i64::from(axis) - i64::from(player_axis)).pow(2))
        .sum();
    distance_squared <= radius * radius
}

pub(crate) fn chunk_seed(moment: GrowthMoment, coord: ChunkCoordinate) -> u64 {
    coord
        .iter()
        .fold(hash_mix(moment.world_seed, moment.tick), |seed, &axis| {
            hash_mix(seed, u64::from(axis as u32))
        })
}

impl GrowthClock {
    pub(crate) fn advance(
        &mut self,
        mirror: &MirrorManager,
        rules: &GrowthRules,
        moment: GrowthMoment,
    ) -> Vec<GrowthFiring> {
        let mut firings = Vec::new();
        if rules.voxel_means_by_block.is_empty() && rules.surface_rules.is_empty() {
            return firings;
        }
        if self.visit_queue.is_empty() {
            self.refill_visit_queue(mirror, moment.player_chunk);
        }
        let mut index_builds = 0usize;
        for _ in 0..MAX_TICKER_CHUNKS_PER_TICK {
            if firings.len() >= MAX_GROWTH_FIRINGS_PER_RUN {
                break;
            }
            let Some(&coord) = self.visit_queue.last() else {
                break;
            };
            let Some((page, page_version)) = materialized_page(mirror, coord) else {
                self.visit_queue.pop();
                continue;
            };
            let index_is_current = self
                .chunk_indexes
                .get(&coord)
                .is_some_and(|index| index.page_version == page_version);
            if !index_is_current {
                if index_builds >= MAX_CHUNK_INDEX_BUILDS_PER_RUN {
                    break;
                }
                index_builds += 1;
                self.chunk_indexes
                    .insert(coord, build_chunk_index(page, page_version, rules));
            }
            self.visit_queue.pop();
            let index = &self.chunk_indexes[&coord];
            if index.voxels_by_block.is_empty() && index.columns_by_block.is_empty() {
                self.last_visit_tick.remove(&coord);
                continue;
            }
            let previous_tick = self.last_visit_tick.insert(coord, moment.tick);
            let elapsed_ticks = previous_tick.map_or(0, |tick| moment.tick.saturating_sub(tick));
            collect_chunk_firings(index, page, rules, moment, elapsed_ticks, &mut firings);
        }
        firings
    }

    fn refill_visit_queue(&mut self, mirror: &MirrorManager, player_chunk: ChunkCoordinate) {
        self.visit_queue = mirror
            .pages
            .keys()
            .copied()
            .filter(|&coord| chunk_in_growth_radius(coord, player_chunk))
            .collect();
        self.visit_queue.sort_unstable();
        let queue = &self.visit_queue;
        self.chunk_indexes
            .retain(|coord, _| queue.binary_search(coord).is_ok());
    }
}

fn materialized_page(
    mirror: &MirrorManager,
    coord: ChunkCoordinate,
) -> Option<(&MirrorChunkPage, PageVersion)> {
    let &page_index = mirror.pages.get(&coord)?;
    let page = &mirror.pool[page_index];
    (page.state == MirrorPageState::Materialized).then_some((
        page,
        PageVersion {
            page_index,
            generation: page.generation,
            edit_seq: page.edit_seq,
        },
    ))
}

fn build_chunk_index(
    page: &MirrorChunkPage,
    page_version: PageVersion,
    rules: &GrowthRules,
) -> ChunkGrowthIndex {
    let _zone = vox_tracy::zone_span("growth_clock_index");
    let voxel_blocks: Vec<u32> = rules.voxel_means_by_block.keys().copied().collect();
    let mut surface_blocks: Vec<u32> = rules
        .surface_rules
        .iter()
        .flat_map(|rule| rule.base_block_ids.iter().copied())
        .collect();
    surface_blocks.sort_unstable();
    surface_blocks.dedup();
    ChunkGrowthIndex {
        page_version,
        voxels_by_block: group_positions(voxel_blocks, page.ids.iter().copied()),
        columns_by_block: group_positions(
            surface_blocks,
            page.heights
                .iter()
                .enumerate()
                .map(|(column, &height)| surface_block(page, column, height)),
        ),
    }
}

fn surface_block(page: &MirrorChunkPage, column: usize, height: u16) -> u16 {
    if height == MIRROR_HEIGHT_EMPTY {
        return 0;
    }
    let (local_x, local_z) = (column & 31, column >> 5);
    page.ids[usize::from(height) | (local_z << 5) | (local_x << 10)]
}

fn group_positions(
    mut blocks: Vec<u32>,
    block_ids: impl Iterator<Item = u16>,
) -> Vec<(u32, Vec<u16>)> {
    blocks.retain(|&block_id| block_id != 0);
    blocks.sort_unstable();
    let Some(&highest_block) = blocks.last() else {
        return Vec::new();
    };
    let mut slot_by_block = vec![usize::MAX; highest_block as usize + 1];
    for (slot, &block_id) in blocks.iter().enumerate() {
        slot_by_block[block_id as usize] = slot;
    }
    let mut groups: Vec<(u32, Vec<u16>)> =
        blocks.into_iter().map(|block_id| (block_id, Vec::new())).collect();
    for (position, block_id) in block_ids.enumerate() {
        if let Some(&slot) = slot_by_block.get(usize::from(block_id))
            && slot != usize::MAX
        {
            groups[slot].1.push(position as u16);
        }
    }
    groups.retain(|(_, positions)| !positions.is_empty());
    groups
}

fn collect_chunk_firings(
    index: &ChunkGrowthIndex,
    page: &MirrorChunkPage,
    rules: &GrowthRules,
    moment: GrowthMoment,
    elapsed_ticks: u64,
    firings: &mut Vec<GrowthFiring>,
) {
    let seed = chunk_seed(moment, page.coord);
    for (block_id, positions) in &index.voxels_by_block {
        let target = GrowthTarget::Voxel { block_id: *block_id };
        for (rule_index, &mean) in rules.voxel_means_by_block[block_id].iter().enumerate() {
            let rule_seed = hash_mix(hash_mix(seed, u64::from(*block_id)), rule_index as u64);
            let probability = firing_probability(elapsed_ticks, mean);
            pick_positions(positions, probability, rule_seed, firings, |position, rng_seed| {
                let local = [position >> 10, position & 31, (position >> 5) & 31];
                GrowthFiring { target, rule_index, world_voxel: world_voxel(page.coord, local), rng_seed }
            });
        }
    }
    for (block_id, columns) in &index.columns_by_block {
        let target = GrowthTarget::Surface { block_id: *block_id };
        for (rule_index, rule) in rules.surface_rules.iter().enumerate() {
            if !rule.base_block_ids.contains(block_id) {
                continue;
            }
            let rule_seed = hash_mix(hash_mix(!seed, u64::from(*block_id)), rule_index as u64);
            let probability = firing_probability(elapsed_ticks, rule.mean_interval_seconds);
            pick_positions(columns, probability, rule_seed, firings, |column, rng_seed| {
                let local = [column & 31, page.heights[usize::from(column)], column >> 5];
                GrowthFiring { target, rule_index, world_voxel: world_voxel(page.coord, local), rng_seed }
            });
        }
    }
}

fn pick_positions(
    positions: &[u16],
    probability: f64,
    rule_seed: u64,
    firings: &mut Vec<GrowthFiring>,
    make_firing: impl Fn(u16, u64) -> GrowthFiring,
) {
    if probability <= 0.0 {
        return;
    }
    let start = (rule_seed % positions.len() as u64) as usize;
    let log_survival = (-probability).ln_1p();
    let mut draw = 0u64;
    let mut offset = 0usize;
    while firings.len() < MAX_GROWTH_FIRINGS_PER_RUN {
        draw += 1;
        let sample = 1.0 - unit_sample(hash_mix(rule_seed, draw));
        offset = offset.saturating_add((sample.ln() / log_survival) as usize);
        if offset >= positions.len() {
            return;
        }
        let position = positions[(start + offset) % positions.len()];
        firings.push(make_firing(position, hash_mix(!rule_seed, draw)));
        offset += 1;
    }
}

fn unit_sample(hash: u64) -> f64 {
    (hash >> 11) as f64 / (1u64 << 53) as f64
}

fn world_voxel(coord: ChunkCoordinate, local: [u16; 3]) -> [i32; 3] {
    std::array::from_fn(|axis| coord[axis] * CHUNK_SIZE + i32::from(local[axis]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAPLING: u32 = 30;
    const SOIL: u32 = 1;
    const SAPLING_MEAN_SECONDS: f32 = 180.0;

    fn mirror_with(chunks: &[ChunkCoordinate], blocks: &[([i32; 3], u32)]) -> MirrorManager {
        let solid_table = vec![true; 64];
        let mut mirror = MirrorManager::new(chunks.len() as u32, 2);
        for &coord in chunks {
            let page_index = mirror.acquire_page(coord).unwrap();
            mirror.fill_empty(page_index, &solid_table);
            for &(local, block_id) in blocks {
                let world: [i32; 3] = std::array::from_fn(|axis| coord[axis] * CHUNK_SIZE + local[axis]);
                mirror.journal_apply(coord, world, block_id, &solid_table);
            }
        }
        mirror
    }

    fn sapling_rules() -> GrowthRules {
        GrowthRules {
            voxel_means_by_block: HashMap::from([(SAPLING, vec![SAPLING_MEAN_SECONDS])]),
            surface_rules: Vec::new(),
        }
    }

    fn moment(tick: u64, world_seed: u64) -> GrowthMoment {
        GrowthMoment { world_seed, tick, player_chunk: [0, 0, 0] }
    }

    fn mean_growth_seconds(chunks: &[ChunkCoordinate], blocks: &[([i32; 3], u32)]) -> f64 {
        let mirror = mirror_with(chunks, blocks);
        let rules = sapling_rules();
        let mut clock = GrowthClock::default();
        let mut first_firing: HashMap<[i32; 3], u64> = HashMap::new();
        let saplings = chunks.len() * blocks.len();
        let mut tick = 1;
        while first_firing.len() < saplings {
            for firing in clock.advance(&mirror, &rules, moment(tick, 77)) {
                first_firing.entry(firing.world_voxel).or_insert(tick);
            }
            tick += 3;
        }
        let total: u64 = first_firing.values().sum();
        total as f64 / saplings as f64 / f64::from(TICKS_PER_SECOND)
    }

    #[test]
    fn mean_growth_time_matches_the_requested_interval_for_any_loaded_area() {
        let blocks: Vec<([i32; 3], u32)> =
            (0..32).map(|column| ([column % 8 * 4, 5, column / 8 * 4], SAPLING)).collect();
        let small_area: Vec<ChunkCoordinate> =
            (0..32).map(|index| [index % 4 - 2, index / 16, index / 4 % 4 - 2]).collect();
        let full_area: Vec<ChunkCoordinate> = (-6..=6)
            .flat_map(|x| (-6..=6).flat_map(move |y| (-6..=6).map(move |z| [x, y, z])))
            .filter(|&coord| chunk_in_growth_radius(coord, [0, 0, 0]))
            .collect();
        for area in [small_area, full_area] {
            let measured = mean_growth_seconds(&area, &blocks);
            assert!(
                (measured / f64::from(SAPLING_MEAN_SECONDS) - 1.0).abs() < 0.1,
                "{} chunks: {measured} s",
                area.len()
            );
        }
    }

    #[test]
    fn a_plant_alone_in_its_chunk_fires_at_its_own_position() {
        let mirror = mirror_with(&[[-1, 2, 3]], &[([31, 0, 7], SAPLING)]);
        let mut clock = GrowthClock::default();
        assert!(clock.advance(&mirror, &sapling_rules(), moment(1, 1)).is_empty());
        let firings = clock.advance(&mirror, &sapling_rules(), moment(100_000_000, 1));
        assert_eq!(firings.len(), 1);
        assert_eq!(firings[0].world_voxel, [-1, 64, 103]);
        assert_eq!(firings[0].target, GrowthTarget::Voxel { block_id: SAPLING });
    }

    #[test]
    fn surface_rules_fire_only_on_the_top_block_of_each_column() {
        let mirror = mirror_with(
            &[[0, 0, 0]],
            &[([3, 4, 9], SOIL), ([5, 4, 9], SOIL), ([5, 5, 9], 2)],
        );
        let rules = GrowthRules {
            voxel_means_by_block: HashMap::new(),
            surface_rules: vec![SurfaceGrowthRule {
                base_block_ids: vec![SOIL],
                mean_interval_seconds: 0.0,
            }],
        };
        let firings = GrowthClock::default().advance(&mirror, &rules, moment(1, 1));
        let voxels: Vec<[i32; 3]> = firings.iter().map(|firing| firing.world_voxel).collect();
        assert_eq!(voxels, vec![[3, 4, 9]]);
    }

    #[test]
    fn edited_and_reloaded_chunks_rebuild_their_index() {
        let solid_table = vec![true; 64];
        let rules = GrowthRules {
            voxel_means_by_block: HashMap::from([(SAPLING, vec![0.0])]),
            surface_rules: Vec::new(),
        };
        let mut mirror = mirror_with(&[[0, 0, 0]], &[([1, 1, 1], SAPLING)]);
        let mut clock = GrowthClock::default();
        assert_eq!(clock.advance(&mirror, &rules, moment(1, 1)).len(), 1);
        mirror.journal_apply([0, 0, 0], [1, 1, 1], 0, &solid_table);
        assert!(clock.advance(&mirror, &rules, moment(4, 1)).is_empty());
        mirror.release_page([0, 0, 0]);
        let page_index = mirror.acquire_page([0, 0, 0]).unwrap();
        mirror.fill_empty(page_index, &solid_table);
        mirror.journal_apply([0, 0, 0], [2, 1, 1], SAPLING, &solid_table);
        mirror.journal_apply([0, 0, 0], [3, 1, 1], SAPLING, &solid_table);
        assert_eq!(clock.advance(&mirror, &rules, moment(7, 1)).len(), 2);
    }

    #[test]
    fn crowded_chunks_respect_the_firing_budget() {
        let blocks: Vec<([i32; 3], u32)> = (0..1024)
            .map(|column| ([column % 32, 1, column / 32], SAPLING))
            .collect();
        let mirror = mirror_with(&[[0, 0, 0], [1, 0, 0]], &blocks);
        let rules = GrowthRules {
            voxel_means_by_block: HashMap::from([(SAPLING, vec![0.0])]),
            surface_rules: Vec::new(),
        };
        let firings = GrowthClock::default().advance(&mirror, &rules, moment(1, 1));
        assert_eq!(firings.len(), MAX_GROWTH_FIRINGS_PER_RUN);
    }
}
