use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use vox_vpack::hydrology::{
    HYDRO_WATER_KIND_DRY, HYDRO_WATER_KIND_OCEAN, HydroTile, HydroTileSample,
    build_hydro_tile_with_sampler, carve_generated_height, hydrology_region_coord,
    sample_generated_water,
};
use vox_vpack::vegetation::{
    MissingVegetationTile, VEGETATION_TILE_COLUMNS, VEGETATION_TILE_SIZE,
    VEGETATION_WATER_DISTANCE_LIMIT, VegetationColumn, VegetationCondition, VegetationField,
    VegetationLayer, VegetationPlacement, VegetationRules, VegetationSite,
};
use vox_vpack::{
    BIOME_MAX_HEIGHT, BIOME_MIN_HEIGHT, BiomeDefinition, BiomeGlobals, BiomeNoiseLayer,
    CompiledNoiseGraphs, NOISE_GRAPH_INVALID_ID, biome_height, worldgen_climate_cpu,
    worldgen_column_and_climate_cpu, worldgen_column_cpu,
};

use crate::model::{ModProject, StaticStructureAsset};
use crate::noise_preview::{build_vpack_biomes_with_graphs, compile_project_graphs};
use crate::vegetation_model::{VegetationAsset, VegetationTargetKind};
use crate::vegetation_rules::{CompiledVegetation, canonical_name, compile_project_vegetation};

pub(crate) const VEGETATION_MAP_SIDES: [i32; 3] = [128, 256, 512];
pub(crate) const VEGETATION_MAP_PIXELS: u32 = 1024;
pub(crate) const SELECTED_PLANT_COLOR: [u8; 3] = [0xF2, 0xB5, 0x44];

const WATER_FLUID_ID: u8 = 1;
const MIN_PLANT_MARKER_PIXELS: i32 = 4;
const MIN_STRUCTURE_MARKER_PIXELS: i32 = 10;
const HEIGHT_SIDE: i32 = VEGETATION_TILE_SIZE + 2;
const WET_SIDE: i32 = 24;
const WET_MARGIN: i32 = 32;
const WET_REACH: i32 = 9;
const WET_TEXEL_SIZE: i32 = 4;
const MAX_CACHED_TILES: usize = 1600;
const MAX_WORKER_THREADS: usize = 8;
const BIOME_SEARCH_STEP: i32 = 64;
const BIOME_SEARCH_RINGS: i32 = 96;
const RINGS_PER_COVERAGE_STEP: i32 = 14;
const SIMULATED_HEIGHT_ABOVE_SEA: f32 = 14.0;
const SIMULATED_AMPLITUDE: f32 = 12.0;
const SIMULATED_FREQUENCY: f32 = 0.008;
const DEFAULT_LEAF_COLOR: [f32; 3] = [0.24, 0.42, 0.2];
const WATER_COLOR: [f32; 3] = [0.16, 0.36, 0.55];
const LEAF_WORDS: [&str; 4] = ["leaves", "leaf", "folha", "copa"];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum VegetationMapPlace {
    SpeciesBiome,
    WorldOrigin,
    Biome(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VegetationMapParams {
    pub(crate) place: VegetationMapPlace,
    pub(crate) offset: [i32; 2],
    pub(crate) side: i32,
    pub(crate) seed: u32,
    pub(crate) selected_asset: Option<usize>,
    pub(crate) dims_rejected_ground: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct VegetationMapColumn {
    pub(crate) height: i32,
    pub(crate) biome_index: usize,
    pub(crate) surface_block: usize,
    pub(crate) water_depth: f32,
    pub(crate) plant: Option<usize>,
    pub(crate) unmet_condition: Option<VegetationCondition>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SelectedSpeciesStats {
    pub(crate) accepted_columns: usize,
    pub(crate) drawn_columns: usize,
    pub(crate) rejected_columns: Vec<(VegetationCondition, usize)>,
}

#[derive(Clone, Debug)]
pub(crate) struct VegetationMap {
    pub(crate) origin: [i32; 2],
    pub(crate) side: i32,
    pub(crate) columns: Vec<VegetationMapColumn>,
    pub(crate) bgra: Vec<u8>,
    pub(crate) plant_counts: Vec<(usize, usize)>,
    pub(crate) selected: Option<SelectedSpeciesStats>,
    pub(crate) biome_names: Arc<[String]>,
    pub(crate) block_names: Arc<[String]>,
    pub(crate) notes: Vec<String>,
}

pub(crate) struct VegetationMapSource {
    params: VegetationMapParams,
    compiled: CompiledVegetation,
    terrain: TerrainGenerator,
    wanted_ground: WantedGround,
    plant_sprites: Vec<PlantSprite>,
    block_colors: Vec<[f32; 3]>,
    notes: Vec<String>,
}

#[derive(Default)]
pub(crate) struct VegetationTerrainCache {
    key: u64,
    hydro_tiles: HashMap<[i32; 2], Arc<HydroTile>>,
    tiles: HashMap<[i32; 2], Arc<TerrainTile>>,
    centers: HashMap<WantedGround, Option<[i32; 2]>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct WantedGround {
    biomes: Vec<usize>,
    altitude: [Option<i32>; 2],
}

struct TerrainGenerator {
    globals: BiomeGlobals,
    biomes: Vec<BiomeDefinition>,
    layers: Vec<BiomeNoiseLayer>,
    graphs: CompiledNoiseGraphs,
    surface_blocks: Vec<[usize; 2]>,
    has_water: bool,
    simulated_biome: Option<SimulatedBiome>,
}

#[derive(Clone, Copy)]
struct SimulatedBiome {
    biome_index: usize,
    definition: BiomeDefinition,
    surface_block: Option<usize>,
    climate: [f32; 2],
}

#[derive(Clone, Copy, Default)]
struct TerrainColumn {
    height: i32,
    biome_index: usize,
    surface_block: usize,
    slope: f32,
    climate: [f32; 2],
    water_distance: f32,
    water_depth: f32,
}

struct TerrainTile {
    columns: Vec<TerrainColumn>,
}

enum PlantSprite {
    Dot([f32; 3]),
    Canopy {
        origin: [i32; 2],
        side: [i32; 2],
        colors: Vec<Option<[f32; 3]>>,
    },
}

struct MapCanvas {
    pixels_per_block: i32,
    side: i32,
    colors: Vec<[f32; 3]>,
}

impl VegetationMapSource {
    pub(crate) fn collect(project: &ModProject, params: VegetationMapParams) -> Self {
        let compiled = compile_project_vegetation(project);
        let mod_id = &project.manifest.id;
        let graphs = compile_project_graphs(project);
        let (globals, biomes, layers) =
            build_vpack_biomes_with_graphs(project, params.seed, graphs.as_ref());
        let block_index = |name: &str| {
            let canonical = canonical_name(mod_id, name);
            compiled.block_names.iter().position(|block| *block == canonical).unwrap_or(0)
        };
        let surface_blocks = project
            .biomes
            .iter()
            .map(|biome| [block_index(&biome.surface_block), block_index(&biome.deep_block)])
            .collect();
        let has_standard_generator = uses_standard_generator(project);
        let mut notes = Vec::new();
        if !has_standard_generator {
            notes.push(
                "Este mod gera o mundo com um gerador próprio em Slang. O mapa usa o terreno padrão e pode diferir do jogo."
                    .to_string(),
            );
        }
        let wanted_ground = wanted_ground_for(project, &compiled, &params);
        let mut terrain = TerrainGenerator {
            globals,
            biomes,
            layers,
            graphs: graphs.unwrap_or_default(),
            surface_blocks,
            has_water: has_standard_generator,
            simulated_biome: None,
        };
        if let Some(&biome_index) = wanted_ground.biomes.first()
            && biome_index >= project.biomes.len()
        {
            terrain.simulate_external_biome(biome_index, &compiled, params.selected_asset);
            notes.push(format!(
                "O bioma '{}' é de outro mod. O mapa usa um terreno simulado, com o solo e o clima que a espécie pede.",
                compiled.biome_names[biome_index]
            ));
        } else if project.biomes.is_empty() {
            notes.push("O mod não tem biomas, então nada nasce no mapa.".to_string());
        }
        let block_colors = compiled
            .block_names
            .iter()
            .map(|name| rgb_of(project.block_preview_color(name)))
            .collect();
        let plant_sprites = compiled
            .asset_of_species
            .iter()
            .map(|&asset| PlantSprite::for_species(project, &project.vegetation[asset]))
            .collect();
        Self {
            params,
            compiled,
            terrain,
            wanted_ground,
            plant_sprites,
            block_colors,
            notes,
        }
    }

    pub(crate) fn problems_of_selected(&self) -> Vec<String> {
        self.params
            .selected_asset
            .into_iter()
            .flat_map(|asset| self.compiled.problems_of(asset))
            .map(|problem| problem.message.clone())
            .collect()
    }

    pub(crate) fn generate(mut self, cache: &mut VegetationTerrainCache) -> VegetationMap {
        cache.prepare(&self.terrain);
        let center = self.locate_center(cache);
        let half_side = self.params.side / 2;
        let origin = [0, 1].map(|axis| center[axis] + self.params.offset[axis] - half_side);
        let first_tile = origin.map(|coordinate| coordinate.div_euclid(VEGETATION_TILE_SIZE));
        let last_tile = origin
            .map(|coordinate| (coordinate + self.params.side - 1).div_euclid(VEGETATION_TILE_SIZE));
        cache.build_area(
            &self.terrain,
            first_tile.map(|coordinate| coordinate - 2),
            last_tile.map(|coordinate| coordinate + 2),
        );

        let rules = &self.compiled.rules;
        let mut field = VegetationField::new(self.params.seed);
        let mut placements = Vec::new();
        for layer in [VegetationLayer::Blocks, VegetationLayer::Structures] {
            let ring = i32::from(layer == VegetationLayer::Structures);
            for tile_z in first_tile[1] - ring..=last_tile[1] + ring {
                for tile_x in first_tile[0] - ring..=last_tile[0] + ring {
                    placements.extend(resolve_tile(
                        &mut field,
                        rules,
                        cache,
                        &self.terrain,
                        self.params.seed,
                        [tile_x, tile_z],
                        layer,
                    ));
                }
            }
        }

        let mut map = VegetationMap {
            origin,
            side: self.params.side,
            columns: Vec::with_capacity((self.params.side * self.params.side) as usize),
            bgra: Vec::new(),
            plant_counts: Vec::new(),
            selected: None,
            biome_names: self.compiled.biome_names.clone().into(),
            block_names: self.compiled.block_names.clone().into(),
            notes: std::mem::take(&mut self.notes),
        };
        self.fill_columns(cache, &mut map);
        self.count_plants(&placements, &mut map);
        map.bgra = self.draw(cache, &placements, &map);
        map
    }

    #[cfg(test)]
    fn generate_plant_counts(
        mut self,
        cache: &mut VegetationTerrainCache,
    ) -> ([i32; 2], HashMap<usize, usize>, Vec<String>) {
        cache.prepare(&self.terrain);
        let center = self.locate_center(cache);
        let half_side = self.params.side / 2;
        let origin = [0, 1].map(|axis| center[axis] + self.params.offset[axis] - half_side);
        let first_tile = origin.map(|coordinate| coordinate.div_euclid(VEGETATION_TILE_SIZE));
        let last_tile = origin
            .map(|coordinate| (coordinate + self.params.side - 1).div_euclid(VEGETATION_TILE_SIZE));
        let mut local_cache;
        let active_cache = if self.terrain.simulated_biome.is_some() {
            local_cache = VegetationTerrainCache::default();
            local_cache.prepare(&self.terrain);
            &mut local_cache
        } else {
            cache
        };
        active_cache.build_area(
            &self.terrain,
            first_tile.map(|coordinate| coordinate - 2),
            last_tile.map(|coordinate| coordinate + 2),
        );

        let rules = &self.compiled.rules;
        let mut field = VegetationField::new(self.params.seed);
        let mut counts: HashMap<usize, usize> = HashMap::new();
        for layer in [VegetationLayer::Blocks, VegetationLayer::Structures] {
            let ring = i32::from(layer == VegetationLayer::Structures);
            for tile_z in first_tile[1] - ring..=last_tile[1] + ring {
                for tile_x in first_tile[0] - ring..=last_tile[0] + ring {
                    for placement in resolve_tile(
                        &mut field,
                        rules,
                        active_cache,
                        &self.terrain,
                        self.params.seed,
                        [tile_x, tile_z],
                        layer,
                    ) {
                        let local = [
                            placement.ground[0] - origin[0],
                            placement.ground[2] - origin[1],
                        ];
                        if local
                            .iter()
                            .all(|coordinate| (0..self.params.side).contains(coordinate))
                        {
                            let asset =
                                self.compiled.asset_of_species[usize::from(placement.species_index)];
                            *counts.entry(asset).or_default() += 1;
                        }
                    }
                }
            }
        }
        (origin, counts, std::mem::take(&mut self.notes))
    }

    fn locate_center(&mut self, cache: &mut VegetationTerrainCache) -> [i32; 2] {
        let Some(&biome_index) = self.wanted_ground.biomes.first() else {
            return [0, 0];
        };
        if self.terrain.simulated_biome.is_some() {
            return [0, 0];
        }
        let radius = self.params.side / 4;
        let center = *cache
            .centers
            .entry(self.wanted_ground.clone())
            .or_insert_with(|| self.terrain.find_ground(&self.wanted_ground, radius));
        if let Some(center) = center {
            return center;
        }
        let definition = self.terrain.biomes[biome_index];
        self.terrain.simulated_biome = Some(SimulatedBiome {
            biome_index,
            definition,
            surface_block: None,
            climate: definition.centro_climatico,
        });
        self.notes.push(format!(
            "O bioma '{}' não aparece perto da origem com esta seed. O mapa usa um terreno simulado só com ele.",
            self.compiled.biome_names[biome_index]
        ));
        cache.prepare(&self.terrain);
        [0, 0]
    }

    fn fill_columns(&self, cache: &VegetationTerrainCache, map: &mut VegetationMap) {
        let selected_species = self
            .params
            .selected_asset
            .and_then(|asset| self.compiled.species_of_asset(asset));
        let mut stats = SelectedSpeciesStats::default();
        let mut rejected: BTreeMap<VegetationCondition, usize> = BTreeMap::new();
        for index in 0..map.side * map.side {
            let position = [
                map.origin[0] + index % map.side,
                map.origin[1] + index / map.side,
            ];
            let terrain = cache.column(position);
            let site = terrain.site();
            let unmet_condition = selected_species
                .and_then(|species| self.compiled.rules.unmet_condition(species, &site));
            if let Some(species) = selected_species {
                match unmet_condition {
                    Some(condition) => *rejected.entry(condition).or_default() += 1,
                    None => {
                        stats.accepted_columns += 1;
                        let candidates = self.compiled.rules.site_candidates(
                            self.params.seed,
                            position,
                            &site,
                        );
                        let bit = self.compiled.rules.biome_species[terrain.biome_index]
                            .iter()
                            .position(|&member| usize::from(member) == species);
                        let is_drawn = bit.is_some_and(|bit| candidates & (1 << bit) != 0);
                        stats.drawn_columns += usize::from(is_drawn);
                    }
                }
            }
            map.columns.push(VegetationMapColumn {
                height: terrain.height,
                biome_index: terrain.biome_index,
                surface_block: terrain.surface_block,
                water_depth: terrain.water_depth,
                plant: None,
                unmet_condition,
            });
        }
        stats.rejected_columns = rejected.into_iter().collect();
        stats.rejected_columns.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
        map.selected = selected_species.map(|_| stats);
    }

    fn count_plants(&self, placements: &[VegetationPlacement], map: &mut VegetationMap) {
        let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
        for placement in placements {
            let position = [placement.ground[0], placement.ground[2]];
            let Some(column) = map.column_index(position) else {
                continue;
            };
            let asset = self.compiled.asset_of_species[usize::from(placement.species_index)];
            map.columns[column].plant = Some(asset);
            *counts.entry(asset).or_default() += 1;
        }
        map.plant_counts = counts.into_iter().collect();
        map.plant_counts.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    }

    fn draw(
        &self,
        cache: &VegetationTerrainCache,
        placements: &[VegetationPlacement],
        map: &VegetationMap,
    ) -> Vec<u8> {
        let mut canvas = MapCanvas::new(map.side);
        for (index, column) in map.columns.iter().enumerate() {
            let position = [index as i32 % map.side, index as i32 / map.side];
            let world = [map.origin[0] + position[0], map.origin[1] + position[1]];
            let neighbor = |offset: [i32; 2]| {
                cache.column([world[0] + offset[0], world[1] + offset[1]]).height as f32
            };
            let relief = (neighbor([1, 1]) - neighbor([-1, -1])) * 0.09;
            let mut color = self.block_colors[column.surface_block]
                .map(|channel| channel * (0.92 + relief.clamp(-0.32, 0.32)));
            if column.water_depth > 0.0 {
                let opacity = (0.55 + column.water_depth * 0.03).min(0.88);
                color = mix(color, WATER_COLOR, opacity);
            }
            if self.params.dims_rejected_ground && column.unmet_condition.is_some() {
                let gray = color.iter().sum::<f32>() / 3.0;
                color = mix(color, [gray * 0.55; 3], 0.75);
            }
            canvas.fill(position, color);
        }

        let selected_species = self
            .params
            .selected_asset
            .and_then(|asset| self.compiled.species_of_asset(asset));
        let is_selected = |placement: &&VegetationPlacement| {
            Some(usize::from(placement.species_index)) == selected_species
        };
        for placement in placements {
            let local = [
                placement.ground[0] - map.origin[0],
                placement.ground[2] - map.origin[1],
            ];
            let opacity = if selected_species.is_none() || is_selected(&placement) {
                1.0
            } else {
                0.72
            };
            self.plant_sprites[usize::from(placement.species_index)].draw(
                &mut canvas,
                local,
                opacity,
            );
        }
        for placement in placements.iter().filter(is_selected) {
            let local = [
                placement.ground[0] - map.origin[0],
                placement.ground[2] - map.origin[1],
            ];
            let marker = match self.plant_sprites[usize::from(placement.species_index)] {
                PlantSprite::Dot(_) => MIN_PLANT_MARKER_PIXELS,
                PlantSprite::Canopy { .. } => MIN_STRUCTURE_MARKER_PIXELS,
            };
            canvas.mark(local, marker);
        }
        canvas.into_bgra()
    }
}

impl VegetationMap {
    pub(crate) fn column_at(&self, local: [i32; 2]) -> Option<([i32; 2], &VegetationMapColumn)> {
        let world = [self.origin[0] + local[0], self.origin[1] + local[1]];
        self.column_index(world).map(|index| (world, &self.columns[index]))
    }

    pub(crate) fn count_of(&self, asset: usize) -> usize {
        self.plant_counts
            .iter()
            .find(|&&(plant, _)| plant == asset)
            .map_or(0, |&(_, count)| count)
    }

    fn column_index(&self, world: [i32; 2]) -> Option<usize> {
        let local = [world[0] - self.origin[0], world[1] - self.origin[1]];
        local
            .iter()
            .all(|coordinate| (0..self.side).contains(coordinate))
            .then(|| (local[0] + local[1] * self.side) as usize)
    }
}

impl VegetationTerrainCache {
    fn prepare(&mut self, terrain: &TerrainGenerator) {
        let key = terrain.key();
        if self.key != key {
            *self = Self {
                key,
                ..Self::default()
            };
        }
    }

    fn build_area(&mut self, terrain: &TerrainGenerator, first: [i32; 2], last: [i32; 2]) {
        let wanted: Vec<[i32; 2]> = (first[1]..=last[1])
            .flat_map(|tile_z| (first[0]..=last[0]).map(move |tile_x| [tile_x, tile_z]))
            .collect();
        if self.tiles.len() + wanted.len() > MAX_CACHED_TILES {
            self.tiles.retain(|tile, _| {
                (0..2).all(|axis| (first[axis]..=last[axis]).contains(&tile[axis]))
            });
        }
        let missing: Vec<[i32; 2]> = wanted
            .into_iter()
            .filter(|tile| !self.tiles.contains_key(tile))
            .collect();
        self.build_tiles(terrain, &missing);
    }

    fn build_tiles(&mut self, terrain: &TerrainGenerator, tiles: &[[i32; 2]]) {
        if terrain.has_water {
            let mut regions: Vec<[i32; 2]> = tiles
                .iter()
                .flat_map(|tile| {
                    let origin = tile.map(|coordinate| coordinate * VEGETATION_TILE_SIZE);
                    let end = VEGETATION_TILE_SIZE + WET_MARGIN;
                    [[-WET_MARGIN, -WET_MARGIN], [end, -WET_MARGIN], [-WET_MARGIN, end], [end, end]]
                        .map(|[x, z]| hydrology_region_coord(origin[0] + x, origin[1] + z))
                })
                .filter(|region| !self.hydro_tiles.contains_key(region))
                .collect();
            regions.sort_unstable();
            regions.dedup();
            let built = build_in_parallel(&regions, |region| terrain.hydro_tile(region));
            self.hydro_tiles.extend(regions.into_iter().zip(built.into_iter().map(Arc::new)));
        }
        let hydro_tiles = &self.hydro_tiles;
        let built = build_in_parallel(tiles, |tile| terrain.tile(hydro_tiles, tile));
        self.tiles.extend(tiles.iter().copied().zip(built.into_iter().map(Arc::new)));
    }

    fn column(&self, world: [i32; 2]) -> TerrainColumn {
        let tile = world.map(|coordinate| coordinate.div_euclid(VEGETATION_TILE_SIZE));
        let local = world.map(|coordinate| coordinate.rem_euclid(VEGETATION_TILE_SIZE));
        self.tiles
            .get(&tile)
            .map(|tile| tile.columns[(local[0] | (local[1] << 5)) as usize])
            .unwrap_or_default()
    }
}

impl TerrainGenerator {
    fn simulate_external_biome(
        &mut self,
        biome_index: usize,
        compiled: &CompiledVegetation,
        selected_asset: Option<usize>,
    ) {
        let layer_start = self.layers.len() as u32;
        self.layers.push(BiomeNoiseLayer {
            amplitude: SIMULATED_AMPLITUDE,
            frequencia: SIMULATED_FREQUENCY,
            oitavas: 3,
            ..BiomeNoiseLayer::default()
        });
        let rule = selected_asset
            .and_then(|asset| compiled.species_of_asset(asset))
            .map(|species| compiled.rules.species[species].site);
        let surface_block = rule
            .filter(|rule| rule.soil_count > 0)
            .map(|rule| compiled.rules.soil_blocks[rule.soil_first as usize] as usize);
        let climate = rule.map_or([0.0; 2], |rule| {
            [
                0.0f32.max(rule.temperature_min).min(rule.temperature_max),
                0.0f32.max(rule.humidity_min).min(rule.humidity_max),
            ]
        });
        self.simulated_biome = Some(SimulatedBiome {
            biome_index,
            definition: BiomeDefinition {
                altura_base: self.globals.sea_level + SIMULATED_HEIGHT_ABOVE_SEA,
                layer_start,
                layer_count: 1,
                ..BiomeDefinition::default()
            },
            surface_block: Some(surface_block.unwrap_or(0)),
            climate,
        });
    }

    fn key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        bytemuck::bytes_of(&self.globals).hash(&mut hasher);
        bytemuck::cast_slice::<_, u8>(&self.biomes).hash(&mut hasher);
        bytemuck::cast_slice::<_, u8>(&self.layers).hash(&mut hasher);
        bytemuck::cast_slice::<_, u8>(&self.graphs.headers).hash(&mut hasher);
        bytemuck::cast_slice::<_, u8>(&self.graphs.ops).hash(&mut hasher);
        self.surface_blocks.hash(&mut hasher);
        self.has_water.hash(&mut hasher);
        if let Some(simulated) = &self.simulated_biome {
            simulated.biome_index.hash(&mut hasher);
            simulated.surface_block.hash(&mut hasher);
            simulated.climate.map(f32::to_bits).hash(&mut hasher);
        }
        hasher.finish()
    }

    fn sample(&self, world_x: i32, world_z: i32) -> (i32, usize, [f32; 2]) {
        if let Some(simulated) = &self.simulated_biome {
            let height = biome_height(
                simulated.definition,
                simulated.biome_index as u32,
                self.globals.semente,
                [world_x as f32, world_z as f32],
                &self.layers,
            )
            .clamp(BIOME_MIN_HEIGHT, BIOME_MAX_HEIGHT);
            return (height.round() as i32, simulated.biome_index, simulated.climate);
        }
        if self.globals.terrain_graph_id != NOISE_GRAPH_INVALID_ID {
            let ((height, biome_index, _), climate) = worldgen_column_and_climate_cpu(
                self.globals,
                &self.biomes,
                &self.layers,
                &self.graphs,
                world_x,
                world_z,
            );
            return (height as i32, biome_index as usize, climate);
        }
        let (height, biome_index) =
            worldgen_column_cpu(self.globals, &self.biomes, &self.layers, world_x, world_z);
        let climate = worldgen_climate_cpu(self.globals, &self.graphs, world_x, world_z);
        (height as i32, biome_index as usize, climate)
    }

    fn find_ground(&self, wanted: &WantedGround, radius: i32) -> Option<[i32; 2]> {
        let matches = |position: [i32; 2]| {
            let (height, biome_index, ..) = self.sample(position[0], position[1]);
            wanted.biomes.contains(&biome_index)
                && wanted.altitude[0].is_none_or(|minimum| height >= minimum)
                && wanted.altitude[1].is_none_or(|maximum| height <= maximum)
        };
        let neighborhood = [-1, 0, 1]
            .into_iter()
            .flat_map(|x| [-1, 0, 1].map(|z| [x * radius, z * radius]));
        let mut best: Option<(usize, [i32; 2])> = None;
        for ring in 0..=BIOME_SEARCH_RINGS {
            for [x, z] in ring_offsets(ring) {
                let position = [x * BIOME_SEARCH_STEP, z * BIOME_SEARCH_STEP];
                if !matches(position) {
                    continue;
                }
                let coverage = neighborhood
                    .clone()
                    .filter(|offset| matches([position[0] + offset[0], position[1] + offset[1]]))
                    .count();
                if best.is_none_or(|(best_coverage, _)| coverage > best_coverage) {
                    best = Some((coverage, position));
                }
            }
            let enough_coverage = 8 - (ring / RINGS_PER_COVERAGE_STEP) as usize;
            if best.is_some_and(|(coverage, _)| coverage >= enough_coverage) {
                break;
            }
        }
        best.map(|(_, position)| position)
    }

    fn hydro_tile(&self, region: [i32; 2]) -> HydroTile {
        build_hydro_tile_with_sampler(
            region,
            self.globals.sea_level.round() as i32,
            WATER_FLUID_ID,
            1,
            |world_x, world_z| self.sample(world_x, world_z).0,
        )
    }

    fn tile(&self, hydro_tiles: &HashMap<[i32; 2], Arc<HydroTile>>, tile: [i32; 2]) -> TerrainTile {
        let origin = tile.map(|coordinate| coordinate * VEGETATION_TILE_SIZE);
        let sample_tile = |world_x: i32, world_z: i32| -> Option<HydroTileSample> {
            hydro_tiles
                .get(&hydrology_region_coord(world_x, world_z))
                .map(|region| region.sample_at(world_x, world_z))
        };
        let samples: Vec<(i32, usize, [f32; 2])> = (0..HEIGHT_SIDE * HEIGHT_SIDE)
            .map(|index| {
                let world_x = origin[0] + index % HEIGHT_SIDE - 1;
                let world_z = origin[1] + index / HEIGHT_SIDE - 1;
                let (height, biome_index, climate) = self.sample(world_x, world_z);
                let carved = carve_generated_height(world_x, world_z, height, sample_tile);
                (carved, biome_index, climate)
            })
            .collect();
        let wet_texels: Vec<bool> = (0..WET_SIDE * WET_SIDE)
            .map(|index| {
                let center = [index % WET_SIDE, index / WET_SIDE]
                    .map(|texel| texel * WET_TEXEL_SIZE + WET_TEXEL_SIZE / 2 - WET_MARGIN);
                sample_tile(origin[0] + center[0], origin[1] + center[1])
                    .is_some_and(|sample| sample.water_kind() != HYDRO_WATER_KIND_DRY)
            })
            .collect();
        let has_wet_texel = wet_texels.contains(&true);
        let sea_level = self.globals.sea_level.round() as i32;
        let columns = (0..VEGETATION_TILE_COLUMNS as i32)
            .map(|index| {
                let local = [index & 31, index >> 5];
                let center = (local[0] + 1 + (local[1] + 1) * HEIGHT_SIDE) as usize;
                let (height, biome_index, climate) = samples[center];
                let difference =
                    |step: usize| (samples[center + step].0 - samples[center - step].0) as f32;
                let gradient = [difference(1), difference(HEIGHT_SIDE as usize)];
                let slope =
                    0.5 * (gradient[0] * gradient[0] + gradient[1] * gradient[1]).sqrt();
                let world = [origin[0] + local[0], origin[1] + local[1]];
                let surface_y = sample_generated_water(world[0], world[1], sample_tile).map(
                    |(surface_y, _, kind, _, _)| {
                        if kind == HYDRO_WATER_KIND_OCEAN { sea_level } else { surface_y }
                    },
                );
                TerrainColumn {
                    height,
                    biome_index,
                    surface_block: self.surface_block(biome_index, slope),
                    slope,
                    climate,
                    water_distance: if has_wet_texel {
                        water_distance(&wet_texels, local)
                    } else {
                        VEGETATION_WATER_DISTANCE_LIMIT
                    },
                    water_depth: surface_y
                        .map_or(0.0, |surface_y| (surface_y - 1 - height).max(0) as f32),
                }
            })
            .collect();
        TerrainTile { columns }
    }

    fn surface_block(&self, biome_index: usize, slope: f32) -> usize {
        if let Some(surface_block) =
            self.simulated_biome.and_then(|simulated| simulated.surface_block)
        {
            return surface_block;
        }
        self.surface_blocks.get(biome_index).map_or(0, |&[surface, deep]| {
            if slope > self.globals.cliff_slope_threshold { deep } else { surface }
        })
    }
}

impl TerrainColumn {
    fn site(&self) -> VegetationSite {
        VegetationSite {
            height: self.height as u32,
            biome_index: self.biome_index as u32,
            surface_block: self.surface_block as u32,
            slope: self.slope,
            temperature: self.climate[0],
            humidity: self.climate[1],
            water_distance: self.water_distance,
            water_depth: self.water_depth,
        }
    }
}

impl TerrainTile {
    fn vegetation_columns(
        &self,
        rules: &VegetationRules,
        seed: u32,
        tile: [i32; 2],
    ) -> Box<[VegetationColumn]> {
        self.columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                let position = [
                    tile[0] * VEGETATION_TILE_SIZE + (index as i32 & 31),
                    tile[1] * VEGETATION_TILE_SIZE + (index as i32 >> 5),
                ];
                VegetationColumn {
                    height: column.height as u16,
                    biome_index: column.biome_index as u16,
                    water_blocks: column.water_depth as u8,
                    candidates: rules.site_candidates(seed, position, &column.site()),
                }
            })
            .collect()
    }
}

impl PlantSprite {
    fn for_species(project: &ModProject, species: &VegetationAsset) -> Self {
        match species.target() {
            Some((VegetationTargetKind::Structure, name)) => Self::for_structure(project, name),
            Some((VegetationTargetKind::Block, name)) => {
                Self::Dot(rgb_of(project.block_preview_color(name)))
            }
            None => Self::Dot(DEFAULT_LEAF_COLOR),
        }
    }

    fn for_structure(project: &ModProject, name: &str) -> Self {
        let canonical = canonical_name(&project.manifest.id, name);
        let is_target = |name: &str| canonical_name(&project.manifest.id, name) == canonical;
        if let Some(structure) =
            project.static_structures.iter().find(|structure| is_target(&structure.name))
        {
            return Self::from_static_structure(project, structure);
        }
        let procedural =
            project.procedural_structures.iter().find(|structure| is_target(&structure.name));
        let leaf_color = procedural
            .and_then(|structure| {
                structure.palette.iter().find(|(slot, block)| {
                    LEAF_WORDS.iter().any(|word| slot.contains(word) || block.contains(word))
                })
            })
            .map_or(DEFAULT_LEAF_COLOR, |(_, block)| rgb_of(project.block_preview_color(block)));
        let diameter = procedural.map_or(5, |structure| {
            (structure.max_extents[0].min(structure.max_extents[2]) as i32).clamp(3, 7)
        });
        Self::round_canopy(diameter, leaf_color)
    }

    fn from_static_structure(project: &ModProject, structure: &StaticStructureAsset) -> Self {
        let [width, height, depth] = structure.size.map(|extent| extent as i32);
        let colors = (0..width * depth)
            .map(|index| {
                (0..height).rev().find_map(|y| {
                    structure
                        .get(index % width, y, index / width)
                        .map(|block| rgb_of(project.block_preview_color(block)))
                        .map(|color| color.map(|channel| channel * canopy_light(y, height)))
                })
            })
            .collect();
        Self::Canopy {
            origin: [structure.anchor_offset[0], structure.anchor_offset[2]],
            side: [width, depth],
            colors,
        }
    }

    fn round_canopy(diameter: i32, color: [f32; 3]) -> Self {
        let radius = diameter as f32 * 0.5;
        let colors = (0..diameter * diameter)
            .map(|index| {
                let offset = [index % diameter, index / diameter]
                    .map(|cell| cell as f32 + 0.5 - radius);
                let distance = offset[0].hypot(offset[1]);
                (distance <= radius).then(|| color.map(|channel| channel * (1.1 - distance * 0.06)))
            })
            .collect();
        Self::Canopy {
            origin: [-diameter / 2; 2],
            side: [diameter; 2],
            colors,
        }
    }

    fn draw(&self, canvas: &mut MapCanvas, local: [i32; 2], opacity: f32) {
        match self {
            Self::Dot(color) => canvas.dot(local, *color, opacity),
            Self::Canopy { origin, side, colors } => {
                for (index, color) in colors.iter().enumerate() {
                    if let Some(color) = color {
                        let cell = [
                            local[0] + origin[0] + index as i32 % side[0],
                            local[1] + origin[1] + index as i32 / side[0],
                        ];
                        canvas.blend(cell, *color, opacity);
                    }
                }
            }
        }
    }
}

impl MapCanvas {
    fn new(side: i32) -> Self {
        Self {
            pixels_per_block: VEGETATION_MAP_PIXELS as i32 / side,
            side,
            colors: vec![[0.0; 3]; (VEGETATION_MAP_PIXELS * VEGETATION_MAP_PIXELS) as usize],
        }
    }

    fn fill(&mut self, block: [i32; 2], color: [f32; 3]) {
        self.blend(block, color, 1.0);
    }

    fn blend(&mut self, block: [i32; 2], color: [f32; 3], opacity: f32) {
        let size = self.pixels_per_block;
        self.blend_pixels(block.map(|cell| cell * size), size, color, opacity);
    }

    fn dot(&mut self, block: [i32; 2], color: [f32; 3], opacity: f32) {
        let size = self.pixels_per_block;
        let inset = size / 4;
        let origin = block.map(|cell| cell * size);
        self.blend_pixels(origin, size, color.map(|channel| channel * 0.45), opacity * 0.7);
        self.blend_pixels(
            origin.map(|pixel| pixel + inset),
            size - 2 * inset,
            color.map(|channel| (channel * 1.15).min(1.0)),
            opacity,
        );
    }

    fn mark(&mut self, block: [i32; 2], minimum: i32) {
        if !block.iter().all(|cell| (0..self.side).contains(cell)) {
            return;
        }
        let size = self.pixels_per_block;
        let marker = size.max(minimum);
        let origin = block.map(|cell| cell * size + (size - marker) / 2);
        self.blend_pixels(origin.map(|pixel| pixel - 1), marker + 2, [0.05; 3], 1.0);
        let color = SELECTED_PLANT_COLOR.map(|channel| f32::from(channel) / 255.0);
        self.blend_pixels(origin, marker, color, 1.0);
    }

    fn blend_pixels(&mut self, origin: [i32; 2], size: i32, color: [f32; 3], opacity: f32) {
        let limit = VEGETATION_MAP_PIXELS as i32;
        for pixel_y in origin[1].max(0)..(origin[1] + size).min(limit) {
            for pixel_x in origin[0].max(0)..(origin[0] + size).min(limit) {
                let pixel = &mut self.colors[(pixel_x + pixel_y * limit) as usize];
                *pixel = mix(*pixel, color, opacity);
            }
        }
    }

    fn into_bgra(self) -> Vec<u8> {
        self.colors
            .iter()
            .flat_map(|color| {
                let [red, green, blue] =
                    color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8);
                [blue, green, red, 255]
            })
            .collect()
    }
}

pub(crate) fn condition_label(condition: VegetationCondition) -> &'static str {
    match condition {
        VegetationCondition::Biome => "Outro bioma",
        VegetationCondition::WaterDepth => "Profundidade da água",
        VegetationCondition::Soil => "Solo",
        VegetationCondition::Altitude => "Altitude",
        VegetationCondition::Slope => "Inclinação",
        VegetationCondition::Temperature => "Temperatura",
        VegetationCondition::Humidity => "Umidade",
        VegetationCondition::WaterDistance => "Distância da água",
    }
}

fn resolve_tile(
    field: &mut VegetationField,
    rules: &VegetationRules,
    cache: &mut VegetationTerrainCache,
    terrain: &TerrainGenerator,
    seed: u32,
    tile: [i32; 2],
    layer: VegetationLayer,
) -> Vec<VegetationPlacement> {
    loop {
        match field.resolve(rules, tile, layer) {
            Ok(placements) => return placements,
            Err(MissingVegetationTile(missing)) => {
                if !cache.tiles.contains_key(&missing) {
                    cache.build_tiles(terrain, &[missing]);
                }
                let columns = cache.tiles[&missing].vegetation_columns(rules, seed, missing);
                field.insert(missing, columns);
            }
        }
    }
}

fn wanted_ground_for(
    project: &ModProject,
    compiled: &CompiledVegetation,
    params: &VegetationMapParams,
) -> WantedGround {
    let mod_id = &project.manifest.id;
    let selected = params
        .selected_asset
        .and_then(|index| project.vegetation.get(index));
    let biome_index = |name: &str| {
        let canonical = canonical_name(mod_id, name);
        compiled
            .biome_names
            .iter()
            .position(|biome| *biome == canonical)
    };
    let mut wanted_ground = match &params.place {
        VegetationMapPlace::WorldOrigin => WantedGround::default(),
        VegetationMapPlace::Biome(name) => WantedGround {
            biomes: biome_index(name).into_iter().collect(),
            altitude: [None, None],
        },
        VegetationMapPlace::SpeciesBiome => selected
            .map(|species| WantedGround {
                biomes: species
                    .texts("biomes")
                    .into_iter()
                    .filter_map(biome_index)
                    .collect(),
                altitude: species
                    .range("altitude")
                    .map(|limit| limit.map(|limit| limit as i32)),
            })
            .unwrap_or_default(),
    };
    if wanted_ground
        .biomes
        .iter()
        .any(|&biome| biome < project.biomes.len())
    {
        wanted_ground
            .biomes
            .retain(|&biome| biome < project.biomes.len());
    }
    wanted_ground
}

fn uses_standard_generator(project: &ModProject) -> bool {
    let is_standard = |name: Option<&str>, accepted: &[&str], accepts_empty: bool| {
        let name = name.unwrap_or("").trim();
        (accepts_empty && name.is_empty())
            || accepted.contains(&name.strip_prefix("core:").unwrap_or(name))
    };
    let worldgen = project.manifest.worldgen.as_ref();
    let generators = ["CoreLayeredBiomeGen"];
    is_standard(
        worldgen.and_then(|worldgen| worldgen.pipeline.as_deref()),
        &["CoreTopographicPipeline", "CoreClimatePipeline"],
        worldgen.is_none(),
    ) && is_standard(
        worldgen.and_then(|worldgen| worldgen.default_biome_generator.as_deref()),
        &generators,
        true,
    ) && project
        .biomes
        .iter()
        .all(|biome| is_standard(biome.generator.as_deref(), &generators, true))
}

fn build_in_parallel<T: Send>(
    items: &[[i32; 2]],
    build: impl Fn([i32; 2]) -> T + Sync,
) -> Vec<T> {
    let thread_count = std::thread::available_parallelism()
        .map_or(1, |count| count.get() / 2)
        .clamp(1, MAX_WORKER_THREADS);
    if items.len() < 2 || thread_count == 1 {
        return items.iter().map(|&item| build(item)).collect();
    }
    let build = &build;
    std::thread::scope(|scope| {
        let workers: Vec<_> = items
            .chunks(items.len().div_ceil(thread_count))
            .map(|chunk| {
                scope.spawn(move || chunk.iter().map(|&item| build(item)).collect::<Vec<T>>())
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("cálculo do terreno"))
            .collect()
    })
}

fn water_distance(wet_texels: &[bool], local: [i32; 2]) -> f32 {
    let center = local.map(|coordinate| (coordinate + WET_MARGIN) as f32 + 0.5);
    let texel = center.map(|coordinate| (coordinate / WET_TEXEL_SIZE as f32) as i32);
    let range = texel.map(|texel| (texel - WET_REACH).max(0)..=(texel + WET_REACH).min(WET_SIDE - 1));
    let mut nearest_squared = VEGETATION_WATER_DISTANCE_LIMIT * VEGETATION_WATER_DISTANCE_LIMIT;
    for texel_z in range[1].clone() {
        for texel_x in range[0].clone() {
            if !wet_texels[(texel_x + texel_z * WET_SIDE) as usize] {
                continue;
            }
            let gap = [(center[0], texel_x), (center[1], texel_z)].map(|(center, texel)| {
                let half_texel = WET_TEXEL_SIZE as f32 * 0.5;
                let texel_center = (texel * WET_TEXEL_SIZE) as f32 + half_texel;
                ((center - texel_center).abs() - half_texel).max(0.0)
            });
            nearest_squared = nearest_squared.min(gap[0] * gap[0] + gap[1] * gap[1]);
        }
    }
    nearest_squared.sqrt()
}

fn ring_offsets(ring: i32) -> Vec<[i32; 2]> {
    if ring == 0 {
        return vec![[0, 0]];
    }
    (-ring..ring)
        .flat_map(|step| [[step, -ring], [ring, step], [-step, ring], [-ring, -step]])
        .collect()
}

fn canopy_light(y: i32, height: i32) -> f32 {
    0.8 + 0.3 * (y + 1) as f32 / height.max(1) as f32
}

fn rgb_of(rgba: [f32; 4]) -> [f32; 3] {
    [rgba[0], rgba[1], rgba[2]]
}

fn mix(from: [f32; 3], to: [f32; 3], amount: f32) -> [f32; 3] {
    std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * amount)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;
    use vox_vpack::vegetation::{VegetationContent, VegetationPlace};

    use super::*;

    const SEED: u32 = 13388;

    fn core_project() -> ModProject {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        crate::io::load_mod_directory(&root).expect("abrir mods/core")
    }

    fn params(selected_asset: Option<usize>) -> VegetationMapParams {
        VegetationMapParams {
            place: VegetationMapPlace::SpeciesBiome,
            offset: [0, 0],
            side: 128,
            seed: SEED,
            selected_asset,
            dims_rejected_ground: true,
        }
    }

    fn asset_named(project: &ModProject, name: &str) -> usize {
        project.vegetation.iter().position(|species| species.name() == name).unwrap()
    }

    fn cave_place(compiled: &CompiledVegetation, asset: usize) -> Option<VegetationPlace> {
        let species_index = compiled.asset_of_species.iter().position(|&index| index == asset)?;
        let place = compiled.rules.species[species_index].place;
        (place != VegetationPlace::Surface).then_some(place)
    }

    fn grows_in_cave(compiled: &CompiledVegetation, asset: usize, place: VegetationPlace) -> bool {
        let block_count = compiled.block_names.len() as u32;
        (0..compiled.biome_names.len() as u16).any(|biome| {
            (0..256).any(|world_y| {
                (0..16 * 16).any(|column| {
                    let position = [column % 16, world_y, column / 16];
                    (0..block_count).any(|support| {
                        compiled
                            .rules
                            .cave_plant(SEED, biome, place, position, support)
                            .is_some_and(|plant| {
                                compiled.asset_of_species[usize::from(plant.species_index)] == asset
                            })
                    })
                })
            })
        })
    }

    #[test]
    fn every_core_species_grows_somewhere_in_its_map() {
        let project = core_project();
        let mut cache = VegetationTerrainCache::default();
        let compiled = compile_project_vegetation(&project);
        let export_directory = std::env::var("VOX_VEGETATION_MAPS").ok();
        let mut counts_by_ground: HashMap<WantedGround, ([i32; 2], HashMap<usize, usize>, Vec<String>)> =
            HashMap::new();
        let mut absent = Vec::new();
        for (asset, species) in project.vegetation.iter().enumerate() {
            let species_params = VegetationMapParams {
                side: 512,
                ..params(Some(asset))
            };
            let grows = if let Some(directory) = export_directory.as_deref() {
                let map = VegetationMapSource::collect(&project, species_params).generate(&mut cache);
                let stats = map.selected.as_ref().unwrap();
                println!(
                    "{:24} {:5} plantas, {:6} aceitas, {:?} {:?}",
                    species.name(),
                    map.count_of(asset),
                    stats.accepted_columns,
                    map.origin,
                    map.notes
                );
                let rgba = map
                    .bgra
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|&[blue, green, red, alpha]| [red, green, blue, alpha])
                    .collect();
                image::RgbaImage::from_raw(VEGETATION_MAP_PIXELS, VEGETATION_MAP_PIXELS, rgba)
                    .unwrap()
                    .save(Path::new(directory).join(format!("{}.png", species.name())))
                    .unwrap();
                match cave_place(&compiled, asset) {
                    Some(place) => grows_in_cave(&compiled, asset, place),
                    None => map.count_of(asset) > 0,
                }
            } else if let Some(place) = cave_place(&compiled, asset) {
                grows_in_cave(&compiled, asset, place)
            } else {
                let wanted_ground = wanted_ground_for(&project, &compiled, &species_params);
                let (origin, counts, notes) = counts_by_ground
                    .entry(wanted_ground)
                    .or_insert_with(|| {
                        VegetationMapSource::collect(&project, species_params)
                            .generate_plant_counts(&mut cache)
                    });
                let count = counts.get(&asset).copied().unwrap_or(0);
                println!("{:24} {:5} plantas, {:?} {:?}", species.name(), count, origin, notes);
                count > 0
            };
            if !grows {
                absent.push(species.name().to_string());
            }
        }
        assert!(absent.is_empty(), "sem plantas no mapa ou na caverna: {absent:?}");
    }

    #[test]
    fn map_does_not_depend_on_where_it_is_opened() {
        let project = core_project();
        let selected = Some(asset_named(&project, "bushy_oak"));
        let mut cache = VegetationTerrainCache::default();
        let centered =
            VegetationMapSource::collect(&project, params(selected)).generate(&mut cache);
        let moved = VegetationMapSource::collect(
            &project,
            VegetationMapParams {
                offset: [40, -24],
                ..params(selected)
            },
        )
        .generate(&mut VegetationTerrainCache::default());
        let mut compared = 0;
        for index in 0..centered.columns.len() as i32 {
            let local = [index % 128, index / 128];
            let (world, column) = centered.column_at(local).unwrap();
            if let Some(same) = moved.column_index(world) {
                assert_eq!(*column, moved.columns[same]);
                compared += 1;
            }
        }
        assert_eq!(compared, 88 * 104);
        assert!(centered.count_of(selected.unwrap()) > 0);
    }

    #[test]
    fn external_biome_uses_a_simulated_terrain() {
        let mut project = ModProject::new_starter();
        let fields = json!({
            "block": "grama", "biomes": ["outro:mata"], "soil": ["terra"], "density": 0.5,
            "temperature": {"min": 0.4}
        });
        project.vegetation =
            vec![VegetationAsset::from_fields("flor", fields.as_object().unwrap().clone())];
        let source = VegetationMapSource::collect(&project, params(Some(0)));
        assert_eq!(source.problems_of_selected(), Vec::<String>::new());
        assert!(matches!(
            source.compiled.rules.species[0].content,
            VegetationContent::Block { .. }
        ));
        let map = source.generate(&mut VegetationTerrainCache::default());
        assert!(map.count_of(0) > 1000);
        assert!(map.notes.iter().any(|note| note.contains("outro:mata")));
    }

    #[test]
    fn empty_project_draws_an_empty_map() {
        let mut project = ModProject::new_starter();
        project.biomes.clear();
        let map = VegetationMapSource::collect(&project, params(None))
            .generate(&mut VegetationTerrainCache::default());
        assert!(map.plant_counts.is_empty());
        assert_eq!(map.bgra.len(), (VEGETATION_MAP_PIXELS * VEGETATION_MAP_PIXELS * 4) as usize);
    }
}
