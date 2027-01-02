use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use vox_vpack::vegetation::{VegetationPlace, VegetationRules};

use crate::biome_lookup::{BiomeColumnSample, BiomeLookup};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_mirror::{MirrorChunkPage, MirrorManager, MirrorPageState};
use crate::voxel_multiblock::{MultiblockRegistry, prepare_large_areas};
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate, pack_voxel_edit};
use crate::voxel_water_settlement::{GeneratedWater, SettledWaterTile};
use crate::world_edits::WorldEditStore;

const CAVE_LIFE_BUDGET_MS: f64 = 1.0;
const CAVE_LIFE_MINIMUM_COVER: i32 = 5;
const HEIGHT_SAMPLE_STEP: i32 = 4;
const HEIGHT_SAMPLES_PER_AXIS: usize = (CHUNK_SIZE / HEIGHT_SAMPLE_STEP) as usize + 1;
const COLUMNS_PER_CHUNK: usize = (CHUNK_SIZE * CHUNK_SIZE) as usize;
const FACE_OFFSETS: [ChunkCoordinate; 6] = [
    [-1, 0, 0],
    [1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ChunkVersion {
    chunk_generation: u32,
    page_generation: u32,
}

struct ChunkSurroundings<'a> {
    page: &'a MirrorChunkPage,
    neighbors: [&'a MirrorChunkPage; 6],
}

struct SurfaceSamples {
    columns: Box<[BiomeColumnSample; HEIGHT_SAMPLES_PER_AXIS * HEIGHT_SAMPLES_PER_AXIS]>,
}

// cada palavra guarda uma coluna do chunk: bit y = celula (x, y, z)
struct ColumnFaces {
    open: u32,
    floors: u32,
    ceilings: u32,
    walls: u32,
}

pub(crate) struct CaveLife {
    rules: Arc<VegetationRules>,
    seed: u32,
    biomes: BiomeLookup,
    floor_blocks: Vec<u32>,
    is_natural_block: Vec<bool>,
    finished: HashMap<ChunkCoordinate, ChunkVersion>,
    scanned_state: Option<(u64, u64, ChunkCoordinate)>,
    scanned_water: GeneratedWater,
}

impl ChunkSurroundings<'_> {
    fn collect(
        mirror: &MirrorManager,
        coordinate: ChunkCoordinate,
    ) -> Option<ChunkSurroundings<'_>> {
        let page_at = |offset: ChunkCoordinate| {
            let near = std::array::from_fn(|axis| coordinate[axis] + offset[axis]);
            materialized_page(mirror, near)
        };
        let page = page_at([0; 3])?;
        let mut neighbors = [page; 6];
        for (neighbor, offset) in neighbors.iter_mut().zip(FACE_OFFSETS) {
            *neighbor = page_at(offset)?;
        }
        Some(ChunkSurroundings { page, neighbors })
    }

    fn column_faces(&self, local_x: usize, local_z: usize, covered: u32) -> ColumnFaces {
        let last = CHUNK_SIZE as usize - 1;
        let solid = self.page.solid[column_word(local_x, local_z)];
        let [west, east, below, above, north, south] = self.neighbors;
        let below_solid = below.solid[column_word(local_x, local_z)] >> 31;
        let above_solid = above.solid[column_word(local_x, local_z)] & 1;
        let side = |is_inside: bool, inner: [usize; 2], page: &MirrorChunkPage, outer: [usize; 2]| {
            if is_inside {
                self.page.solid[column_word(inner[0], inner[1])]
            } else {
                page.solid[column_word(outer[0], outer[1])]
            }
        };
        let walls = side(
            local_x > 0,
            [local_x.wrapping_sub(1), local_z],
            west,
            [last, local_z],
        ) | side(local_x < last, [local_x + 1, local_z], east, [0, local_z])
            | side(
                local_z > 0,
                [local_x, local_z.wrapping_sub(1)],
                north,
                [local_x, last],
            )
            | side(local_z < last, [local_x, local_z + 1], south, [local_x, 0]);
        let open = !solid & covered;
        ColumnFaces {
            open,
            floors: open & ((solid << 1) | below_solid),
            ceilings: open & ((solid >> 1) | (above_solid << 31)),
            walls: open & walls,
        }
    }

    fn block_near(&self, local: [i32; 3]) -> u16 {
        let mut page = self.page;
        for (neighbor, offset) in self.neighbors.iter().zip(FACE_OFFSETS) {
            let is_neighbor = (0..3).any(|axis| {
                offset[axis] != 0 && local[axis].div_euclid(CHUNK_SIZE) == offset[axis]
            });
            if is_neighbor {
                page = neighbor;
            }
        }
        let [x, y, z] = local.map(|value| value.rem_euclid(CHUNK_SIZE) as usize);
        page.ids[y | (z << 5) | (x << 10)]
    }
}

impl SurfaceSamples {
    fn collect(biomes: &mut BiomeLookup, coordinate: ChunkCoordinate) -> Option<Self> {
        let empty = BiomeColumnSample {
            biome_index: 0,
            height: 0,
        };
        let mut columns = Box::new([empty; HEIGHT_SAMPLES_PER_AXIS * HEIGHT_SAMPLES_PER_AXIS]);
        for (index, column) in columns.iter_mut().enumerate() {
            let sample_x = (index % HEIGHT_SAMPLES_PER_AXIS) as i32 * HEIGHT_SAMPLE_STEP;
            let sample_z = (index / HEIGHT_SAMPLES_PER_AXIS) as i32 * HEIGHT_SAMPLE_STEP;
            *column = biomes.column_info(
                coordinate[0] * CHUNK_SIZE + sample_x,
                coordinate[2] * CHUNK_SIZE + sample_z,
            )?;
        }
        Some(Self { columns })
    }

    fn highest(&self) -> i32 {
        self.columns
            .iter()
            .map(|column| column.height as i32)
            .max()
            .unwrap_or(i32::MIN)
    }

    fn at(&self, local_x: usize, local_z: usize) -> BiomeColumnSample {
        let step = HEIGHT_SAMPLE_STEP as usize;
        let first = local_x / step + (local_z / step) * HEIGHT_SAMPLES_PER_AXIS;
        let lowest = [
            first,
            first + 1,
            first + HEIGHT_SAMPLES_PER_AXIS,
            first + HEIGHT_SAMPLES_PER_AXIS + 1,
        ]
        .into_iter()
        .map(|index| self.columns[index].height)
        .min()
        .unwrap_or(0);
        BiomeColumnSample {
            biome_index: self.columns[first].biome_index,
            height: lowest,
        }
    }
}

impl CaveLife {
    pub(crate) fn from_assets(assets: &VoxelAssets) -> Option<Self> {
        if !assets.vegetation_rules.has_cave_species() {
            return None;
        }
        let biomes = BiomeLookup::from_assets(assets, None);
        if !biomes.has_cpu_worldgen() {
            return None;
        }
        let mut is_natural_block = vec![false; assets.block_names.len()];
        for biome in &assets.biomes.biomes {
            for block_id in [
                biome.bloco_superficie,
                biome.bloco_subsuperficie,
                biome.bloco_profundo,
            ] {
                if let Some(is_natural) = is_natural_block.get_mut(block_id as usize) {
                    *is_natural = block_id != 0;
                }
            }
        }
        let mut floor_blocks: Vec<u32> = assets
            .biomes
            .biomes
            .iter()
            .map(|biome| biome.bloco_superficie)
            .collect();
        for underground in &assets.underground_biomes.biomes {
            for block_id in [
                underground.deep_block,
                underground.floor_block,
                underground.subsurface_block,
                underground.wall_block,
                underground.ceiling_block,
            ] {
                if let Some(is_natural) = is_natural_block.get_mut(block_id as usize) {
                    *is_natural = block_id != 0;
                }
            }
            if underground.floor_block != 0
                && let Some(slot) = floor_blocks.get_mut(underground.biome_index as usize)
            {
                *slot = underground.floor_block;
            }
        }
        Some(Self {
            rules: Arc::clone(&assets.vegetation_rules),
            seed: assets.biomes.globals.semente,
            biomes,
            floor_blocks,
            is_natural_block,
            finished: HashMap::new(),
            scanned_state: None,
            scanned_water: GeneratedWater::default(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn update(
        &mut self,
        mirror: &MirrorManager,
        registry: &Mutex<MultiblockRegistry>,
        world_edits: &WorldEditStore,
        generated_water: Option<&GeneratedWater>,
        camera_chunk: ChunkCoordinate,
        world_revision: u64,
        chunk_generation: impl Fn(ChunkCoordinate) -> Option<u32>,
    ) -> Vec<(ChunkCoordinate, u32, Vec<u32>)> {
        let state = (
            mirror.stats_materialized_total as u64,
            world_revision,
            camera_chunk,
        );
        let is_same_water =
            generated_water.is_none_or(|water| water.is_same_as(&self.scanned_water));
        if self.scanned_state == Some(state) && is_same_water {
            return Vec::new();
        }
        let _zone = vox_tracy::zone_span("cave_vegetation");
        let start = Instant::now();
        self.finished
            .retain(|coordinate, _| mirror.pages.contains_key(coordinate));
        let mut waiting: Vec<(ChunkCoordinate, ChunkVersion)> = mirror
            .pages
            .iter()
            .filter_map(|(&coordinate, &page_index)| {
                let page = &mirror.pool[page_index];
                let version = ChunkVersion {
                    chunk_generation: chunk_generation(coordinate)?,
                    page_generation: page.generation,
                };
                (page.state == MirrorPageState::Materialized
                    && self.finished.get(&coordinate) != Some(&version))
                .then_some((coordinate, version))
            })
            .collect();
        waiting.sort_unstable_by_key(|(coordinate, _)| {
            let distance: i32 = (0..3)
                .map(|axis| (coordinate[axis] - camera_chunk[axis]).pow(2))
                .sum();
            (distance, *coordinate)
        });

        let mut planned = Vec::new();
        for (coordinate, version) in waiting {
            if start.elapsed().as_secs_f64() * 1000.0 >= CAVE_LIFE_BUDGET_MS {
                return planned;
            }
            let Some(edits) =
                self.plan_chunk(mirror, registry, world_edits, generated_water, coordinate)
            else {
                continue;
            };
            self.finished.insert(coordinate, version);
            if !edits.is_empty() {
                planned.push((coordinate, version.chunk_generation, edits));
            }
        }
        self.scanned_state = Some(state);
        self.scanned_water = generated_water.cloned().unwrap_or_default();
        planned
    }

    fn plan_chunk(
        &mut self,
        mirror: &MirrorManager,
        registry: &Mutex<MultiblockRegistry>,
        world_edits: &WorldEditStore,
        generated_water: Option<&GeneratedWater>,
        coordinate: ChunkCoordinate,
    ) -> Option<Vec<u32>> {
        let first_y = coordinate[1] * CHUNK_SIZE;
        let Some(samples) = SurfaceSamples::collect(&mut self.biomes, coordinate) else {
            return Some(Vec::new());
        };
        if first_y > samples.highest() - CAVE_LIFE_MINIMUM_COVER {
            return Some(Vec::new());
        }
        let surroundings = ChunkSurroundings::collect(mirror, coordinate)?;
        let water_tile = match generated_water {
            Some(water) => {
                Some(water.region_tile(coordinate[0] * CHUNK_SIZE, coordinate[2] * CHUNK_SIZE)?)
            }
            None => None,
        };
        let mut edits = Vec::new();
        let mut has_prepared_areas = false;
        for column in 0..COLUMNS_PER_CHUNK {
            let (local_x, local_z) = (column & 31, column >> 5);
            let surface = samples.at(local_x, local_z);
            let falling_water = water_tile.map_or(0, |tile| {
                falling_water_cells(
                    tile,
                    coordinate[0] * CHUNK_SIZE + local_x as i32,
                    coordinate[2] * CHUNK_SIZE + local_z as i32,
                    first_y,
                )
            });
            let covered = covered_cells(surface.height as i32 - CAVE_LIFE_MINIMUM_COVER, first_y)
                & !falling_water;
            if covered == 0 {
                continue;
            }
            let faces = surroundings.column_faces(local_x, local_z, covered);
            if faces.floors | faces.ceilings | faces.walls == 0 {
                continue;
            }
            if !has_prepared_areas {
                prepare_large_areas(registry, &[[coordinate[0], 0, coordinate[2]]]);
                has_prepared_areas = true;
            }
            self.plan_column(
                &surroundings,
                registry,
                world_edits,
                coordinate,
                [local_x as i32, local_z as i32],
                surface,
                &faces,
                &mut edits,
            );
        }
        Some(edits)
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_column(
        &self,
        surroundings: &ChunkSurroundings<'_>,
        registry: &Mutex<MultiblockRegistry>,
        world_edits: &WorldEditStore,
        coordinate: ChunkCoordinate,
        [local_x, local_z]: [i32; 2],
        surface: BiomeColumnSample,
        faces: &ColumnFaces,
        edits: &mut Vec<u32>,
    ) {
        let origin = coordinate.map(|value| value * CHUNK_SIZE);
        let world_at = |local_y: i32| {
            [
                origin[0] + local_x,
                origin[1] + local_y,
                origin[2] + local_z,
            ]
        };
        let cave_biome = |local_y: i32| {
            self.biomes
                .cave_biome_at_column(surface, world_at(local_y))
                .map(|biome_index| biome_index as u16)
        };
        let is_natural_support = |support: [i32; 3]| {
            let block_id = surroundings.block_near(support);
            self.is_natural_block
                .get(usize::from(block_id))
                .copied()
                .unwrap_or(false)
                && !is_edited(world_edits, std::array::from_fn(|axis| origin[axis] + support[axis]))
        };
        let is_free_of_structures =
            |local_y: i32| !registry.lock().is_covered_by_large_area(world_at(local_y));

        let mut occupied = 0u32;
        for local_y in set_bits(faces.floors | faces.ceilings | faces.walls) {
            let bit = 1u32 << local_y;
            let Some(biome_index) = cave_biome(local_y) else {
                continue;
            };
            let places = [
                (VegetationPlace::CaveFloor, faces.floors, [[0, -1, 0]; 4]),
                (VegetationPlace::CaveCeiling, faces.ceilings, [[0, 1, 0]; 4]),
                (
                    VegetationPlace::CaveWall,
                    faces.walls,
                    [[-1, 0, 0], [1, 0, 0], [0, 0, -1], [0, 0, 1]],
                ),
            ];
            let plant = places
                .into_iter()
                .filter(|&(_, cells, _)| cells & bit != 0)
                .find_map(|(place, _, supports)| {
                    let floor_block = u32::from(surroundings.block_near([local_x, local_y - 1, local_z]));
                    let plant = self.rules.cave_plant(
                        self.seed,
                        biome_index,
                        place,
                        world_at(local_y),
                        floor_block,
                    )?;
                    supports
                        .iter()
                        .any(|offset| {
                            is_natural_support([
                                local_x + offset[0],
                                local_y + offset[1],
                                local_z + offset[2],
                            ])
                        })
                        .then_some((place, plant))
                });
            let Some((place, plant)) = plant else {
                continue;
            };
            if !is_free_of_structures(local_y) {
                continue;
            }
            let direction = if place == VegetationPlace::CaveCeiling {
                -1
            } else {
                1
            };
            let height = if place == VegetationPlace::CaveWall {
                1
            } else {
                plant.height as i32
            };
            for step in 0..height {
                let plant_y = local_y + step * direction;
                if !(0..CHUNK_SIZE).contains(&plant_y)
                    || faces.open & (1 << plant_y) == 0
                    || occupied & (1 << plant_y) != 0
                    || surroundings.block_near([local_x, plant_y, local_z]) != 0
                    || is_edited(world_edits, world_at(plant_y))
                {
                    break;
                }
                occupied |= 1 << plant_y;
                edits.push(pack_voxel_edit(
                    gpu_voxel_index(local_x, plant_y, local_z),
                    u32::from(plant.block_id),
                ));
            }
        }
    }
}

fn materialized_page(
    mirror: &MirrorManager,
    coordinate: ChunkCoordinate,
) -> Option<&MirrorChunkPage> {
    mirror
        .pages
        .get(&coordinate)
        .map(|&page_index| &mirror.pool[page_index])
        .filter(|page| page.state == MirrorPageState::Materialized)
}

fn is_edited(world_edits: &WorldEditStore, world_voxel: [i32; 3]) -> bool {
    let (coordinate, voxel_index) = crate::voxel_edit::voxel_chunk_and_index(world_voxel);
    world_edits
        .chunk(coordinate)
        .is_some_and(|edits| edits.block(voxel_index as u16).is_some())
}

fn covered_cells(highest_covered: i32, first_y: i32) -> u32 {
    match highest_covered - first_y {
        count if count < 0 => 0,
        count if count >= CHUNK_SIZE - 1 => u32::MAX,
        count => (1u32 << (count + 1)) - 1,
    }
}

fn falling_water_cells(
    water_tile: &SettledWaterTile,
    world_x: i32,
    world_z: i32,
    first_y: i32,
) -> u32 {
    if water_tile.falling_water_depth(world_x, world_z) == 0.0 {
        return 0;
    }
    !covered_cells(water_tile.column_at(world_x, world_z).terrain_top, first_y)
}

fn set_bits(mut mask: u32) -> impl Iterator<Item = i32> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let bit = mask.trailing_zeros();
        mask &= mask - 1;
        Some(bit as i32)
    })
}

fn column_word(local_x: usize, local_z: usize) -> usize {
    local_z | (local_x << 5)
}

fn gpu_voxel_index(local_x: i32, local_y: i32, local_z: i32) -> u32 {
    (local_x | (local_z << 5) | (local_y << 10)) as u32
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bytemuck::Zeroable;

    use super::*;
    use crate::voxel_multiblock::MultiblockAssetsView;
    use crate::voxel_river_falls::{RiverFall, RiverFallBlock};

    const SOLID_BLOCK_TOP: usize = 8;
    const LOAD_ORDERS: [[i32; 3]; 3] = [[1, 1, 1], [-1, 1, -1], [1, -1, 1]];

    fn cave_world(
        assets: &VoxelAssets,
        life: &mut CaveLife,
        base: ChunkCoordinate,
        direction: [i32; 3],
    ) -> HashMap<ChunkCoordinate, Vec<u32>> {
        let rock = assets.biomes.biomes[0].bloco_profundo as u16;
        let mut solid_table = vec![false; assets.block_names.len()];
        solid_table[usize::from(rock)] = true;
        for &floor_block in &life.floor_blocks {
            solid_table[floor_block as usize] = true;
        }
        let mut hollow = vec![rock; crate::voxel_types::CHUNK_VOXEL_COUNT];
        for (index, block_id) in hollow.iter_mut().enumerate() {
            let y = index & 31;
            if (SOLID_BLOCK_TOP..24).contains(&y) {
                *block_id = 0;
            }
        }
        let registry = Mutex::new(MultiblockRegistry::new(
            MultiblockAssetsView::from_voxel_assets(assets),
        ));
        let world_edits = WorldEditStore::default();
        let mut mirror = MirrorManager::new(64, 1);
        let mut planned = HashMap::new();
        let ordered = |step: i32| if step > 0 { [-1, 0, 1] } else { [1, 0, -1] };
        for offset_x in ordered(direction[0]) {
            for offset_y in ordered(direction[1]) {
                for offset_z in ordered(direction[2]) {
                    let coordinate = [base[0] + offset_x, base[1] + offset_y, base[2] + offset_z];
                    let mut hollow = vec![rock; crate::voxel_types::CHUNK_VOXEL_COUNT];
                    for (index, block_id) in hollow.iter_mut().enumerate() {
                        let y = index & 31;
                        if (SOLID_BLOCK_TOP..24).contains(&y) {
                            *block_id = 0;
                        } else if y == SOLID_BLOCK_TOP - 1 {
                            let z = (index >> 5) & 31;
                            let x = index >> 10;
                            let world_x = coordinate[0] * CHUNK_SIZE + x as i32;
                            let world_y = coordinate[1] * CHUNK_SIZE + y as i32;
                            let world_z = coordinate[2] * CHUNK_SIZE + z as i32;
                            if let Some(biome) =
                                life.biomes.cave_biome_at(world_x, world_y + 1, world_z)
                            {
                                let floor = life.floor_blocks[biome as usize];
                                if floor != 0 {
                                    *block_id = floor as u16;
                                }
                            }
                        }
                    }
                    let page_index = mirror.acquire_page(coordinate).expect("page");
                    let slot = mirror.try_reserve_ring(coordinate, 1);
                    mirror.pool[page_index].ring_slot = slot;
                    mirror.materialize_from_ring(coordinate, 1, slot, true, &hollow, &solid_table);
                    loop {
                        let results =
                            life.update(&mirror, &registry, &world_edits, None, base, 0, |_| {
                                Some(1)
                            });
                        for (chunk, _, edits) in results {
                            for &edit in &edits {
                                let voxel_index = edit & 0x7FFF;
                                let world_voxel = [
                                    chunk[0] * CHUNK_SIZE + (voxel_index & 31) as i32,
                                    chunk[1] * CHUNK_SIZE + (voxel_index >> 10) as i32,
                                    chunk[2] * CHUNK_SIZE + ((voxel_index >> 5) & 31) as i32,
                                ];
                                mirror.journal_apply(chunk, world_voxel, edit >> 16, &solid_table);
                            }
                            planned.insert(chunk, edits);
                        }
                        if life.scanned_state.is_some_and(|state| {
                            state.0 == mirror.stats_materialized_total as u64
                        }) {
                            break;
                        }
                    }
                }
            }
        }
        planned
    }

    #[test]
    fn cave_life_is_the_same_in_every_loading_order() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        if !path.exists() {
            return;
        }
        let assets = VoxelAssets::load(&path).expect("game.vpack");
        let mut lookup = BiomeLookup::from_assets(&assets, None);
        let base = (0..128)
            .find_map(|step| {
                let column_x = step * 8;
                let column_z = step * 5;
                let surface =
                    lookup.column_info(column_x * CHUNK_SIZE + 16, column_z * CHUNK_SIZE + 16)?;
                [3, 2, 1].into_iter().find_map(|chunk_y| {
                    if surface.height as i32 <= (chunk_y + 1) * CHUNK_SIZE + CAVE_LIFE_MINIMUM_COVER
                    {
                        return None;
                    }
                    let biome = lookup.cave_biome_at_column(
                        surface,
                        [
                            column_x * CHUNK_SIZE + 16,
                            chunk_y * CHUNK_SIZE + SOLID_BLOCK_TOP as i32,
                            column_z * CHUNK_SIZE + 16,
                        ],
                    )?;
                    matches!(
                        lookup.biome_name(biome),
                        Some("core:gruta_de_musgo" | "core:gruta_de_cristal")
                    )
                    .then_some([column_x, chunk_y, column_z])
                })
            })
            .expect("terreno alto com bioma de caverna vegetado");
        let results: Vec<_> = LOAD_ORDERS
            .into_iter()
            .map(|direction| {
                let mut life = CaveLife::from_assets(&assets).expect("vegetacao de caverna");
                cave_world(&assets, &mut life, base, direction)
            })
            .collect();
        assert!(results[0].get(&base).is_some_and(|edits| !edits.is_empty()));
        assert_eq!(results[0], results[1]);
        assert_eq!(results[0], results[2]);
    }

    #[test]
    fn cave_plants_stay_out_of_the_falling_water() {
        let mut block = RiverFallBlock::zeroed();
        block.world_x = 4;
        block.world_z = 8;
        block.film_mask = 1 << 6;
        let fall = RiverFall {
            block,
            source_voxel: [0; 3],
        };
        let water = GeneratedWater::with_river_falls([0, 0], vec![fall]);
        let tile = water.region_tile(0, 0).unwrap();
        assert_eq!(falling_water_cells(tile, 6, 9, 0), !1);
        assert_eq!(falling_water_cells(tile, 6, 9, 32), u32::MAX);
        assert_eq!(falling_water_cells(tile, 6, 9, -32), 0);
        assert_eq!(falling_water_cells(tile, 5, 9, 0), 0);
    }

    #[test]
    fn covered_cells_stop_below_the_surface() {
        assert_eq!(covered_cells(31, 32), 0);
        assert_eq!(covered_cells(32, 32), 1);
        assert_eq!(covered_cells(35, 32), 0b1111);
        assert_eq!(covered_cells(500, 32), u32::MAX);
    }
}
