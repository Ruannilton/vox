use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use tracing::error;
use vox_vpack::vegetation::{
    VEGETATION_TILE_SIZE, VegetationColumn, VegetationContent, VegetationField, VegetationLayer,
    VegetationPlacement, VegetationRules,
};

use crate::voxel_edit::voxel_chunk_and_index;
use crate::voxel_hydrology_window::chunk_reads_region;
use crate::voxel_multiblock::{MultiblockRegistry, prepare_large_areas};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate, pack_voxel_edit};
use crate::voxel_vegetation_gpu::{
    VEGETATION_BATCHES_IN_FLIGHT, VEGETATION_TILES_PER_BATCH, VegetationDispatcher,
};
use crate::voxel_water_settlement::GeneratedWater;

const RESOLVE_BUDGET_MS: f64 = 2.0;
const RADIUS_MARGIN: i32 = 2;
const CANDIDATE_REACH: i32 = 3;
const CANDIDATE_TILES_BEFORE_DISCARD: usize = 384;

type Tile = [i32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VegetationStructure {
    pub(crate) definition_index: u32,
    pub(crate) anchor: [i32; 3],
    pub(crate) instance_seed: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ChunkVegetation {
    pub(crate) structures: Vec<VegetationStructure>,
    pub(crate) blocks: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WaitingChunk {
    pub(crate) coordinate: ChunkCoordinate,
    pub(crate) generation: u32,
}

#[derive(Clone, Copy, Debug)]
struct PlantedBlock {
    ground: [i32; 3],
    block_id: u16,
    height: u16,
}

#[derive(Default)]
struct TileVegetation {
    structures: Vec<VegetationStructure>,
    blocks: Option<Vec<PlantedBlock>>,
}

struct VegetationWorld {
    rules: Arc<VegetationRules>,
    field: VegetationField,
    tiles: HashMap<Tile, TileVegetation>,
    waiting_chunks: HashMap<Tile, HashMap<ChunkCoordinate, u32>>,
    waiting_coarse: HashMap<Tile, HashSet<ChunkCoordinate>>,
    ready_chunks: Vec<WaitingChunk>,
    dirty_coarse: Vec<ChunkCoordinate>,
}

pub(crate) struct VegetationManager {
    world: VegetationWorld,
    dispatcher: VegetationDispatcher,
    requested: HashSet<Tile>,
    offsets: Vec<(Tile, bool)>,
    cursor: usize,
    center: Option<Tile>,
    is_settled: bool,
}

impl VegetationManager {
    pub(crate) fn new(
        rules: Arc<VegetationRules>,
        seed: u32,
        dispatcher: VegetationDispatcher,
        full_radius: u32,
        coarse_radius: u32,
    ) -> Self {
        Self {
            world: VegetationWorld::new(rules, seed),
            dispatcher,
            requested: HashSet::new(),
            offsets: tile_offsets(full_radius as i32, coarse_radius as i32),
            cursor: 0,
            center: None,
            is_settled: false,
        }
    }

    pub(crate) fn update(
        &mut self,
        registry: &Mutex<MultiblockRegistry>,
        camera_chunk: ChunkCoordinate,
        generated_water: &GeneratedWater,
        is_terrain_ready: impl FnMut(ChunkCoordinate) -> bool,
    ) {
        let _zone = vox_tracy::zone_span("vegetation_update");
        let center = [camera_chunk[0], camera_chunk[2]];
        self.dispatcher.collect(|tile, mut columns| {
            restrict_to_water(&self.world.rules, generated_water, tile, &mut columns);
            self.requested.remove(&tile);
            self.world.field.insert(tile, columns);
            self.is_settled = false;
        });
        if self.center != Some(center) {
            self.recenter(center);
        }
        if self.is_settled {
            return;
        }
        let missing_tiles = self.resolve_tiles(registry, center, is_terrain_ready);
        self.request_tiles(missing_tiles);
        self.discard_used_candidates(center);
    }

    pub(crate) fn restart(&mut self) {
        self.is_settled = false;
    }

    pub(crate) fn reads_region(&self, region: [i32; 2]) -> bool {
        self.requested
            .iter()
            .any(|tile| chunk_reads_region([tile[0], 0, tile[1]], region))
    }

    pub(crate) fn has_work(&self) -> bool {
        self.dispatcher.has_ready_batch()
            || (!self.is_settled
                && !self.dispatcher.has_in_flight()
                && self.dispatcher.compiled_pipeline().is_some())
    }

    pub(crate) fn has_in_flight(&self) -> bool {
        self.dispatcher.has_in_flight() || self.dispatcher.is_compiling()
    }

    pub(crate) fn wait_all_in_flight(&self) {
        self.dispatcher.wait_all_in_flight();
    }

    pub(crate) fn chunk_vegetation(
        &mut self,
        coordinate: ChunkCoordinate,
    ) -> Option<ChunkVegetation> {
        self.world.chunk_vegetation(coordinate)
    }

    pub(crate) fn wait_for_chunk(&mut self, chunk: WaitingChunk) {
        self.world.wait_for_chunk(chunk);
    }

    pub(crate) fn coarse_structures(
        &mut self,
        coordinate: ChunkCoordinate,
    ) -> Vec<VegetationStructure> {
        self.world.coarse_structures(coordinate)
    }

    pub(crate) fn take_ready_chunks(&mut self) -> Vec<WaitingChunk> {
        std::mem::take(&mut self.world.ready_chunks)
    }

    pub(crate) fn return_ready_chunks(&mut self, chunks: Vec<WaitingChunk>) {
        self.world.ready_chunks.extend(chunks);
    }

    pub(crate) fn take_dirty_coarse(&mut self) -> Vec<ChunkCoordinate> {
        std::mem::take(&mut self.world.dirty_coarse)
    }

    fn recenter(&mut self, center: Tile) {
        self.center = Some(center);
        self.cursor = 0;
        self.is_settled = false;
        let radius = self
            .offsets
            .last()
            .map_or(0, |(offset, _)| squared_length(*offset))
            .isqrt()
            + RADIUS_MARGIN;
        self.world
            .retain(|tile| squared_length(difference(tile, center)) <= radius * radius);
    }

    fn resolve_tiles(
        &mut self,
        registry: &Mutex<MultiblockRegistry>,
        center: Tile,
        mut is_terrain_ready: impl FnMut(ChunkCoordinate) -> bool,
    ) -> Vec<Tile> {
        let _zone = vox_tracy::zone_span("vegetation_resolve");
        let start = Instant::now();
        let request_capacity = if self.dispatcher.can_submit() {
            VEGETATION_TILES_PER_BATCH
        } else {
            0
        };
        let mut missing_tiles = Vec::new();
        let mut is_settled = true;
        let mut has_blocked_tile = false;
        for index in self.cursor..self.offsets.len() {
            let (offset, needs_blocks) = self.offsets[index];
            let tile = [center[0] + offset[0], center[1] + offset[1]];
            if !self.world.is_resolved(tile, needs_blocks) {
                if !is_terrain_ready([tile[0], 0, tile[1]]) {
                    has_blocked_tile = true;
                    continue;
                }
                let mut wanted_tiles: Vec<Tile> = neighbourhood(tile)
                    .filter(|near| !self.world.field.contains(*near))
                    .collect();
                if wanted_tiles.is_empty() {
                    wanted_tiles
                        .extend(self.world.resolve_tile(registry, tile, needs_blocks).err());
                }
                is_settled &= wanted_tiles.is_empty();
                for wanted in wanted_tiles {
                    if !self.requested.contains(&wanted) && !missing_tiles.contains(&wanted) {
                        missing_tiles.push(wanted);
                    }
                }
                let is_over_budget = start.elapsed().as_secs_f64() * 1000.0 >= RESOLVE_BUDGET_MS;
                if missing_tiles.len() >= request_capacity.max(1) || is_over_budget {
                    is_settled &= index + 1 == self.offsets.len();
                    break;
                }
            }
            if is_settled && !has_blocked_tile {
                self.cursor = index + 1;
            }
        }
        self.is_settled = is_settled;
        missing_tiles.truncate(request_capacity);
        missing_tiles
    }

    fn request_tiles(&mut self, tiles: Vec<Tile>) {
        if tiles.is_empty() || !self.dispatcher.can_submit() {
            return;
        }
        self.requested.extend(&tiles);
        if let Err(submit_error) = self.dispatcher.submit(tiles) {
            error!("falha ao pedir candidatas de vegetacao: {submit_error}");
        }
    }

    fn discard_used_candidates(&mut self, center: Tile) {
        if !self.is_settled
            && self.world.field.tile_count()
                < CANDIDATE_TILES_BEFORE_DISCARD
                    + VEGETATION_BATCHES_IN_FLIGHT * VEGETATION_TILES_PER_BATCH
        {
            return;
        }
        let unresolved: HashSet<Tile> = self.offsets[self.cursor..]
            .iter()
            .map(|&(offset, needs_blocks)| {
                ([center[0] + offset[0], center[1] + offset[1]], needs_blocks)
            })
            .filter(|&(tile, needs_blocks)| !self.world.is_resolved(tile, needs_blocks))
            .map(|(tile, _)| tile)
            .collect();
        self.world.field.retain(|tile| {
            (-CANDIDATE_REACH..=CANDIDATE_REACH).any(|offset_x| {
                (-CANDIDATE_REACH..=CANDIDATE_REACH)
                    .any(|offset_z| unresolved.contains(&[tile[0] + offset_x, tile[1] + offset_z]))
            })
        });
    }
}

impl VegetationWorld {
    fn new(rules: Arc<VegetationRules>, seed: u32) -> Self {
        Self {
            rules,
            field: VegetationField::new(seed),
            tiles: HashMap::new(),
            waiting_chunks: HashMap::new(),
            waiting_coarse: HashMap::new(),
            ready_chunks: Vec::new(),
            dirty_coarse: Vec::new(),
        }
    }

    fn is_resolved(&self, tile: Tile, needs_blocks: bool) -> bool {
        self.tiles
            .get(&tile)
            .is_some_and(|resolved| !needs_blocks || resolved.blocks.is_some())
    }

    fn is_column_ready(&self, column: Tile) -> bool {
        self.is_resolved(column, true)
            && neighbourhood(column).all(|tile| self.is_resolved(tile, false))
    }

    fn resolve_tile(
        &mut self,
        registry: &Mutex<MultiblockRegistry>,
        tile: Tile,
        needs_blocks: bool,
    ) -> Result<(), Tile> {
        let has_structures = self.is_resolved(tile, false);
        let structures = if has_structures {
            Vec::new()
        } else {
            self.field
                .resolve(&self.rules, tile, VegetationLayer::Structures)
                .map_err(|missing| missing.0)?
        };
        let blocks = if needs_blocks {
            Some(
                self.field
                    .resolve(&self.rules, tile, VegetationLayer::Blocks)
                    .map_err(|missing| missing.0)?,
            )
        } else {
            None
        };
        prepare_large_areas(registry, &[[tile[0], 0, tile[1]]]);
        let mut registry = registry.lock();
        let mut is_free =
            |placement: &VegetationPlacement| !registry.is_blocked_for_vegetation(placement.ground);
        let structures: Vec<VegetationStructure> = structures
            .iter()
            .filter(|placement| is_free(placement))
            .filter_map(|placement| self.planted_structure(placement))
            .collect();
        let blocks = blocks.map(|placements| {
            placements
                .iter()
                .filter(|placement| is_free(placement))
                .filter_map(|placement| self.planted_block(placement))
                .collect()
        });
        let entry = self.tiles.entry(tile).or_default();
        if !has_structures {
            entry.structures = structures;
        }
        if blocks.is_some() {
            entry.blocks = blocks;
        }
        self.release_waiting_chunks(tile);
        if !has_structures {
            self.release_waiting_coarse(&mut registry, tile);
        }
        Ok(())
    }

    fn chunk_vegetation(&self, coordinate: ChunkCoordinate) -> Option<ChunkVegetation> {
        let column = [coordinate[0], coordinate[2]];
        if !self.is_column_ready(column) {
            return None;
        }
        let first_y = coordinate[1] * CHUNK_SIZE;
        let last_y = first_y + CHUNK_SIZE - 1;
        let mut blocks = Vec::new();
        for planted in self.tiles[&column].blocks.iter().flatten() {
            let [world_x, ground_y, world_z] = planted.ground;
            let top_y = ground_y + i32::from(planted.height);
            for world_y in (ground_y + 1).max(first_y)..=top_y.min(last_y) {
                let (_, voxel_index) = voxel_chunk_and_index([world_x, world_y, world_z]);
                blocks.push(pack_voxel_edit(voxel_index, u32::from(planted.block_id)));
            }
        }
        Some(ChunkVegetation {
            structures: self.structures_around(column),
            blocks,
        })
    }

    fn structures_around(&self, column: Tile) -> Vec<VegetationStructure> {
        neighbourhood(column)
            .filter_map(|tile| self.tiles.get(&tile))
            .flat_map(|resolved| resolved.structures.iter().copied())
            .collect()
    }

    fn coarse_structures(&mut self, coordinate: ChunkCoordinate) -> Vec<VegetationStructure> {
        let column = [coordinate[0], coordinate[2]];
        if !neighbourhood(column).all(|tile| self.is_resolved(tile, false)) {
            self.waiting_coarse
                .entry(column)
                .or_default()
                .insert(coordinate);
        }
        self.structures_around(column)
    }

    fn wait_for_chunk(&mut self, chunk: WaitingChunk) {
        let column = [chunk.coordinate[0], chunk.coordinate[2]];
        if self.is_column_ready(column) {
            self.ready_chunks.push(chunk);
        } else {
            self.waiting_chunks
                .entry(column)
                .or_default()
                .insert(chunk.coordinate, chunk.generation);
        }
    }

    fn release_waiting_chunks(&mut self, tile: Tile) {
        for column in neighbourhood(tile) {
            if !self.waiting_chunks.contains_key(&column) || !self.is_column_ready(column) {
                continue;
            }
            let released = self.waiting_chunks.remove(&column).into_iter().flatten();
            self.ready_chunks
                .extend(released.map(|(coordinate, generation)| WaitingChunk {
                    coordinate,
                    generation,
                }));
        }
    }

    fn release_waiting_coarse(&mut self, registry: &mut MultiblockRegistry, tile: Tile) {
        for column in neighbourhood(tile) {
            let Some(waiting) = self.waiting_coarse.get(&column) else {
                continue;
            };
            let structures = &self.tiles[&tile].structures;
            self.dirty_coarse
                .extend(waiting.iter().copied().filter(|&coordinate| {
                    structures
                        .iter()
                        .any(|structure| registry.vegetation_touches_chunk(structure, coordinate))
                }));
            if neighbourhood(column).all(|near| self.is_resolved(near, false)) {
                self.waiting_coarse.remove(&column);
            }
        }
    }

    fn retain(&mut self, keep: impl Fn(Tile) -> bool) {
        self.field.retain(&keep);
        self.tiles.retain(|&tile, _| keep(tile));
        self.waiting_chunks.retain(|&tile, _| keep(tile));
        self.waiting_coarse.retain(|&tile, _| keep(tile));
    }

    fn planted_structure(&self, placement: &VegetationPlacement) -> Option<VegetationStructure> {
        match self.rules.species[placement.species_index as usize].content {
            VegetationContent::Structure { structure_index } => Some(VegetationStructure {
                definition_index: structure_index,
                anchor: placement.ground,
                instance_seed: placement.instance_seed,
            }),
            VegetationContent::Block { .. } => None,
        }
    }

    fn planted_block(&self, placement: &VegetationPlacement) -> Option<PlantedBlock> {
        let species = &self.rules.species[placement.species_index as usize];
        match species.content {
            VegetationContent::Block { block_id, .. } => Some(PlantedBlock {
                ground: placement.ground,
                block_id,
                height: species.block_height(placement) as u16,
            }),
            VegetationContent::Structure { .. } => None,
        }
    }
}

fn restrict_to_water(
    rules: &VegetationRules,
    generated_water: &GeneratedWater,
    tile: Tile,
    columns: &mut [VegetationColumn],
) {
    let origin = tile.map(|coordinate| coordinate * VEGETATION_TILE_SIZE);
    let water_tile = generated_water.region_tile(origin[0], origin[1]);
    for (column_index, column) in columns.iter_mut().enumerate() {
        if column.candidates == 0 {
            continue;
        }
        let world_x = origin[0] + (column_index as i32 & 31);
        let world_z = origin[1] + (column_index as i32 >> 5);
        let water_depth = water_tile.map_or(0.0, |water_tile| {
            water_tile
                .column_at(world_x, world_z)
                .water_depth(i32::from(column.height))
                .max(water_tile.falling_water_depth(world_x, world_z))
        });
        column.restrict_to_water_depth(rules, water_depth);
    }
}

fn tile_offsets(full_radius: i32, coarse_radius: i32) -> Vec<(Tile, bool)> {
    let block_radius = full_radius + RADIUS_MARGIN;
    let radius = full_radius.max(coarse_radius) + RADIUS_MARGIN;
    let mut offsets: Vec<(Tile, bool)> = (-radius..=radius)
        .flat_map(|x| (-radius..=radius).map(move |z| [x, z]))
        .filter(|&offset| squared_length(offset) <= radius * radius)
        .map(|offset| {
            (
                offset,
                squared_length(offset) <= block_radius * block_radius,
            )
        })
        .collect();
    offsets.sort_by_key(|&(offset, _)| squared_length(offset));
    offsets
}

fn neighbourhood(tile: Tile) -> impl Iterator<Item = Tile> {
    (-1..=1).flat_map(move |offset_x| {
        (-1..=1).map(move |offset_z| [tile[0] + offset_x, tile[1] + offset_z])
    })
}

fn difference(first: Tile, second: Tile) -> Tile {
    [first[0] - second[0], first[1] - second[1]]
}

fn squared_length(offset: Tile) -> i32 {
    offset[0] * offset[0] + offset[1] * offset[1]
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use vox_vpack::vegetation::{
        VEGETATION_TILE_COLUMNS, VEGETATION_WATER_DISTANCE_LIMIT, VegetationSite,
    };

    use super::*;
    use crate::voxel_assets::VoxelAssets;
    use crate::voxel_multiblock::MultiblockAssetsView;

    const SEED: u32 = 13388;

    struct TestWorld {
        world: VegetationWorld,
        registry: Mutex<MultiblockRegistry>,
        biome_index: u32,
        surface_block: u32,
    }

    impl TestWorld {
        fn core(biome_index: u32) -> Option<Self> {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
            if !path.exists() {
                return None;
            }
            let assets = VoxelAssets::load(&path).expect("game.vpack");
            Some(Self {
                world: VegetationWorld::new(Arc::clone(&assets.vegetation_rules), SEED),
                registry: Mutex::new(MultiblockRegistry::new(
                    MultiblockAssetsView::from_voxel_assets(&assets),
                )),
                biome_index,
                surface_block: assets.biomes.biomes[biome_index as usize].bloco_superficie,
            })
        }

        fn resolve(&mut self, tile: Tile, needs_blocks: bool) {
            while let Err(missing) = self.world.resolve_tile(&self.registry, tile, needs_blocks) {
                let columns = self.columns(missing);
                self.world.field.insert(missing, columns);
            }
        }

        fn sea_columns(&self, tile: Tile) -> Box<[VegetationColumn]> {
            let species_count = self.world.rules.biome_species[self.biome_index as usize].len();
            let mut columns = self.columns(tile);
            for (column_index, column) in columns.iter_mut().enumerate() {
                if column_index % 7 == 0 {
                    column.candidates = (1 << species_count) - 1;
                }
            }
            columns
        }

        fn columns(&self, tile: Tile) -> Box<[VegetationColumn]> {
            (0..VEGETATION_TILE_COLUMNS as i32)
                .map(|column| {
                    let position = [
                        tile[0] * VEGETATION_TILE_SIZE + (column & 31),
                        tile[1] * VEGETATION_TILE_SIZE + (column >> 5),
                    ];
                    let site = VegetationSite {
                        height: 150,
                        biome_index: self.biome_index,
                        surface_block: self.surface_block,
                        slope: 0.0,
                        temperature: 0.0,
                        humidity: 0.0,
                        water_distance: VEGETATION_WATER_DISTANCE_LIMIT,
                        water_depth: 0.0,
                    };
                    VegetationColumn {
                        height: site.height as u16,
                        biome_index: site.biome_index as u16,
                        water_blocks: 0,
                        candidates: self.world.rules.site_candidates(SEED, position, &site),
                    }
                })
                .collect()
        }
    }

    #[test]
    fn chunk_waits_for_every_tile_that_reaches_it() {
        let Some(mut test_world) = TestWorld::core(0) else {
            return;
        };
        let chunk = WaitingChunk {
            coordinate: [0, 4, 0],
            generation: 7,
        };
        test_world.world.wait_for_chunk(chunk);
        for tile in neighbourhood([0, 0]) {
            assert!(test_world.world.ready_chunks.is_empty());
            assert!(
                test_world
                    .world
                    .chunk_vegetation(chunk.coordinate)
                    .is_none()
            );
            test_world.resolve(tile, tile == [0, 0]);
        }
        assert_eq!(test_world.world.ready_chunks, [chunk]);
        assert!(
            test_world
                .world
                .chunk_vegetation(chunk.coordinate)
                .is_some()
        );
    }

    #[test]
    fn coarse_chunk_stamped_early_is_redone_when_its_trees_arrive() {
        for biome_index in 0..8 {
            let Some(mut test_world) = TestWorld::core(biome_index) else {
                return;
            };
            let coordinates: Vec<ChunkCoordinate> = (4..7).map(|y| [0, y, 0]).collect();
            let early: Vec<_> = coordinates
                .iter()
                .map(|&coordinate| test_world.world.coarse_structures(coordinate).len())
                .collect();
            assert_eq!(early, [0, 0, 0]);
            for tile in neighbourhood([0, 0]) {
                test_world.resolve(tile, false);
            }
            let trees = test_world.world.coarse_structures([0, 4, 0]);
            let mut registry = test_world.registry.lock();
            for coordinate in coordinates {
                let has_tree = trees
                    .iter()
                    .any(|tree| registry.vegetation_touches_chunk(tree, coordinate));
                assert_eq!(
                    test_world.world.dirty_coarse.contains(&coordinate),
                    has_tree
                );
            }
        }
    }

    #[test]
    fn reloaded_tiles_repeat_the_same_vegetation() {
        for biome_index in 0..8 {
            let Some(mut first) = TestWorld::core(biome_index) else {
                return;
            };
            let mut second = TestWorld::core(biome_index).unwrap();
            let tiles: Vec<Tile> = neighbourhood([0, 0]).collect();
            for &tile in &tiles {
                first.resolve(tile, true);
            }
            for &tile in tiles.iter().rev() {
                second.resolve(tile, true);
            }
            second.world.retain(|tile| tile != [0, 0]);
            second.resolve([0, 0], true);
            let expected = first.world.chunk_vegetation([0, 4, 0]).unwrap();
            let repeated = second.world.chunk_vegetation([0, 4, 0]).unwrap();
            assert_eq!(expected.structures, repeated.structures);
            assert_eq!(expected.blocks, repeated.blocks);
        }
    }

    #[test]
    fn sea_plants_stay_between_the_seabed_and_the_surface() {
        const WATER_REGION: [i32; 2] = [0, 0];
        const GROUND_HEIGHT: i16 = 150;
        let ocean = |test_world: &TestWorld| {
            test_world
                .world
                .rules
                .species
                .iter()
                .position(|species| species.name == "core:kelp")
                .map(|kelp| {
                    test_world
                        .world
                        .rules
                        .biome_species
                        .iter()
                        .position(|members| members.contains(&(kelp as u16)))
                        .unwrap()
                })
        };
        let Some(biome_index) = TestWorld::core(0).as_ref().and_then(ocean) else {
            return;
        };
        let mut planted_counts = Vec::new();
        for water_blocks in [0, 5, 20] {
            let mut test_world = TestWorld::core(biome_index as u32).unwrap();
            let surface_y = GROUND_HEIGHT + 1 + water_blocks;
            let water = GeneratedWater::uniform(WATER_REGION, GROUND_HEIGHT, surface_y as u16);
            for tile in (0..10).flat_map(|x| (0..10).map(move |z| [x, z])) {
                let mut columns = test_world.sea_columns(tile);
                restrict_to_water(&test_world.world.rules, &water, tile, &mut columns);
                test_world.world.field.insert(tile, columns);
            }
            let mut planted_count = 0;
            for tile in (3..7).flat_map(|x| (3..7).map(move |z| [x, z])) {
                test_world.resolve(tile, true);
                for planted in test_world.world.tiles[&tile].blocks.iter().flatten() {
                    assert!(planted.height <= water_blocks as u16);
                    planted_count += 1;
                }
            }
            planted_counts.push(planted_count);
        }
        assert_eq!(planted_counts[0], 0);
        assert!(
            planted_counts[1..].iter().all(|&count| count > 100),
            "{planted_counts:?}"
        );
    }
}
