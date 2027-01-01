use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use parking_lot::{Mutex, RwLock};
use vox_save::region_of_chunk;
use vox_vpack::{
    BiomeStructureEntry, CompiledNoiseGraphs, MAX_STRUCTURE_EXTENT_XZ, MAX_WFC_EXTENT_XZ,
    NOISE_GRAPH_INVALID_ID, STRUCTURE_CELL_SIZE, STRUCTURE_EVENT_ON_BROKEN,
    STRUCTURE_EVENT_ON_REPLACED, STRUCTURE_EVENT_ON_SPAWN, STRUCTURE_FLAG_CARVE_AIR,
    STRUCTURE_FLAG_RANDOM_YAW, STRUCTURE_FLAG_WEATHERING, STRUCTURE_KIND_PROCEDURAL,
    STRUCTURE_KIND_STATIC, STRUCTURE_KIND_WFC, StructureCellCandidate, StructureDefinition,
    StructurePaletteEntry, StructureParam, WfcSolveError, structure_cell_candidate,
    structure_rotate_local_coordinate,
    terrain_fit::{
        CompiledStructureRoads, CompiledTerrainFit, MAX_TERRAIN_FIT_MARGIN, TerrainFitMode,
    },
    worldgen_column_cpu, worldgen_column_topographic_cpu,
};

use crate::audio_zones::{StructureVolume, ZoneVolume};
use crate::flora_tickers::NativeTickerCatalog;
use crate::structure_overlap::StructureFootprint;
use crate::structure_roads::RoadBlueprint;
use crate::structure_terrain_fit::{GroundSample, compute_terrain_fit};
use crate::structure_wfc::{GroundColumn, WfcArea};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_edit::voxel_chunk_and_index;
use crate::voxel_engine::{GenerationTask, StructureInstanceRef, WorldLifecycleEvent};
use crate::voxel_hydrology::{
    carve_generated_height, hydrology_region_coord, sample_generated_water,
};
use crate::voxel_hydrology_stream::HydroTileMap;
use crate::voxel_types::{
    BLOCK_DEFINITION_FLAG_CAST_SHADOWS, BLOCK_DEFINITION_FLAG_NON_SOLID,
    BLOCK_DEFINITION_FLAG_TRANSLUCENT, BLOCK_DEFINITION_FLAG_TRANSPARENT, BiomeDefinition,
    BiomeGlobals, BiomeNoiseLayer, BlockDefinition, CHUNK_SIZE, CHUNK_VOXEL_COUNT,
    COARSE_CELL_COUNT, COARSE_CHUNKS_PER_BATCH, COARSE_CUTOUT_MIN_VOXELS,
    COARSE_STAMP_ONLY_EMPTY_BIT, ChunkCoordinate, CoarseStampJob, MAX_COARSE_STAMP_CELLS_PER_BATCH,
    MeshTemplate, NEIGHBOR_OFFSETS, StampChunkJob, TEMPLATE_FLAG_FULL_CUBE, VpackWasmModule,
    pack_voxel_edit,
};
use crate::voxel_vegetation::{ChunkVegetation, VegetationStructure};
use crate::wasm_runtime::{
    DEFAULT_WASM_GENERATE_FUEL, WasmInvocationContext, WasmModRuntime,
    WasmStructureBindings, WasmStructureHandler,
};
use crate::world_conditions::WorldConditionCatalog;
use crate::world_edits::{ChunkEdits, WorldEditStore};
use crate::world_regions::RegionCoordinate;

pub const MAX_BFS_EXPANSIONS_PER_TICK: usize = 512;
const LARGE_CELL_SIZE: i32 = 2 * MAX_WFC_EXTENT_XZ as i32;
const LARGE_CELL_SEED_SALT: u32 = 0x5743_4641;
const STANDARD_NEIGHBOR_REACH: i32 =
    2 * MAX_STRUCTURE_EXTENT_XZ as i32 + MAX_TERRAIN_FIT_MARGIN + STRUCTURE_CELL_SIZE;
const MAX_CACHED_LARGE_AREAS: usize = 48;
const MAX_CACHED_VEGETATION_BLUEPRINTS: usize = 4096;
pub const MULTIBLOCK_HANDLE_INVALID: MultiblockHandle = MultiblockHandle {
    index: u32::MAX,
    generation: 0,
};
pub const STRUCTURE_HANDLER_INVALID: StructureHandlerId = StructureHandlerId(u32::MAX);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum StructureTier {
    #[default]
    Standard,
    Large,
    Vegetation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StructureCell {
    pub(crate) tier: StructureTier,
    pub(crate) coordinate: [i32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StructureHandlerId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MultiblockHandle {
    pub index: u32,
    pub generation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AabbI32 {
    pub min_point: [i32; 3],
    pub max_point: [i32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct MultiblockVoxelEntry {
    pub world_voxel: [i32; 3],
    pub block_id: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct PendingVoxelMutation {
    pub world_voxel: [i32; 3],
    pub block_id: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructureProtection {
    pub definition_index: u32,
    pub is_weathering: bool,
    pub is_solid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StructureBoxEntry {
    cell: Option<StructureCell>,
    definition_index: u32,
    flags: u32,
    anchor: [i32; 3],
    rotation_yaw: u32,
    bounds: AabbI32,
}

pub struct MultiblockAssetsView {
    pub structure_definitions: Vec<StructureDefinition>,
    pub structure_handlers: Vec<String>,
    pub structure_palette_entries: Vec<StructurePaletteEntry>,
    pub structure_params: Vec<StructureParam>,
    pub structure_terrain_fits: Vec<CompiledTerrainFit>,
    pub structure_roads: Vec<Option<CompiledStructureRoads>>,
    pub vegetation_structure_ids: HashSet<u32>,
    pub(crate) wfc_areas: Vec<Option<Arc<WfcArea>>>,
    pub(crate) hydrology_tiles: RwLock<HydroTileMap>,
    pub structure_voxels: Vec<u32>,
    pub biome_structures: Vec<BiomeStructureEntry>,
    pub biome_globals: BiomeGlobals,
    pub biomes: Vec<BiomeDefinition>,
    pub biome_layers: Vec<BiomeNoiseLayer>,
    pub compiled_noise_graphs: CompiledNoiseGraphs,
    pub can_use_cpu_worldgen_parity: bool,
    pub registry: Vec<BlockDefinition>,
    pub templates: Vec<MeshTemplate>,
    pub block_names: Vec<String>,
}

impl CellBlueprint {
    fn empty() -> Self {
        Self {
            has_structure: false,
            definition_index: 0,
            anchor: [0; 3],
            rotation_yaw: 0,
            instance_seed: 0,
            voxels: Vec::new(),
            column_tops: HashMap::new(),
            full_stamps: HashMap::new(),
            coarse_stamps: HashMap::new(),
        }
    }
}

impl MultiblockAssetsView {
    pub(crate) fn replace_hydrology_tiles(&self, tiles: HydroTileMap) {
        *self.hydrology_tiles.write() = tiles;
    }

    pub fn from_voxel_assets(assets: &VoxelAssets) -> Self {
        let ticker_catalog =
            NativeTickerCatalog::from_assets(assets, &mut WorldConditionCatalog::default());
        let mut structure_definitions = assets.structure_definitions.clone();
        for (structure_id, definition) in (0u32..).zip(&mut structure_definitions) {
            if ticker_catalog.tracks_structure(structure_id) {
                definition.event_mask |= STRUCTURE_EVENT_ON_SPAWN;
            }
        }
        let vegetation_structure_ids: HashSet<u32> = assets
            .vegetation_rules
            .species
            .iter()
            .filter_map(|species| match species.content {
                vox_vpack::vegetation::VegetationContent::Structure { structure_index } => {
                    Some(structure_index)
                }
                vox_vpack::vegetation::VegetationContent::Block { .. } => None,
            })
            .collect();
        Self {
            structure_definitions,
            structure_handlers: assets.structure_handlers.clone(),
            structure_palette_entries: assets.structure_palette_entries.clone(),
            structure_params: assets.structure_params.clone(),
            structure_terrain_fits: assets.structure_terrain_fits.clone(),
            structure_roads: assets.structure_roads.clone(),
            vegetation_structure_ids,
            wfc_areas: assets.wfc_areas.clone(),
            hydrology_tiles: RwLock::default(),
            structure_voxels: assets.structure_voxels.clone(),
            biome_structures: assets.biome_structures.clone(),
            biome_globals: assets.biomes.globals,
            biomes: assets.biomes.biomes.clone(),
            biome_layers: assets.biomes.layers.clone(),
            compiled_noise_graphs: assets.compiled_noise_graphs.clone(),
            can_use_cpu_worldgen_parity: assets.can_use_cpu_worldgen_parity,
            registry: assets.registry.clone(),
            templates: assets.templates.clone(),
            block_names: assets.block_names.clone(),
        }
    }

    pub fn palette_block(&self, definition_index: u32, key: &str) -> Option<u16> {
        let definition = self.structure_definitions.get(definition_index as usize)?;
        let start = definition.palette_offset as usize;
        let end = start + (definition.palette_count as usize);
        if end > self.structure_palette_entries.len() {
            return None;
        }
        for entry in &self.structure_palette_entries[start..end] {
            let len = (entry.key_length as usize).min(entry.key.len());
            if let Ok(entry_key) = std::str::from_utf8(&entry.key[..len])
                && entry_key == key
            {
                return Some(entry.block_id as u16);
            }
        }
        None
    }

    pub fn param(&self, definition_index: u32, key: &str, default_value: f32) -> f32 {
        let Some(definition) = self.structure_definitions.get(definition_index as usize) else {
            return default_value;
        };
        let start = definition.param_offset as usize;
        let end = start + (definition.param_count as usize);
        if end > self.structure_params.len() {
            return default_value;
        }
        for param in &self.structure_params[start..end] {
            let len = (param.key_length as usize).min(param.key.len());
            if let Ok(param_key) = std::str::from_utf8(&param.key[..len])
                && param_key == key
            {
                return param.value;
            }
        }
        default_value
    }

    fn wasm_bindings(&self) -> Vec<Arc<WasmStructureBindings>> {
        let mut block_ids = HashMap::new();
        for (block_id, block_name) in (0u16..).zip(&self.block_names) {
            block_ids.insert(block_name.clone(), block_id);
            if let Some((_, short_name)) = block_name.split_once(':') {
                block_ids.entry(short_name.to_owned()).or_insert(block_id);
            }
        }
        let block_ids = Arc::new(block_ids);
        self.structure_definitions
            .iter()
            .map(|definition| {
                let palette_start = definition.palette_offset as usize;
                let palette_end = palette_start + definition.palette_count as usize;
                let palette = self
                    .structure_palette_entries
                    .get(palette_start..palette_end)
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| {
                        let key = binding_key(&entry.key, entry.key_length)?;
                        Some((key, entry.block_id as u16))
                    })
                    .collect();
                let param_start = definition.param_offset as usize;
                let param_end = param_start + definition.param_count as usize;
                let params = self
                    .structure_params
                    .get(param_start..param_end)
                    .into_iter()
                    .flatten()
                    .filter_map(|param| {
                        Some((binding_key(&param.key, param.key_length)?, param.value))
                    })
                    .collect();
                Arc::new(WasmStructureBindings {
                    anchor_offset: definition.anchor_offset,
                    palette,
                    params,
                    block_ids: Arc::clone(&block_ids),
                })
            })
            .collect()
    }

    fn structure_tier(&self, structure_index: u32) -> StructureTier {
        match self.structure_definitions.get(structure_index as usize) {
            Some(definition)
                if definition.kind == STRUCTURE_KIND_WFC
                    && definition.size[0].max(definition.size[2]) > MAX_STRUCTURE_EXTENT_XZ =>
            {
                StructureTier::Large
            }
            _ => StructureTier::Standard,
        }
    }

    fn active_tiers(&self) -> Vec<StructureTier> {
        let has_large_area = self
            .biome_structures
            .iter()
            .any(|entry| self.structure_tier(entry.structure_index) == StructureTier::Large);
        if has_large_area {
            vec![StructureTier::Large, StructureTier::Standard]
        } else {
            vec![StructureTier::Standard]
        }
    }

    fn standard_chance_ceiling(&self) -> u32 {
        self.biomes
            .iter()
            .filter_map(|biome| self.biome_structure_entries(biome))
            .map(|entries| {
                entries
                    .iter()
                    .filter(|entry| {
                        self.structure_tier(entry.structure_index) == StructureTier::Standard
                    })
                    .fold(0u32, |total, entry| {
                        total.saturating_add(entry.spawn_chance_per_mille)
                    })
            })
            .max()
            .unwrap_or(0)
    }

    fn biome_structure_entries(&self, biome: &BiomeDefinition) -> Option<&[BiomeStructureEntry]> {
        let first_entry = (biome.packed_structures & 0xFFFF) as usize;
        let entry_count = ((biome.packed_structures >> 16) & 0xFFFF) as usize;
        self.biome_structures
            .get(first_entry..first_entry + entry_count)
    }

    fn coarse_coverage(&self, block_id: u16) -> Option<CoarseCoverage> {
        if block_id == 0 {
            return None;
        }
        let block_definition = self.registry.get(block_id as usize)?;
        let template = self
            .templates
            .get(block_definition.mesh_template_index as usize)?;
        let has_flag = |flag: u32| block_definition.flags & flag != 0;
        if has_flag(BLOCK_DEFINITION_FLAG_NON_SOLID)
            || template.flags & TEMPLATE_FLAG_FULL_CUBE == 0
        {
            None
        } else if !has_flag(BLOCK_DEFINITION_FLAG_TRANSPARENT)
            || has_flag(BLOCK_DEFINITION_FLAG_CAST_SHADOWS)
        {
            Some(CoarseCoverage::Opaque)
        } else if has_flag(BLOCK_DEFINITION_FLAG_TRANSLUCENT) {
            None
        } else {
            Some(CoarseCoverage::Cutout)
        }
    }

    fn pack_coarse_stamp(&self, cell_index: u32, block_id: u16) -> u32 {
        let only_empty = match self.coarse_coverage(block_id) {
            Some(CoarseCoverage::Cutout) => COARSE_STAMP_ONLY_EMPTY_BIT,
            _ => 0,
        };
        cell_index | only_empty | (u32::from(block_id) << 16)
    }
}

pub struct MultiblockContext<'a> {
    pub handle: MultiblockHandle,
    pub definition_index: u32,
    pub anchor: [i32; 3],
    pub rotation_yaw: u32,
    pub instance_seed: u32,
    pub is_generating: bool,
    pub assets: &'a MultiblockAssetsView,
    pub emit_buffer: Option<&'a mut Vec<MultiblockVoxelEntry>>,
}

impl MultiblockContext<'_> {
    pub fn palette_block(&self, key: &str) -> Option<u16> {
        self.assets.palette_block(self.definition_index, key)
    }

    pub fn param(&self, key: &str, default_value: f32) -> f32 {
        self.assets.param(self.definition_index, key, default_value)
    }
}

pub type StructureGenerateFn = fn(&mut MultiblockContext<'_>);

#[derive(Clone, Copy, Default)]
pub struct NativeStructureHandler {
    pub on_generate: Option<StructureGenerateFn>,
}

#[derive(Clone)]
pub enum StructureHandler {
    Native(NativeStructureHandler),
    Wasm(WasmStructureHandler),
}

pub struct MultiblockHeader {
    pub generation: u32,
    pub active: bool,
    pub definition_index: u32,
    pub handler_id: StructureHandlerId,
    pub event_mask: u32,
    pub flags: u32,
    pub anchor: [i32; 3],
    pub rotation_yaw: u32,
    pub instance_seed: u32,
    pub(crate) cell: Option<StructureCell>,
    pub bounds: AabbI32,
    pub voxel_count: u32,
    pub active_chunk_count: u32,
    pub state_words: [u64; 4],
    pub occupancy_bits: Vec<u64>,
    pub local_blocks: HashMap<[i32; 3], u16>,
    pub intersecting_chunks: Vec<ChunkCoordinate>,
}

pub(crate) struct LargeAreaJob {
    cell: StructureCell,
    structure: SelectedStructure,
    assets: Arc<MultiblockAssetsView>,
    hydrology_tiles: Arc<HydroTileMap>,
}

pub(crate) struct LargeArea {
    cell: StructureCell,
    blueprint: CellBlueprint,
}

struct CellBlueprint {
    has_structure: bool,
    definition_index: u32,
    anchor: [i32; 3],
    rotation_yaw: u32,
    instance_seed: u32,
    voxels: Vec<MultiblockVoxelEntry>,
    column_tops: HashMap<[i32; 2], i32>,
    full_stamps: HashMap<ChunkCoordinate, Vec<u32>>,
    coarse_stamps: HashMap<ChunkCoordinate, Vec<u32>>,
}

struct CoarseEditCells {
    filled_cells: Vec<(u32, u16)>,
    removed_mask: [u64; COARSE_CELL_COUNT / 64],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CoarseCoverage {
    Opaque,
    Cutout,
}

#[derive(Clone, Default)]
struct CoarseCellTally {
    block_counts: Vec<(u16, u32)>,
    opaque_voxels: u32,
    cutout_voxels: u32,
}

impl CoarseCellTally {
    fn add(&mut self, block_id: u16, coverage: CoarseCoverage) {
        match coverage {
            CoarseCoverage::Opaque => self.opaque_voxels += 1,
            CoarseCoverage::Cutout => self.cutout_voxels += 1,
        }
        match self
            .block_counts
            .iter_mut()
            .find(|(counted_block, _)| *counted_block == block_id)
        {
            Some((_, count)) => *count += 1,
            None => self.block_counts.push((block_id, 1)),
        }
    }

    fn dominant_block(&self) -> Option<u16> {
        if self.opaque_voxels == 0 && self.cutout_voxels < COARSE_CUTOUT_MIN_VOXELS {
            return None;
        }
        self.block_counts
            .iter()
            .max_by_key(|&&(block_id, count)| (count, std::cmp::Reverse(block_id)))
            .map(|&(block_id, _)| block_id)
    }
}

#[derive(Clone, Copy, Debug)]
struct SelectedStructure {
    definition_index: u32,
    anchor: [i32; 3],
    rotation_yaw: u32,
    instance_seed: u32,
}

#[derive(Clone, Copy, Debug)]
struct StructureReservation {
    footprint: StructureFootprint,
    priority: (u32, [i32; 2]),
}

pub struct BudgetedBfsJob {
    pub origin: [i32; 3],
    pub max_nodes: usize,
    pub match_block_ids: Vec<u16>,
    pub target_block_ids: Vec<u16>,
    pub queue: VecDeque<[i32; 3]>,
    pub visited: HashSet<[i32; 3]>,
    pub expanded: usize,
    pub tag: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetedBfsResult {
    pub origin: [i32; 3],
    pub tag: u64,
    pub found_target: bool,
}

#[derive(bevy_ecs::prelude::Resource, Default)]
pub struct BudgetedBfsQueue {
    jobs: VecDeque<BudgetedBfsJob>,
}

impl BudgetedBfsQueue {
    pub fn enqueue(
        &mut self,
        origin: [i32; 3],
        max_nodes: usize,
        match_block_ids: Vec<u16>,
        target_block_ids: Vec<u16>,
        tag: u64,
    ) {
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        queue.push_back(origin);
        visited.insert(origin);
        self.jobs.push_back(BudgetedBfsJob {
            origin,
            max_nodes: max_nodes.max(1),
            match_block_ids,
            target_block_ids,
            queue,
            visited,
            expanded: 0,
            tag,
        });
    }

    pub fn pending_count(&self) -> usize {
        self.jobs.len()
    }

    pub fn step_budget(
        &mut self,
        mirror: &crate::voxel_mirror::MirrorManager,
        budget: usize,
    ) -> Vec<BudgetedBfsResult> {
        let mut finished = Vec::new();
        let mut remaining = budget;
        while remaining > 0 && !self.jobs.is_empty() {
            let Some(mut job) = self.jobs.pop_front() else {
                break;
            };
            let mut completed: Option<bool> = None;
            while remaining > 0 && job.expanded < job.max_nodes {
                let Some(current) = job.queue.pop_front() else {
                    completed = Some(false);
                    break;
                };
                remaining -= 1;
                job.expanded += 1;
                for offset in NEIGHBOR_OFFSETS {
                    let neighbor = [
                        current[0] + offset[0],
                        current[1] + offset[1],
                        current[2] + offset[2],
                    ];
                    if job.visited.contains(&neighbor) {
                        continue;
                    }
                    let Some(sample) = mirror.voxel_get(neighbor) else {
                        continue;
                    };
                    if job.target_block_ids.contains(&sample.block_id) {
                        completed = Some(true);
                        break;
                    }
                    if job.match_block_ids.contains(&sample.block_id) {
                        job.visited.insert(neighbor);
                        job.queue.push_back(neighbor);
                    }
                }
                if completed.is_some() {
                    break;
                }
            }
            if completed.is_none() && (job.expanded >= job.max_nodes || job.queue.is_empty()) {
                completed = Some(false);
            }
            if let Some(found_target) = completed {
                finished.push(BudgetedBfsResult {
                    origin: job.origin,
                    tag: job.tag,
                    found_target,
                });
            } else {
                self.jobs.push_back(job);
            }
        }
        finished
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SpawnedStructure {
    pub(crate) definition_index: u32,
    pub(crate) anchor: [i32; 3],
    pub(crate) rotation_yaw: u32,
    pub(crate) instance_seed: u32,
}

struct SpawnedEntry {
    structure: SpawnedStructure,
    handle: MultiblockHandle,
}

pub struct MultiblockRegistry {
    spawned_structures: BTreeMap<(u32, [i32; 3]), SpawnedEntry>,
    spawned_by_chunk: HashMap<ChunkCoordinate, Vec<(u32, [i32; 3])>>,
    active_tiers: Vec<StructureTier>,
    standard_chance_ceiling: u32,
    standard_reservations: HashMap<StructureCell, Option<StructureReservation>>,
    pub assets: Arc<MultiblockAssetsView>,
    pub instances: Vec<MultiblockHeader>,
    free_indices: Vec<u32>,
    pub voxel_to_mb: HashMap<[i32; 3], MultiblockHandle>,
    pub chunk_to_mbs: HashMap<ChunkCoordinate, Vec<MultiblockHandle>>,
    structure_boxes_by_chunk: HashMap<ChunkCoordinate, Vec<StructureBoxEntry>>,
    road_blueprints: HashMap<([i32; 2], [i32; 2]), RoadBlueprint>,
    active_chunks_set: HashSet<ChunkCoordinate>,
    pub pending_chunk_mutations: HashMap<ChunkCoordinate, Vec<PendingVoxelMutation>>,
    cell_blueprints: HashMap<StructureCell, CellBlueprint>,
    cell_column_cache: HashMap<StructureCell, (u32, u32)>,
    cell_to_handle: HashMap<StructureCell, MultiblockHandle>,
    vegetation_cells: VecDeque<StructureCell>,
    lifecycle_outbox: Vec<WorldLifecycleEvent>,
    handlers: Vec<StructureHandler>,
    handler_names: HashMap<String, StructureHandlerId>,
    wasm_runtime: Option<WasmModRuntime>,
    wasm_bindings: Vec<Arc<WasmStructureBindings>>,
    bfs_queue: VecDeque<[i32; 3]>,
    bfs_visited: HashSet<[i32; 3]>,
    pub active_instance_count: i64,
    pub pending_mutation_count: i64,
}

pub fn multiblock_emit_voxel(
    context: &mut MultiblockContext<'_>,
    relative_offset: [i32; 3],
    block_id: u16,
) {
    if !context.is_generating || block_id == 0 {
        return;
    }
    if let Some(buffer) = context.emit_buffer.as_deref_mut() {
        buffer.push(MultiblockVoxelEntry {
            world_voxel: [
                context.anchor[0] + relative_offset[0],
                context.anchor[1] + relative_offset[1],
                context.anchor[2] + relative_offset[2],
            ],
            block_id,
        });
    }
}

pub(crate) fn prepare_large_areas(
    registry: &Mutex<MultiblockRegistry>,
    chunk_coords: &[ChunkCoordinate],
) {
    let jobs = registry.lock().missing_large_areas(chunk_coords);
    for job in jobs {
        let area = job.build();
        registry.lock().insert_large_area(area);
    }
}

impl LargeAreaJob {
    pub(crate) fn cell(&self) -> StructureCell {
        self.cell
    }

    pub(crate) fn build(self) -> LargeArea {
        LargeArea {
            cell: self.cell,
            blueprint: build_large_area_blueprint(
                &self.assets,
                &self.hydrology_tiles,
                self.structure,
            ),
        }
    }
}

impl LargeArea {
    pub(crate) fn cell(&self) -> StructureCell {
        self.cell
    }
}

impl MultiblockRegistry {
    pub fn new(assets: MultiblockAssetsView) -> Self {
        let wasm_bindings = assets.wasm_bindings();
        Self {
            spawned_structures: BTreeMap::new(),
            spawned_by_chunk: HashMap::new(),
            active_tiers: assets.active_tiers(),
            standard_chance_ceiling: assets.standard_chance_ceiling(),
            standard_reservations: HashMap::new(),
            assets: Arc::new(assets),
            instances: Vec::new(),
            free_indices: Vec::new(),
            voxel_to_mb: HashMap::new(),
            chunk_to_mbs: HashMap::new(),
            structure_boxes_by_chunk: HashMap::new(),
            road_blueprints: HashMap::new(),
            active_chunks_set: HashSet::new(),
            pending_chunk_mutations: HashMap::new(),
            cell_blueprints: HashMap::new(),
            cell_column_cache: HashMap::new(),
            cell_to_handle: HashMap::new(),
            vegetation_cells: VecDeque::new(),
            lifecycle_outbox: Vec::new(),
            handlers: Vec::new(),
            handler_names: HashMap::new(),
            wasm_runtime: None,
            wasm_bindings,
            bfs_queue: VecDeque::new(),
            bfs_visited: HashSet::new(),
            active_instance_count: 0,
            pending_mutation_count: 0,
        }
    }

    pub fn register_handler(
        &mut self,
        name: &str,
        handler: StructureHandler,
    ) -> StructureHandlerId {
        if let Some(&existing_id) = self.handler_names.get(name) {
            self.handlers[existing_id.0 as usize] = handler;
            return existing_id;
        }
        let handler_id = StructureHandlerId(self.handlers.len() as u32);
        self.handlers.push(handler);
        self.handler_names.insert(name.to_owned(), handler_id);
        handler_id
    }

    pub fn register_wasm_modules(&mut self, modules: &[VpackWasmModule]) -> usize {
        if modules.is_empty() {
            return 0;
        }
        if self.wasm_runtime.is_none() {
            match WasmModRuntime::new() {
                Ok(runtime) => self.wasm_runtime = Some(runtime),
                Err(error) => {
                    tracing::error!("Falha ao inicializar WasmModRuntime: {}", error);
                    return 0;
                }
            }
        }
        let mut compiled_handlers = Vec::with_capacity(modules.len());
        if let Some(runtime) = self.wasm_runtime.as_ref() {
            for module in modules {
                match runtime.compile_handler(&module.handler_name, &module.wasm_bytes) {
                    Ok(handler) => {
                        compiled_handlers.push((module.handler_name.as_str(), handler));
                    }
                    Err(error) => {
                        tracing::error!(
                            "Falha ao carregar modulo wasm '{}': {}",
                            module.handler_name,
                            error
                        );
                    }
                }
            }
        }
        let registered_count = compiled_handlers.len();
        for (handler_name, handler) in compiled_handlers {
            self.register_handler(handler_name, StructureHandler::Wasm(handler));
        }
        registered_count
    }

    pub fn overlaps_protected_voxels(
        &self,
        definition_index: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        provenance: &crate::block_provenance::BlockProvenanceSnapshot,
    ) -> bool {
        let Some(definition) = self
            .assets
            .structure_definitions
            .get(definition_index as usize)
            .copied()
        else {
            return false;
        };
        if definition.kind == STRUCTURE_KIND_STATIC {
            let mut emitted = Vec::new();
            emit_static_voxels(&self.assets, definition, anchor, rotation_yaw, &mut emitted);
            for entry in emitted {
                if entry.block_id == 0 || entry.world_voxel == anchor {
                    continue;
                }
                if provenance.is_player_built(entry.world_voxel)
                    || self
                        .structure_at_voxel(entry.world_voxel)
                        .is_some_and(|prot| !prot.is_weathering)
                {
                    return true;
                }
            }
            return false;
        }
        for dx in -1..=1 {
            for dy in 1..=5 {
                for dz in -1..=1 {
                    let coord = [anchor[0] + dx, anchor[1] + dy, anchor[2] + dz];
                    if provenance.is_player_built(coord)
                        || self
                            .structure_at_voxel(coord)
                            .is_some_and(|prot| !prot.is_weathering)
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn validate_structure_clearance(
        &self,
        definition_index: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        mirror: &crate::voxel_mirror::MirrorManager,
        replaceable_ids: &[u32],
    ) -> bool {
        let Some(definition) = self
            .assets
            .structure_definitions
            .get(definition_index as usize)
            .copied()
        else {
            return false;
        };
        if definition.kind == STRUCTURE_KIND_STATIC {
            let mut emitted = Vec::new();
            emit_static_voxels(&self.assets, definition, anchor, rotation_yaw, &mut emitted);
            for entry in emitted {
                if entry.world_voxel == anchor {
                    continue;
                }
                let Some(sample) = mirror.voxel_get(entry.world_voxel) else {
                    return false;
                };
                if sample.block_id != 0 && !replaceable_ids.contains(&u32::from(sample.block_id)) {
                    return false;
                }
            }
            return true;
        }
        for dx in -1..=1 {
            for dy in 1..=5 {
                for dz in -1..=1 {
                    let coord = [anchor[0] + dx, anchor[1] + dy, anchor[2] + dz];
                    let Some(sample) = mirror.voxel_get(coord) else {
                        return false;
                    };
                    if sample.block_id != 0
                        && !replaceable_ids.contains(&u32::from(sample.block_id))
                    {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn spawn(
        &mut self,
        definition_index: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
        handler_override: StructureHandlerId,
    ) -> (MultiblockHandle, Vec<PendingVoxelMutation>) {
        let (resolved_handler_id, emitted_voxels) = self.emit_spawn_voxels(
            definition_index,
            anchor,
            rotation_yaw,
            instance_seed,
            handler_override,
        );
        let definition = self
            .assets
            .structure_definitions
            .get(definition_index as usize)
            .copied();

        let (event_mask, flags) = definition
            .map(|d| (d.event_mask, d.flags))
            .unwrap_or((0, 0));

        let handle = self.create_instance(
            definition_index,
            resolved_handler_id,
            event_mask,
            flags,
            anchor,
            rotation_yaw,
            instance_seed,
            None,
            &emitted_voxels,
        );

        let mut immediate_edits = Vec::new();
        if handle != MULTIBLOCK_HANDLE_INVALID {
            if !emitted_voxels.is_empty() {
                self.track_spawned_structure(
                    SpawnedStructure {
                        definition_index,
                        anchor,
                        rotation_yaw,
                        instance_seed,
                    },
                    handle,
                    &emitted_voxels,
                );
            }
            for entry in &emitted_voxels {
                let (chunk_coord, _) = voxel_chunk_and_index(entry.world_voxel);
                if self.active_chunks_set.contains(&chunk_coord) {
                    immediate_edits.push(PendingVoxelMutation {
                        world_voxel: entry.world_voxel,
                        block_id: entry.block_id,
                    });
                } else {
                    self.record_pending_mutation(chunk_coord, entry.world_voxel, entry.block_id);
                }
            }
        }
        (handle, immediate_edits)
    }

    pub(crate) fn spawned_structures(&self) -> Vec<SpawnedStructure> {
        self.spawned_structures
            .values()
            .map(|entry| entry.structure)
            .collect()
    }

    pub(crate) fn restore_spawned_structures(&mut self, structures: &[SpawnedStructure]) {
        for &structure in structures {
            let key = (structure.definition_index, structure.anchor);
            if self.spawned_structures.contains_key(&key) {
                continue;
            }
            let (_, voxels) = self.emit_spawn_voxels(
                structure.definition_index,
                structure.anchor,
                structure.rotation_yaw,
                structure.instance_seed,
                STRUCTURE_HANDLER_INVALID,
            );
            self.track_spawned_structure(structure, MULTIBLOCK_HANDLE_INVALID, &voxels);
        }
    }

    pub(crate) fn extract_spawned_structures(
        &mut self,
        region: RegionCoordinate,
    ) -> Vec<SpawnedStructure> {
        let (extracted, inactive_keys): (Vec<SpawnedStructure>, Vec<Option<_>>) = self
            .spawned_structures
            .iter()
            .filter(|(key, _)| region_of_chunk(voxel_chunk_and_index(key.1).0) == region)
            .map(|(&key, entry)| {
                let is_inactive = !self.is_handle_valid(entry.handle);
                (entry.structure, is_inactive.then_some(key))
            })
            .unzip();
        let inactive_keys: HashSet<_> = inactive_keys.into_iter().flatten().collect();
        if !inactive_keys.is_empty() {
            self.spawned_structures
                .retain(|key, _| !inactive_keys.contains(key));
            self.spawned_by_chunk.retain(|_, keys| {
                keys.retain(|key| !inactive_keys.contains(key));
                !keys.is_empty()
            });
        }
        extracted
    }

    pub(crate) fn reactivate_spawned_structures(
        &mut self,
        coordinate: ChunkCoordinate,
        world_edits: &WorldEditStore,
    ) {
        let dormant: Vec<SpawnedStructure> = self
            .spawned_by_chunk
            .get(&coordinate)
            .into_iter()
            .flatten()
            .filter_map(|key| self.spawned_structures.get(key))
            .filter(|entry| !self.is_handle_valid(entry.handle))
            .map(|entry| entry.structure)
            .collect();
        for structure in dormant {
            let key = (structure.definition_index, structure.anchor);
            let (handler_id, mut voxels) = self.emit_spawn_voxels(
                structure.definition_index,
                structure.anchor,
                structure.rotation_yaw,
                structure.instance_seed,
                STRUCTURE_HANDLER_INVALID,
            );
            apply_world_edits(&mut voxels, world_edits);
            if voxels.is_empty() {
                self.spawned_structures.remove(&key);
                continue;
            }
            let (event_mask, flags) = self
                .assets
                .structure_definitions
                .get(structure.definition_index as usize)
                .map_or((0, 0), |definition| {
                    (definition.event_mask, definition.flags)
                });
            let handle = self.create_instance(
                structure.definition_index,
                handler_id,
                event_mask,
                flags,
                structure.anchor,
                structure.rotation_yaw,
                structure.instance_seed,
                None,
                &voxels,
            );
            if let Some(entry) = self.spawned_structures.get_mut(&key) {
                entry.handle = handle;
            }
        }
    }

    pub fn set_voxel(
        &mut self,
        handle: MultiblockHandle,
        world_voxel: [i32; 3],
        block_id: u16,
    ) -> (bool, Option<PendingVoxelMutation>) {
        if !self.is_handle_valid(handle) {
            return (false, None);
        }
        let (chunk_coord, _) = voxel_chunk_and_index(world_voxel);
        let index = handle.index as usize;

        if block_id == 0 {
            if self.instances[index]
                .local_blocks
                .remove(&world_voxel)
                .is_some()
            {
                self.instances[index].voxel_count =
                    self.instances[index].voxel_count.saturating_sub(1);
                set_occupancy_bit(&mut self.instances[index], world_voxel, false);
                if self.voxel_to_mb.get(&world_voxel).copied() == Some(handle) {
                    self.voxel_to_mb.remove(&world_voxel);
                }
            }
        } else {
            let existed = self.instances[index]
                .local_blocks
                .insert(world_voxel, block_id)
                .is_some();
            if !existed {
                self.instances[index].voxel_count += 1;
            }
            if !aabb_contains(self.instances[index].bounds, world_voxel) {
                expand_bounds_and_rebuild_occupancy(&mut self.instances[index], world_voxel);
            } else {
                set_occupancy_bit(&mut self.instances[index], world_voxel, true);
            }
            self.voxel_to_mb.insert(world_voxel, handle);
            self.ensure_chunk_link(index, handle, chunk_coord);
        }

        if self.active_chunks_set.contains(&chunk_coord) {
            (
                true,
                Some(PendingVoxelMutation {
                    world_voxel,
                    block_id,
                }),
            )
        } else {
            self.record_pending_mutation(chunk_coord, world_voxel, block_id);
            (true, None)
        }
    }

    pub fn remove_voxel(
        &mut self,
        handle: MultiblockHandle,
        world_voxel: [i32; 3],
    ) -> (bool, Option<PendingVoxelMutation>) {
        self.set_voxel(handle, world_voxel, 0)
    }

    pub fn voxel(&self, handle: MultiblockHandle, world_voxel: [i32; 3]) -> Option<u16> {
        if !self.is_handle_valid(handle) {
            return None;
        }
        self.instances[handle.index as usize]
            .local_blocks
            .get(&world_voxel)
            .copied()
    }

    pub fn find_disconnected_bfs6(
        &mut self,
        handle: MultiblockHandle,
        root_voxels: &[[i32; 3]],
    ) -> Vec<[i32; 3]> {
        let _zone = vox_tracy::zone_span("multiblock_bfs6");
        if !self.is_handle_valid(handle) {
            return Vec::new();
        }
        let index = handle.index as usize;
        if self.instances[index].local_blocks.is_empty() {
            return Vec::new();
        }

        self.bfs_queue.clear();
        self.bfs_visited.clear();

        for &root in root_voxels {
            if self.instances[index].local_blocks.contains_key(&root)
                && self.bfs_visited.insert(root)
            {
                self.bfs_queue.push_back(root);
            }
        }

        while let Some(current) = self.bfs_queue.pop_front() {
            for offset in NEIGHBOR_OFFSETS {
                let neighbor = [
                    current[0] + offset[0],
                    current[1] + offset[1],
                    current[2] + offset[2],
                ];
                if self.instances[index].local_blocks.contains_key(&neighbor)
                    && self.bfs_visited.insert(neighbor)
                {
                    self.bfs_queue.push_back(neighbor);
                }
            }
        }

        self.instances[index]
            .local_blocks
            .keys()
            .copied()
            .filter(|coord| !self.bfs_visited.contains(coord))
            .collect()
    }

    pub fn publish_telemetry(&self) {
        let _zone = vox_tracy::zone_span("multiblock_gameplay_update");
        vox_tracy::plot_f64("mb_active_instances", self.active_instance_count as f64);
        vox_tracy::plot_f64("mb_tracked_voxels", self.voxel_to_mb.len() as f64);
        vox_tracy::plot_f64(
            "mb_pending_chunk_mutations",
            self.pending_mutation_count as f64,
        );
    }

    pub fn drain_lifecycle_outbox(&mut self, destination: &mut Vec<WorldLifecycleEvent>) {
        destination.append(&mut self.lifecycle_outbox);
    }

    pub fn on_chunk_activated(&mut self, coordinate: ChunkCoordinate) -> Vec<PendingVoxelMutation> {
        if self.active_chunks_set.insert(coordinate)
            && let Some(handles) = self.chunk_to_mbs.get(&coordinate).cloned()
        {
            for handle in handles {
                if self.is_handle_valid(handle) {
                    self.instances[handle.index as usize].active_chunk_count += 1;
                }
            }
        }
        if let Some(mutations) = self.pending_chunk_mutations.remove(&coordinate) {
            self.pending_mutation_count -= mutations.len() as i64;
            mutations
        } else {
            Vec::new()
        }
    }

    pub fn on_chunk_unloaded(&mut self, coordinate: ChunkCoordinate) {
        if self.active_chunks_set.remove(&coordinate)
            && let Some(handles) = self.chunk_to_mbs.get(&coordinate).cloned()
        {
            for handle in handles {
                if !self.is_handle_valid(handle) {
                    continue;
                }
                let index = handle.index as usize;
                self.instances[index].active_chunk_count =
                    self.instances[index].active_chunk_count.saturating_sub(1);
                if self.instances[index].active_chunk_count == 0 {
                    if self.instances[index].event_mask != 0 {
                        let instance = self.instance_reference(handle);
                        self.lifecycle_outbox
                            .push(WorldLifecycleEvent::StructureUnloaded { instance });
                    }
                    self.destroy_instance(handle);
                }
            }
        }
    }

    pub fn on_external_voxel_edit(&mut self, world_voxel: [i32; 3], new_block_id: u32) {
        let Some(&handle) = self.voxel_to_mb.get(&world_voxel) else {
            return;
        };
        if !self.is_handle_valid(handle) {
            self.voxel_to_mb.remove(&world_voxel);
            return;
        }
        let index = handle.index as usize;
        let Some(&old_block_id) = self.instances[index].local_blocks.get(&world_voxel) else {
            self.voxel_to_mb.remove(&world_voxel);
            return;
        };
        let new_block_u16 = new_block_id as u16;
        let event_flag = if new_block_u16 == 0 {
            STRUCTURE_EVENT_ON_BROKEN
        } else {
            STRUCTURE_EVENT_ON_REPLACED
        };

        if new_block_u16 == 0 {
            self.instances[index].local_blocks.remove(&world_voxel);
            self.voxel_to_mb.remove(&world_voxel);
            set_occupancy_bit(&mut self.instances[index], world_voxel, false);
            self.instances[index].voxel_count = self.instances[index].voxel_count.saturating_sub(1);
        } else {
            self.instances[index]
                .local_blocks
                .insert(world_voxel, new_block_u16);
            set_occupancy_bit(&mut self.instances[index], world_voxel, true);
        }

        if (self.instances[index].event_mask & event_flag) != 0 {
            let instance = self.instance_reference(handle);
            let event = if new_block_u16 == 0 {
                WorldLifecycleEvent::StructureVoxelBroken {
                    instance,
                    world_voxel,
                    old_block_id: old_block_id as u32,
                    new_block_id: 0,
                }
            } else {
                WorldLifecycleEvent::StructureVoxelReplaced {
                    instance,
                    world_voxel,
                    old_block_id: old_block_id as u32,
                    new_block_id: new_block_u16 as u32,
                }
            };
            self.lifecycle_outbox.push(event);
        }
    }

    pub fn collect_missing_cell_columns(
        &mut self,
        chunk_coords: &[ChunkCoordinate],
    ) -> Vec<(StructureCell, [i32; 2])> {
        if self.assets.structure_definitions.is_empty() || self.assets.biome_structures.is_empty() {
            return Vec::new();
        }
        let standard_margin = MAX_STRUCTURE_EXTENT_XZ as i32 + STRUCTURE_CELL_SIZE;
        let mut seen = HashSet::new();
        let mut missing = Vec::new();
        for &coord in chunk_coords {
            for tier_index in 0..self.active_tiers.len() {
                let tier = self.active_tiers[tier_index];
                let margin = match tier {
                    StructureTier::Standard if !self.assets.can_use_cpu_worldgen_parity => {
                        STANDARD_NEIGHBOR_REACH
                    }
                    StructureTier::Standard | StructureTier::Vegetation => 0,
                    StructureTier::Large => standard_margin,
                };
                for cell in cells_reaching_chunk(coord, tier, margin) {
                    if self.cell_blueprints.contains_key(&cell)
                        || self.cell_column_cache.contains_key(&cell)
                        || !seen.insert(cell)
                    {
                        continue;
                    }
                    let (candidate, anchor) =
                        cell_candidate(self.assets.biome_globals.semente, cell);
                    if !self.can_roll_structure(cell.tier, &candidate) {
                        continue;
                    }
                    if self.assets.can_use_cpu_worldgen_parity {
                        let column = evaluate_column_cpu(&self.assets, anchor[0], anchor[1]);
                        self.cell_column_cache.insert(cell, column);
                    } else {
                        missing.push((cell, anchor));
                    }
                }
            }
        }
        missing
    }

    pub(crate) fn can_prepare_large_areas(&self) -> bool {
        self.assets.can_use_cpu_worldgen_parity
            && self.active_tiers.contains(&StructureTier::Large)
    }

    pub(crate) fn missing_large_areas(
        &mut self,
        chunk_coords: &[ChunkCoordinate],
    ) -> Vec<LargeAreaJob> {
        if !self.active_tiers.contains(&StructureTier::Large) {
            return Vec::new();
        }
        let margin = MAX_STRUCTURE_EXTENT_XZ as i32 + STRUCTURE_CELL_SIZE;
        let cells: HashSet<StructureCell> = chunk_coords
            .iter()
            .flat_map(|&coordinate| cells_reaching_chunk(coordinate, StructureTier::Large, margin))
            .filter(|cell| !self.cell_blueprints.contains_key(cell))
            .collect();
        if cells.is_empty() {
            return Vec::new();
        }
        let hydrology_tiles = Arc::new(self.assets.hydrology_tiles.read().clone());
        let mut jobs = Vec::new();
        for cell in cells {
            match self.select_cell_structure(cell) {
                Some(structure) => jobs.push(LargeAreaJob {
                    cell,
                    structure,
                    assets: Arc::clone(&self.assets),
                    hydrology_tiles: Arc::clone(&hydrology_tiles),
                }),
                None => {
                    self.cell_blueprints.insert(cell, CellBlueprint::empty());
                }
            }
        }
        jobs
    }

    pub(crate) fn insert_large_area(&mut self, area: LargeArea) {
        let LargeArea { cell, blueprint } = area;
        if self.cell_blueprints.contains_key(&cell) {
            return;
        }
        let has_structure = blueprint.has_structure;
        self.cell_blueprints.insert(cell, blueprint);
        if has_structure {
            self.discard_farthest_large_area(cell);
        }
    }

    pub fn insert_probed_cell_columns(&mut self, probed: &[(StructureCell, u32, u32)]) {
        for &(cell, height, biome_index) in probed {
            self.cell_column_cache.insert(cell, (height, biome_index));
        }
    }

    pub(crate) fn build_full_batch_stamps(
        &mut self,
        ring_index: usize,
        chunks_per_batch: usize,
        tasks: &[GenerationTask],
        vegetation: &[Option<ChunkVegetation>],
        full_stamp_jobs_ptr: *mut StampChunkJob,
        full_stamp_edits_ptr: *mut u32,
        world_edits: &WorldEditStore,
    ) -> u32 {
        let _zone = vox_tracy::zone_span("multiblock_stamp_build_full");
        let job_base = ring_index * chunks_per_batch;
        let edit_base = ring_index * chunks_per_batch * CHUNK_VOXEL_COUNT;
        let mut stamp_job_count = 0u32;
        let mut edit_cursor = 0usize;

        for (task_index, task) in tasks.iter().enumerate() {
            if task.clear_empty {
                continue;
            }
            let first_local_edit = edit_cursor;
            let mut task_edit_count = 0usize;
            let mut written_voxels = [0u64; CHUNK_VOXEL_COUNT / 64];

            if let Some(edits) = world_edits.chunk(task.coordinate) {
                let _edits_zone = vox_tracy::zone_span("world_edits_stamp");
                for (voxel_index, block_id) in edits.iter() {
                    mark_first_write(&mut written_voxels, voxel_index as usize);
                    unsafe {
                        *full_stamp_edits_ptr.add(edit_base + edit_cursor) =
                            pack_voxel_edit(u32::from(voxel_index), u32::from(block_id));
                    }
                    edit_cursor += 1;
                    task_edit_count += 1;
                }
            }

            let mut emit = |packed_edit: u32| {
                unsafe {
                    *full_stamp_edits_ptr.add(edit_base + edit_cursor) = packed_edit;
                }
                edit_cursor += 1;
                task_edit_count += 1;
            };
            for cell in self.generated_cells(task.coordinate) {
                self.emit_cell_stamps(
                    cell,
                    task.coordinate,
                    world_edits,
                    &mut written_voxels,
                    &mut emit,
                );
            }
            for road in self.road_blueprints.values() {
                if let Some(stamps) = road.full_stamps.get(&task.coordinate) {
                    let chunk_edits = world_edits.chunk(task.coordinate);
                    for &packed_edit in stamps {
                        let voxel_index = (packed_edit & 0x7FFF) as u16;
                        if chunk_edits.is_some_and(|edits| edits.get(voxel_index).is_some()) {
                            continue;
                        }
                        if mark_first_write(&mut written_voxels, voxel_index as usize) {
                            emit(packed_edit);
                        }
                    }
                }
            }
            if let Some(vegetation) = vegetation.get(task_index).and_then(Option::as_ref) {
                self.emit_vegetation_stamps(
                    task.coordinate,
                    vegetation,
                    world_edits,
                    &mut written_voxels,
                    &mut emit,
                );
            }

            if task_edit_count > 0 {
                unsafe {
                    *full_stamp_jobs_ptr.add(job_base + (stamp_job_count as usize)) =
                        StampChunkJob {
                            batch_chunk_index: task_index as u32,
                            mirror_ring_slot: task.mirror_ring_slot,
                            first_edit: (edit_base + first_local_edit) as u32,
                            edit_count: task_edit_count as u32,
                        };
                }
                stamp_job_count += 1;
            }
        }
        stamp_job_count
    }

    pub(crate) fn build_coarse_batch_stamps(
        &mut self,
        ring_index: usize,
        tasks: &[(ChunkCoordinate, u32, u32)],
        vegetation: &[Vec<VegetationStructure>],
        coarse_stamp_jobs_ptr: *mut CoarseStampJob,
        coarse_stamp_cells_ptr: *mut u32,
        world_edits: &WorldEditStore,
    ) -> u32 {
        let _zone = vox_tracy::zone_span("multiblock_stamp_build_coarse");
        let assets = Arc::clone(&self.assets);
        let job_base = ring_index * COARSE_CHUNKS_PER_BATCH;
        let cell_base = ring_index * MAX_COARSE_STAMP_CELLS_PER_BATCH;
        let mut stamp_job_count = 0u32;
        let mut cell_cursor = 0usize;

        for (task_index, &(coordinate, storage_slot_index, source_full_slot)) in
            tasks.iter().enumerate()
        {
            if source_full_slot != u32::MAX {
                continue;
            }
            let first_local_cell = cell_cursor;
            let mut written_cells = [0u64; COARSE_CELL_COUNT / 64];
            let mut emit_cell = |cell_index: u32, block_id: u16| {
                if !mark_first_write(&mut written_cells, cell_index as usize) {
                    return;
                }
                unsafe {
                    *coarse_stamp_cells_ptr.add(cell_base + cell_cursor) =
                        assets.pack_coarse_stamp(cell_index, block_id);
                }
                cell_cursor += 1;
            };

            let edits = world_edits.chunk(coordinate);
            let mut removed_mask = [0u64; COARSE_CELL_COUNT / 64];
            if let Some(edits) = edits {
                let _edits_zone = vox_tracy::zone_span("world_edits_stamp_coarse");
                let edit_cells = collect_coarse_edit_cells(&self.assets, edits);
                for (cell_index, block_id) in edit_cells.filled_cells {
                    emit_cell(cell_index, block_id);
                }
                removed_mask = edit_cells.removed_mask;
            }

            let generated_cells = self.generated_cells(coordinate);
            for road in self.road_blueprints.values() {
                if let Some(stamps) = road.coarse_stamps.get(&coordinate) {
                    for &packed_cell in stamps {
                        let cell_index = packed_cell & 0x1FF;
                        if !is_marked(&removed_mask, cell_index as usize) {
                            emit_cell(cell_index, (packed_cell >> 16) as u16);
                        }
                    }
                }
            }
            let vegetation_structures = vegetation.get(task_index).map_or(&[][..], Vec::as_slice);
            for source_index in 0..generated_cells.len() + vegetation_structures.len() {
                let cell = match generated_cells.get(source_index) {
                    Some(&cell) => cell,
                    None => self.ensure_vegetation_blueprint(
                        &vegetation_structures[source_index - generated_cells.len()],
                    ),
                };
                let Some(blueprint) = self
                    .cell_blueprints
                    .get(&cell)
                    .filter(|bp| bp.has_structure)
                else {
                    continue;
                };
                for &packed_cell in blueprint
                    .coarse_stamps
                    .get(&coordinate)
                    .into_iter()
                    .flatten()
                {
                    let cell_index = packed_cell & 0x1FF;
                    if !is_marked(&removed_mask, cell_index as usize) {
                        emit_cell(cell_index, (packed_cell >> 16) as u16);
                    }
                }
                let Some(edits) = edits.filter(|_| removed_mask.iter().any(|&word| word != 0))
                else {
                    continue;
                };
                let mut surviving_cells: HashMap<u32, CoarseCellTally> = HashMap::new();
                for &packed_edit in blueprint.full_stamps.get(&coordinate).into_iter().flatten() {
                    let voxel_index = (packed_edit & 0x7FFF) as u16;
                    let block_id = (packed_edit >> 16) as u16;
                    let cell_index = coarse_cell_index(voxel_index);
                    if is_marked(&removed_mask, cell_index as usize)
                        && edits.get(voxel_index).is_none()
                        && let Some(coverage) = self.assets.coarse_coverage(block_id)
                    {
                        surviving_cells
                            .entry(cell_index)
                            .or_default()
                            .add(block_id, coverage);
                    }
                }
                for (cell_index, tally) in surviving_cells {
                    if let Some(block_id) = tally.dominant_block() {
                        emit_cell(cell_index, block_id);
                    }
                }
            }

            let task_cell_count = cell_cursor - first_local_cell;
            if task_cell_count > 0 {
                unsafe {
                    *coarse_stamp_jobs_ptr.add(job_base + (stamp_job_count as usize)) =
                        CoarseStampJob {
                            storage_slot_index,
                            first_cell: (cell_base + first_local_cell) as u32,
                            cell_count: task_cell_count as u32,
                            padding: (job_base + task_index) as u32,
                        };
                }
                stamp_job_count += 1;
            }
        }
        stamp_job_count
    }

    pub(crate) fn compose_vegetation_edits(
        &mut self,
        coordinate: ChunkCoordinate,
        vegetation: &ChunkVegetation,
        world_edits: &WorldEditStore,
    ) -> Vec<u32> {
        let _zone = vox_tracy::zone_span("vegetation_compose");
        let mut written_voxels = [0u64; CHUNK_VOXEL_COUNT / 64];
        for (voxel_index, _) in world_edits
            .chunk(coordinate)
            .into_iter()
            .flat_map(ChunkEdits::iter)
        {
            mark_first_write(&mut written_voxels, voxel_index as usize);
        }
        for cell in self.generated_cells(coordinate) {
            for packed_edit in self
                .cell_blueprints
                .get(&cell)
                .and_then(|blueprint| blueprint.full_stamps.get(&coordinate))
                .into_iter()
                .flatten()
            {
                mark_first_write(&mut written_voxels, (packed_edit & 0x7FFF) as usize);
            }
        }
        let mut vegetation_edits = Vec::new();
        self.emit_vegetation_stamps(
            coordinate,
            vegetation,
            world_edits,
            &mut written_voxels,
            &mut |packed_edit| vegetation_edits.push(packed_edit),
        );
        vegetation_edits
    }

    pub(crate) fn vegetation_touches_chunk(
        &mut self,
        structure: &VegetationStructure,
        coordinate: ChunkCoordinate,
    ) -> bool {
        let cell = self.ensure_vegetation_blueprint(structure);
        self.cell_blueprints
            .get(&cell)
            .is_some_and(|blueprint| blueprint.full_stamps.contains_key(&coordinate))
    }

    fn generated_cells(&mut self, coordinate: ChunkCoordinate) -> Vec<StructureCell> {
        if self.assets.structure_definitions.is_empty() || self.assets.biome_structures.is_empty() {
            return Vec::new();
        }
        let cells: Vec<StructureCell> = self
            .active_tiers
            .iter()
            .flat_map(|&tier| cells_reaching_chunk(coordinate, tier, 0))
            .collect();
        for &cell in &cells {
            self.ensure_cell_blueprint(cell);
        }
        cells
    }

    fn emit_cell_stamps(
        &mut self,
        cell: StructureCell,
        coordinate: ChunkCoordinate,
        world_edits: &WorldEditStore,
        written_voxels: &mut [u64],
        emit: &mut impl FnMut(u32),
    ) {
        let Some(packed_edits) = self
            .cell_blueprints
            .get(&cell)
            .filter(|blueprint| blueprint.has_structure)
            .and_then(|blueprint| blueprint.full_stamps.get(&coordinate))
            .filter(|packed_edits| !packed_edits.is_empty())
            .cloned()
        else {
            return;
        };
        self.ensure_cell_instance(cell, world_edits);
        for packed_edit in packed_edits {
            if mark_first_write(written_voxels, (packed_edit & 0x7FFF) as usize) {
                emit(packed_edit);
            }
        }
    }

    fn emit_vegetation_stamps(
        &mut self,
        coordinate: ChunkCoordinate,
        vegetation: &ChunkVegetation,
        world_edits: &WorldEditStore,
        written_voxels: &mut [u64],
        emit: &mut impl FnMut(u32),
    ) {
        for structure in &vegetation.structures {
            let cell = self.ensure_vegetation_blueprint(structure);
            self.emit_cell_stamps(cell, coordinate, world_edits, written_voxels, emit);
        }
        for &packed_edit in &vegetation.blocks {
            if mark_first_write(written_voxels, (packed_edit & 0x7FFF) as usize) {
                emit(packed_edit);
            }
        }
    }

    fn ensure_vegetation_blueprint(&mut self, structure: &VegetationStructure) -> StructureCell {
        let cell = StructureCell {
            tier: StructureTier::Vegetation,
            coordinate: [structure.anchor[0], structure.anchor[2]],
        };
        if self.cell_blueprints.contains_key(&cell) {
            return cell;
        }
        let has_random_yaw = self
            .assets
            .structure_definitions
            .get(structure.definition_index as usize)
            .is_some_and(|definition| definition.flags & STRUCTURE_FLAG_RANDOM_YAW != 0);
        let blueprint = self.build_standard_blueprint(SelectedStructure {
            definition_index: structure.definition_index,
            anchor: structure.anchor,
            rotation_yaw: if has_random_yaw {
                structure.instance_seed >> 30
            } else {
                0
            },
            instance_seed: structure.instance_seed,
        });
        if self.vegetation_cells.len() >= MAX_CACHED_VEGETATION_BLUEPRINTS
            && let Some(oldest) = self.vegetation_cells.pop_front()
        {
            self.cell_blueprints.remove(&oldest);
        }
        self.cell_blueprints.insert(cell, blueprint);
        self.vegetation_cells.push_back(cell);
        cell
    }

    fn instance_reference(&self, handle: MultiblockHandle) -> StructureInstanceRef {
        let header = &self.instances[handle.index as usize];
        StructureInstanceRef {
            structure_id: header.definition_index,
            instance_index: handle.index,
            instance_generation: handle.generation,
            rotation_yaw: header.rotation_yaw,
            anchor: header.anchor,
        }
    }

    fn is_handle_valid(&self, handle: MultiblockHandle) -> bool {
        if handle.index == u32::MAX || (handle.index as usize) >= self.instances.len() {
            return false;
        }
        let header = &self.instances[handle.index as usize];
        header.active && header.generation == handle.generation
    }

    fn ensure_chunk_link(
        &mut self,
        header_index: usize,
        handle: MultiblockHandle,
        chunk_coord: ChunkCoordinate,
    ) {
        if self.instances[header_index]
            .intersecting_chunks
            .contains(&chunk_coord)
        {
            return;
        }
        self.instances[header_index]
            .intersecting_chunks
            .push(chunk_coord);
        if self.active_chunks_set.contains(&chunk_coord) {
            self.instances[header_index].active_chunk_count += 1;
        }
        self.chunk_to_mbs
            .entry(chunk_coord)
            .or_default()
            .push(handle);
    }

    fn record_pending_mutation(
        &mut self,
        chunk_coord: ChunkCoordinate,
        world_voxel: [i32; 3],
        block_id: u16,
    ) {
        let list = self.pending_chunk_mutations.entry(chunk_coord).or_default();
        for existing in list.iter_mut() {
            if existing.world_voxel == world_voxel {
                existing.block_id = block_id;
                return;
            }
        }
        list.push(PendingVoxelMutation {
            world_voxel,
            block_id,
        });
        self.pending_mutation_count += 1;
    }

    #[allow(clippy::too_many_arguments)]
    fn create_instance(
        &mut self,
        definition_index: u32,
        handler_id: StructureHandlerId,
        event_mask: u32,
        flags: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
        cell: Option<StructureCell>,
        voxels: &[MultiblockVoxelEntry],
    ) -> MultiblockHandle {
        let (slot_index, generation) = if let Some(slot) = self.free_indices.pop() {
            let next_generation = self.instances[slot as usize].generation + 1;
            (slot, next_generation)
        } else {
            let slot = self.instances.len() as u32;
            self.instances.push(MultiblockHeader {
                generation: 0,
                active: false,
                definition_index: 0,
                handler_id: STRUCTURE_HANDLER_INVALID,
                event_mask: 0,
                flags: 0,
                anchor: [0; 3],
                rotation_yaw: 0,
                instance_seed: 0,
                cell: None,
                bounds: AabbI32 {
                    min_point: [0; 3],
                    max_point: [0; 3],
                },
                voxel_count: 0,
                active_chunk_count: 0,
                state_words: [0; 4],
                occupancy_bits: Vec::new(),
                local_blocks: HashMap::new(),
                intersecting_chunks: Vec::new(),
            });
            (slot, 1)
        };

        let mut bounds = AabbI32 {
            min_point: anchor,
            max_point: anchor,
        };
        if let Some(first) = voxels.first() {
            bounds.min_point = first.world_voxel;
            bounds.max_point = first.world_voxel;
            for entry in &voxels[1..] {
                for axis in 0..3 {
                    bounds.min_point[axis] = bounds.min_point[axis].min(entry.world_voxel[axis]);
                    bounds.max_point[axis] = bounds.max_point[axis].max(entry.world_voxel[axis]);
                }
            }
        }

        self.instances[slot_index as usize] = MultiblockHeader {
            generation,
            active: true,
            definition_index,
            handler_id,
            event_mask,
            flags,
            anchor,
            rotation_yaw,
            instance_seed,
            cell,
            bounds,
            voxel_count: 0,
            active_chunk_count: 0,
            state_words: [0; 4],
            occupancy_bits: Vec::new(),
            local_blocks: HashMap::with_capacity(voxels.len().max(8)),
            intersecting_chunks: Vec::new(),
        };

        let handle = MultiblockHandle {
            index: slot_index,
            generation,
        };
        for entry in voxels {
            if entry.block_id == 0 {
                continue;
            }
            let existed = self.instances[slot_index as usize]
                .local_blocks
                .insert(entry.world_voxel, entry.block_id)
                .is_some();
            if !existed {
                self.instances[slot_index as usize].voxel_count += 1;
            }
            self.voxel_to_mb.insert(entry.world_voxel, handle);
            let (chunk_coord, _) = voxel_chunk_and_index(entry.world_voxel);
            self.ensure_chunk_link(slot_index as usize, handle, chunk_coord);
        }
        rebuild_occupancy_bits(&mut self.instances[slot_index as usize]);

        if !self.assets.vegetation_structure_ids.contains(&definition_index) {
            let entry = StructureBoxEntry {
                cell,
                definition_index,
                flags,
                anchor,
                rotation_yaw,
                bounds,
            };
            for &chunk in &self.instances[slot_index as usize].intersecting_chunks {
                self.structure_boxes_by_chunk
                    .entry(chunk)
                    .or_default()
                    .push(entry);
            }
        }
        if let Some(cell) = cell {
            self.cell_to_handle.insert(cell, handle);
        }
        self.active_instance_count += 1;

        if (event_mask & STRUCTURE_EVENT_ON_SPAWN) != 0 {
            let instance = self.instance_reference(handle);
            self.lifecycle_outbox
                .push(WorldLifecycleEvent::StructureSpawned { instance });
        }
        handle
    }

    fn destroy_instance(&mut self, handle: MultiblockHandle) {
        if !self.is_handle_valid(handle) {
            return;
        }
        let index = handle.index as usize;
        let local_coords: Vec<[i32; 3]> =
            self.instances[index].local_blocks.keys().copied().collect();
        for voxel_coord in local_coords {
            if self.voxel_to_mb.get(&voxel_coord).copied() == Some(handle) {
                self.voxel_to_mb.remove(&voxel_coord);
            }
        }
        let chunks = std::mem::take(&mut self.instances[index].intersecting_chunks);
        for chunk_coord in chunks {
            if let Some(handles) = self.chunk_to_mbs.get_mut(&chunk_coord) {
                handles.retain(|&h| h != handle);
                if handles.is_empty() {
                    self.chunk_to_mbs.remove(&chunk_coord);
                }
            }
        }
        if let Some(cell) = self.instances[index].cell {
            self.cell_to_handle.remove(&cell);
        }
        self.instances[index].occupancy_bits.clear();
        self.instances[index].local_blocks.clear();
        self.instances[index].active = false;
        self.instances[index].generation += 1;
        self.free_indices.push(handle.index);
        self.active_instance_count -= 1;
    }

    pub(crate) fn is_blocked_for_vegetation(&mut self, anchor: [i32; 3]) -> bool {
        if self.is_covered_by_large_area(anchor) {
            return true;
        }
        let column = [anchor[0], anchor[2]];
        if self.road_blueprints.values().any(|road| {
            for offset_z in -1..=1 {
                for offset_x in -1..=1 {
                    if road.road_columns.contains(&[column[0] + offset_x, column[1] + offset_z]) {
                        return true;
                    }
                }
            }
            false
        }) {
            return true;
        }
        false
    }

    pub fn structure_at_voxel(&self, world_voxel: [i32; 3]) -> Option<StructureProtection> {
        if let Some(&handle) = self.voxel_to_mb.get(&world_voxel)
            && self.is_handle_valid(handle)
        {
            let header = &self.instances[handle.index as usize];
            if !self
                .assets
                .vegetation_structure_ids
                .contains(&header.definition_index)
            {
                return Some(StructureProtection {
                    definition_index: header.definition_index,
                    is_weathering: (header.flags & STRUCTURE_FLAG_WEATHERING) != 0,
                    is_solid: true,
                });
            }
        }
        let (chunk, dense_index) = voxel_chunk_and_index(world_voxel);
        let entries = self.structure_boxes_by_chunk.get(&chunk)?;
        for entry in entries {
            if !aabb_contains(entry.bounds, world_voxel) {
                continue;
            }
            if self
                .assets
                .vegetation_structure_ids
                .contains(&entry.definition_index)
            {
                continue;
            }
            if let Some(cell) = entry.cell
                && let Some(blueprint) = self.cell_blueprints.get(&cell)
                && let Some(stamps) = blueprint.full_stamps.get(&chunk)
                && stamps
                    .binary_search_by_key(&dense_index, |packed| packed & 0x7FFF)
                    .is_ok()
            {
                return Some(StructureProtection {
                    definition_index: entry.definition_index,
                    is_weathering: (entry.flags & STRUCTURE_FLAG_WEATHERING) != 0,
                    is_solid: true,
                });
            }
        }
        None
    }

    pub(crate) fn structure_volumes_near(
        &self,
        world_voxel: [i32; 3],
        is_wanted: impl Fn(u32) -> bool,
    ) -> Vec<StructureVolume> {
        let (center, _) = voxel_chunk_and_index(world_voxel);
        let mut volumes: Vec<StructureVolume> = Vec::new();
        for offset in 0..27 {
            let chunk = [
                center[0] + offset % 3 - 1,
                center[1] + offset / 3 % 3 - 1,
                center[2] + offset / 9 - 1,
            ];
            for entry in self.structure_boxes_by_chunk.get(&chunk).into_iter().flatten() {
                let is_known = volumes.iter().any(|known| {
                    known.anchor == entry.anchor
                        && known.definition_index == entry.definition_index
                });
                if is_known || !is_wanted(entry.definition_index) {
                    continue;
                }
                let Some(definition) = self
                    .assets
                    .structure_definitions
                    .get(entry.definition_index as usize)
                else {
                    continue;
                };
                volumes.push(StructureVolume {
                    definition_index: entry.definition_index,
                    bounds: ZoneVolume::from_voxels(entry.bounds.min_point, entry.bounds.max_point),
                    anchor: entry.anchor,
                    rotation_yaw: entry.rotation_yaw,
                    size: definition.size,
                    anchor_offset: definition.anchor_offset,
                });
            }
        }
        volumes
    }

    pub(crate) fn is_covered_by_large_area(&mut self, anchor: [i32; 3]) -> bool {
        if !self.active_tiers.contains(&StructureTier::Large) {
            return false;
        }
        cells_reaching_area([anchor[0], anchor[2]], [1; 2], StructureTier::Large, 0)
            .into_iter()
            .any(|cell| {
                self.ensure_cell_blueprint(cell);
                self.cell_blueprints
                    .get(&cell)
                    .and_then(|blueprint| blueprint.column_tops.get(&[anchor[0], anchor[2]]))
                    .is_some_and(|&top| top >= anchor[1])
            })
    }

    fn discard_farthest_large_area(&mut self, center: StructureCell) {
        let cached: Vec<StructureCell> = self
            .cell_blueprints
            .iter()
            .filter(|(cell, blueprint)| {
                cell.tier == StructureTier::Large && blueprint.has_structure
            })
            .map(|(&cell, _)| cell)
            .collect();
        if cached.len() <= MAX_CACHED_LARGE_AREAS {
            return;
        }
        let farthest = cached.into_iter().max_by_key(|cell| {
            (0..2)
                .map(|axis| cell.coordinate[axis].abs_diff(center.coordinate[axis]))
                .max()
        });
        if let Some(farthest) = farthest {
            self.cell_blueprints.remove(&farthest);
        }
    }

    fn select_cell_structure(&self, cell: StructureCell) -> Option<SelectedStructure> {
        let (candidate, [anchor_x, anchor_z]) =
            cell_candidate(self.assets.biome_globals.semente, cell);
        if !self.can_roll_structure(cell.tier, &candidate) {
            return None;
        }
        let (terrain_height, biome_index) = self
            .cell_column_cache
            .get(&cell)
            .copied()
            .unwrap_or_else(|| evaluate_column_cpu(&self.assets, anchor_x, anchor_z));
        let terrain_y = terrain_height as i32;
        let biome = self.assets.biomes.get(biome_index as usize)?;
        let entries = self.assets.biome_structure_entries(biome)?;
        let mut accumulated_chance = 0u32;
        let definition_index = entries
            .iter()
            .filter(|entry| {
                (entry.min_terrain_y..=entry.max_terrain_y).contains(&terrain_y)
                    && self.assets.structure_tier(entry.structure_index) == cell.tier
            })
            .find(|entry| {
                accumulated_chance += entry.spawn_chance_per_mille;
                candidate.roll_per_mille < accumulated_chance
            })?
            .structure_index;
        let definition = self
            .assets
            .structure_definitions
            .get(definition_index as usize)?;
        let rotation_yaw = if (definition.flags & STRUCTURE_FLAG_RANDOM_YAW) != 0 {
            candidate.rotation_steps
        } else {
            0
        };
        Some(SelectedStructure {
            definition_index,
            anchor: [anchor_x, terrain_y, anchor_z],
            rotation_yaw,
            instance_seed: candidate.cell_hash,
        })
    }

    fn can_roll_structure(&self, tier: StructureTier, candidate: &StructureCellCandidate) -> bool {
        tier != StructureTier::Standard || candidate.roll_per_mille < self.standard_chance_ceiling
    }

    fn standard_reservation(&mut self, cell: StructureCell) -> Option<StructureReservation> {
        if let Some(&reservation) = self.standard_reservations.get(&cell) {
            return reservation;
        }
        let reservation = self.select_cell_structure(cell).and_then(|structure| {
            Some(StructureReservation {
                footprint: self.structure_footprint(structure)?,
                priority: (structure.instance_seed, cell.coordinate),
            })
        });
        self.standard_reservations.insert(cell, reservation);
        reservation
    }

    fn structure_footprint(&self, structure: SelectedStructure) -> Option<StructureFootprint> {
        let structure_index = structure.definition_index as usize;
        let definition = self.assets.structure_definitions.get(structure_index)?;
        let fit = self
            .assets
            .structure_terrain_fits
            .get(structure_index)
            .copied()
            .unwrap_or_default();
        if definition.kind == STRUCTURE_KIND_PROCEDURAL {
            StructureFootprint::from_voxels(&self.emit_procedural_voxels(structure), &fit)
        } else {
            StructureFootprint::from_definition(
                definition,
                structure.anchor,
                structure.rotation_yaw,
                &fit,
            )
        }
    }

    fn is_displaced_by_neighbor(&mut self, cell: StructureCell) -> bool {
        let _zone = vox_tracy::zone_span("structure_overlap");
        let Some(reservation) = self.standard_reservation(cell) else {
            return false;
        };
        let (origin, sides) = reservation.footprint.horizontal_area();
        cells_reaching_area(
            origin,
            sides,
            StructureTier::Standard,
            MAX_TERRAIN_FIT_MARGIN,
        )
        .into_iter()
        .any(|neighbor| {
            let (candidate, _) = cell_candidate(self.assets.biome_globals.semente, neighbor);
            (candidate.cell_hash, neighbor.coordinate) > reservation.priority
                && self.can_roll_structure(neighbor.tier, &candidate)
                && self
                    .standard_reservation(neighbor)
                    .is_some_and(|other| other.footprint.overlaps(&reservation.footprint))
        })
    }

    fn ensure_cell_blueprint(&mut self, cell: StructureCell) {
        if self.cell_blueprints.contains_key(&cell) {
            return;
        }
        let selected = self.select_cell_structure(cell);
        if cell.tier == StructureTier::Large {
            let blueprint = selected.map_or_else(CellBlueprint::empty, |structure| {
                build_large_area_blueprint(
                    &self.assets,
                    &self.assets.hydrology_tiles.read(),
                    structure,
                )
            });
            self.insert_large_area(LargeArea { cell, blueprint });
            return;
        }
        let blueprint = match selected {
            Some(structure)
                if !self.is_covered_by_large_area(structure.anchor)
                    && !self.is_displaced_by_neighbor(cell) =>
            {
                self.build_standard_blueprint(structure)
            }
            _ => CellBlueprint::empty(),
        };
        self.cell_blueprints.insert(cell, blueprint);
    }

    fn build_standard_blueprint(&self, structure: SelectedStructure) -> CellBlueprint {
        let Some(&definition) = self
            .assets
            .structure_definitions
            .get(structure.definition_index as usize)
        else {
            return CellBlueprint::empty();
        };
        let mut emitted_voxels = Vec::new();
        if definition.kind == STRUCTURE_KIND_STATIC {
            emit_static_voxels(
                &self.assets,
                definition,
                structure.anchor,
                structure.rotation_yaw,
                &mut emitted_voxels,
            );
        } else if definition.kind == STRUCTURE_KIND_WFC {
            emit_wfc_voxels(
                &self.assets,
                &self.assets.hydrology_tiles.read(),
                structure.definition_index,
                structure.anchor,
                structure.rotation_yaw,
                structure.instance_seed,
                &mut emitted_voxels,
            );
        } else if definition.kind == STRUCTURE_KIND_PROCEDURAL {
            emitted_voxels = self.emit_procedural_voxels(structure);
        }
        if emitted_voxels.is_empty() {
            return CellBlueprint::empty();
        }
        let mut column_tops_map = HashMap::new();
        if let Some(fit) = self
            .assets
            .structure_terrain_fits
            .get(structure.definition_index as usize)
            .filter(|fit| fit.mode != TerrainFitMode::None)
        {
            let hydrology = self.assets.hydrology_tiles.read();
            let Some(fit_output) = compute_terrain_fit(
                fit,
                &emitted_voxels,
                structure.anchor[1],
                &self.assets.biomes,
                |world_x, world_z| {
                    generated_ground_sample(&self.assets, &hydrology, world_x, world_z)
                },
            ) else {
                return CellBlueprint::empty();
            };
            if fit_output.vertical_shift != 0 {
                for entry in &mut emitted_voxels {
                    entry.world_voxel[1] += fit_output.vertical_shift;
                }
            }
            emitted_voxels.extend(fit_output.terrain_voxels);
            column_tops_map = fit_output.covered_columns;
        }
        let mut blueprint = build_cell_blueprint(
            &self.assets,
            structure.definition_index,
            structure.anchor,
            structure.rotation_yaw,
            structure.instance_seed,
            emitted_voxels,
        );
        if !column_tops_map.is_empty() {
            blueprint.column_tops = column_tops_map;
        }
        blueprint
    }

    fn emit_procedural_voxels(&self, structure: SelectedStructure) -> Vec<MultiblockVoxelEntry> {
        let mut emitted_voxels = Vec::new();
        let resolved_handler = self
            .assets
            .structure_handlers
            .get(structure.definition_index as usize)
            .and_then(|name| self.resolve_handler_id(name))
            .and_then(|id| self.handlers.get(id.0 as usize));
        if let Some(handler) = resolved_handler {
            self.invoke_generate_handler(
                handler,
                structure.definition_index,
                structure.anchor,
                structure.rotation_yaw,
                structure.instance_seed,
                &mut emitted_voxels,
            );
        }
        emitted_voxels
    }

    fn ensure_cell_instance(&mut self, cell: StructureCell, world_edits: &WorldEditStore) {
        if let Some(&existing_handle) = self.cell_to_handle.get(&cell) {
            if self.is_handle_valid(existing_handle) {
                return;
            }
            self.cell_to_handle.remove(&cell);
        }
        let Some(bp) = self.cell_blueprints.get(&cell) else {
            return;
        };
        if bp.voxels.is_empty() {
            return;
        }
        let definition_index = bp.definition_index;
        let anchor = bp.anchor;
        let rotation_yaw = bp.rotation_yaw;
        let instance_seed = bp.instance_seed;
        let mut voxels = bp.voxels.clone();
        apply_world_edits(&mut voxels, world_edits);
        if voxels.is_empty() {
            return;
        }
        let Some(&definition) = self
            .assets
            .structure_definitions
            .get(definition_index as usize)
        else {
            return;
        };
        let handler_id = self
            .assets
            .structure_handlers
            .get(definition_index as usize)
            .and_then(|name| self.resolve_handler_id(name))
            .unwrap_or(STRUCTURE_HANDLER_INVALID);
        self.create_instance(
            definition_index,
            handler_id,
            definition.event_mask,
            definition.flags,
            anchor,
            rotation_yaw,
            instance_seed,
            Some(cell),
            &voxels,
        );
    }

    fn track_spawned_structure(
        &mut self,
        structure: SpawnedStructure,
        handle: MultiblockHandle,
        voxels: &[MultiblockVoxelEntry],
    ) {
        let key = (structure.definition_index, structure.anchor);
        for chunk in voxel_chunks(voxels) {
            let keys = self.spawned_by_chunk.entry(chunk).or_default();
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        self.spawned_structures
            .insert(key, SpawnedEntry { structure, handle });
    }

    fn emit_spawn_voxels(
        &self,
        definition_index: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
        handler_override: StructureHandlerId,
    ) -> (StructureHandlerId, Vec<MultiblockVoxelEntry>) {
        let definition = self
            .assets
            .structure_definitions
            .get(definition_index as usize)
            .copied();

        let mut resolved_handler_id = handler_override;
        if resolved_handler_id == STRUCTURE_HANDLER_INVALID
            && let Some(handler_name) = self
                .assets
                .structure_handlers
                .get(definition_index as usize)
            && !handler_name.is_empty()
            && let Some(id) = self.resolve_handler_id(handler_name)
        {
            resolved_handler_id = id;
        }
        let resolved_handler = if resolved_handler_id != STRUCTURE_HANDLER_INVALID {
            self.handlers.get(resolved_handler_id.0 as usize).cloned()
        } else {
            None
        };

        let mut emitted_voxels = Vec::new();
        if let Some(definition) = definition
            && definition.kind == STRUCTURE_KIND_STATIC
        {
            emit_static_voxels(
                &self.assets,
                definition,
                anchor,
                rotation_yaw,
                &mut emitted_voxels,
            );
        } else if definition.is_some_and(|definition| definition.kind == STRUCTURE_KIND_WFC) {
            emit_wfc_voxels(
                &self.assets,
                &self.assets.hydrology_tiles.read(),
                definition_index,
                anchor,
                rotation_yaw,
                instance_seed,
                &mut emitted_voxels,
            );
        } else if let Some(handler) = resolved_handler {
            self.invoke_generate_handler(
                &handler,
                definition_index,
                anchor,
                rotation_yaw,
                instance_seed,
                &mut emitted_voxels,
            );
        }
        (resolved_handler_id, emitted_voxels)
    }

    fn resolve_handler_id(&self, handler_name: &str) -> Option<StructureHandlerId> {
        if let Some(&id) = self.handler_names.get(handler_name) {
            return Some(id);
        }
        if !handler_name.contains(':') {
            let suffix = format!(":{}", handler_name);
            let mut matched = None;
            for (registered_name, &id) in &self.handler_names {
                if registered_name.ends_with(&suffix) {
                    if matched.is_some() {
                        return None;
                    }
                    matched = Some(id);
                }
            }
            return matched;
        }
        None
    }

    fn build_wasm_invocation_context(
        &self,
        definition_index: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
    ) -> WasmInvocationContext {
        WasmInvocationContext {
            bindings: self
                .wasm_bindings
                .get(definition_index as usize)
                .cloned()
                .unwrap_or_default(),
            anchor,
            rotation_yaw,
            instance_seed,
        }
    }

    fn invoke_generate_handler(
        &self,
        handler: &StructureHandler,
        definition_index: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
        emitted_voxels: &mut Vec<MultiblockVoxelEntry>,
    ) {
        match handler {
            StructureHandler::Native(native) => {
                if let Some(gen_proc) = native.on_generate {
                    let mut ctx = MultiblockContext {
                        handle: MULTIBLOCK_HANDLE_INVALID,
                        definition_index,
                        anchor,
                        rotation_yaw,
                        instance_seed,
                        is_generating: true,
                        assets: &self.assets,
                        emit_buffer: Some(emitted_voxels),
                    };
                    gen_proc(&mut ctx);
                }
            }
            StructureHandler::Wasm(wasm_handler) => {
                let context = self.build_wasm_invocation_context(
                    definition_index,
                    anchor,
                    rotation_yaw,
                    instance_seed,
                );
                match wasm_handler.invoke_generate(context, DEFAULT_WASM_GENERATE_FUEL) {
                    Ok(voxels) => {
                        for (world_voxel, block_id) in voxels {
                            emitted_voxels.push(MultiblockVoxelEntry {
                                world_voxel,
                                block_id,
                            });
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            "Wasm mod_on_generate '{}' falhou: {}",
                            wasm_handler.handler_name(),
                            error
                        );
                    }
                }
            }
        }
    }
}

fn binding_key(key: &[u8], key_length: u32) -> Option<String> {
    let length = (key_length as usize).min(key.len());
    std::str::from_utf8(&key[..length]).ok().map(str::to_owned)
}

fn emit_static_voxels(
    assets: &MultiblockAssetsView,
    definition: StructureDefinition,
    anchor: [i32; 3],
    rotation_yaw: u32,
    out_voxels: &mut Vec<MultiblockVoxelEntry>,
) {
    let size_x = definition.size[0];
    let size_y = definition.size[1];
    let size_z = definition.size[2];
    let total = (size_x as u64) * (size_y as u64) * (size_z as u64);
    if (definition.voxel_offset as u64) + total > (assets.structure_voxels.len() as u64) {
        return;
    }
        let carve_air = (definition.flags & STRUCTURE_FLAG_CARVE_AIR) != 0;
        for y in 0..size_y {
            for z in 0..size_z {
                for x in 0..size_x {
                    let linear_index =
                        (definition.voxel_offset + (y * size_z + z) * size_x + x) as usize;
                    let block_id = assets.structure_voxels[linear_index];
                    if block_id == 0 && !carve_air {
                        continue;
                    }
                    let rotated =
                        structure_rotate_local_coordinate([x, y, z], definition.size, rotation_yaw);
                    let world_voxel = [
                        anchor[0] + definition.anchor_offset[0] + rotated[0] as i32,
                        anchor[1] + definition.anchor_offset[1] + rotated[1] as i32,
                        anchor[2] + definition.anchor_offset[2] + rotated[2] as i32,
                    ];
                    out_voxels.push(MultiblockVoxelEntry {
                        world_voxel,
                        block_id: block_id as u16,
                    });
                }
            }
        }
}

fn cell_candidate(world_seed: u32, cell: StructureCell) -> (StructureCellCandidate, [i32; 2]) {
    let [cell_x, cell_z] = cell.coordinate;
    match cell.tier {
        StructureTier::Standard => {
            let candidate = structure_cell_candidate(world_seed, cell_x, cell_z);
            let anchor = [
                cell_x * STRUCTURE_CELL_SIZE + candidate.local_x,
                cell_z * STRUCTURE_CELL_SIZE + candidate.local_z,
            ];
            (candidate, anchor)
        }
        StructureTier::Large => {
            let candidate =
                structure_cell_candidate(world_seed ^ LARGE_CELL_SEED_SALT, cell_x, cell_z);
            let anchor = [
                cell_x * LARGE_CELL_SIZE + (candidate.cell_hash % MAX_WFC_EXTENT_XZ) as i32,
                cell_z * LARGE_CELL_SIZE + ((candidate.cell_hash >> 8) % MAX_WFC_EXTENT_XZ) as i32,
            ];
            (candidate, anchor)
        }
        StructureTier::Vegetation => (
            structure_cell_candidate(world_seed, cell_x, cell_z),
            cell.coordinate,
        ),
    }
}

fn cells_reaching_chunk(
    chunk_coordinate: ChunkCoordinate,
    tier: StructureTier,
    margin: i32,
) -> Vec<StructureCell> {
    cells_reaching_area(
        [
            chunk_coordinate[0] * CHUNK_SIZE,
            chunk_coordinate[2] * CHUNK_SIZE,
        ],
        [CHUNK_SIZE; 2],
        tier,
        margin,
    )
}

fn cells_reaching_area(
    origin: [i32; 2],
    sides: [i32; 2],
    tier: StructureTier,
    margin: i32,
) -> Vec<StructureCell> {
    let (cell_size, reach) = match tier {
        StructureTier::Standard => (STRUCTURE_CELL_SIZE, MAX_STRUCTURE_EXTENT_XZ as i32),
        StructureTier::Large => (LARGE_CELL_SIZE, MAX_WFC_EXTENT_XZ as i32),
        StructureTier::Vegetation => (1, MAX_STRUCTURE_EXTENT_XZ as i32),
    };
    let first = origin.map(|start| (start - reach - margin).div_euclid(cell_size));
    let last = [0, 1].map(|axis| {
        (origin[axis] + sides[axis] - 1 + reach + margin).div_euclid(cell_size)
    });
    (first[0]..=last[0])
        .flat_map(|cell_x| {
            (first[1]..=last[1]).map(move |cell_z| StructureCell {
                tier,
                coordinate: [cell_x, cell_z],
            })
        })
        .collect()
}

fn voxel_chunks(voxels: &[MultiblockVoxelEntry]) -> HashSet<ChunkCoordinate> {
    voxels
        .iter()
        .map(|entry| voxel_chunk_and_index(entry.world_voxel).0)
        .collect()
}

fn apply_world_edits(voxels: &mut Vec<MultiblockVoxelEntry>, world_edits: &WorldEditStore) {
    voxels.retain_mut(|entry| {
        let (chunk, voxel_index) = voxel_chunk_and_index(entry.world_voxel);
        if let Some(block_id) = world_edits
            .chunk(chunk)
            .and_then(|edits| edits.block(voxel_index as u16))
        {
            entry.block_id = block_id;
        }
        entry.block_id != 0
    });
}

fn mark_first_write(written: &mut [u64], index: usize) -> bool {
    let bit_mask = 1u64 << (index % 64);
    let is_first = written[index / 64] & bit_mask == 0;
    written[index / 64] |= bit_mask;
    is_first
}

fn column_tops(voxels: &[MultiblockVoxelEntry]) -> HashMap<[i32; 2], i32> {
    let mut tops = HashMap::new();
    for entry in voxels {
        let [x, y, z] = entry.world_voxel;
        tops.entry([x, z])
            .and_modify(|top: &mut i32| *top = (*top).max(y))
            .or_insert(y);
    }
    tops
}

fn emit_wfc_voxels(
    assets: &MultiblockAssetsView,
    hydrology_tiles: &HydroTileMap,
    definition_index: u32,
    anchor: [i32; 3],
    rotation_yaw: u32,
    instance_seed: u32,
    destination: &mut Vec<MultiblockVoxelEntry>,
) {
    let structure_index = definition_index as usize;
    let (Some(definition), Some(Some(area))) = (
        assets.structure_definitions.get(structure_index),
        assets.wfc_areas.get(structure_index),
    ) else {
        return;
    };
    let default_fit = vox_vpack::terrain_fit::CompiledTerrainFit::default();
    let fit = assets
        .structure_terrain_fits
        .get(structure_index)
        .unwrap_or(&default_fit);
    let outcome = area.emit_voxels(
        &assets.structure_voxels,
        definition.anchor_offset,
        anchor,
        rotation_yaw,
        instance_seed,
        fit,
        |[world_x, world_z]| {
            if assets.can_use_cpu_worldgen_parity {
                generated_ground_column(assets, hydrology_tiles, world_x, world_z)
            } else {
                GroundColumn {
                    height: anchor[1],
                    is_flooded: false,
                }
            }
        },
        destination,
    );
    match outcome {
        Ok(()) => {}
        Err(error @ (WfcSolveError::Impossible { .. } | WfcSolveError::MinimumDoesNotFit)) => {
            tracing::debug!(
                "Estrutura WFC {} não cabe no terreno em {:?}: {}",
                definition_index,
                anchor,
                error
            );
        }
        Err(error) => {
            tracing::warn!(
                "Estrutura WFC {} descartada em {:?}: {}",
                definition_index,
                anchor,
                error
            );
        }
    }
}

fn build_large_area_blueprint(
    assets: &MultiblockAssetsView,
    hydrology_tiles: &HydroTileMap,
    structure: SelectedStructure,
) -> CellBlueprint {
    let mut emitted_voxels = Vec::new();
    emit_wfc_voxels(
        assets,
        hydrology_tiles,
        structure.definition_index,
        structure.anchor,
        structure.rotation_yaw,
        structure.instance_seed,
        &mut emitted_voxels,
    );
    if emitted_voxels.is_empty() {
        return CellBlueprint::empty();
    }
    let _zone = vox_tracy::zone_span("wfc_build_blueprint");
    let mut fitted_columns = HashMap::new();
    if let Some(fit) = assets
        .structure_terrain_fits
        .get(structure.definition_index as usize)
        .filter(|fit| fit.mode != TerrainFitMode::None)
    {
        let Some(fit_output) = compute_terrain_fit(
            fit,
            &emitted_voxels,
            structure.anchor[1],
            &assets.biomes,
            |world_x, world_z| generated_ground_sample(assets, hydrology_tiles, world_x, world_z),
        ) else {
            return CellBlueprint::empty();
        };
        if fit_output.vertical_shift != 0 {
            for entry in &mut emitted_voxels {
                entry.world_voxel[1] += fit_output.vertical_shift;
            }
        }
        emitted_voxels.extend(fit_output.terrain_voxels);
        fitted_columns = fit_output.covered_columns;
    }
    let mut blueprint = build_cell_blueprint(
        assets,
        structure.definition_index,
        structure.anchor,
        structure.rotation_yaw,
        structure.instance_seed,
        emitted_voxels,
    );
    blueprint.column_tops = if fitted_columns.is_empty() {
        column_tops(&blueprint.voxels)
    } else {
        fitted_columns
    };
    let has_events = assets
        .structure_definitions
        .get(structure.definition_index as usize)
        .is_some_and(|definition| definition.event_mask != 0);
    if !has_events {
        blueprint.voxels = Vec::new();
    }
    blueprint
}

fn generated_ground_sample(
    assets: &MultiblockAssetsView,
    hydrology_tiles: &HydroTileMap,
    world_x: i32,
    world_z: i32,
) -> GroundSample {
    let sample_tile = |sample_x: i32, sample_z: i32| {
        hydrology_tiles
            .get(&hydrology_region_coord(sample_x, sample_z))
            .map(|tile| tile.sample_at(sample_x, sample_z))
    };
    let (base_height, biome_index) = evaluate_column_cpu(assets, world_x, world_z);
    let height = carve_generated_height(world_x, world_z, base_height as i32, sample_tile);
    let water = sample_generated_water(world_x, world_z, sample_tile);
    GroundSample {
        height,
        biome_index,
        is_flooded: water.is_some_and(|(surface_y, ..)| surface_y > height),
    }
}

fn generated_ground_column(
    assets: &MultiblockAssetsView,
    hydrology_tiles: &HydroTileMap,
    world_x: i32,
    world_z: i32,
) -> GroundColumn {
    let sample_tile = |sample_x: i32, sample_z: i32| {
        hydrology_tiles
            .get(&hydrology_region_coord(sample_x, sample_z))
            .map(|tile| tile.sample_at(sample_x, sample_z))
    };
    let base_height = evaluate_column_cpu(assets, world_x, world_z).0 as i32;
    let height = carve_generated_height(world_x, world_z, base_height, sample_tile);
    let water = sample_generated_water(world_x, world_z, sample_tile);
    GroundColumn {
        height,
        is_flooded: water.is_some_and(|(surface_y, ..)| surface_y > height),
    }
}

fn coarse_cell_index(voxel_index: u16) -> u32 {
    // indice denso: x | (z << 5) | (y << 10); celula coarse: x | (z << 3) | (y << 6)
    let local_x = u32::from(voxel_index & 31);
    let local_z = u32::from((voxel_index >> 5) & 31);
    let local_y = u32::from(voxel_index >> 10);
    (local_x >> 2) | ((local_z >> 2) << 3) | ((local_y >> 2) << 6)
}

fn is_marked(mask: &[u64], index: usize) -> bool {
    mask[index / 64] & (1u64 << (index % 64)) != 0
}

fn collect_coarse_edit_cells(assets: &MultiblockAssetsView, edits: &ChunkEdits) -> CoarseEditCells {
    let mut removed_mask = [0u64; COARSE_CELL_COUNT / 64];
    let mut tallies = vec![CoarseCellTally::default(); COARSE_CELL_COUNT];
    for (voxel_index, block_id) in edits.iter() {
        let cell_index = coarse_cell_index(voxel_index) as usize;
        match assets.coarse_coverage(block_id) {
            Some(coverage) => tallies[cell_index].add(block_id, coverage),
            None => {
                mark_first_write(&mut removed_mask, cell_index);
            }
        }
    }
    let mut filled_cells = Vec::new();
    for (cell_index, tally) in tallies.iter().enumerate() {
        if let Some(block_id) = tally.dominant_block() {
            filled_cells.push((cell_index as u32, block_id));
        } else if tally.cutout_voxels > 0 {
            mark_first_write(&mut removed_mask, cell_index);
        }
    }
    CoarseEditCells {
        filled_cells,
        removed_mask,
    }
}

fn build_cell_blueprint(
    assets: &MultiblockAssetsView,
    definition_index: u32,
    anchor: [i32; 3],
    rotation_yaw: u32,
    instance_seed: u32,
    voxels: Vec<MultiblockVoxelEntry>,
) -> CellBlueprint {
    let mut full_stamps: HashMap<ChunkCoordinate, Vec<u32>> = HashMap::new();
    let mut coarse_accumulators: HashMap<ChunkCoordinate, HashMap<u32, CoarseCellTally>> =
        HashMap::new();

    for entry in &voxels {
        let (chunk_coord, dense_index) = voxel_chunk_and_index(entry.world_voxel);
        let packed_edit = pack_voxel_edit(dense_index, entry.block_id as u32);
        full_stamps
            .entry(chunk_coord)
            .or_default()
            .push(packed_edit);

        if let Some(coverage) = assets.coarse_coverage(entry.block_id) {
            coarse_accumulators
                .entry(chunk_coord)
                .or_default()
                .entry(coarse_cell_index(dense_index as u16))
                .or_default()
                .add(entry.block_id, coverage);
        }
    }

    let mut coarse_stamps: HashMap<ChunkCoordinate, Vec<u32>> = HashMap::new();
    for (chunk_coord, cells_map) in coarse_accumulators {
        let mut packed_cells = Vec::with_capacity(cells_map.len());
        for (cell_index, tally) in cells_map {
            if let Some(block_id) = tally.dominant_block() {
                packed_cells.push(assets.pack_coarse_stamp(cell_index, block_id));
            }
        }
        coarse_stamps.insert(chunk_coord, packed_cells);
    }

    for stamps in full_stamps.values_mut() {
        stamps.sort_by_key(|packed| packed & 0x7FFF);
        stamps.dedup_by_key(|packed| *packed & 0x7FFF);
    }

    CellBlueprint {
        has_structure: true,
        definition_index,
        anchor,
        rotation_yaw,
        instance_seed,
        voxels,
        column_tops: HashMap::new(),
        full_stamps,
        coarse_stamps,
    }
}

fn aabb_contains(bounds: AabbI32, point: [i32; 3]) -> bool {
    point[0] >= bounds.min_point[0]
        && point[0] <= bounds.max_point[0]
        && point[1] >= bounds.min_point[1]
        && point[1] <= bounds.max_point[1]
        && point[2] >= bounds.min_point[2]
        && point[2] <= bounds.max_point[2]
}

fn set_occupancy_bit(header: &mut MultiblockHeader, world_voxel: [i32; 3], occupied: bool) {
    if !aabb_contains(header.bounds, world_voxel) {
        return;
    }
    let extent_x = (header.bounds.max_point[0] - header.bounds.min_point[0] + 1) as usize;
    let extent_z = (header.bounds.max_point[2] - header.bounds.min_point[2] + 1) as usize;
    let local_x = (world_voxel[0] - header.bounds.min_point[0]) as usize;
    let local_y = (world_voxel[1] - header.bounds.min_point[1]) as usize;
    let local_z = (world_voxel[2] - header.bounds.min_point[2]) as usize;
    let linear_index = local_x + local_z * extent_x + local_y * extent_x * extent_z;
    let word_index = linear_index / 64;
    let bit_index = linear_index % 64;
    if word_index >= header.occupancy_bits.len() {
        return;
    }
    if occupied {
        header.occupancy_bits[word_index] |= 1u64 << bit_index;
    } else {
        header.occupancy_bits[word_index] &= !(1u64 << bit_index);
    }
}

fn rebuild_occupancy_bits(header: &mut MultiblockHeader) {
    header.occupancy_bits.clear();
    if header.local_blocks.is_empty() {
        return;
    }
    let extent_x = (header.bounds.max_point[0] - header.bounds.min_point[0] + 1) as usize;
    let extent_y = (header.bounds.max_point[1] - header.bounds.min_point[1] + 1) as usize;
    let extent_z = (header.bounds.max_point[2] - header.bounds.min_point[2] + 1) as usize;
    let word_count = (extent_x * extent_y * extent_z).div_ceil(64);
    header.occupancy_bits.resize(word_count, 0);
    let coords: Vec<[i32; 3]> = header.local_blocks.keys().copied().collect();
    for coord in coords {
        set_occupancy_bit(header, coord, true);
    }
}

fn expand_bounds_and_rebuild_occupancy(header: &mut MultiblockHeader, point: [i32; 3]) {
    if header.local_blocks.len() <= 1 {
        header.bounds = AabbI32 {
            min_point: point,
            max_point: point,
        };
    } else {
        for axis in 0..3 {
            header.bounds.min_point[axis] = header.bounds.min_point[axis].min(point[axis]);
            header.bounds.max_point[axis] = header.bounds.max_point[axis].max(point[axis]);
        }
    }
    rebuild_occupancy_bits(header);
}

fn evaluate_column_cpu(assets: &MultiblockAssetsView, world_x: i32, world_z: i32) -> (u32, u32) {
    if assets.biome_globals.terrain_graph_id != NOISE_GRAPH_INVALID_ID {
        let (height, biome_index, _) = worldgen_column_topographic_cpu(
            assets.biome_globals,
            &assets.biomes,
            &assets.biome_layers,
            &assets.compiled_noise_graphs,
            world_x,
            world_z,
        );
        (height, biome_index)
    } else {
        worldgen_column_cpu(
            assets.biome_globals,
            &assets.biomes,
            &assets.biome_layers,
            world_x,
            world_z,
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::voxel_large_areas::LargeAreaStream;
    use vox_vpack::{BiomeGlobals, STRUCTURE_EVENT_NONE};

    use super::*;

    fn empty_assets() -> MultiblockAssetsView {
        MultiblockAssetsView {
            structure_definitions: Vec::new(),
            structure_handlers: Vec::new(),
            structure_palette_entries: Vec::new(),
            structure_params: Vec::new(),
            wfc_areas: Vec::new(),
            hydrology_tiles: RwLock::default(),
            structure_voxels: Vec::new(),
            structure_terrain_fits: Vec::new(),
            structure_roads: Vec::new(),
            vegetation_structure_ids: HashSet::new(),
            biome_structures: Vec::new(),
            biome_globals: BiomeGlobals::default(),
            biomes: Vec::new(),
            biome_layers: Vec::new(),
            compiled_noise_graphs: CompiledNoiseGraphs::default(),
            can_use_cpu_worldgen_parity: true,
            registry: Vec::new(),
            templates: Vec::new(),
            block_names: Vec::new(),
        }
    }

    fn gen_cross_four(ctx: &mut MultiblockContext<'_>) {
        multiblock_emit_voxel(ctx, [0, 0, 0], 2);
        multiblock_emit_voxel(ctx, [1, 0, 0], 2);
        multiblock_emit_voxel(ctx, [0, 0, 1], 3);
        multiblock_emit_voxel(ctx, [1, 0, 1], 3);
    }

    fn gen_t_bridge(ctx: &mut MultiblockContext<'_>) {
        multiblock_emit_voxel(ctx, [0, 0, 0], 1);
        multiblock_emit_voxel(ctx, [0, 1, 0], 1);
        multiblock_emit_voxel(ctx, [0, 2, 0], 1);
        multiblock_emit_voxel(ctx, [-1, 2, 0], 2);
        multiblock_emit_voxel(ctx, [1, 2, 0], 2);
    }

    #[test]
    fn test_multiblock_procedural_cross_chunk_and_stamps() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_handlers.push("cross_four".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "cross_four",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_cross_four),
            }),
        );

        let (handle, immediate) =
            registry.spawn(0, [31, 10, 31], 0, 1234, STRUCTURE_HANDLER_INVALID);
        assert_ne!(handle, MULTIBLOCK_HANDLE_INVALID);
        assert!(immediate.is_empty());
        assert_eq!(
            registry.instances[handle.index as usize]
                .intersecting_chunks
                .len(),
            4
        );
        assert_eq!(registry.instances[handle.index as usize].voxel_count, 4);
        assert_eq!(
            registry.instances[handle.index as usize].active_chunk_count,
            0
        );
        assert_eq!(registry.voxel_to_mb.len(), 4);

        let mut drained = Vec::new();
        drained.extend(registry.on_chunk_activated([0, 0, 0]));
        drained.extend(registry.on_chunk_activated([1, 0, 0]));
        assert_eq!(
            registry.instances[handle.index as usize].active_chunk_count,
            2
        );
        drained.extend(registry.on_chunk_activated([0, 0, 1]));
        drained.extend(registry.on_chunk_activated([1, 0, 1]));
        assert_eq!(
            registry.instances[handle.index as usize].active_chunk_count,
            4
        );
        assert_eq!(drained.len(), 4);
    }

    fn large_area_assets(event_mask: u32) -> MultiblockAssetsView {
        let mut assets = empty_assets();
        let faces = r#"{"east":"a","west":"a","up":"a","down":"a","south":"a","north":"a"}"#;
        let rules = format!(
            r#"{{"piece_size":[8,8,8],"grid":[12,2,12],"carve_air":true,"pieces":[
            {{"structure":"piece","allow_rotation":true,"faces":{faces}}},
            {{"faces":{faces}}}]}}"#
        );
        let names = ["area", "piece", "bush"].map(str::to_owned).to_vec();
        assets.structure_definitions = vec![
            StructureDefinition {
                kind: STRUCTURE_KIND_WFC,
                event_mask,
                size: [96, 16, 96],
                anchor_offset: [-48, -4, -48],
                ..Default::default()
            },
            StructureDefinition {
                kind: STRUCTURE_KIND_STATIC,
                size: [8, 8, 8],
                ..Default::default()
            },
            StructureDefinition {
                kind: STRUCTURE_KIND_STATIC,
                size: [1, 3, 1],
                voxel_offset: 512,
                ..Default::default()
            },
        ];
        assets.structure_handlers = vec![String::new(); 3];
        assets.structure_voxels = (0..512u32)
            .map(|index| if index % 3 == 0 { 1 + index % 5 } else { 0 })
            .chain([9, 9, 9])
            .collect();
        assets.wfc_areas = crate::structure_wfc::build_wfc_areas(
            &assets.structure_definitions,
            &names,
            &[vox_vpack::VpackWfcRules {
                structure_name: "area".to_owned(),
                json_source: rules,
            }],
        )
        .expect("regras");
        assets.biome_structures = vec![
            BiomeStructureEntry {
                structure_index: 0,
                spawn_chance_per_mille: 1000,
                min_terrain_y: 0,
                max_terrain_y: 1000,
            },
            BiomeStructureEntry {
                structure_index: 2,
                spawn_chance_per_mille: 1000,
                min_terrain_y: 0,
                max_terrain_y: 1000,
            },
        ];
        assets.biome_globals.num_biomas = 1;
        assets.biome_globals.terrain_graph_id = NOISE_GRAPH_INVALID_ID;
        assets.biomes = vec![BiomeDefinition {
            altura_base: 40.0,
            packed_structures: 2 << 16,
            ..Default::default()
        }];
        assets
    }

    fn crowded_assets() -> MultiblockAssetsView {
        let mut assets = empty_assets();
        assets.structure_definitions = vec![
            StructureDefinition {
                kind: STRUCTURE_KIND_STATIC,
                flags: STRUCTURE_FLAG_RANDOM_YAW,
                size: [13, 4, 9],
                anchor_offset: [-6, 1, -4],
                ..Default::default()
            },
            StructureDefinition {
                kind: STRUCTURE_KIND_PROCEDURAL,
                ..Default::default()
            },
        ];
        assets.structure_handlers = vec![String::new(), "wide_bridge".to_owned()];
        assets.structure_voxels = vec![1; 13 * 4 * 9];
        assets.biome_structures = [(0, 150), (1, 50)]
            .map(|(structure_index, spawn_chance_per_mille)| BiomeStructureEntry {
                structure_index,
                spawn_chance_per_mille,
                min_terrain_y: 0,
                max_terrain_y: 45,
            })
            .to_vec();
        assets.biome_globals.num_biomas = 1;
        assets.biome_globals.terrain_graph_id = NOISE_GRAPH_INVALID_ID;
        assets.biomes = vec![BiomeDefinition {
            altura_base: 40.0,
            packed_structures: 2 << 16,
            ..Default::default()
        }];
        assets
    }

    fn gen_wide_bridge(ctx: &mut MultiblockContext<'_>) {
        for offset in -14..=14 {
            multiblock_emit_voxel(ctx, [offset, 1, 0], 2);
            multiblock_emit_voxel(ctx, [offset, 1, 1], 2);
        }
    }

    fn crowded_registry(assets: MultiblockAssetsView) -> MultiblockRegistry {
        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "wide_bridge",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_wide_bridge),
            }),
        );
        registry
    }

    fn placed_standard_voxels(registry: &MultiblockRegistry) -> Vec<HashSet<[i32; 3]>> {
        registry
            .cell_blueprints
            .values()
            .filter(|blueprint| blueprint.has_structure)
            .map(|blueprint| {
                blueprint
                    .voxels
                    .iter()
                    .map(|entry| entry.world_voxel)
                    .collect()
            })
            .collect()
    }

    #[test]
    fn small_structures_never_share_a_voxel_and_ignore_the_chunk_order() {
        let chunks: Vec<ChunkCoordinate> = (-5..5)
            .flat_map(|x| (-5..5).map(move |z| [x, 1, z]))
            .collect();
        let reversed: Vec<ChunkCoordinate> = chunks.iter().rev().copied().collect();
        let mut registry = crowded_registry(crowded_assets());
        let world = stamp_chunks(&mut registry, &chunks);
        let mut reversed_registry = crowded_registry(crowded_assets());
        assert_eq!(world, stamp_chunks(&mut reversed_registry, &reversed));

        let placed = placed_standard_voxels(&registry);
        let mut occupied = HashSet::new();
        for voxels in &placed {
            for &voxel in voxels {
                assert!(occupied.insert(voxel), "voxel repetido em {voxel:?}");
            }
        }

        let cells: Vec<StructureCell> = registry.cell_blueprints.keys().copied().collect();
        let mut displaced_count = 0;
        for cell in cells {
            let Some(reservation) = registry.standard_reservation(cell) else {
                continue;
            };
            if registry.cell_blueprints[&cell].has_structure {
                continue;
            }
            displaced_count += 1;
            let has_winner = registry.standard_reservations.values().flatten().any(|other| {
                other.priority > reservation.priority
                    && other.footprint.overlaps(&reservation.footprint)
            });
            assert!(has_winner, "estrutura retirada sem vizinha em {cell:?}");
        }
        assert!(displaced_count > 0);
        assert!(placed.len() > displaced_count);
    }

    #[test]
    fn small_structures_probed_on_the_gpu_ignore_the_chunk_order() {
        let chunks: Vec<ChunkCoordinate> = (-4..4)
            .flat_map(|x| (-4..4).map(move |z| [x, 1, z]))
            .collect();
        let reversed: Vec<ChunkCoordinate> = chunks.iter().rev().copied().collect();
        let probe_and_stamp = |order: &[ChunkCoordinate]| {
            let mut assets = crowded_assets();
            assets.can_use_cpu_worldgen_parity = false;
            let mut registry = crowded_registry(assets);
            let mut world = HashMap::new();
            for &coordinate in order {
                let probed: Vec<(StructureCell, u32, u32)> = registry
                    .collect_missing_cell_columns(&[coordinate])
                    .into_iter()
                    .map(|(cell, [world_x, _])| {
                        let height = if world_x.div_euclid(24) % 3 == 0 { 90 } else { 42 };
                        (cell, height, 0)
                    })
                    .collect();
                registry.insert_probed_cell_columns(&probed);
                world.extend(stamp_chunks(&mut registry, &[coordinate]));
            }
            let uncached = registry
                .standard_reservations
                .keys()
                .filter(|cell| !registry.cell_column_cache.contains_key(cell))
                .count();
            assert_eq!(uncached, 0);
            world
        };
        let world = probe_and_stamp(&chunks);
        assert!(!world.is_empty());
        assert_eq!(world, probe_and_stamp(&reversed));
    }

    fn stamp_chunks(
        registry: &mut MultiblockRegistry,
        chunks: &[ChunkCoordinate],
    ) -> HashMap<[i32; 3], u32> {
        stamp_chunks_with_edits(registry, chunks, &WorldEditStore::default())
    }

    fn stamp_chunks_with_edits(
        registry: &mut MultiblockRegistry,
        chunks: &[ChunkCoordinate],
        world_edits: &WorldEditStore,
    ) -> HashMap<[i32; 3], u32> {
        stamp_chunks_with_vegetation(registry, chunks, world_edits, None)
    }

    fn stamp_chunks_with_vegetation(
        registry: &mut MultiblockRegistry,
        chunks: &[ChunkCoordinate],
        world_edits: &WorldEditStore,
        vegetation: Option<&ChunkVegetation>,
    ) -> HashMap<[i32; 3], u32> {
        let mut world = HashMap::new();
        for &coordinate in chunks {
            let tasks = [GenerationTask {
                coordinate,
                storage_slot_index: 0,
                generation: 0,
                mirror_ring_slot: -1,
                export_only: false,
                clear_empty: false,
                keep_slot_if_empty: false,
                enqueued_instant: std::time::Instant::now(),
            }];
            let mut jobs = [StampChunkJob::default(); 1];
            let mut edits = vec![0u32; CHUNK_VOXEL_COUNT];
            let job_count = registry.build_full_batch_stamps(
                0,
                1,
                &tasks,
                &[vegetation.cloned()],
                jobs.as_mut_ptr(),
                edits.as_mut_ptr(),
                world_edits,
            );
            if job_count == 0 {
                continue;
            }
            for &edit in &edits[..jobs[0].edit_count as usize] {
                let index = (edit & 0x7FFF) as i32;
                let world_voxel = [
                    coordinate[0] * CHUNK_SIZE + (index & 31),
                    coordinate[1] * CHUNK_SIZE + ((index >> 10) & 31),
                    coordinate[2] * CHUNK_SIZE + ((index >> 5) & 31),
                ];
                assert!(world.insert(world_voxel, edit >> 16).is_none());
            }
        }
        world
    }

    #[test]
    fn large_wfc_area_is_the_same_in_any_chunk_order() {
        let chunks: Vec<ChunkCoordinate> = (-6..6)
            .flat_map(|x| (0..3).flat_map(move |y| (-6..6).map(move |z| [x, y, z])))
            .collect();
        let mut reversed = chunks.clone();
        reversed.reverse();
        let mut first = MultiblockRegistry::new(large_area_assets(0));
        let mut second = MultiblockRegistry::new(large_area_assets(0));
        let world = stamp_chunks(&mut first, &chunks);
        assert_eq!(world, stamp_chunks(&mut second, &reversed));

        let areas: Vec<StructureCell> = first
            .cell_blueprints
            .iter()
            .filter(|(cell, blueprint)| {
                cell.tier == StructureTier::Large && blueprint.has_structure
            })
            .map(|(&cell, _)| cell)
            .collect();
        assert!(!areas.is_empty());
        let mut compared_voxels = 0;
        let mut area_columns = HashSet::new();
        for cell in areas {
            let (candidate, [anchor_x, anchor_z]) = cell_candidate(0, cell);
            let (height, _) = evaluate_column_cpu(&first.assets, anchor_x, anchor_z);
            let mut expected = Vec::new();
            emit_wfc_voxels(
                &first.assets,
                &HydroTileMap::new(),
                0,
                [anchor_x, height as i32, anchor_z],
                0,
                candidate.cell_hash,
                &mut expected,
            );
            for entry in expected {
                let [x, _, z] = entry.world_voxel;
                area_columns.insert([x, z]);
                if (-192..192).contains(&x) && (-192..192).contains(&z) {
                    assert_eq!(
                        world.get(&entry.world_voxel),
                        Some(&u32::from(entry.block_id))
                    );
                    compared_voxels += 1;
                }
            }
        }
        assert!(compared_voxels > 20_000);
        let bushes: Vec<&[i32; 3]> = world
            .iter()
            .filter(|(_, block_id)| **block_id == 9)
            .map(|(position, _)| position)
            .collect();
        assert!(!bushes.is_empty());
        assert!(
            bushes
                .iter()
                .all(|position| !area_columns.contains(&[position[0], position[2]]))
        );
        assert!(
            first
                .voxel_to_mb
                .values()
                .all(|handle| { first.instances[handle.index as usize].definition_index == 2 })
        );
    }

    #[test]
    fn areas_prepared_outside_the_lock_match_areas_built_on_demand() {
        let chunks: Vec<ChunkCoordinate> = (-6..6)
            .flat_map(|x| (0..3).flat_map(move |y| (-6..6).map(move |z| [x, y, z])))
            .collect();
        let prepared = Mutex::new(MultiblockRegistry::new(large_area_assets(0)));
        assert!(!prepared.lock().missing_large_areas(&chunks).is_empty());
        prepare_large_areas(&prepared, &chunks);
        assert!(prepared.lock().missing_large_areas(&chunks).is_empty());

        let mut on_demand = MultiblockRegistry::new(large_area_assets(0));
        assert_eq!(
            stamp_chunks(&mut prepared.lock(), &chunks),
            stamp_chunks(&mut on_demand, &chunks)
        );
    }

    #[test]
    fn areas_built_in_the_background_match_areas_built_on_demand() {
        let chunks: Vec<ChunkCoordinate> = (-6..6)
            .flat_map(|x| (0..3).flat_map(move |y| (-6..6).map(move |z| [x, y, z])))
            .collect();
        let mut assets = large_area_assets(0);
        assets.can_use_cpu_worldgen_parity = true;
        let streamed = Mutex::new(MultiblockRegistry::new(assets));
        let (wake_sender, wake_receiver) = std::sync::mpsc::channel();
        let job_system = Arc::new(crate::job_system::JobSystem::new(2));
        let mut stream = LargeAreaStream::spawn(Arc::clone(&job_system), move || {
            let _ = wake_sender.send(());
        });
        while !chunks
            .iter()
            .fold(true, |is_ready, &chunk| {
                stream.is_ready(&streamed, chunk) && is_ready
            })
        {
            wake_receiver
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("area pronta");
            stream.collect(&streamed);
        }
        drop(stream);
        job_system.shutdown();
        assert!(streamed.lock().missing_large_areas(&chunks).is_empty());

        let mut assets = large_area_assets(0);
        assets.can_use_cpu_worldgen_parity = true;
        let mut on_demand = MultiblockRegistry::new(assets);
        assert_eq!(
            stamp_chunks(&mut streamed.lock(), &chunks),
            stamp_chunks(&mut on_demand, &chunks)
        );
    }

    #[test]
    fn large_wfc_area_with_events_tracks_its_voxels() {
        let mut registry = MultiblockRegistry::new(large_area_assets(STRUCTURE_EVENT_ON_BROKEN));
        let chunks: Vec<ChunkCoordinate> = (-4..4)
            .flat_map(|x| (0..3).flat_map(move |y| (-4..4).map(move |z| [x, y, z])))
            .collect();
        stamp_chunks(&mut registry, &chunks);
        assert!(
            registry
                .voxel_to_mb
                .values()
                .any(|handle| { registry.instances[handle.index as usize].definition_index == 0 })
        );
    }

    #[test]
    fn test_multiblock_lifecycle_outbox_selective() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_ON_SPAWN
                | STRUCTURE_EVENT_ON_BROKEN
                | STRUCTURE_EVENT_ON_REPLACED,
            ..Default::default()
        });
        assets.structure_handlers.push("silent_handler".to_owned());
        assets.structure_handlers.push("sub_handler".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        for name in ["silent_handler", "sub_handler"] {
            registry.register_handler(
                name,
                StructureHandler::Native(NativeStructureHandler {
                    on_generate: Some(gen_cross_four),
                }),
            );
        }

        registry.on_chunk_activated([0, 0, 0]);
        let (silent_handle, _) = registry.spawn(0, [2, 2, 2], 0, 1, STRUCTURE_HANDLER_INVALID);
        let (sub_handle, _) = registry.spawn(1, [10, 2, 10], 0, 2, STRUCTURE_HANDLER_INVALID);
        assert_ne!(silent_handle, MULTIBLOCK_HANDLE_INVALID);
        assert_ne!(sub_handle, MULTIBLOCK_HANDLE_INVALID);

        registry.on_external_voxel_edit([2, 2, 2], 0);
        registry.on_external_voxel_edit([10, 2, 10], 5);
        registry.on_external_voxel_edit([11, 2, 10], 0);

        let mut events = Vec::new();
        registry.drain_lifecycle_outbox(&mut events);
        assert_eq!(events.len(), 3);
        assert!(matches!(
            events[0],
            WorldLifecycleEvent::StructureSpawned { instance } if instance.structure_id == 1
        ));
        assert!(matches!(
            events[1],
            WorldLifecycleEvent::StructureVoxelReplaced {
                world_voxel: [10, 2, 10],
                new_block_id: 5,
                ..
            }
        ));
        assert!(matches!(
            events[2],
            WorldLifecycleEvent::StructureVoxelBroken {
                world_voxel: [11, 2, 10],
                new_block_id: 0,
                ..
            }
        ));
        registry.drain_lifecycle_outbox(&mut events);
        assert_eq!(events.len(), 3);
    }

    #[test]
    fn test_multiblock_inactive_chunk_pending_mutations() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_handlers.push("labyrinth".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "labyrinth",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_cross_four),
            }),
        );

        registry.on_chunk_activated([0, 0, 0]);
        let (handle, _) = registry.spawn(0, [31, 4, 2], 0, 99, STRUCTURE_HANDLER_INVALID);
        let (ok, immediate) = registry.set_voxel(handle, [35, 4, 2], 7);
        assert!(ok);
        assert!(immediate.is_none());
        assert!(registry.pending_chunk_mutations.contains_key(&[1, 0, 0]));

        let drained = registry.on_chunk_activated([1, 0, 0]);
        assert!(!registry.pending_chunk_mutations.contains_key(&[1, 0, 0]));
        assert!(!drained.is_empty());
    }

    #[test]
    fn test_multiblock_bfs6_disconnection() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_handlers.push("t_bridge".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "t_bridge",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_t_bridge),
            }),
        );

        registry.on_chunk_activated([0, 0, 0]);
        let (handle, _) = registry.spawn(0, [10, 10, 10], 0, 42, STRUCTURE_HANDLER_INVALID);
        let roots = [[10, 10, 10]];

        assert_eq!(registry.find_disconnected_bfs6(handle, &roots).len(), 0);
        registry.remove_voxel(handle, [10, 11, 10]);
        assert_eq!(registry.find_disconnected_bfs6(handle, &roots).len(), 3);
        registry.remove_voxel(handle, [10, 10, 10]);
        assert_eq!(registry.find_disconnected_bfs6(handle, &roots).len(), 3);
    }

    #[test]
    fn test_multiblock_unload_cleanup_no_leaks() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_ON_BROKEN,
            ..Default::default()
        });
        assets.structure_handlers.push("unload_test".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "unload_test",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_cross_four),
            }),
        );

        registry.on_chunk_activated([0, 0, 0]);
        registry.on_chunk_activated([1, 0, 0]);
        let (handle, _) = registry.spawn(0, [31, 5, 5], 0, 77, STRUCTURE_HANDLER_INVALID);
        assert_eq!(registry.active_instance_count, 1);

        registry.on_chunk_unloaded([0, 0, 0]);
        assert_eq!(registry.active_instance_count, 1);
        let mut events = Vec::new();
        registry.drain_lifecycle_outbox(&mut events);
        assert!(events.is_empty());

        registry.on_chunk_unloaded([1, 0, 0]);
        assert_eq!(registry.active_instance_count, 0);
        registry.drain_lifecycle_outbox(&mut events);
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events[0],
            WorldLifecycleEvent::StructureUnloaded { instance } if instance.instance_index == handle.index
        ));
        assert!(registry.voxel_to_mb.is_empty());
        assert!(registry.chunk_to_mbs.is_empty());
        assert!(registry.voxel(handle, [31, 5, 5]).is_none());
    }

    #[test]
    fn test_procedural_tree_variety() {
        let mut log_entry = StructurePaletteEntry {
            key_length: 3,
            block_id: 10,
            ..Default::default()
        };
        log_entry.key[..3].copy_from_slice(b"log");
        let mut leaves_entry = StructurePaletteEntry {
            key_length: 6,
            block_id: 17,
            ..Default::default()
        };
        leaves_entry.key[..6].copy_from_slice(b"leaves");

        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            palette_offset: 0,
            palette_count: 2,
            ..Default::default()
        });
        assets
            .structure_handlers
            .push("core:procedural_tree".to_owned());
        assets.structure_palette_entries.push(log_entry);
        assets.structure_palette_entries.push(leaves_entry);

        let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../mods/core/scripts/procedural_tree.wasm");
        let wasm_bytes =
            std::fs::read(&wasm_path).expect("mods/core/scripts/procedural_tree.wasm deve existir");

        let mut registry = MultiblockRegistry::new(assets);
        let registered = registry.register_wasm_modules(&[VpackWasmModule {
            handler_name: "core:procedural_tree".to_owned(),
            wasm_bytes,
        }]);
        assert_eq!(registered, 1);

        let (spawned_handle, _) =
            registry.spawn(0, [16, 40, 16], 0, 12345, STRUCTURE_HANDLER_INVALID);
        assert_ne!(spawned_handle, MULTIBLOCK_HANDLE_INVALID);
        assert!(registry.instances[spawned_handle.index as usize].voxel_count > 10);

        let handler = match registry.handlers.first().cloned().expect("handler wasm") {
            StructureHandler::Wasm(wasm_handler) => wasm_handler,
            StructureHandler::Native(_) => panic!("esperado handler Wasm"),
        };

        let mut saw_radius_1 = false;
        let mut saw_radius_2 = false;
        let mut saw_radius_3 = false;
        let mut saw_with_roots = false;
        let mut saw_without_roots = false;
        let mut min_voxels = usize::MAX;
        let mut max_voxels = 0usize;

        for seed_index in 1u32..=48u32 {
            let anchor = [0, 40, 0];
            let context = registry.build_wasm_invocation_context(
                0,
                anchor,
                seed_index & 3,
                seed_index.wrapping_mul(2_654_435_761),
            );
            let emitted_raw = handler
                .invoke_generate(context, DEFAULT_WASM_GENERATE_FUEL)
                .expect("execucao wasm procedural_tree");
            let emitted: Vec<MultiblockVoxelEntry> = emitted_raw
                .into_iter()
                .map(|(world_voxel, block_id)| MultiblockVoxelEntry {
                    world_voxel,
                    block_id,
                })
                .collect();

            let mut log_count = 0usize;
            let mut leaves_count = 0usize;
            let mut base_y0_logs = 0usize;
            let mut below_ground_logs = 0usize;
            let mut seen_coords = HashSet::with_capacity(emitted.len());
            for entry in &emitted {
                assert!(seen_coords.insert(entry.world_voxel));
                let rel = [
                    entry.world_voxel[0] - anchor[0],
                    entry.world_voxel[1] - anchor[1],
                    entry.world_voxel[2] - anchor[2],
                ];
                assert!(rel[0].abs() <= 15 && rel[2].abs() <= 15);
                assert!(rel[1] >= -4 && rel[1] <= 34);
                if entry.block_id == 10 {
                    log_count += 1;
                    if rel[1] == 3 && rel[0].abs() <= 3 && rel[2].abs() <= 3 {
                        base_y0_logs += 1;
                    }
                    if rel[1] <= -2 {
                        below_ground_logs += 1;
                    }
                } else if entry.block_id == 17 {
                    leaves_count += 1;
                }
            }
            assert!(log_count > 0 && leaves_count > 0);
            if base_y0_logs == 1 {
                saw_radius_1 = true;
            } else if base_y0_logs <= 9 {
                saw_radius_2 = true;
            } else {
                saw_radius_3 = true;
            }
            if below_ground_logs > 0 {
                saw_with_roots = true;
            } else {
                saw_without_roots = true;
            }
            min_voxels = min_voxels.min(emitted.len());
            max_voxels = max_voxels.max(emitted.len());
        }

        assert!(saw_radius_1);
        assert!(saw_radius_2);
        assert!(saw_radius_3);
        assert!(saw_with_roots);
        assert!(saw_without_roots);
        assert!(max_voxels > min_voxels * 2);
    }

    fn gen_negative_split(ctx: &mut MultiblockContext<'_>) {
        let offsets = [[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 0, 1], [-32, 0, -32]];
        for offset in offsets {
            multiblock_emit_voxel(ctx, offset, 3);
        }
    }

    #[test]
    fn test_multiblock_negative_world_coords_chunk_split() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_NONE,
            ..Default::default()
        });
        assets.structure_handlers.push("neg_split".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        registry.register_handler(
            "neg_split",
            StructureHandler::Native(NativeStructureHandler {
                on_generate: Some(gen_negative_split),
            }),
        );

        let coords = [
            [-1, 30, -1],
            [0, 30, -1],
            [-1, 30, 0],
            [0, 30, 0],
            [-33, 30, -33],
        ];
        let _ = registry.on_chunk_activated([-1, 0, -1]);
        let (handle, _) = registry.spawn(0, [-1, 30, -1], 0, 44, STRUCTURE_HANDLER_INVALID);

        let header = &registry.instances[handle.index as usize];
        assert!(header.active);
        assert_eq!(header.active_chunk_count, 1);
        assert_eq!(header.bounds.min_point, [-33, 30, -33]);
        assert_eq!(header.bounds.max_point, [0, 30, 0]);

        for coord in coords {
            assert_eq!(registry.voxel(handle, coord), Some(3));
        }

        let (ok1, _) = registry.set_voxel(handle, [-33, 30, -33], 16);
        let (ok2, _) = registry.set_voxel(handle, [0, 30, 0], 16);
        assert!(ok1);
        assert!(ok2);
        assert!(registry.pending_chunk_mutations.contains_key(&[-2, 0, -2]));
        assert!(registry.pending_chunk_mutations.contains_key(&[0, 0, 0]));

        registry.on_chunk_unloaded([-1, 0, -1]);
        assert!(!registry.instances[handle.index as usize].active);
        assert_eq!(registry.active_instance_count, 0);
    }

    #[test]
    fn test_multiblock_wasm_handler_spawn_and_broken_event() {
        let wat_source = r#"
            (module
              (import "env" "host_emit_voxel" (func $emit (param i32 i32 i32 i32)))
              (memory (export "memory") 1)
              (func (export "mod_on_generate") (param i32 i32 i32 i32 i32)
                (call $emit (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 4))
                (call $emit (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 4))
              )
            )
        "#;
        let wasm_bytes = wat::parse_str(wat_source).expect("wat valido");
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_PROCEDURAL,
            event_mask: STRUCTURE_EVENT_ON_BROKEN,
            ..Default::default()
        });
        assets
            .structure_handlers
            .push("demo_mod:wasm_pillar".to_owned());

        let mut registry = MultiblockRegistry::new(assets);
        let registered = registry.register_wasm_modules(&[VpackWasmModule {
            handler_name: "demo_mod:wasm_pillar".to_owned(),
            wasm_bytes,
        }]);
        assert_eq!(registered, 1);

        registry.on_chunk_activated([0, 0, 0]);
        let (handle, immediate) = registry.spawn(0, [5, 10, 5], 0, 99, STRUCTURE_HANDLER_INVALID);
        assert_ne!(handle, MULTIBLOCK_HANDLE_INVALID);
        assert_eq!(immediate.len(), 2);
        assert_eq!(registry.voxel(handle, [5, 10, 5]), Some(4));
        assert_eq!(registry.voxel(handle, [5, 11, 5]), Some(4));

        registry.on_external_voxel_edit([5, 10, 5], 0);
        let mut events = Vec::new();
        registry.drain_lifecycle_outbox(&mut events);
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events[0],
            WorldLifecycleEvent::StructureVoxelBroken {
                world_voxel: [5, 10, 5],
                old_block_id: 4,
                new_block_id: 0,
                ..
            }
        ));
    }

    #[test]
    fn test_e2e_vmod_vpack_wasm_to_multiblock_registry() {
        use std::path::Path;
        use std::process::Command;
        use vox_vpack::vmod::{VmodEntryKind, VmodInputEntry, vmod_encode};

        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let vox_pack_exe =
            workspace_root.join(format!("bin/vox-pack{}", std::env::consts::EXE_SUFFIX));
        let core_vmod = workspace_root.join("bin/mods/core.vmod");
        if !vox_pack_exe.exists() || !core_vmod.exists() {
            return;
        }

        let wat_source = r#"
            (module
              (import "env" "host_palette_block" (func $palette (param i32 i32) (result i32)))
              (import "env" "host_emit_voxel" (func $emit (param i32 i32 i32 i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "main")
              (func (export "mod_on_generate") (param i32 i32 i32 i32 i32)
                (local $block i32)
                (local.set $block (call $palette (i32.const 0) (i32.const 4)))
                (call $emit (i32.const 0) (i32.const 0) (i32.const 0) (local.get $block))
                (call $emit (i32.const 0) (i32.const 1) (i32.const 0) (local.get $block))
              )
            )
        "#;
        let wasm_bytes = wat::parse_str(wat_source).expect("wat valido");
        let manifest_json =
            br#"{"id":"wasm_e2e","name":"Wasm E2E","version":"1.0.0","dependencies":["core"]}"#;
        let structure_json = br#"{"name":"e2e_pillar","kind":"procedural","handler":"e2e_pillar","max_extents":[8,16,8],"anchor_offset":[0,0,0],"palette":{"main":"core:pedra"},"params":{}}"#;

        let vmod_bytes = vmod_encode(
            "wasm_e2e",
            "1.0.0",
            &[
                VmodInputEntry {
                    kind: VmodEntryKind::Manifest,
                    path: "mod.json",
                    data: manifest_json,
                },
                VmodInputEntry {
                    kind: VmodEntryKind::StructureJson,
                    path: "structures/e2e_pillar.json",
                    data: structure_json,
                },
                VmodInputEntry {
                    kind: VmodEntryKind::WasmModule,
                    path: "scripts/e2e_pillar.wasm",
                    data: &wasm_bytes,
                },
            ],
        )
        .expect("vmod_encode");

        let temp_dir = std::env::temp_dir().join(format!("vox_wasm_e2e_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).expect("temp_dir");
        let vmod_path = temp_dir.join("wasm_e2e.vmod");
        let vpack_path = temp_dir.join("e2e.vpack");
        std::fs::write(&vmod_path, &vmod_bytes).expect("write vmod");

        let status = Command::new(&vox_pack_exe)
            .arg(&core_vmod)
            .arg(&vmod_path)
            .arg("-o")
            .arg(&vpack_path)
            .status()
            .expect("executar vox-pack.exe");
        assert!(
            status.success(),
            "vox-pack.exe deve gerar e2e.vpack com sucesso"
        );

        let loaded_assets = VoxelAssets::load(&vpack_path).expect("VoxelAssets::load");
        assert!(
            loaded_assets
                .wasm_modules
                .iter()
                .any(|m| m.handler_name == "core:procedural_tree")
        );
        assert!(
            loaded_assets
                .wasm_modules
                .iter()
                .any(|m| m.handler_name == "wasm_e2e:e2e_pillar")
        );

        let structure_index = loaded_assets
            .structure_names
            .iter()
            .position(|name| name == "wasm_e2e:e2e_pillar")
            .expect("estrutura wasm_e2e:e2e_pillar presente no vpack")
            as u32;

        let mut registry =
            MultiblockRegistry::new(MultiblockAssetsView::from_voxel_assets(&loaded_assets));
        assert_eq!(
            registry.register_wasm_modules(&loaded_assets.wasm_modules),
            loaded_assets.wasm_modules.len()
        );

        registry.on_chunk_activated([0, 0, 0]);
        let (handle, immediate) =
            registry.spawn(structure_index, [2, 10, 2], 0, 7, STRUCTURE_HANDLER_INVALID);
        assert_ne!(handle, MULTIBLOCK_HANDLE_INVALID);
        assert_eq!(immediate.len(), 2);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_static_structure_broken_event_tracks_voxels() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_STATIC,
            event_mask: STRUCTURE_EVENT_ON_BROKEN,
            size: [1, 4, 1],
            anchor_offset: [0, 0, 0],
            voxel_offset: 0,
            ..Default::default()
        });
        assets.structure_handlers.push(String::new());
        assets.structure_voxels = vec![1, 1, 1, 2];

        let mut registry = MultiblockRegistry::new(assets);
        registry.on_chunk_activated([0, 0, 0]);
        let (handle, _) = registry.spawn(0, [10, 5, 10], 0, 1, STRUCTURE_HANDLER_INVALID);
        assert_ne!(handle, MULTIBLOCK_HANDLE_INVALID);
        assert_eq!(registry.voxel(handle, [10, 8, 10]), Some(2));

        registry.on_external_voxel_edit([10, 6, 10], 0);
        let mut events = Vec::new();
        registry.drain_lifecycle_outbox(&mut events);
        assert_eq!(events.len(), 1);
        assert!(matches!(
            events[0],
            WorldLifecycleEvent::StructureVoxelBroken {
                world_voxel: [10, 6, 10],
                old_block_id: 1,
                new_block_id: 0,
                ..
            }
        ));
        assert_eq!(registry.voxel(handle, [10, 6, 10]), None);
        assert_eq!(registry.voxel(handle, [10, 7, 10]), Some(1));
    }

    #[test]
    fn validate_structure_clearance_and_budgeted_bfs_work() {
        let mut assets = empty_assets();
        assets.structure_definitions.push(StructureDefinition {
            kind: STRUCTURE_KIND_STATIC,
            size: [1, 3, 1],
            voxel_offset: 0,
            anchor_offset: [0, 0, 0],
            palette_offset: 0,
            palette_count: 0,
            param_offset: 0,
            param_count: 0,
            event_mask: STRUCTURE_EVENT_NONE,
            flags: 0,
            tick_interval_ms: 0,
            reserved: 0,
        });
        assets.structure_voxels = vec![2, 2, 3];
        let registry = MultiblockRegistry::new(assets);

        let mut mirror = crate::voxel_mirror::MirrorManager::new(4, 2);
        let page_idx = mirror.acquire_page([0, 0, 0]).unwrap();
        mirror.pool[page_idx].state = crate::voxel_mirror::MirrorPageState::Materialized;

        assert!(registry.validate_structure_clearance(0, [5, 5, 5], 0, &mirror, &[]));
        mirror.pool[page_idx].solid[5 | (5 << 5)] |= 1u32 << 6;
        mirror.pool[page_idx].ids[6 | (5 << 5) | (5 << 10)] = 9;
        assert!(!registry.validate_structure_clearance(0, [5, 5, 5], 0, &mirror, &[]));
        assert!(registry.validate_structure_clearance(0, [5, 5, 5], 0, &mirror, &[9]));

        mirror.pool[page_idx].ids[5 | (5 << 5) | (6 << 10)] = 10;
        mirror.pool[page_idx].ids[5 | (5 << 5) | (7 << 10)] = 10;
        mirror.pool[page_idx].ids[5 | (5 << 5) | (8 << 10)] = 11;
        let mut bfs = BudgetedBfsQueue::default();
        bfs.enqueue([6, 5, 5], 16, vec![10], vec![11], 77);
        let first = bfs.step_budget(&mirror, 1);
        assert!(first.is_empty());
        let done = bfs.step_budget(&mirror, 16);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].tag, 77);
        assert!(done[0].found_target);
    }

    fn record_world_voxel(store: &mut WorldEditStore, world_voxel: [i32; 3], block_id: u16) {
        let (chunk, voxel_index) = voxel_chunk_and_index(world_voxel);
        store.record(chunk, voxel_index as u16, block_id);
    }

    fn coarse_opaque_assets() -> MultiblockAssetsView {
        let mut assets = empty_assets();
        assets.templates = vec![
            MeshTemplate::default(),
            MeshTemplate {
                flags: TEMPLATE_FLAG_FULL_CUBE,
                ..Default::default()
            },
        ];
        assets.registry = vec![
            BlockDefinition {
                mesh_template_index: 1,
                ..Default::default()
            };
            100
        ];
        assets.registry[50].flags = BLOCK_DEFINITION_FLAG_TRANSPARENT;
        assets.registry[51].mesh_template_index = 0;
        assets
    }

    fn stamp_coarse_tasks(
        registry: &mut MultiblockRegistry,
        tasks: &[(ChunkCoordinate, u32, u32)],
        world_edits: &WorldEditStore,
    ) -> Vec<Vec<(u32, u16)>> {
        stamp_coarse_tasks_with_vegetation(registry, tasks, world_edits, &[])
    }

    fn stamp_coarse_tasks_with_vegetation(
        registry: &mut MultiblockRegistry,
        tasks: &[(ChunkCoordinate, u32, u32)],
        world_edits: &WorldEditStore,
        vegetation: &[Vec<VegetationStructure>],
    ) -> Vec<Vec<(u32, u16)>> {
        let mut jobs = vec![CoarseStampJob::default(); COARSE_CHUNKS_PER_BATCH];
        let mut cells = vec![0u32; MAX_COARSE_STAMP_CELLS_PER_BATCH];
        let job_count = registry.build_coarse_batch_stamps(
            0,
            tasks,
            vegetation,
            jobs.as_mut_ptr(),
            cells.as_mut_ptr(),
            world_edits,
        );
        let mut stamped = vec![Vec::new(); tasks.len()];
        for job in &jobs[..job_count as usize] {
            let first = job.first_cell as usize;
            let task_cells = &mut stamped[job.padding as usize];
            *task_cells = cells[first..first + job.cell_count as usize]
                .iter()
                .map(|&word| (word & 0x1FF, (word >> 16) as u16))
                .collect();
            task_cells.sort_unstable();
        }
        stamped
    }

    #[test]
    fn coarse_cells_need_enough_cutout_voxels_and_keep_the_most_common_block() {
        let tally = |blocks: &[(u16, CoarseCoverage, usize)]| {
            let mut tally = CoarseCellTally::default();
            for &(block_id, coverage, count) in blocks {
                for _ in 0..count {
                    tally.add(block_id, coverage);
                }
            }
            tally.dominant_block()
        };
        let minimum = COARSE_CUTOUT_MIN_VOXELS as usize;
        assert_eq!(tally(&[]), None);
        assert_eq!(tally(&[(50, CoarseCoverage::Cutout, minimum - 1)]), None);
        assert_eq!(tally(&[(50, CoarseCoverage::Cutout, minimum)]), Some(50));
        assert_eq!(tally(&[(7, CoarseCoverage::Opaque, 1)]), Some(7));
        assert_eq!(
            tally(&[
                (7, CoarseCoverage::Opaque, 4),
                (50, CoarseCoverage::Cutout, 20)
            ]),
            Some(50)
        );
        assert_eq!(
            tally(&[
                (9, CoarseCoverage::Opaque, 3),
                (7, CoarseCoverage::Opaque, 3)
            ]),
            Some(7)
        );
    }

    #[test]
    fn coarse_coverage_follows_the_block_flags() {
        let mut assets = coarse_opaque_assets();
        assets.registry[52].flags =
            BLOCK_DEFINITION_FLAG_TRANSPARENT | BLOCK_DEFINITION_FLAG_TRANSLUCENT;
        assets.registry[53].flags =
            BLOCK_DEFINITION_FLAG_TRANSPARENT | BLOCK_DEFINITION_FLAG_NON_SOLID;
        assets.registry[54].flags =
            BLOCK_DEFINITION_FLAG_TRANSPARENT | BLOCK_DEFINITION_FLAG_CAST_SHADOWS;
        assert_eq!(assets.coarse_coverage(0), None);
        assert_eq!(assets.coarse_coverage(1), Some(CoarseCoverage::Opaque));
        assert_eq!(assets.coarse_coverage(50), Some(CoarseCoverage::Cutout));
        assert_eq!(assets.coarse_coverage(51), None);
        assert_eq!(assets.coarse_coverage(52), None);
        assert_eq!(assets.coarse_coverage(53), None);
        assert_eq!(assets.coarse_coverage(54), Some(CoarseCoverage::Opaque));
        assert_eq!(assets.coarse_coverage(1000), None);
        assert_eq!(assets.pack_coarse_stamp(3, 1), 3 | (1 << 16));
        assert_eq!(
            assets.pack_coarse_stamp(3, 50),
            3 | COARSE_STAMP_ONLY_EMPTY_BIT | (50 << 16)
        );
    }

    #[test]
    fn coarse_tree_crowns_shrink_as_their_leaves_are_removed() {
        let mut registry = MultiblockRegistry::new(coarse_opaque_assets());
        let leaves: Vec<MultiblockVoxelEntry> = (0..16)
            .map(|index| MultiblockVoxelEntry {
                world_voxel: [index & 3, 8, index >> 2],
                block_id: 50,
            })
            .collect();
        let structure = VegetationStructure {
            definition_index: 0,
            anchor: [0, 0, 0],
            instance_seed: 1,
        };
        let cell = StructureCell {
            tier: StructureTier::Vegetation,
            coordinate: [0, 0],
        };
        let blueprint = build_cell_blueprint(&registry.assets, 0, [0, 0, 0], 0, 1, leaves.clone());
        registry.cell_blueprints.insert(cell, blueprint);
        let crown_cell = coarse_cell_index(voxel_chunk_and_index([0, 8, 0]).1 as u16);
        let mut stamp_after_removing = |removed: usize| {
            let mut store = WorldEditStore::default();
            for leaf in &leaves[..removed] {
                record_world_voxel(&mut store, leaf.world_voxel, 0);
            }
            stamp_coarse_tasks_with_vegetation(
                &mut registry,
                &[([0, 0, 0], 0, u32::MAX)],
                &store,
                &[vec![structure]],
            )
            .remove(0)
        };
        assert_eq!(stamp_after_removing(0), [(crown_cell, 50)]);
        assert_eq!(stamp_after_removing(10), [(crown_cell, 50)]);
        assert_eq!(stamp_after_removing(11), []);
    }

    #[test]
    fn world_edits_coarse_stamps_without_structures_with_negative_coordinates() {
        let mut registry = MultiblockRegistry::new(coarse_opaque_assets());
        let mut store = WorldEditStore::default();
        record_world_voxel(&mut store, [-1, -33, -32], 7);
        record_world_voxel(&mut store, [4, 8, 12], 8);
        let tasks = [
            ([-1, -2, -1], 0, u32::MAX),
            ([0, 0, 0], 1, u32::MAX),
            ([0, 0, 0], 2, 9),
        ];

        let stamped = stamp_coarse_tasks(&mut registry, &tasks, &store);

        assert_eq!(
            stamped,
            vec![
                vec![(7 | (7 << 6), 7)],
                vec![(1 | (3 << 3) | (2 << 6), 8)],
                Vec::new(),
            ]
        );
    }

    #[test]
    fn world_edits_coarse_ignores_air_and_non_opaque_blocks() {
        let mut registry = MultiblockRegistry::new(coarse_opaque_assets());
        let mut store = WorldEditStore::default();
        record_world_voxel(&mut store, [0, 0, 0], 0);
        record_world_voxel(&mut store, [4, 0, 0], 50);
        record_world_voxel(&mut store, [8, 0, 0], 51);
        record_world_voxel(&mut store, [12, 0, 0], 200);

        let stamped = stamp_coarse_tasks(&mut registry, &[([0, 0, 0], 0, u32::MAX)], &store);

        assert_eq!(stamped, vec![Vec::new()]);
    }

    #[test]
    fn world_edits_coarse_picks_the_same_block_for_any_insertion_order() {
        let voxels = [
            ([0, 0, 0], 9),
            ([1, 0, 0], 9),
            ([2, 0, 0], 3),
            ([3, 0, 0], 3),
        ];
        let majority = [([4, 0, 0], 2), ([5, 0, 0], 9), ([6, 0, 0], 9)];
        for reversed in [false, true] {
            let mut registry = MultiblockRegistry::new(coarse_opaque_assets());
            let mut store = WorldEditStore::default();
            let mut ordered: Vec<([i32; 3], u16)> =
                voxels.iter().chain(&majority).copied().collect();
            if reversed {
                ordered.reverse();
            }
            for (world_voxel, block_id) in ordered {
                record_world_voxel(&mut store, world_voxel, block_id);
            }

            let stamped = stamp_coarse_tasks(&mut registry, &[([0, 0, 0], 0, u32::MAX)], &store);

            assert_eq!(stamped, vec![vec![(0, 3), (1, 9)]]);
        }
    }

    #[test]
    fn world_edits_coarse_limit_fills_every_cell_of_a_full_batch() {
        let mut registry = MultiblockRegistry::new(coarse_opaque_assets());
        let mut chunk_edits = ChunkEdits::default();
        for voxel_index in 0..CHUNK_VOXEL_COUNT {
            chunk_edits.set(voxel_index as u16, 7);
        }
        let store = WorldEditStore::from_chunks(
            (0..COARSE_CHUNKS_PER_BATCH as i32)
                .map(|x| ([x, 0, 0], chunk_edits.clone()))
                .collect(),
        );
        let tasks: Vec<(ChunkCoordinate, u32, u32)> = (0..COARSE_CHUNKS_PER_BATCH as u32)
            .map(|slot| ([slot as i32, 0, 0], slot, u32::MAX))
            .collect();

        let stamped = stamp_coarse_tasks(&mut registry, &tasks, &store);

        let every_cell: Vec<(u32, u16)> = (0..COARSE_CELL_COUNT as u32)
            .map(|cell| (cell, 7))
            .collect();
        assert!(stamped.iter().all(|cells| *cells == every_cell));
    }

    #[test]
    fn world_edits_coarse_take_precedence_and_drop_removed_structure_blocks() {
        let mut assets = large_area_assets(0);
        let opaque = coarse_opaque_assets();
        assets.templates = opaque.templates;
        assets.registry = opaque.registry;
        let tasks: Vec<(ChunkCoordinate, u32, u32)> = (-2..2)
            .flat_map(|x| (0..3).flat_map(move |y| (-2..2).map(move |z| [x, y, z])))
            .map(|coordinate| (coordinate, 0, u32::MAX))
            .collect();
        let chunks: Vec<ChunkCoordinate> = tasks.iter().map(|task| task.0).collect();
        let mut registry = MultiblockRegistry::new(assets);
        let structure_voxels = stamp_chunks(&mut registry, &chunks);
        let original = stamp_coarse_tasks(&mut registry, &tasks, &WorldEditStore::default());
        let task_index = original.iter().position(|cells| cells.len() > 1).unwrap();
        let coordinate = tasks[task_index].0;
        let [(removed_cell, _), (replaced_cell, _)] =
            [original[task_index][0], original[task_index][1]];
        let voxels_of = |cell: u32| {
            let mut voxels: Vec<[i32; 3]> = structure_voxels
                .iter()
                .filter(|&(&world_voxel, &block_id)| {
                    let (chunk, voxel_index) = voxel_chunk_and_index(world_voxel);
                    block_id != 0
                        && chunk == coordinate
                        && coarse_cell_index(voxel_index as u16) == cell
                })
                .map(|(&world_voxel, _)| world_voxel)
                .collect();
            voxels.sort_unstable();
            voxels
        };
        let mut store = WorldEditStore::default();
        for world_voxel in voxels_of(removed_cell) {
            record_world_voxel(&mut store, world_voxel, 0);
        }
        record_world_voxel(&mut store, voxels_of(replaced_cell)[0], 77);

        let edited = stamp_coarse_tasks(&mut registry, &tasks, &store);

        let mut expected = original[task_index].clone();
        expected.retain(|&(cell, _)| cell != removed_cell);
        expected[0].1 = 77;
        assert_eq!(edited[task_index], expected);
    }

    #[test]
    fn world_edits_stamp_without_structures_including_air_and_negative_coordinates() {
        let mut registry = MultiblockRegistry::new(empty_assets());
        let mut store = WorldEditStore::default();
        record_world_voxel(&mut store, [-1, -33, -32], 7);
        record_world_voxel(&mut store, [-2, -33, -32], 0);
        record_world_voxel(&mut store, [3, 4, 5], 2);
        let chunks = [[-1, -2, -1], [0, 0, 0], [5, 5, 5]];

        let world = stamp_chunks_with_edits(&mut registry, &chunks, &store);

        assert_eq!(
            world,
            HashMap::from([([-1, -33, -32], 7), ([-2, -33, -32], 0), ([3, 4, 5], 2)])
        );
    }

    #[test]
    fn world_edits_stamp_takes_precedence_over_structure_voxels() {
        let chunks: Vec<ChunkCoordinate> = (-2..2)
            .flat_map(|x| (0..3).flat_map(move |y| (-2..2).map(move |z| [x, y, z])))
            .collect();
        let mut registry = MultiblockRegistry::new(large_area_assets(0));
        let original = stamp_chunks(&mut registry, &chunks);
        let mut solid_voxels: Vec<[i32; 3]> = original
            .iter()
            .filter(|(_, block_id)| **block_id != 0)
            .map(|(&world_voxel, _)| world_voxel)
            .collect();
        solid_voxels.sort_unstable();
        let [removed, replaced] = [solid_voxels[0], solid_voxels[1]];
        let mut store = WorldEditStore::default();
        record_world_voxel(&mut store, removed, 0);
        record_world_voxel(&mut store, replaced, 77);

        let edited = stamp_chunks_with_edits(&mut registry, &chunks, &store);

        let mut expected = original;
        expected.insert(removed, 0);
        expected.insert(replaced, 77);
        assert_eq!(edited, expected);
    }

    #[test]
    fn world_edits_stamp_reaches_export_tasks_and_skips_clear_empty() {
        let mut registry = MultiblockRegistry::new(empty_assets());
        let mut store = WorldEditStore::default();
        record_world_voxel(&mut store, [1, 1, 1], 3);
        let task = GenerationTask {
            coordinate: [0, 0, 0],
            storage_slot_index: 0,
            generation: 0,
            mirror_ring_slot: 0,
            export_only: true,
            clear_empty: false,
            keep_slot_if_empty: false,
            enqueued_instant: std::time::Instant::now(),
        };
        let materialize = GenerationTask {
            export_only: false,
            clear_empty: true,
            ..task
        };
        let mut jobs = [StampChunkJob::default(); 2];
        let mut edits = vec![0u32; 2 * CHUNK_VOXEL_COUNT];

        let job_count = registry.build_full_batch_stamps(
            0,
            2,
            &[materialize, task],
            &[],
            jobs.as_mut_ptr(),
            edits.as_mut_ptr(),
            &store,
        );

        assert_eq!(job_count, 1);
        assert_eq!(jobs[0].batch_chunk_index, 1);
        assert_eq!(jobs[0].edit_count, 1);
    }

    fn vegetation_tree_assets() -> MultiblockAssetsView {
        let mut assets = large_area_assets(0);
        assets.biome_structures.clear();
        assets
    }

    const VEGETATION_TREE: VegetationStructure = VegetationStructure {
        definition_index: 2,
        anchor: [31, 40, -1],
        instance_seed: 77,
    };

    #[test]
    fn vegetation_applied_later_matches_vegetation_stamped_with_the_chunk() {
        let coordinate = [0, 1, -1];
        let mut store = WorldEditStore::default();
        record_world_voxel(&mut store, [4, 41, -5], 3);
        let block = |world_voxel: [i32; 3], block_id| {
            pack_voxel_edit(voxel_chunk_and_index(world_voxel).1, block_id)
        };
        let vegetation = ChunkVegetation {
            structures: vec![VEGETATION_TREE],
            blocks: vec![
                block([4, 41, -5], 6),
                block([6, 41, -5], 6),
                block([31, 41, -1], 6),
            ],
        };
        let mut registry = MultiblockRegistry::new(vegetation_tree_assets());
        let bare = stamp_chunks_with_edits(&mut registry, &[coordinate], &store);
        let complete =
            stamp_chunks_with_vegetation(&mut registry, &[coordinate], &store, Some(&vegetation));
        let mut later = MultiblockRegistry::new(vegetation_tree_assets());
        let edits = later.compose_vegetation_edits(coordinate, &vegetation, &store);
        assert_eq!(bare.len() + edits.len(), complete.len());
        for packed_edit in edits {
            let index = (packed_edit & 0x7FFF) as i32;
            let world_voxel = [index & 31, 32 + (index >> 10), -32 + ((index >> 5) & 31)];
            assert!(!bare.contains_key(&world_voxel));
            assert_eq!(complete[&world_voxel], packed_edit >> 16);
        }
        assert_eq!(complete[&[4, 41, -5]], 3);
        assert_eq!(complete[&[6, 41, -5]], 6);
        assert_eq!(complete[&[31, 41, -1]], 9);
    }

    #[test]
    fn vegetation_trees_match_between_full_and_coarse_chunks() {
        let mut assets = vegetation_tree_assets();
        let coarse_assets = coarse_opaque_assets();
        assets.registry = coarse_assets.registry;
        assets.templates = coarse_assets.templates;
        let mut registry = MultiblockRegistry::new(assets);
        let coordinate = [0, 1, -1];
        let vegetation = ChunkVegetation {
            structures: vec![VEGETATION_TREE],
            blocks: Vec::new(),
        };
        let store = WorldEditStore::default();
        let full =
            stamp_chunks_with_vegetation(&mut registry, &[coordinate], &store, Some(&vegetation));
        assert!(!full.is_empty());
        assert!(registry.vegetation_touches_chunk(&VEGETATION_TREE, coordinate));
        assert!(!registry.vegetation_touches_chunk(&VEGETATION_TREE, [-1, 1, -1]));
        let expected: HashSet<u32> = full
            .keys()
            .map(|&world_voxel| coarse_cell_index(voxel_chunk_and_index(world_voxel).1 as u16))
            .collect();
        let coarse = stamp_coarse_tasks_with_vegetation(
            &mut registry,
            &[(coordinate, 0, u32::MAX)],
            &store,
            &[vec![VEGETATION_TREE]],
        );
        let stamped: HashSet<u32> = coarse[0]
            .iter()
            .map(|&(cell_index, _)| cell_index)
            .collect();
        assert_eq!(stamped, expected);
    }
}
