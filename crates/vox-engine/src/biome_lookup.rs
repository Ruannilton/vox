use std::collections::HashMap;
use std::sync::Arc;

use bevy_ecs::prelude::Resource;
use vox_vpack::{
    BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, CompiledNoiseGraphs,
    worldgen_column_topographic_cpu,
};

use crate::voxel_assets::VoxelAssets;

const LOOKUP_AREA_SIZE: i32 = 32;
const LOOKUP_SAMPLE_STEP: i32 = 4;
const LOOKUP_SAMPLES_PER_AXIS: i32 = LOOKUP_AREA_SIZE / LOOKUP_SAMPLE_STEP;
const LOOKUP_SAMPLE_COUNT: usize = (LOOKUP_SAMPLES_PER_AXIS * LOOKUP_SAMPLES_PER_AXIS) as usize;
const LOOKUP_MAX_CACHED_AREAS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BiomeColumn {
    pub biome_index: u16,
    pub terrain_height: i32,
}

#[derive(Clone, Debug)]
pub struct BiomeColumnSource {
    globals: BiomeGlobals,
    biomes: Arc<[BiomeDefinition]>,
    layers: Arc<[BiomeNoiseLayer]>,
    noise_graphs: Arc<CompiledNoiseGraphs>,
}

#[derive(Resource, Clone, Debug, Default)]
pub struct BiomeLookup {
    source: Option<Arc<BiomeColumnSource>>,
    names: Arc<[String]>,
    cached_areas: HashMap<[i32; 2], [Option<BiomeColumn>; LOOKUP_SAMPLE_COUNT]>,
}

impl BiomeColumnSource {
    pub fn from_assets(assets: &VoxelAssets) -> Option<Self> {
        if !assets.can_use_cpu_worldgen_parity || assets.biomes.biomes.is_empty() {
            return None;
        }
        Some(Self {
            globals: assets.biomes.globals,
            biomes: assets.biomes.biomes.clone().into(),
            layers: assets.biomes.layers.clone().into(),
            noise_graphs: Arc::new(assets.compiled_noise_graphs.clone()),
        })
    }

    pub fn sea_level(&self) -> f32 {
        self.globals.sea_level
    }
}

impl BiomeLookup {
    pub fn from_assets(assets: &VoxelAssets) -> Self {
        Self {
            source: BiomeColumnSource::from_assets(assets).map(Arc::new),
            names: Arc::default(),
            cached_areas: HashMap::new(),
        }
    }

    pub fn source(&self) -> Option<Arc<BiomeColumnSource>> {
        self.source.clone()
    }

    pub fn biome_at(&mut self, world_x: i32, world_z: i32) -> Option<u16> {
        self.column_at(world_x, world_z)
            .map(|column| column.biome_index)
    }

    pub fn column_at(&mut self, world_x: i32, world_z: i32) -> Option<BiomeColumn> {
        let source = self.source.as_ref()?;
        let area = [
            world_x.div_euclid(LOOKUP_AREA_SIZE),
            world_z.div_euclid(LOOKUP_AREA_SIZE),
        ];
        let sample_x = world_x.rem_euclid(LOOKUP_AREA_SIZE) / LOOKUP_SAMPLE_STEP;
        let sample_z = world_z.rem_euclid(LOOKUP_AREA_SIZE) / LOOKUP_SAMPLE_STEP;
        let sample_index = (sample_x + sample_z * LOOKUP_SAMPLES_PER_AXIS) as usize;
        if self.cached_areas.len() >= LOOKUP_MAX_CACHED_AREAS
            && !self.cached_areas.contains_key(&area)
        {
            self.cached_areas.clear();
        }
        let samples = self
            .cached_areas
            .entry(area)
            .or_insert([None; LOOKUP_SAMPLE_COUNT]);
        if samples[sample_index].is_none() {
            samples[sample_index] = biome_column_at(
                source,
                area[0] * LOOKUP_AREA_SIZE + sample_x * LOOKUP_SAMPLE_STEP,
                area[1] * LOOKUP_AREA_SIZE + sample_z * LOOKUP_SAMPLE_STEP,
            );
        }
        samples[sample_index]
    }

    pub fn biome_name(&self, biome_index: u16) -> Option<&str> {
        self.names.get(biome_index as usize).map(String::as_str)
    }

    pub fn biome_index_by_name(&self, name: &str) -> Option<u16> {
        self.names
            .iter()
            .position(|candidate| candidate == name)
            .map(|index| index as u16)
    }
}

pub fn biome_index_at_column(
    source: &BiomeColumnSource,
    world_x: i32,
    world_z: i32,
) -> Option<u16> {
    biome_column_at(source, world_x, world_z).map(|column| column.biome_index)
}

pub fn biome_column_at(
    source: &BiomeColumnSource,
    world_x: i32,
    world_z: i32,
) -> Option<BiomeColumn> {
    if source.globals.num_biomas == 0 {
        return None;
    }
    let (terrain_height, biome_index, _) = worldgen_column_topographic_cpu(
        source.globals,
        &source.biomes,
        &source.layers,
        &source.noise_graphs,
        world_x,
        world_z,
    );
    Some(BiomeColumn {
        biome_index: biome_index as u16,
        terrain_height: terrain_height as i32,
    })
}
