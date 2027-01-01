use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ash::vk;
use parking_lot::{Condvar, Mutex, RwLock};
use tracing::info;
use vox_save::region_of_chunk;
use vox_vpack::worldgen_column_topographic_cpu;

use crate::config::{Config, MAX_FRAMES_IN_FLIGHT};
use crate::physics::{BlockPhysicsTables, PhysicsRayHit, physics_raycast_with_mirror};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_edit::{EditLightingImpact, EditManager, voxel_chunk_and_index};
use crate::job_system::JobSystem;
use crate::voxel_fluid_worker::FluidCapture;
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_hydrology::{HYDRO_TILE_TEXELS, HydroTileSample, HydrologyTableSlot};
use crate::voxel_hydrology_stream::{
    GeneratedTerrain, HydrologyJobHandle, HydrologyStream, start_hydrology_stream,
};
use crate::voxel_hydrology_window::{RegionTileTable, WorkerHydrology};
use crate::voxel_lod::CoarseLodManager;
use crate::voxel_mirror::{MirrorManager, VoxelSample};
use crate::voxel_large_areas::LargeAreaStream;
use crate::voxel_multiblock::{MultiblockAssetsView, MultiblockRegistry};
use crate::voxel_types::{
    CHUNK_SIZE, ChunkCoordinate, ChunkGenerationJob, CoarseGenerationJob, CoarseStampJob,
    EditChunkJob, LIGHT_GRID_CELL_COUNT, LIGHT_GRID_DIM_X, LIGHT_GRID_DIM_Y, LIGHT_GRID_DIM_Z,
    NEIGHBOR_OFFSETS, NEIGHBOR_SLOT_INVALID, StampChunkJob, VisibleChunk, VisibleCoarseChunk,
};
use crate::voxel_cave_life::CaveLife;
use crate::voxel_vegetation::VegetationManager;
use crate::voxel_vegetation_gpu::VegetationDispatcher;
use crate::voxel_worker::worker_thread_process;
use crate::vulkan::GpuContext;
use crate::world_edits::WorldEditStore;
use crate::world_regions::{RegionCommand, RegionCoordinate, RegionGate, STRUCTURE_REACH_CHUNKS};
use crate::world_save::VoxelCapture;

const RELOAD_CAPTURE_TIMEOUT: Duration = Duration::from_secs(5);
pub const STREAMING_SLICE_BUDGET_MS: f64 = 6.0;
pub const STREAMING_TICK_INTERVAL: usize = 64;
pub const PUBLISH_SNAPSHOT_SLOT_COUNT: usize = 3;
pub const TASK_DISTANCE_BUCKET_COUNT: usize = 64;
pub const TASK_DISTANCE_BUCKET_SHIFT: u32 = 4;
pub const OPPOSITE_NEIGHBOR_INDEX: [usize; 6] = [1, 0, 3, 2, 5, 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BatchKind {
    Generation,
    MirrorExport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkState {
    Generating,
    Cached,
    Renderable,
    Empty,
}

#[derive(Clone, Copy, Debug)]
pub struct ChunkRecord {
    pub state: ChunkState,
    pub storage_slot_index: u32,
    pub generation: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct VisibleSetEntry {
    pub coordinate: ChunkCoordinate,
    pub storage_slot_index: u32,
}

#[derive(Default)]
pub struct ReloadWorldCapture {
    voxels: VoxelCapture,
    fluids: FluidCapture,
}

#[derive(Clone, Copy, Debug)]
pub struct WorldSnapshotMeta {
    pub publish_id: u64,
    pub published_frame: u64,
    pub visible_count: u32,
    pub coarse_visible_count: u32,
    pub loaded_count: u32,
    pub compute_value: u64,
    pub coarse_compute_value: u64,
    pub camera_chunk: ChunkCoordinate,
    pub light_grid_min: ChunkCoordinate,
    pub world_revision: u64,
    pub empty_chunks_active: u32,
    pub slots_saved_total: u64,
}

impl Default for WorldSnapshotMeta {
    fn default() -> Self {
        Self {
            publish_id: 0,
            published_frame: 0,
            visible_count: 0,
            coarse_visible_count: 0,
            loaded_count: 0,
            compute_value: 0,
            coarse_compute_value: 0,
            camera_chunk: [0, 0, 0],
            light_grid_min: [i32::MAX, i32::MAX, i32::MAX],
            world_revision: 0,
            empty_chunks_active: 0,
            slots_saved_total: 0,
        }
    }
}

pub struct PublishSnapshotSlot {
    pub meta: WorldSnapshotMeta,
    pub visible_entries: Vec<VisibleChunk>,
    pub coarse_visible_entries: Vec<VisibleCoarseChunk>,
    pub active_leases: AtomicI32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructureInstanceRef {
    pub structure_id: u32,
    pub instance_index: u32,
    pub instance_generation: u32,
    pub rotation_yaw: u32,
    pub anchor: [i32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldLifecycleEvent {
    StructureSpawned {
        instance: StructureInstanceRef,
    },
    StructureUnloaded {
        instance: StructureInstanceRef,
    },
    StructureVoxelBroken {
        instance: StructureInstanceRef,
        world_voxel: [i32; 3],
        old_block_id: u32,
        new_block_id: u32,
    },
    StructureVoxelReplaced {
        instance: StructureInstanceRef,
        world_voxel: [i32; 3],
        old_block_id: u32,
        new_block_id: u32,
    },
    VoxelEdited {
        world_voxel: [i32; 3],
        old_block_id: u32,
        new_block_id: u32,
        cause: u8,
    },
    VoxelEditRefused {
        world_voxel: [i32; 3],
        attempted_block_id: u32,
        cause: u8,
    },
    ChunkLoaded {
        coordinate: ChunkCoordinate,
    },
    ChunkUnloaded {
        coordinate: ChunkCoordinate,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct GenerationTask {
    pub coordinate: ChunkCoordinate,
    pub storage_slot_index: u32,
    pub generation: u32,
    pub mirror_ring_slot: i32,
    pub export_only: bool,
    pub clear_empty: bool,
    pub keep_slot_if_empty: bool,
    pub enqueued_instant: Instant,
}

pub struct SubmittedBatch {
    pub compute_timeline_value: u64,
    pub batch_slot_index: usize,
    pub gpu_spans: Vec<(u32, u32, vox_tracy::TracyGpuSpan)>,
    pub tasks: Vec<GenerationTask>,
}

#[derive(Clone, Copy, Debug)]
pub struct RetiringSlot {
    pub storage_slot_index: u32,
    pub release_frame_value: u64,
    pub release_coarse_value: Option<u64>,
}

impl ReloadWorldCapture {
    fn into_regions(self, loaded_regions: Vec<RegionCoordinate>) -> BTreeMap<RegionCoordinate, Self> {
        let mut regions: BTreeMap<RegionCoordinate, Self> = loaded_regions
            .into_iter()
            .map(|region| (region, Self::default()))
            .collect();
        for (chunk, edits) in self.voxels.chunks {
            let content = regions.entry(region_of_chunk(chunk)).or_default();
            content.voxels.chunks.insert(chunk, edits);
        }
        for structure in self.voxels.spawned_structures {
            let anchor_chunk = voxel_chunk_and_index(structure.anchor).0;
            let content = regions.entry(region_of_chunk(anchor_chunk)).or_default();
            content.voxels.spawned_structures.push(structure);
        }
        for (chunk, runs) in self.fluids {
            let content = regions.entry(region_of_chunk(chunk)).or_default();
            content.fluids.insert(chunk, runs);
        }
        regions
    }
}

impl WorldLifecycleEvent {
    fn chunk_coordinate(&self) -> ChunkCoordinate {
        match *self {
            Self::StructureSpawned { instance } | Self::StructureUnloaded { instance } => {
                voxel_chunk_and_index(instance.anchor).0
            }
            Self::StructureVoxelBroken { world_voxel, .. }
            | Self::StructureVoxelReplaced { world_voxel, .. }
            | Self::VoxelEdited { world_voxel, .. }
            | Self::VoxelEditRefused { world_voxel, .. } => voxel_chunk_and_index(world_voxel).0,
            Self::ChunkLoaded { coordinate } | Self::ChunkUnloaded { coordinate } => coordinate,
        }
    }
}

impl RetiringSlot {
    pub(crate) fn is_released(&self, completed_graphics: u64, completed_coarse: u64) -> bool {
        self.release_frame_value <= completed_graphics
            && self
                .release_coarse_value
                .is_none_or(|value| value <= completed_coarse)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RetiringComputeSlot {
    pub storage_slot_index: u32,
    pub release_timeline_value: u64,
}

pub struct StreamingCursor {
    pub center: ChunkCoordinate,
    pub offsets: Vec<ChunkCoordinate>,
    pub position: usize,
    pub pending_unload: Vec<ChunkCoordinate>,
    pub center_initialized: bool,
}

pub struct WorkerGpuHandles {
    pub gpu: Arc<GpuContext>,
    pub descriptor_set: vk::DescriptorSet,
    pub worldgen_columns_pipeline: vk::Pipeline,
    pub generation_pipeline: vk::Pipeline,
    pub decorate_underground_pipeline: vk::Pipeline,
    pub generate_ores_pipeline: vk::Pipeline,
    pub has_underground_biomes: bool,
    pub has_ore_rules: bool,
    pub worldgen_probe_pipeline: vk::Pipeline,
    pub packing_pipeline: vk::Pipeline,
    pub stamp_pipeline: vk::Pipeline,
    pub export_mirror_pipeline: vk::Pipeline,
    pub lod_generate_pipeline: vk::Pipeline,
    pub coarse_stamp_pipeline: vk::Pipeline,
    pub compute_command_buffers: Vec<vk::CommandBuffer>,
    pub coarse_command_buffers: Vec<vk::CommandBuffer>,
    pub worldgen_probe_command_buffer: vk::CommandBuffer,
    pub worldgen_probe_fence: vk::Fence,
    pub worldgen_probe_globals_ptr: *mut u8,
    pub worldgen_probe_requests_ptr: *mut u8,
    pub worldgen_probe_results_ptr: *mut u8,
    pub worldgen_probe_request_address: u64,
    pub worldgen_probe_result_address: u64,
    pub generation_jobs_ptr: *mut ChunkGenerationJob,
    pub coarse_generation_jobs_ptr: *mut CoarseGenerationJob,
    pub full_stamp_jobs_ptr: *mut StampChunkJob,
    pub full_stamp_edits_ptr: *mut u32,
    pub coarse_stamp_jobs_ptr: *mut CoarseStampJob,
    pub coarse_stamp_cells_ptr: *mut u32,
    pub chunk_result_flags_ptr: *const u32,
    pub chunk_grid_ptr: *mut u32,
    pub chunk_result_flags_size: usize,
    pub mirror_export_ring_ptr: *const u16,
    pub mirror_export_ring_range: Option<vk::MappedMemoryRange<'static>>,
    pub coarse_generation_jobs_range: Option<vk::MappedMemoryRange<'static>>,
    pub edit_results_ptr: *const u32,
    pub edit_jobs_ptr: *const EditChunkJob,
    pub voxel_edits_ptr: *const u32,
    pub initial_gpu_timestamp: Option<i64>,
}

unsafe impl Send for WorkerGpuHandles {}
unsafe impl Sync for WorkerGpuHandles {}

impl WorkerGpuHandles {
    pub fn invalidate_mirror_export_ring(&self) {
        if let Some(range) = self.mirror_export_ring_range {
            let _ = unsafe { self.gpu.device.invalidate_mapped_memory_ranges(&[range]) };
        }
    }

    pub fn invalidate_coarse_generation_jobs(&self) {
        if let Some(range) = self.coarse_generation_jobs_range {
            let _ = unsafe { self.gpu.device.invalidate_mapped_memory_ranges(&[range]) };
        }
    }

    pub fn probe_worldgen_columns(&self, columns: &[[i32; 2]]) -> Vec<(u32, u32)> {
        crate::voxel_gpu::probe_worldgen_columns_raw(
            &self.gpu,
            self.descriptor_set,
            self.worldgen_probe_pipeline,
            self.worldgen_probe_command_buffer,
            self.worldgen_probe_fence,
            self.worldgen_probe_globals_ptr,
            self.worldgen_probe_requests_ptr,
            self.worldgen_probe_results_ptr,
            self.worldgen_probe_request_address,
            self.worldgen_probe_result_address,
            columns,
        )
    }
}

pub(crate) struct VoxelEngineShared {
    pub(crate) requested_camera_packed: AtomicU64,
    pub(crate) requested_frame: AtomicU64,
    pub(crate) publish_bump: AtomicU64,
    pub(crate) worker_stop_requested: AtomicBool,
    pub(crate) worker_wake_pending: AtomicBool,
    pub(crate) worker_sleeping: AtomicBool,
    pub(crate) streaming_idle: AtomicBool,
    pub(crate) wake_mutex: Mutex<()>,
    pub(crate) wake_condvar: Condvar,
    pub(crate) frame_mutex: Mutex<Option<usize>>,
    pub(crate) publish_slots: [Mutex<PublishSnapshotSlot>; PUBLISH_SNAPSHOT_SLOT_COUNT],
    pub(crate) mirror: Arc<RwLock<MirrorManager>>,
    pub(crate) fluid_bridge: Arc<crate::voxel_fluid_worker::FluidBridge>,
    pub(crate) edit: Mutex<EditManager>,
    pub(crate) multiblock: Mutex<MultiblockRegistry>,
    pub(crate) solid_table: Arc<Vec<bool>>,
    pub(crate) physics_chunk_requests: Mutex<Vec<ChunkCoordinate>>,
    pub(crate) lifecycle_events: Mutex<VecDeque<WorldLifecycleEvent>>,
    pub(crate) region_commands: Mutex<Vec<RegionCommand>>,
    pub(crate) quiet_regions: Mutex<Vec<RegionCoordinate>>,
    pub(crate) last_generate_us_bits: AtomicU64,
    pub(crate) last_pack_us_bits: AtomicU64,
    pub(crate) biome_probe_bridge: Arc<crate::biome_lookup::BiomeProbeBridge>,
    pub(crate) provenance_snapshot: Arc<RwLock<crate::block_provenance::BlockProvenanceSnapshot>>,
    pub(crate) overgrows_catalog: Arc<crate::block_provenance::OvergrowsCatalog>,
    #[cfg(debug_assertions)]
    pub(crate) debug_port: Arc<crate::debug::state::WorldDebugPort>,
}

pub(crate) struct WorkerState {
    pub(crate) config: Config,
    pub(crate) active_chunks: HashMap<ChunkCoordinate, ChunkRecord>,
    pub(crate) free_storage_slots: Vec<u32>,
    pub(crate) retiring_slots: Vec<RetiringSlot>,
    pub(crate) retiring_compute_slots: Vec<RetiringComputeSlot>,
    pub(crate) slot_generations: Vec<u32>,
    pub(crate) slot_neighbors: Vec<[u32; 6]>,
    pub(crate) last_camera_chunk: ChunkCoordinate,
    pub(crate) streaming_cursor: StreamingCursor,
    pub(crate) visible_set: Vec<VisibleSetEntry>,
    pub(crate) visible_membership: HashMap<ChunkCoordinate, usize>,
    pub(crate) visible_set_camera: ChunkCoordinate,
    pub(crate) visible_set_initialized: bool,
    pub(crate) slots_starved: bool,
    pub(crate) highest_completed_compute_value: u64,
    pub(crate) empty_chunks_active: usize,
    pub(crate) slots_saved_total: u64,
    pub(crate) last_empty_log_instant: Instant,
    pub(crate) light_grid_min: ChunkCoordinate,
    pub(crate) task_buckets: [Vec<GenerationTask>; TASK_DISTANCE_BUCKET_COUNT],
    pub(crate) pending_task_count: usize,
    pub(crate) task_bucket_center: ChunkCoordinate,
    pub(crate) task_bucket_initialized: bool,
    pub(crate) pending_export_tasks: Vec<GenerationTask>,
    pub(crate) last_batch_kind: Option<BatchKind>,
    pub(crate) pending_empty_transitions: Vec<crate::voxel_edit::SubmittedEditJobMeta>,
    pub(crate) submitted_batches: VecDeque<SubmittedBatch>,
    pub(crate) last_mirror_camera_chunk: ChunkCoordinate,
    pub(crate) last_mirror_world_revision: u64,
    pub(crate) next_publish_id: u64,
    pub(crate) last_published_request_frame: u64,
    pub(crate) published_camera_chunk: ChunkCoordinate,
    pub(crate) world_revision: u64,
    pub(crate) published_revision: u64,
    pub(crate) published_coarse_revision: u64,
    pub(crate) has_published: bool,
    pub(crate) consumed_publish_bump: u64,
    pub(crate) coarse_lod: CoarseLodManager,
    pub(crate) world_edits: WorldEditStore,
    pub(crate) block_provenance: crate::block_provenance::BlockProvenanceStore,
    pub(crate) region_gate: RegionGate,
    pub(crate) vegetation: Option<VegetationManager>,
    pub(crate) cave_life: Option<CaveLife>,
    pub(crate) hydrology: Option<WorkerHydrology>,
    pub(crate) large_areas: LargeAreaStream,
}

pub struct VoxelEngine {
    shared: Arc<VoxelEngineShared>,
    block_physics_tables: Arc<BlockPhysicsTables>,
    raycast_pending_requests: Mutex<HashSet<ChunkCoordinate>>,
    raycast_pending_count: AtomicI32,
    worker: Option<JoinHandle<()>>,
    fluid_worker: Option<crate::voxel_fluid_worker::FluidSimulationHandle>,
    job_system: Arc<JobSystem>,
    large_area_delay_ms: Arc<std::sync::atomic::AtomicU64>,
    hydrology_stream: Option<Arc<HydrologyStream>>,
    hydrology_worker: Option<HydrologyJobHandle>,
    gpu_ring_publish_id: [u64; MAX_FRAMES_IN_FLIGHT as usize],
    frames_in_flight: u32,
    region_load_radius: i32,
}

impl VoxelEngine {
    pub fn job_system(&self) -> Arc<JobSystem> {
        Arc::clone(&self.job_system)
    }

    pub fn apply_scheduler_config(&self, config: &vox_config::SimulationSchedulerConfig) {
        self.job_system
            .set_background_worker_limit(config.background_workers);
        if let Some(fluid_worker) = self.fluid_worker.as_ref() {
            fluid_worker.apply_scheduler_config(config);
        }
        if let Some(hydrology_worker) = self.hydrology_worker.as_ref() {
            hydrology_worker.apply_scheduler_config(config);
        }
        let large_area_delay_ms =
            u64::from(config.large_areas_interval_ticks.saturating_sub(1)) * 1000 / 60;
        self.large_area_delay_ms
            .store(large_area_delay_ms, Ordering::Relaxed);
    }

    pub fn fluid_bridge(&self) -> Arc<crate::voxel_fluid_worker::FluidBridge> {
        Arc::clone(&self.shared.fluid_bridge)
    }

    pub(crate) fn biome_probe_bridge(&self) -> Arc<crate::biome_lookup::BiomeProbeBridge> {
        Arc::clone(&self.shared.biome_probe_bridge)
    }

    pub fn provenance_snapshot(
        &self,
    ) -> Arc<RwLock<crate::block_provenance::BlockProvenanceSnapshot>> {
        Arc::clone(&self.shared.provenance_snapshot)
    }

    #[cfg(debug_assertions)]
    pub fn debug_port(&self) -> Arc<crate::debug::state::WorldDebugPort> {
        Arc::clone(&self.shared.debug_port)
    }

    pub fn start(
        gpu: Arc<GpuContext>,
        voxel_gpu: &VoxelGpu,
        config: &Config,
        assets: &VoxelAssets,
        has_saved_world: bool,
        job_system: Arc<JobSystem>,
    ) -> Self {
        let visible_capacity = config.visible_capacity as usize;
        let coarse_visible_capacity = config.coarse_visible_capacity as usize;
        let publish_slots = std::array::from_fn(|_| {
            Mutex::new(PublishSnapshotSlot {
                meta: WorldSnapshotMeta::default(),
                visible_entries: vec![VisibleChunk::default(); visible_capacity],
                coarse_visible_entries: vec![
                    VisibleCoarseChunk::default();
                    coarse_visible_capacity
                ],
                active_leases: AtomicI32::new(0),
            })
        });

        let block_physics_tables = Arc::new(BlockPhysicsTables::from_assets(assets));
        let solid_table = Arc::new(block_physics_tables.solid.clone());
        let mirror = Arc::new(RwLock::new(MirrorManager::new(
            config.mirror_pages,
            config.mirror_ring_slots,
        )));

        let multiblock_assets = MultiblockAssetsView::from_voxel_assets(assets);
        let mut multiblock_registry = MultiblockRegistry::new(multiblock_assets);
        let registered_wasm = multiblock_registry.register_wasm_modules(&assets.wasm_modules);
        if registered_wasm > 0 {
            info!(
                "Wasm mods registrados no MultiblockRegistry: {}",
                registered_wasm
            );
        }

        let shared = Arc::new(VoxelEngineShared {
            requested_camera_packed: AtomicU64::new(pack_chunk_coordinate([
                i16::MAX as i32,
                i16::MAX as i32,
                i16::MAX as i32,
            ])),
            requested_frame: AtomicU64::new(0),
            publish_bump: AtomicU64::new(0),
            worker_stop_requested: AtomicBool::new(false),
            worker_wake_pending: AtomicBool::new(false),
            worker_sleeping: AtomicBool::new(false),
            streaming_idle: AtomicBool::new(false),
            wake_mutex: Mutex::new(()),
            wake_condvar: Condvar::new(),
            frame_mutex: Mutex::new(None),
            publish_slots,
            mirror,
            fluid_bridge: Arc::new(crate::voxel_fluid_worker::FluidBridge::new()),
            edit: Mutex::new(EditManager::new()),
            multiblock: Mutex::new(multiblock_registry),
            solid_table,
            physics_chunk_requests: Mutex::new(Vec::new()),
            lifecycle_events: Mutex::new(VecDeque::new()),
            region_commands: Mutex::new(Vec::new()),
            quiet_regions: Mutex::new(Vec::new()),
            last_generate_us_bits: AtomicU64::new(0),
            last_pack_us_bits: AtomicU64::new(0),
            biome_probe_bridge: Arc::new(crate::biome_lookup::BiomeProbeBridge::new()),
            provenance_snapshot: Arc::new(RwLock::default()),
            overgrows_catalog: Arc::new(crate::block_provenance::OvergrowsCatalog::from_assets(
                assets,
            )),
            #[cfg(debug_assertions)]
            debug_port: Arc::new(crate::debug::state::WorldDebugPort::from_assets(assets)),
        });

        let initial_gpu_timestamp = if gpu.compute_timestamps_supported {
            gpu.sample_initial_gpu_timestamp()
        } else {
            None
        };
        let mirror_export_ring_range = voxel_gpu.mirror_export_ring.non_coherent_range(&gpu);
        let coarse_generation_jobs_range = voxel_gpu.coarse_generation_jobs.non_coherent_range(&gpu);
        let vegetation = voxel_gpu.vegetation.as_ref().map(|vegetation_gpu| {
            VegetationManager::new(
                Arc::clone(&assets.vegetation_rules),
                assets.biomes.globals.semente,
                VegetationDispatcher::new(&gpu, vegetation_gpu, voxel_gpu.descriptor_set),
                config.full_radius_unload,
                config.lod_radius_coarse_unload,
            )
        });
        let handles = WorkerGpuHandles {
            gpu: Arc::clone(&gpu),
            descriptor_set: voxel_gpu.descriptor_set,
            worldgen_columns_pipeline: voxel_gpu.worldgen_columns_pipeline,
            generation_pipeline: voxel_gpu.generation_pipeline,
            decorate_underground_pipeline: voxel_gpu.decorate_underground_pipeline,
            generate_ores_pipeline: voxel_gpu.generate_ores_pipeline,
            has_underground_biomes: voxel_gpu.underground.has_underground_biomes,
            has_ore_rules: voxel_gpu.underground.has_ore_rules,
            worldgen_probe_pipeline: voxel_gpu.worldgen_probe_pipeline,
            packing_pipeline: voxel_gpu.packing_pipeline,
            stamp_pipeline: voxel_gpu.stamp_pipeline,
            export_mirror_pipeline: voxel_gpu.export_mirror_pipeline,
            lod_generate_pipeline: voxel_gpu.lod_generate_pipeline,
            coarse_stamp_pipeline: voxel_gpu.coarse_stamp_pipeline,
            compute_command_buffers: voxel_gpu.compute_command_buffers.clone(),
            coarse_command_buffers: voxel_gpu.coarse_command_buffers.clone(),
            worldgen_probe_command_buffer: voxel_gpu.worldgen_probe_command_buffer,
            worldgen_probe_fence: voxel_gpu.worldgen_probe_fence,
            worldgen_probe_globals_ptr: voxel_gpu.worldgen_probe_globals.mapped_ptr,
            worldgen_probe_requests_ptr: voxel_gpu.worldgen_probe_requests.mapped_ptr,
            worldgen_probe_results_ptr: voxel_gpu.worldgen_probe_results.mapped_ptr,
            worldgen_probe_request_address: voxel_gpu.worldgen_probe_request_address,
            worldgen_probe_result_address: voxel_gpu.worldgen_probe_result_address,
            generation_jobs_ptr: voxel_gpu.generation_jobs.mapped_ptr as *mut ChunkGenerationJob,
            coarse_generation_jobs_ptr: voxel_gpu.coarse_generation_jobs.mapped_ptr
                as *mut CoarseGenerationJob,
            full_stamp_jobs_ptr: voxel_gpu.full_stamp_jobs.mapped_ptr as *mut StampChunkJob,
            full_stamp_edits_ptr: voxel_gpu.full_stamp_edits.mapped_ptr as *mut u32,
            coarse_stamp_jobs_ptr: voxel_gpu.coarse_stamp_jobs.mapped_ptr as *mut CoarseStampJob,
            coarse_stamp_cells_ptr: voxel_gpu.coarse_stamp_cells.mapped_ptr as *mut u32,
            chunk_result_flags_ptr: voxel_gpu.chunk_result_flags.mapped_ptr as *const u32,
            chunk_grid_ptr: voxel_gpu.chunk_grid.mapped_ptr as *mut u32,
            chunk_result_flags_size: voxel_gpu.chunk_result_flags.size as usize,
            mirror_export_ring_ptr: voxel_gpu.mirror_export_ring.mapped_ptr as *const u16,
            mirror_export_ring_range,
            coarse_generation_jobs_range,
            edit_results_ptr: voxel_gpu.edit_results.mapped_ptr as *const u32,
            edit_jobs_ptr: voxel_gpu.edit_jobs.mapped_ptr as *const EditChunkJob,
            voxel_edits_ptr: voxel_gpu.voxel_edits.mapped_ptr as *const u32,
            initial_gpu_timestamp,
        };

        let resident_slots = config.resident_slots as usize;
        let mut free_storage_slots = Vec::with_capacity(resident_slots);
        for slot_index in 0..config.resident_slots {
            free_storage_slots.push(slot_index);
        }

        let hydrology_stream = (config.fluids_enabled && assets.can_use_cpu_worldgen_parity)
            .then(|| Arc::new(HydrologyStream::new()));
        let worker_hydrology = hydrology_stream.as_ref().map(|stream| {
            let table = unsafe {
                RegionTileTable::new(
                    config.hydrology_window_side(),
                    config.hydrology_window_reach(),
                    voxel_gpu.hydrology_table_slots.mapped_ptr as *mut HydrologyTableSlot,
                    voxel_gpu.hydrology_tiles_pool.mapped_ptr,
                    HYDRO_TILE_TEXELS * size_of::<HydroTileSample>(),
                )
            };
            WorkerHydrology::new(Arc::clone(stream), table)
        });

        let area_shared = Arc::clone(&shared);
        let large_areas =
            LargeAreaStream::spawn(Arc::clone(&job_system), move || worker_wake(&area_shared));
        let large_area_delay_ms = large_areas.delay_handle();
        let biome_wake_shared = Arc::clone(&shared);
        shared
            .biome_probe_bridge
            .set_wake_callback(Box::new(move || worker_wake(&biome_wake_shared)));

        let worker_state = WorkerState {
            config: config.clone(),
            active_chunks: HashMap::new(),
            free_storage_slots,
            retiring_slots: Vec::new(),
            retiring_compute_slots: Vec::new(),
            slot_generations: vec![0; resident_slots],
            slot_neighbors: vec![[NEIGHBOR_SLOT_INVALID; 6]; resident_slots],
            last_camera_chunk: [i32::MAX, i32::MAX, i32::MAX],
            streaming_cursor: build_streaming_cursor(config.full_radius_unload as i32),
            visible_set: Vec::new(),
            visible_membership: HashMap::new(),
            visible_set_camera: [i32::MAX, i32::MAX, i32::MAX],
            visible_set_initialized: false,
            slots_starved: false,
            highest_completed_compute_value: 0,
            empty_chunks_active: 0,
            slots_saved_total: 0,
            last_empty_log_instant: Instant::now(),
            light_grid_min: [i32::MAX, i32::MAX, i32::MAX],
            task_buckets: std::array::from_fn(|_| Vec::new()),
            pending_task_count: 0,
            task_bucket_center: [0, 0, 0],
            task_bucket_initialized: false,
            pending_export_tasks: Vec::new(),
            last_batch_kind: None,
            pending_empty_transitions: Vec::new(),
            submitted_batches: VecDeque::new(),
            last_mirror_camera_chunk: [i32::MAX, i32::MAX, i32::MAX],
            last_mirror_world_revision: u64::MAX,
            next_publish_id: 1,
            last_published_request_frame: 0,
            published_camera_chunk: [i32::MAX, i32::MAX, i32::MAX],
            world_revision: 0,
            published_revision: 0,
            published_coarse_revision: 0,
            has_published: false,
            consumed_publish_bump: 0,
            coarse_lod: CoarseLodManager::new(config),
            world_edits: WorldEditStore::default(),
            block_provenance: crate::block_provenance::BlockProvenanceStore::default(),
            region_gate: RegionGate::for_saved_world(has_saved_world),
            vegetation,
            cave_life: CaveLife::from_assets(assets),
            hydrology: worker_hydrology,
            large_areas,
        };

        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("voxel_worker".to_owned())
            .spawn(move || {
                worker_thread_process(worker_shared, handles, worker_state);
            })
            .expect("falha ao iniciar thread voxel_worker");

        gpu.pipeline_cache.save(&gpu.device);
        info!(
            "Voxel engine inicializada: {} slots de chunk",
            config.resident_slots
        );

        let fluid_worker = if config.fluids_enabled {
            Some(crate::voxel_fluid_worker::start_fluid_simulation(
                Arc::clone(&shared.fluid_bridge),
                Arc::clone(&shared.mirror),
                assets.biomes.globals.sea_level.round() as i32,
                hydrology_stream.clone(),
                config.fluid_max_dense_pages as usize,
                config.fluid_active_brick_budget_per_tick,
                config.fluid_sim_hz,
                RegionGate::for_saved_world(has_saved_world),
                Arc::clone(&job_system),
            ))
        } else {
            None
        };

        let hydrology_worker = hydrology_stream.as_ref().map(|stream| {
            start_hydrology_stream(
                Arc::clone(stream),
                generated_terrain(assets, stream),
                config.hydrology_window_reach() as i32,
                Arc::clone(&job_system),
            )
        });

        let engine = Self {
            shared,
            block_physics_tables,
            raycast_pending_requests: Mutex::new(HashSet::new()),
            raycast_pending_count: AtomicI32::new(0),
            worker: Some(worker),
            fluid_worker,
            job_system,
            large_area_delay_ms,
            hydrology_stream,
            hydrology_worker,
            gpu_ring_publish_id: [0; MAX_FRAMES_IN_FLIGHT as usize],
            frames_in_flight: config.frames_in_flight,
            region_load_radius: (config.lod_radius_coarse_unload as i32)
                .max(config.full_radius_unload as i32 + STRUCTURE_REACH_CHUNKS)
                + 1,
        };
        engine.apply_scheduler_config(&config.scheduler);
        engine
    }

    pub fn capture_for_reload(&self) -> ReloadWorldCapture {
        let _zone = vox_tracy::zone_span("streaming_capture_reload");
        let voxel_receiver = self.request_world_capture();
        let fluid_receiver = self.request_fluid_capture();
        let voxels = voxel_receiver.recv_timeout(RELOAD_CAPTURE_TIMEOUT).unwrap_or_default();
        let fluids = fluid_receiver
            .and_then(|receiver| receiver.recv_timeout(RELOAD_CAPTURE_TIMEOUT).ok())
            .unwrap_or_default();
        info!(
            "Streaming reload capturado: chunks_editados={} estruturas={} fluidos={}",
            voxels.chunks.len(),
            voxels.spawned_structures.len(),
            fluids.len()
        );
        ReloadWorldCapture { voxels, fluids }
    }

    pub fn restore_from_reload(
        &self,
        captured: ReloadWorldCapture,
        loaded_regions: Vec<RegionCoordinate>,
    ) {
        let _zone = vox_tracy::zone_span("streaming_restore_reload");
        for (region, content) in captured.into_regions(loaded_regions) {
            self.restore_region(region, content.voxels, content.fluids);
        }
    }

    pub(crate) fn region_load_radius(&self) -> i32 {
        self.region_load_radius
    }

    pub(crate) fn restore_region(
        &self,
        region: RegionCoordinate,
        voxels: VoxelCapture,
        fluids: FluidCapture,
    ) {
        if self.fluid_worker.is_some() {
            self.shared.fluid_bridge.enqueue_restore_region(
                region,
                fluids,
                voxels.chunks.clone(),
                Arc::clone(&self.shared.solid_table),
            );
        }
        self.enqueue_region_command(RegionCommand::Restore {
            region,
            edits: voxels.chunks,
            player_blocks: voxels.player_blocks,
            spawned_structures: voxels.spawned_structures,
        });
    }

    pub(crate) fn close_region(&self, region: RegionCoordinate) {
        self.forget_quiet_region(region);
        self.enqueue_region_command(RegionCommand::Close { region });
    }

    pub(crate) fn reopen_region(&self, region: RegionCoordinate) {
        self.forget_quiet_region(region);
        self.enqueue_region_command(RegionCommand::Reopen { region });
    }

    pub(crate) fn take_quiet_regions(&self) -> Vec<RegionCoordinate> {
        let mut quiet_regions = self.shared.quiet_regions.lock();
        if quiet_regions.is_empty() {
            return Vec::new();
        }
        let lifecycle_events = self.shared.lifecycle_events.lock();
        let has_pending_events = |region: RegionCoordinate| {
            lifecycle_events
                .iter()
                .any(|event| region_of_chunk(event.chunk_coordinate()) == region)
        };
        quiet_regions
            .extract_if(.., |region| !has_pending_events(*region))
            .collect()
    }

    pub(crate) fn extract_region_voxels(
        &self,
        region: RegionCoordinate,
    ) -> mpsc::Receiver<VoxelCapture> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.enqueue_region_command(RegionCommand::Extract { region, reply });
        receiver
    }

    pub(crate) fn extract_region_fluids(
        &self,
        region: RegionCoordinate,
    ) -> Option<mpsc::Receiver<FluidCapture>> {
        let worker = self.fluid_worker.as_ref()?;
        Some(if worker.is_finished() {
            mpsc::channel().1
        } else {
            self.shared.fluid_bridge.request_region_extraction(region)
        })
    }

    pub(crate) fn request_world_capture(&self) -> mpsc::Receiver<VoxelCapture> {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.enqueue_region_command(RegionCommand::Capture { reply });
        receiver
    }

    pub(crate) fn request_fluid_capture(&self) -> Option<mpsc::Receiver<FluidCapture>> {
        let worker = self.fluid_worker.as_ref()?;
        Some(if worker.is_finished() {
            mpsc::channel().1
        } else {
            self.shared.fluid_bridge.request_capture()
        })
    }

    pub fn request_voxel_edit(&self, world_voxel: [i32; 3], block_id: u32) {
        self.request_voxel_edit_with_cause(
            world_voxel,
            block_id,
            vox_mod_abi::EDIT_CAUSE_UNKNOWN,
        );
    }

    pub fn request_voxel_edit_with_cause(&self, world_voxel: [i32; 3], block_id: u32, cause: u8) {
        #[cfg(debug_assertions)]
        crate::debug::journal::world_capture::record_edit_request(world_voxel, block_id, cause);
        self.shared
            .edit
            .lock()
            .enqueue_with_cause(world_voxel, block_id, cause);
        worker_wake(&self.shared);
    }

    pub(crate) fn multiblock_handle(&self) -> Arc<VoxelEngineShared> {
        Arc::clone(&self.shared)
    }

    pub fn can_spawn_growth_structure(
        &self,
        structure_id: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        replaceable_ids: &[u32],
    ) -> bool {
        let provenance = self.shared.provenance_snapshot.read();
        let mirror = self.shared.mirror.read();
        let multiblock = self.shared.multiblock.lock();
        if !multiblock.validate_structure_clearance(
            structure_id,
            anchor,
            rotation_yaw,
            &mirror,
            replaceable_ids,
        ) {
            return false;
        }
        !multiblock.overlaps_protected_voxels(structure_id, anchor, rotation_yaw, &provenance)
    }

    pub fn can_spawn_structure_with_clearance(
        &self,
        structure_id: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        replaceable_ids: &[u32],
    ) -> bool {
        let mirror = self.shared.mirror.read();
        self.shared.multiblock.lock().validate_structure_clearance(
            structure_id,
            anchor,
            rotation_yaw,
            &mirror,
            replaceable_ids,
        )
    }

    pub fn request_structure_spawn(
        &self,
        structure_id: u32,
        anchor: [i32; 3],
        rotation_yaw: u32,
        instance_seed: u32,
        cause: u8,
    ) -> crate::voxel_multiblock::MultiblockHandle {
        let (handle, immediate_edits) = self.shared.multiblock.lock().spawn(
            structure_id,
            anchor,
            rotation_yaw,
            instance_seed,
            crate::voxel_multiblock::STRUCTURE_HANDLER_INVALID,
        );
        if !immediate_edits.is_empty() {
            let mut edit_guard = self.shared.edit.lock();
            for edit in immediate_edits {
                edit_guard.enqueue_with_cause(edit.world_voxel, u32::from(edit.block_id), cause);
            }
            drop(edit_guard);
            worker_wake(&self.shared);
        }
        handle
    }

    pub fn drain_lifecycle_events(&self, destination: &mut Vec<WorldLifecycleEvent>) {
        let mut structure_events = Vec::new();
        if let Some(mut multiblock) = self.shared.multiblock.try_lock() {
            multiblock.drain_lifecycle_outbox(&mut structure_events);
        }
        let mut queue = self.shared.lifecycle_events.lock();
        destination.extend(queue.drain(..));
        destination.append(&mut structure_events);
    }

    pub fn multiblock_gameplay_update(&self) {
        if let Some(multiblock) = self.shared.multiblock.try_lock() {
            multiblock.publish_telemetry();
        }
    }

    pub fn edit_ring_write(
        &self,
        frame_index: u32,
        signal_value: u64,
        edit_jobs_ptr: *mut EditChunkJob,
        voxel_edits_ptr: *mut u32,
    ) -> EditLightingImpact {
        let mut guard = self.shared.edit.lock();
        let mut impact = guard.staged_lighting_impact(frame_index, self.frames_in_flight);
        let count = guard.write_ring(
            frame_index,
            self.frames_in_flight,
            signal_value,
            edit_jobs_ptr,
            voxel_edits_ptr,
        );
        drop(guard);
        if count == 0 {
            return EditLightingImpact::default();
        }
        worker_wake(&self.shared);
        impact.job_count = count;
        impact
    }

    pub(crate) fn mirror(&self) -> &Arc<RwLock<MirrorManager>> {
        &self.shared.mirror
    }

    pub(crate) fn request_physics_chunks(&self, coords: &[ChunkCoordinate]) {
        if coords.is_empty() {
            return;
        }
        let mut requests = self.shared.physics_chunk_requests.lock();
        for &coord in coords {
            if !requests.contains(&coord) {
                requests.push(coord);
            }
        }
    }

    pub fn is_streaming_idle(&self) -> bool {
        self.shared.streaming_idle.load(Ordering::Acquire)
    }

    pub fn edit_stats(&self) -> (u64, u64, u64, u64) {
        let guard = self.shared.edit.lock();
        (
            guard.stats_applied,
            guard.stats_noop,
            guard.stats_rejected,
            guard.stats_deferred,
        )
    }

    pub fn last_compute_times_us(&self) -> (f64, f64) {
        let generate_us = f64::from_bits(self.shared.last_generate_us_bits.load(Ordering::Relaxed));
        let pack_us = f64::from_bits(self.shared.last_pack_us_bits.load(Ordering::Relaxed));
        (generate_us, pack_us)
    }

    pub fn voxel_get(&self, world_voxel: [i32; 3]) -> Option<VoxelSample> {
        self.shared.mirror.read().voxel_get(world_voxel)
    }

    pub fn validate_surface_readback(
        &self,
    ) -> Result<crate::voxel_mirror::SurfaceReadbackReport, String> {
        self.shared
            .mirror
            .read()
            .validate_surface_chunk_readback(&self.shared.solid_table)
    }

    pub fn raycast(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> PhysicsRayHit {
        physics_raycast_with_mirror(
            &self.shared.mirror,
            &self.block_physics_tables,
            &self.raycast_pending_requests,
            &self.raycast_pending_count,
            origin,
            direction,
            max_distance,
        )
    }

    pub fn raycast_with_subvoxels<'a, F>(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        subvoxel_lookup: F,
    ) -> PhysicsRayHit
    where
        F: Fn(
            [i32; 3],
            u32,
        ) -> Option<(
            &'a crate::subvoxel_grid::SubvoxelSlotGpu,
            u8,
            crate::voxel_types::SubvoxelCollisionMode,
        )>,
    {
        crate::physics::physics_raycast_with_mirror_and_subvoxels(
            &self.shared.mirror,
            &self.block_physics_tables,
            &self.raycast_pending_requests,
            &self.raycast_pending_count,
            origin,
            direction,
            max_distance,
            subvoxel_lookup,
        )
    }

    pub fn pump_physics_chunk_requests(&self) {
        if self.raycast_pending_count.load(Ordering::Acquire) > 0 {
            let mut pending = self.raycast_pending_requests.lock();
            if !pending.is_empty() {
                let mut requests = self.shared.physics_chunk_requests.lock();
                for coord in pending.drain() {
                    if !requests.contains(&coord) {
                        requests.push(coord);
                    }
                }
                self.raycast_pending_count.store(0, Ordering::Release);
                worker_wake(&self.shared);
            }
        }
    }

    pub fn request_frame(&self, frame_value: u64, camera_chunk: ChunkCoordinate) {
        let packed_camera = pack_chunk_coordinate(camera_chunk);
        let previous_camera = self
            .shared
            .requested_camera_packed
            .swap(packed_camera, Ordering::AcqRel);
        self.shared
            .requested_frame
            .store(frame_value + 1, Ordering::Release);
        if previous_camera != packed_camera {
            if let Some(stream) = &self.hydrology_stream {
                stream.follow_camera(camera_chunk);
            }
            worker_wake(&self.shared);
        }
    }

    pub fn consume_snapshot(
        &mut self,
        frame_value: u64,
        frame_index: u32,
        camera_chunk: ChunkCoordinate,
        visible_chunks_ptr: *mut VisibleChunk,
        visible_capacity: u32,
        coarse_visible_chunks_ptr: *mut VisibleCoarseChunk,
        coarse_visible_capacity: u32,
    ) -> WorldSnapshotMeta {
        let slot_index = {
            let _zone = vox_tracy::zone_span("wait_published_lock");
            let latest_guard = self.shared.frame_mutex.lock();
            let chosen = *latest_guard;
            if let Some(index) = chosen {
                let slot_guard = self.shared.publish_slots[index].lock();
                slot_guard.active_leases.fetch_add(1, Ordering::AcqRel);
            }
            chosen
        };

        let Some(index) = slot_index else {
            return WorldSnapshotMeta::default();
        };

        {
            let slot_guard = self.shared.publish_slots[index].lock();
            let meta = slot_guard.meta;
            if meta.camera_chunk != camera_chunk || frame_value > meta.published_frame + 2 {
                self.shared.publish_bump.fetch_add(1, Ordering::AcqRel);
                worker_wake(&self.shared);
            }

            let ring_slot = (frame_index % self.frames_in_flight) as usize;
            if self.gpu_ring_publish_id[ring_slot] != meta.publish_id {
                let _copy_zone = vox_tracy::zone_span("copy_published_ring");
                let count = (meta.visible_count as usize).min(visible_capacity as usize);
                if count > 0 {
                    let destination_offset = ring_slot * (visible_capacity as usize);
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            slot_guard.visible_entries.as_ptr(),
                            visible_chunks_ptr.add(destination_offset),
                            count,
                        );
                    }
                }
                let coarse_count =
                    (meta.coarse_visible_count as usize).min(coarse_visible_capacity as usize);
                if coarse_count > 0 {
                    let coarse_destination_offset = ring_slot * (coarse_visible_capacity as usize);
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            slot_guard.coarse_visible_entries.as_ptr(),
                            coarse_visible_chunks_ptr.add(coarse_destination_offset),
                            coarse_count,
                        );
                    }
                }
                self.gpu_ring_publish_id[ring_slot] = meta.publish_id;
            }
            slot_guard.active_leases.fetch_sub(1, Ordering::AcqRel);
            meta
        }
    }

    pub fn stop_workers(&mut self) {
        if let Some(stream) = &self.hydrology_stream {
            stream.request_stop();
        }
        if let Some(handle) = self.fluid_worker.take() {
            handle.stop_and_wait();
        }
        if let Some(handle) = self.worker.take() {
            self.shared
                .worker_stop_requested
                .store(true, Ordering::Release);
            worker_wake(&self.shared);
            let _guard = self.shared.wake_mutex.lock();
            self.shared.wake_condvar.notify_all();
            drop(_guard);
            let _ = handle.join();
        }
        if let Some(handle) = self.hydrology_worker.take() {
            handle.stop_and_wait();
        }
    }

    fn forget_quiet_region(&self, region: RegionCoordinate) {
        self.shared
            .quiet_regions
            .lock()
            .retain(|&quiet| quiet != region);
    }

    fn enqueue_region_command(&self, command: RegionCommand) {
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
        {
            self.shared.region_commands.lock().push(command);
            worker_wake(&self.shared);
        }
    }
}

impl Drop for VoxelEngine {
    fn drop(&mut self) {
        self.stop_workers();
    }
}

pub fn calculate_squared_distance(a: ChunkCoordinate, b: ChunkCoordinate) -> i64 {
    let delta_x = a[0] as i64 - b[0] as i64;
    let delta_y = a[1] as i64 - b[1] as i64;
    let delta_z = a[2] as i64 - b[2] as i64;
    delta_x * delta_x + delta_y * delta_y + delta_z * delta_z
}

pub fn floor_div_i32(value: i32, divisor: i32) -> i32 {
    let mut quotient = value / divisor;
    if value % divisor != 0 && (value < 0) != (divisor < 0) {
        quotient -= 1;
    }
    quotient
}

pub fn chunk_coordinate_from_world(position: [f32; 3]) -> ChunkCoordinate {
    [
        floor_div_i32(position[0].floor() as i32, CHUNK_SIZE),
        floor_div_i32(position[1].floor() as i32, CHUNK_SIZE),
        floor_div_i32(position[2].floor() as i32, CHUNK_SIZE),
    ]
}

// bits 0..15 = x (i16) | bits 16..31 = y (i16) | bits 32..47 = z (i16)
pub fn pack_chunk_coordinate(coordinate: ChunkCoordinate) -> u64 {
    (coordinate[0] as i16 as u16 as u64)
        | ((coordinate[1] as i16 as u16 as u64) << 16)
        | ((coordinate[2] as i16 as u16 as u64) << 32)
}

// bits 0..15 = x (i16) | bits 16..31 = y (i16) | bits 32..47 = z (i16)
pub fn unpack_chunk_coordinate(packed: u64) -> ChunkCoordinate {
    [
        (packed as u16 as i16) as i32,
        ((packed >> 16) as u16 as i16) as i32,
        ((packed >> 32) as u16 as i16) as i32,
    ]
}

pub(crate) fn worker_wake(shared: &VoxelEngineShared) {
    shared.worker_wake_pending.store(true, Ordering::Release);
    if shared.worker_sleeping.load(Ordering::Acquire) {
        let _guard = shared.wake_mutex.lock();
        shared.wake_condvar.notify_one();
    }
}

pub(crate) fn task_bucket_index(coordinate: ChunkCoordinate, center: ChunkCoordinate) -> usize {
    let distance_squared = calculate_squared_distance(coordinate, center);
    let bucket = (distance_squared >> TASK_DISTANCE_BUCKET_SHIFT) as usize;
    bucket.min(TASK_DISTANCE_BUCKET_COUNT - 1)
}

pub(crate) fn task_matches(
    task: &GenerationTask,
    coordinate: ChunkCoordinate,
    record: &ChunkRecord,
) -> bool {
    task.coordinate == coordinate
        && task.storage_slot_index == record.storage_slot_index
        && task.generation == record.generation
}

pub(crate) fn full_link_slot_neighbors(
    state: &mut WorkerState,
    coordinate: ChunkCoordinate,
    slot_index: u32,
) {
    state.slot_neighbors[slot_index as usize] = [NEIGHBOR_SLOT_INVALID; 6];
    for (direction, offset) in NEIGHBOR_OFFSETS.iter().enumerate() {
        let neighbor_coordinate = [
            coordinate[0] + offset[0],
            coordinate[1] + offset[1],
            coordinate[2] + offset[2],
        ];
        if let Some(&neighbor_record) = state.active_chunks.get(&neighbor_coordinate)
            && (neighbor_record.state == ChunkState::Cached
                || neighbor_record.state == ChunkState::Renderable)
        {
            state.slot_neighbors[slot_index as usize][direction] =
                neighbor_record.storage_slot_index;
            state.slot_neighbors[neighbor_record.storage_slot_index as usize]
                [OPPOSITE_NEIGHBOR_INDEX[direction]] = slot_index;
        }
    }
}

pub(crate) fn full_unlink_slot_neighbors(
    state: &mut WorkerState,
    coordinate: ChunkCoordinate,
    slot_index: u32,
) {
    for (direction, offset) in NEIGHBOR_OFFSETS.iter().enumerate() {
        let neighbor_coordinate = [
            coordinate[0] + offset[0],
            coordinate[1] + offset[1],
            coordinate[2] + offset[2],
        ];
        if let Some(&neighbor_record) = state.active_chunks.get(&neighbor_coordinate)
            && (neighbor_record.state == ChunkState::Cached
                || neighbor_record.state == ChunkState::Renderable)
        {
            let opposite_direction = OPPOSITE_NEIGHBOR_INDEX[direction];
            if state.slot_neighbors[neighbor_record.storage_slot_index as usize][opposite_direction]
                == slot_index
            {
                state.slot_neighbors[neighbor_record.storage_slot_index as usize]
                    [opposite_direction] = NEIGHBOR_SLOT_INVALID;
            }
        }
    }
    state.slot_neighbors[slot_index as usize] = [NEIGHBOR_SLOT_INVALID; 6];
}

fn generated_terrain(assets: &VoxelAssets, stream: &Arc<HydrologyStream>) -> GeneratedTerrain {
    let biomes = assets.biomes.clone();
    let compiled_noise_graphs = assets.compiled_noise_graphs.clone();
    let stream = Arc::clone(stream);
    let sea_level = biomes.globals.sea_level.round() as i32;
    GeneratedTerrain {
        sea_level,
        sample_height: Box::new(move |world_x, world_z| {
            if stream.is_stopping() {
                return sea_level;
            }
            let (height, _, _) = worldgen_column_topographic_cpu(
                biomes.globals,
                &biomes.biomes,
                &biomes.layers,
                &compiled_noise_graphs,
                world_x,
                world_z,
            );
            height as i32
        }),
    }
}

pub(crate) fn light_grid_publish(
    light_grid_min: ChunkCoordinate,
    chunk_grid_ptr: *mut u32,
    coordinate: ChunkCoordinate,
    storage_slot_index: u32,
) {
    if light_grid_min[0] == i32::MAX {
        return;
    }
    let local_x = coordinate[0] - light_grid_min[0];
    let local_y = coordinate[1] - light_grid_min[1];
    let local_z = coordinate[2] - light_grid_min[2];
    if !(0..LIGHT_GRID_DIM_X).contains(&local_x)
        || !(0..LIGHT_GRID_DIM_Y).contains(&local_y)
        || !(0..LIGHT_GRID_DIM_Z).contains(&local_z)
    {
        return;
    }
    let cell_index = (local_x as usize)
        + (local_z as usize) * (LIGHT_GRID_DIM_X as usize)
        + (local_y as usize) * (LIGHT_GRID_DIM_X as usize) * (LIGHT_GRID_DIM_Z as usize);
    if cell_index < LIGHT_GRID_CELL_COUNT {
        unsafe {
            *chunk_grid_ptr.add(cell_index) = storage_slot_index;
        }
    }
}

pub(crate) fn light_grid_recenter(
    state: &mut WorkerState,
    chunk_grid_ptr: *mut u32,
    camera_chunk: ChunkCoordinate,
) {
    let desired_min = [
        camera_chunk[0] - LIGHT_GRID_DIM_X / 2,
        camera_chunk[1] - LIGHT_GRID_DIM_Y / 2,
        camera_chunk[2] - LIGHT_GRID_DIM_Z / 2,
    ];
    if state.light_grid_min == desired_min {
        return;
    }
    state.light_grid_min = desired_min;
    unsafe {
        let grid_slice = std::slice::from_raw_parts_mut(chunk_grid_ptr, LIGHT_GRID_CELL_COUNT);
        grid_slice.fill(NEIGHBOR_SLOT_INVALID);
    }
    for (&coordinate, &record) in &state.active_chunks {
        if record.state == ChunkState::Cached || record.state == ChunkState::Renderable {
            light_grid_publish(
                state.light_grid_min,
                chunk_grid_ptr,
                coordinate,
                record.storage_slot_index,
            );
        }
    }
}

pub(crate) fn build_streaming_cursor(radius: i32) -> StreamingCursor {
    let mut offsets = Vec::new();
    for x in -radius..=radius {
        for y in -radius..=radius {
            for z in -radius..=radius {
                offsets.push([x, y, z]);
            }
        }
    }
    offsets.sort_by(|left, right| {
        let distance_left = calculate_squared_distance([0, 0, 0], *left);
        let distance_right = calculate_squared_distance([0, 0, 0], *right);
        distance_left
            .cmp(&distance_right)
            .then_with(|| left[0].cmp(&right[0]))
            .then_with(|| left[1].cmp(&right[1]))
            .then_with(|| left[2].cmp(&right[2]))
    });
    StreamingCursor {
        center: [0, 0, 0],
        offsets,
        position: 0,
        pending_unload: Vec::new(),
        center_initialized: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_multiblock::SpawnedStructure;

    #[test]
    fn test_chunk_coordinate_pack_and_floor_div() {
        let samples = [[0, 0, 0], [12, -3, 45], [-128, -1, -512], [1024, 64, -2048]];
        for coordinate in samples {
            assert_eq!(
                unpack_chunk_coordinate(pack_chunk_coordinate(coordinate)),
                coordinate
            );
        }
        assert_eq!(floor_div_i32(-1, 32), -1);
        assert_eq!(floor_div_i32(-32, 32), -1);
        assert_eq!(floor_div_i32(-33, 32), -2);
        assert_eq!(chunk_coordinate_from_world([-0.1, 31.9, 32.0]), [-1, 0, 1]);
        assert_eq!(task_bucket_index([0, 0, 0], [0, 0, 0]), 0);
        assert_eq!(
            task_bucket_index([1000, 0, 0], [0, 0, 0]),
            TASK_DISTANCE_BUCKET_COUNT - 1
        );
    }

    #[test]
    fn reload_capture_is_split_by_region_and_keeps_empty_loaded_regions() {
        let structure = SpawnedStructure {
            definition_index: 2,
            anchor: [-1, 0, 0],
            rotation_yaw: 0,
            instance_seed: 9,
        };
        let far_chunk = [40, 0, 0];
        let capture = ReloadWorldCapture {
            voxels: VoxelCapture {
                chunks: HashMap::from([(far_chunk, Arc::default()), ([0, 0, 0], Arc::default())]),
                player_blocks: HashMap::new(),
                spawned_structures: vec![structure],
            },
            fluids: FluidCapture::from([(far_chunk, Vec::new())]),
        };
        let loaded_region = [7, 7, 7];
        let regions = capture.into_regions(vec![loaded_region]);
        assert_eq!(regions.len(), 4);
        let far_content = &regions[&region_of_chunk(far_chunk)];
        assert!(far_content.voxels.chunks.contains_key(&far_chunk));
        assert!(far_content.fluids.contains_key(&far_chunk));
        assert_eq!(regions[&[0, 0, 0]].voxels.chunks.len(), 1);
        assert_eq!(regions[&[-1, 0, 0]].voxels.spawned_structures.len(), 1);
        assert!(regions[&loaded_region].voxels.chunks.is_empty());
    }
}
