use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use ash::vk;
use tracing::{info, warn};

use crate::config::Config;
use crate::voxel_engine::{
    ChunkRecord, ChunkState, OPPOSITE_NEIGHBOR_INDEX, StreamingCursor, VoxelEngineShared,
    WorkerGpuHandles, build_streaming_cursor, calculate_squared_distance,
};
use crate::voxel_hydrology_window::chunk_reads_region;
use crate::voxel_multiblock::{StructureCell, prepare_large_areas};
use crate::voxel_types::{
    CHUNK_FLAG_EMPTY, CHUNK_SIZE, COARSE_BATCHES_IN_FLIGHT, COARSE_CHUNKS_PER_BATCH,
    COARSE_EDIT_MASK_WORD_BASE, COARSE_EDIT_MASK_WORDS_PER_JOB, COARSE_SOURCE_EDITED_WORLDGEN,
    COARSE_SOURCE_EMPTY_SLOT, ChunkCoordinate, CoarseGenerationJob, NEIGHBOR_OFFSETS,
    NEIGHBOR_SLOT_INVALID, VisibleCoarseChunk, VoxelPushConstants,
};
use crate::voxel_vegetation::{VegetationManager, VegetationStructure};
use crate::world_edits::{ChunkEdits, WorldEditStore};

const COARSE_STREAM_SLICE_BUDGET_MS: f64 = 2.0;
const COARSE_STREAM_TICK_INTERVAL: usize = 64;
const COARSE_TASK_BUCKET_COUNT: usize = 64;
const COARSE_TASK_BUCKET_SHIFT: u32 = 4;
const COARSE_SURFACE_BAND_Y: i32 = 2;
const SLOT_INDEX_INVALID: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoarseChunkState {
    Generating,
    Cached,
    Empty,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CoarseChunkRecord {
    pub(crate) state: CoarseChunkState,
    pub(crate) storage_slot_index: u32,
    pub(crate) generation: u32,
    pub(crate) revision: u32,
    pub(crate) regenerating: bool,
    pub(crate) dirty_pending: bool,
    pub(crate) pending_slot: u32,
    pub(crate) pending_generation: u32,
}

#[derive(Clone, Copy, Debug)]
struct CoarseTask {
    coordinate: ChunkCoordinate,
    storage_slot_index: u32,
    generation: u32,
    revision: u32,
    source_full_slot: u32,
}

struct CoarseSubmittedBatch {
    compute_timeline_value: u64,
    batch_ring_index: usize,
    tasks: Vec<CoarseTask>,
}

#[derive(Clone, Copy, Debug)]
struct CoarseRetiringSlot {
    storage_slot_index: u32,
    release_timeline_value: u64,
}

#[derive(Clone, Copy, Debug)]
struct CoarseRetiringGraphicsSlot {
    storage_slot_index: u32,
    release_frame_value: u64,
}

#[derive(Clone, Copy, Debug)]
struct CoarseTransition {
    start_ms: u32,
    to_coarse: bool,
}

#[derive(Clone, Copy)]
struct CoarseCachedEntry {
    coordinate: ChunkCoordinate,
    storage_slot_index: u32,
}

pub(crate) struct CoarseLodManager {
    config: Config,
    records: HashMap<ChunkCoordinate, CoarseChunkRecord>,
    free_slots: Vec<u32>,
    slot_generations: Vec<u32>,
    slot_neighbors: Vec<[u32; 6]>,
    retiring_compute_slots: Vec<CoarseRetiringSlot>,
    retiring_graphics_slots: Vec<CoarseRetiringGraphicsSlot>,
    cursor: StreamingCursor,
    task_buckets: [Vec<CoarseTask>; COARSE_TASK_BUCKET_COUNT],
    task_bucket_heads: [usize; COARSE_TASK_BUCKET_COUNT],
    task_bucket_center: ChunkCoordinate,
    task_bucket_initialized: bool,
    pending_task_count: usize,
    priority_tasks: Vec<CoarseTask>,
    priority_task_head: usize,
    submitted_batches: VecDeque<CoarseSubmittedBatch>,
    submitted_batch_count: u64,
    pub(crate) highest_completed_value: u64,
    pub(crate) world_revision: u64,
    stale_count: u64,
    empty_chunks_active: usize,
    slots_saved_total: u64,
    slots_starved: bool,
    level_sticky: HashMap<ChunkCoordinate, u8>,
    last_drawn: HashMap<ChunkCoordinate, u8>,
    transitions: HashMap<ChunkCoordinate, CoarseTransition>,
    init_instant: Instant,
    last_now_ms: u32,
    last_camera: ChunkCoordinate,
    last_camera_initialized: bool,
    cached_entries: Vec<CoarseCachedEntry>,
    cached_index: HashMap<ChunkCoordinate, usize>,
    visible_cache: Vec<VisibleCoarseChunk>,
    visible_cache_coordinates: Vec<ChunkCoordinate>,
    visible_cache_index: HashMap<ChunkCoordinate, usize>,
    visible_cache_dirty: HashSet<ChunkCoordinate>,
    border_faces_dirty: HashSet<ChunkCoordinate>,
    visible_cache_camera: ChunkCoordinate,
    visible_cache_initialized: bool,
    full_chunks_changed: bool,
    dirty_retry: Vec<ChunkCoordinate>,
    last_log_instant: Instant,
    logged_first_activity: bool,
    last_published_count: u32,
}

impl CoarseLodManager {
    pub(crate) fn new(config: &Config) -> Self {
        let resident_slots = config.coarse_resident_slots as usize;
        let mut free_slots = Vec::with_capacity(resident_slots);
        for slot_index in 0..config.coarse_resident_slots {
            free_slots.push(slot_index);
        }
        let now = Instant::now();
        Self {
            config: config.clone(),
            records: HashMap::new(),
            free_slots,
            slot_generations: vec![0; resident_slots],
            slot_neighbors: vec![[NEIGHBOR_SLOT_INVALID; 6]; resident_slots],
            retiring_compute_slots: Vec::new(),
            retiring_graphics_slots: Vec::new(),
            cursor: build_streaming_cursor(config.lod_radius_coarse_unload as i32),
            task_buckets: std::array::from_fn(|_| Vec::new()),
            task_bucket_heads: [0; COARSE_TASK_BUCKET_COUNT],
            task_bucket_center: [0, 0, 0],
            task_bucket_initialized: false,
            pending_task_count: 0,
            priority_tasks: Vec::new(),
            priority_task_head: 0,
            submitted_batches: VecDeque::new(),
            submitted_batch_count: 0,
            highest_completed_value: 0,
            world_revision: 0,
            stale_count: 0,
            empty_chunks_active: 0,
            slots_saved_total: 0,
            slots_starved: false,
            level_sticky: HashMap::new(),
            last_drawn: HashMap::new(),
            transitions: HashMap::new(),
            init_instant: now,
            last_now_ms: 0,
            last_camera: [0, 0, 0],
            last_camera_initialized: false,
            cached_entries: Vec::new(),
            cached_index: HashMap::new(),
            visible_cache: Vec::new(),
            visible_cache_coordinates: Vec::new(),
            visible_cache_index: HashMap::new(),
            visible_cache_dirty: HashSet::new(),
            border_faces_dirty: HashSet::new(),
            visible_cache_camera: [0, 0, 0],
            visible_cache_initialized: false,
            full_chunks_changed: false,
            dirty_retry: Vec::new(),
            last_log_instant: now,
            logged_first_activity: false,
            last_published_count: 0,
        }
    }

    pub(crate) fn update(
        &mut self,
        shared: &VoxelEngineShared,
        handles: &WorkerGpuHandles,
        active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
        requested_frame: u64,
        camera_chunk: ChunkCoordinate,
        world_edits: &WorldEditStore,
        vegetation: Option<&mut VegetationManager>,
        is_terrain_ready: impl FnMut(ChunkCoordinate) -> bool,
    ) {
        let _zone = vox_tracy::zone_span("coarse_lod_update");
        self.process_completions(handles);
        self.drain_dirty_retry();
        self.streaming_advance(handles, requested_frame, camera_chunk, is_terrain_ready);
        self.claim_and_submit(
            shared,
            handles,
            active_chunks,
            camera_chunk,
            world_edits,
            vegetation,
        );
        self.update_transitions(active_chunks, camera_chunk);
        self.full_chunks_changed = false;
        self.report();
    }

    fn is_always_coarse(&self, coordinate: ChunkCoordinate, distance_squared: i64) -> bool {
        let sticky_limit = (self.config.full_radius_vision as i64) + 2;
        distance_squared > sticky_limit * sticky_limit
            && !self.transitions.contains_key(&coordinate)
    }

    fn is_coarse_level(&mut self, coordinate: ChunkCoordinate, distance_squared: i64) -> bool {
        let sticky_limit = (self.config.full_radius_vision as i64) + 2;
        if distance_squared > sticky_limit * sticky_limit {
            return true;
        }
        let hysteresis = (self.config.lod_hysteresis_half_chunks as f64) * 0.5;
        let full = self.config.lod_radius_full as f64;
        let low_squared = (full - hysteresis).max(0.0).powi(2);
        let high_squared = (full + hysteresis).powi(2);
        let distance = distance_squared as f64;

        if distance <= low_squared {
            self.level_sticky.remove(&coordinate);
            return false;
        }
        if distance > high_squared {
            if self.level_sticky.contains_key(&coordinate) {
                self.level_sticky.insert(coordinate, 1);
            } else if self.last_drawn.get(&coordinate).copied() == Some(0) {
                self.level_sticky.insert(coordinate, 1);
            }
            return true;
        }
        if let Some(&level) = self.level_sticky.get(&coordinate) {
            return level == 1;
        }
        let is_coarse = distance > full * full;
        self.level_sticky
            .insert(coordinate, if is_coarse { 1 } else { 0 });
        is_coarse
    }

    fn ready(&self, coordinate: ChunkCoordinate) -> bool {
        self.records.get(&coordinate).is_some_and(|record| {
            matches!(
                record.state,
                CoarseChunkState::Cached | CoarseChunkState::Empty
            ) && !record.regenerating
        })
    }

    pub(crate) fn mark_dirty(&mut self, coordinate: ChunkCoordinate) {
        let Some(record) = self.records.get_mut(&coordinate) else {
            return;
        };
        record.revision = record.revision.wrapping_add(1);
        let should_push = !record.dirty_pending;
        if should_push {
            record.dirty_pending = true;
        }
        self.cancel_transition(coordinate);
        if should_push {
            self.dirty_retry.push(coordinate);
        }
    }

    pub(crate) fn full_chunk_changed(&mut self, coordinate: ChunkCoordinate) {
        if self.records.contains_key(&coordinate) {
            self.full_chunks_changed = true;
            self.visible_mark_dirty(coordinate);
        }
    }

    pub(crate) fn invalidate_visible_cache(&mut self) {
        self.visible_cache_initialized = false;
    }

    pub(crate) fn has_active_transitions(&self) -> bool {
        !self.transitions.is_empty()
    }

    pub(crate) fn full_slot_release_value(&self, slot: u32) -> Option<u64> {
        self.submitted_batches
            .iter()
            .rev()
            .find(|batch| batch.tasks.iter().any(|task| task.source_full_slot == slot))
            .map(|batch| batch.compute_timeline_value)
    }

    pub(crate) fn full_draw_transition(
        &mut self,
        coordinate: ChunkCoordinate,
        distance_squared: i64,
    ) -> Option<(u32, u32)> {
        self.full_transition(coordinate).or_else(|| {
            let is_drawn_as_coarse =
                self.is_coarse_level(coordinate, distance_squared) && self.ready(coordinate);
            (!is_drawn_as_coarse).then_some((0, 0))
        })
    }

    fn full_transition(&self, coordinate: ChunkCoordinate) -> Option<(u32, u32)> {
        let transition = self.transitions.get(&coordinate)?;
        let mode = if transition.to_coarse { 1 } else { 2 };
        Some((mode, self.transition_weight(*transition)))
    }

    fn coarse_transition(&self, coordinate: ChunkCoordinate) -> Option<(u32, u32)> {
        let transition = self.transitions.get(&coordinate)?;
        let mode = if transition.to_coarse { 2 } else { 1 };
        Some((mode, self.transition_weight(*transition)))
    }

    pub(crate) fn publish_visible(
        &mut self,
        destination: &mut [VisibleCoarseChunk],
        active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
        camera_chunk: ChunkCoordinate,
    ) -> u32 {
        let _zone = vox_tracy::zone_span("lod_publish");
        let coarse_radius_squared =
            (self.config.lod_radius_coarse as i64) * (self.config.lod_radius_coarse as i64);

        if !self.visible_cache_initialized || self.visible_cache_camera != camera_chunk {
            self.visible_cache.clear();
            self.visible_cache_coordinates.clear();
            self.visible_cache_index.clear();
            self.visible_cache_dirty.clear();
            self.border_faces_dirty.clear();
            self.visible_cache_initialized = false;

            for cached in self.cached_entries.clone() {
                let coordinate = cached.coordinate;
                let distance_squared = calculate_squared_distance(camera_chunk, coordinate);
                if distance_squared > coarse_radius_squared {
                    continue;
                }
                if self.is_always_coarse(coordinate, distance_squared) {
                    self.visible_append(coordinate, cached.storage_slot_index, 0, 0);
                    continue;
                }
                self.visible_sync_entry(
                    coordinate,
                    active_chunks,
                    camera_chunk,
                    coarse_radius_squared,
                );
            }
            for index in 0..self.visible_cache.len() {
                self.expose_faces_toward_full_chunks(index, camera_chunk);
            }
            self.visible_cache_camera = camera_chunk;
            self.visible_cache_initialized = true;
        } else {
            let dirty_coordinates: Vec<ChunkCoordinate> =
                self.visible_cache_dirty.drain().collect();
            for coordinate in dirty_coordinates {
                if !self.transitions.contains_key(&coordinate) {
                    self.visible_sync_entry(
                        coordinate,
                        active_chunks,
                        camera_chunk,
                        coarse_radius_squared,
                    );
                }
            }
            let transition_coordinates: Vec<ChunkCoordinate> =
                self.transitions.keys().copied().collect();
            for coordinate in transition_coordinates {
                self.visible_sync_entry(
                    coordinate,
                    active_chunks,
                    camera_chunk,
                    coarse_radius_squared,
                );
            }
            let border_coordinates: Vec<ChunkCoordinate> =
                self.border_faces_dirty.drain().collect();
            for coordinate in border_coordinates {
                if let Some(&index) = self.visible_cache_index.get(&coordinate) {
                    self.expose_faces_toward_full_chunks(index, camera_chunk);
                }
            }
        }

        let count = self.visible_cache.len().min(destination.len());
        if count > 0 {
            destination[..count].copy_from_slice(&self.visible_cache[..count]);
        }
        self.last_published_count = count as u32;
        count as u32
    }

    pub(crate) fn has_work(&self, camera_chunk: ChunkCoordinate) -> bool {
        let cursor_active = !self.cursor.pending_unload.is_empty()
            || !self.cursor.center_initialized
            || self.cursor.center != camera_chunk
            || (self.cursor.position < self.cursor.offsets.len() && !self.free_slots.is_empty())
            || (self.slots_starved && !self.free_slots.is_empty());
        if cursor_active {
            return true;
        }
        if self.submitted_batches.len() >= COARSE_BATCHES_IN_FLIGHT {
            return false;
        }
        let has_pending_tasks =
            self.priority_task_head < self.priority_tasks.len() || self.pending_task_count > 0;
        (!self.dirty_retry.is_empty() && !self.free_slots.is_empty()) || has_pending_tasks
    }

    pub(crate) fn has_ready_completions(&self, handles: &WorkerGpuHandles) -> bool {
        if !self.submitted_batches.is_empty() || !self.retiring_compute_slots.is_empty() {
            let completed_coarse = unsafe {
                handles
                    .gpu
                    .device
                    .get_semaphore_counter_value(handles.gpu.coarse_timeline)
                    .unwrap_or(0)
            };
            if self
                .submitted_batches
                .front()
                .is_some_and(|front| front.compute_timeline_value <= completed_coarse)
            {
                return true;
            }
            if self
                .retiring_compute_slots
                .iter()
                .any(|slot| slot.release_timeline_value <= completed_coarse)
            {
                return true;
            }
        }
        if !self.retiring_graphics_slots.is_empty() {
            let completed_graphics = unsafe {
                handles
                    .gpu
                    .device
                    .get_semaphore_counter_value(handles.gpu.graphics_timeline)
                    .unwrap_or(0)
            };
            if self
                .retiring_graphics_slots
                .iter()
                .any(|slot| slot.release_frame_value <= completed_graphics)
            {
                return true;
            }
        }
        false
    }

    pub(crate) fn should_update(
        &self,
        handles: &WorkerGpuHandles,
        camera_chunk: ChunkCoordinate,
    ) -> bool {
        self.full_chunks_changed
            || self.has_work(camera_chunk)
            || self.has_ready_completions(handles)
            || self.has_active_transitions()
    }

    pub(crate) fn restart_streaming(&mut self) {
        self.cursor.position = 0;
    }

    pub(crate) fn is_streamed_around(&self, camera_chunk: ChunkCoordinate) -> bool {
        self.cursor.center == camera_chunk && self.cursor.pending_unload.is_empty()
    }

    pub(crate) fn has_records_in(&self, is_inside: impl Fn(ChunkCoordinate) -> bool) -> bool {
        self.records.keys().any(|&coordinate| is_inside(coordinate))
    }

    pub(crate) fn reads_region(&self, region: [i32; 2]) -> bool {
        self.submitted_batches
            .iter()
            .flat_map(|batch| &batch.tasks)
            .any(|task| chunk_reads_region(task.coordinate, region))
    }

    pub(crate) fn has_in_flight_batches(&self) -> bool {
        !self.submitted_batches.is_empty()
            || !self.retiring_compute_slots.is_empty()
            || !self.retiring_graphics_slots.is_empty()
    }

    pub(crate) fn wait_all_in_flight(&self, handles: &WorkerGpuHandles) {
        if self.submitted_batch_count == 0 {
            return;
        }
        let semaphores = [handles.gpu.coarse_timeline];
        let values = [self.submitted_batch_count];
        let wait_info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let _ = unsafe { handles.gpu.device.wait_semaphores(&wait_info, u64::MAX) };
    }

    fn process_completions(&mut self, handles: &WorkerGpuHandles) {
        if !self.submitted_batches.is_empty() || !self.retiring_compute_slots.is_empty() {
            let completed = unsafe {
                handles
                    .gpu
                    .device
                    .get_semaphore_counter_value(handles.gpu.coarse_timeline)
                    .unwrap_or(0)
            };
            if !self.submitted_batches.is_empty() {
                handles.invalidate_coarse_generation_jobs();
            }
            while self
                .submitted_batches
                .front()
                .is_some_and(|front| front.compute_timeline_value <= completed)
            {
                let Some(batch) = self.submitted_batches.pop_front() else {
                    break;
                };
                for (task_index, task) in batch.tasks.iter().enumerate() {
                    let result_flags = unsafe {
                        (*handles
                            .coarse_generation_jobs_ptr
                            .add(batch.batch_ring_index * COARSE_CHUNKS_PER_BATCH + task_index))
                        .reserved
                    };
                    let is_empty = (result_flags & CHUNK_FLAG_EMPTY) != 0;
                    if let Some(mut record) = self.records.get(&task.coordinate).copied() {
                        if record.regenerating
                            && record.pending_slot == task.storage_slot_index
                            && record.pending_generation == task.generation
                        {
                            let old_slot = record.storage_slot_index;
                            if is_empty {
                                if old_slot != SLOT_INDEX_INVALID {
                                    self.unlink_slot_neighbors(task.coordinate, old_slot);
                                    self.cached_remove(task.coordinate);
                                    self.visible_mark_dirty_with_neighbors(task.coordinate);
                                    let completed_graphics = unsafe {
                                        handles
                                            .gpu
                                            .device
                                            .get_semaphore_counter_value(
                                                handles.gpu.graphics_timeline,
                                            )
                                            .unwrap_or(0)
                                    };
                                    self.retiring_graphics_slots
                                        .push(CoarseRetiringGraphicsSlot {
                                            storage_slot_index: old_slot,
                                            release_frame_value: completed_graphics
                                                + (self.config.frames_in_flight as u64),
                                        });
                                    self.empty_chunks_active += 1;
                                }
                                self.free_slots.push(task.storage_slot_index);
                                self.slots_saved_total += 1;
                                record.storage_slot_index = SLOT_INDEX_INVALID;
                                record.generation = task.generation;
                                record.revision = task.revision;
                                record.regenerating = false;
                                record.pending_slot = 0;
                                record.pending_generation = 0;
                                record.state = CoarseChunkState::Empty;
                                self.records.insert(task.coordinate, record);
                                self.world_revision += 1;
                            } else {
                                if old_slot != SLOT_INDEX_INVALID {
                                    self.unlink_slot_neighbors(task.coordinate, old_slot);
                                    let completed_graphics = unsafe {
                                        handles
                                            .gpu
                                            .device
                                            .get_semaphore_counter_value(
                                                handles.gpu.graphics_timeline,
                                            )
                                            .unwrap_or(0)
                                    };
                                    self.retiring_graphics_slots
                                        .push(CoarseRetiringGraphicsSlot {
                                            storage_slot_index: old_slot,
                                            release_frame_value: completed_graphics
                                                + (self.config.frames_in_flight as u64),
                                        });
                                } else {
                                    self.empty_chunks_active =
                                        self.empty_chunks_active.saturating_sub(1);
                                }
                                record.storage_slot_index = task.storage_slot_index;
                                record.generation = task.generation;
                                record.revision = task.revision;
                                record.regenerating = false;
                                record.pending_slot = 0;
                                record.pending_generation = 0;
                                record.state = CoarseChunkState::Cached;
                                self.records.insert(task.coordinate, record);
                                self.cached_add(task.coordinate, task.storage_slot_index);
                                self.link_slot_neighbors(task.coordinate, task.storage_slot_index);
                                self.visible_mark_dirty_with_neighbors(task.coordinate);
                                self.world_revision += 1;
                            }
                        } else if record.state == CoarseChunkState::Generating
                            && record.storage_slot_index == task.storage_slot_index
                            && record.generation == task.generation
                        {
                            if is_empty {
                                record.state = CoarseChunkState::Empty;
                                record.storage_slot_index = SLOT_INDEX_INVALID;
                                record.revision = task.revision;
                                self.records.insert(task.coordinate, record);
                                self.free_slots.push(task.storage_slot_index);
                                self.empty_chunks_active += 1;
                                self.slots_saved_total += 1;
                            } else {
                                record.state = CoarseChunkState::Cached;
                                record.revision = task.revision;
                                self.records.insert(task.coordinate, record);
                                self.cached_add(task.coordinate, task.storage_slot_index);
                                self.link_slot_neighbors(task.coordinate, task.storage_slot_index);
                                self.visible_mark_dirty_with_neighbors(task.coordinate);
                                self.world_revision += 1;
                            }
                        } else {
                            self.stale_count += 1;
                        }
                    } else {
                        self.stale_count += 1;
                    }
                }
                self.highest_completed_value = self
                    .highest_completed_value
                    .max(batch.compute_timeline_value);
            }

            let mut index = self.retiring_compute_slots.len();
            while index > 0 {
                index -= 1;
                if self.retiring_compute_slots[index].release_timeline_value <= completed {
                    let retired = self.retiring_compute_slots.swap_remove(index);
                    self.free_slots.push(retired.storage_slot_index);
                }
            }
        }

        if !self.retiring_graphics_slots.is_empty() {
            let completed_graphics = unsafe {
                handles
                    .gpu
                    .device
                    .get_semaphore_counter_value(handles.gpu.graphics_timeline)
                    .unwrap_or(0)
            };
            let mut index = self.retiring_graphics_slots.len();
            while index > 0 {
                index -= 1;
                if self.retiring_graphics_slots[index].release_frame_value <= completed_graphics {
                    let retired = self.retiring_graphics_slots.swap_remove(index);
                    self.free_slots.push(retired.storage_slot_index);
                }
            }
        }
    }

    fn drain_dirty_retry(&mut self) {
        if self.dirty_retry.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.dirty_retry);
        let mut retry = Vec::new();
        for coordinate in pending {
            let Some(mut record) = self.records.get(&coordinate).copied() else {
                continue;
            };
            if !record.dirty_pending {
                continue;
            }
            if record.regenerating {
                retry.push(coordinate);
                continue;
            }
            let Some(slot) = self.free_slots.pop() else {
                retry.push(coordinate);
                continue;
            };
            self.slot_generations[slot as usize] =
                self.slot_generations[slot as usize].wrapping_add(1);
            let generation = self.slot_generations[slot as usize];
            record.regenerating = true;
            record.dirty_pending = false;
            record.pending_slot = slot;
            record.pending_generation = generation;
            self.records.insert(coordinate, record);
            if record.state == CoarseChunkState::Cached {
                self.visible_mark_dirty(coordinate);
            }
            self.cancel_transition(coordinate);
            self.priority_tasks.push(CoarseTask {
                coordinate,
                storage_slot_index: slot,
                generation,
                revision: record.revision,
                source_full_slot: SLOT_INDEX_INVALID,
            });
        }
        self.dirty_retry = retry;
    }

    fn streaming_advance(
        &mut self,
        handles: &WorkerGpuHandles,
        requested_frame: u64,
        camera_chunk: ChunkCoordinate,
        mut is_terrain_ready: impl FnMut(ChunkCoordinate) -> bool,
    ) {
        if !self.cursor.center_initialized {
            self.cursor.center = camera_chunk;
            self.cursor.center_initialized = true;
        }
        let start = Instant::now();
        let full_radius_squared =
            (self.config.lod_radius_full as i64) * (self.config.lod_radius_full as i64);
        let generate_radius_squared =
            (self.config.lod_radius_coarse as i64) * (self.config.lod_radius_coarse as i64);
        let unload_radius_squared = (self.config.lod_radius_coarse_unload as i64)
            * (self.config.lod_radius_coarse_unload as i64);
        if self.cursor.center != camera_chunk {
            self.cursor.pending_unload.clear();
            for &coordinate in self.records.keys() {
                if calculate_squared_distance(camera_chunk, coordinate) > unload_radius_squared {
                    self.cursor.pending_unload.push(coordinate);
                }
            }
            self.cursor.center = camera_chunk;
            self.cursor.position = 0;
            self.slots_starved = false;
        }
        let mut slots_exhausted = false;

        while let Some(coordinate) = self.cursor.pending_unload.pop() {
            self.unload_chunk(
                handles,
                requested_frame,
                coordinate,
                camera_chunk,
                unload_radius_squared,
            );
            if start.elapsed().as_secs_f64() * 1000.0 >= COARSE_STREAM_SLICE_BUDGET_MS {
                break;
            }
        }

        while self.cursor.pending_unload.is_empty()
            && self.cursor.position < self.cursor.offsets.len()
        {
            let offset = self.cursor.offsets[self.cursor.position];
            self.cursor.position += 1;
            let coordinate = [
                self.cursor.center[0] + offset[0],
                self.cursor.center[1] + offset[1],
                self.cursor.center[2] + offset[2],
            ];
            let distance_squared = calculate_squared_distance([0, 0, 0], offset);
            if distance_squared > full_radius_squared
                && distance_squared <= generate_radius_squared
                && !self.records.contains_key(&coordinate)
                && is_terrain_ready(coordinate)
            {
                if let Some(slot) = self.free_slots.pop() {
                    self.slot_generations[slot as usize] =
                        self.slot_generations[slot as usize].wrapping_add(1);
                    let generation = self.slot_generations[slot as usize];
                    self.records.insert(
                        coordinate,
                        CoarseChunkRecord {
                            state: CoarseChunkState::Generating,
                            storage_slot_index: slot,
                            generation,
                            revision: 0,
                            regenerating: false,
                            dirty_pending: false,
                            pending_slot: 0,
                            pending_generation: 0,
                        },
                    );
                    self.pending_tasks_enqueue(
                        CoarseTask {
                            coordinate,
                            storage_slot_index: slot,
                            generation,
                            revision: 0,
                            source_full_slot: SLOT_INDEX_INVALID,
                        },
                        camera_chunk,
                    );
                } else {
                    slots_exhausted = true;
                }
            }
            if self
                .cursor
                .position
                .is_multiple_of(COARSE_STREAM_TICK_INTERVAL)
                && start.elapsed().as_secs_f64() * 1000.0 >= COARSE_STREAM_SLICE_BUDGET_MS
            {
                break;
            }
        }

        if slots_exhausted {
            if !self.slots_starved {
                warn!("pool de slots coarse esgotado; novas requisicoes aguardam reciclagem");
            }
            self.slots_starved = true;
        }
        if self.cursor.pending_unload.is_empty()
            && self.cursor.position == self.cursor.offsets.len()
            && self.slots_starved
            && !self.free_slots.is_empty()
        {
            self.cursor.position = 0;
            self.slots_starved = false;
        }
    }

    fn unload_chunk(
        &mut self,
        handles: &WorkerGpuHandles,
        requested_frame: u64,
        coordinate: ChunkCoordinate,
        camera_chunk: ChunkCoordinate,
        unload_radius_squared: i64,
    ) {
        let Some(record) = self.records.get(&coordinate).copied() else {
            return;
        };
        if calculate_squared_distance(camera_chunk, coordinate) <= unload_radius_squared {
            return;
        }
        self.records.remove(&coordinate);
        self.level_sticky.remove(&coordinate);
        self.last_drawn.remove(&coordinate);
        self.transitions.remove(&coordinate);
        match record.state {
            CoarseChunkState::Generating => {
                self.visible_mark_dirty(coordinate);
                self.retire_or_free_slot(coordinate, record.storage_slot_index, record.generation);
                if record.regenerating {
                    self.retire_or_free_slot(
                        coordinate,
                        record.pending_slot,
                        record.pending_generation,
                    );
                }
            }
            CoarseChunkState::Empty => {
                self.empty_chunks_active = self.empty_chunks_active.saturating_sub(1);
                if record.regenerating {
                    self.retire_or_free_slot(
                        coordinate,
                        record.pending_slot,
                        record.pending_generation,
                    );
                }
            }
            CoarseChunkState::Cached => {
                self.unlink_slot_neighbors(coordinate, record.storage_slot_index);
                self.cached_remove(coordinate);
                self.visible_mark_dirty_with_neighbors(coordinate);
                self.world_revision += 1;
                if record.regenerating {
                    self.retire_or_free_slot(
                        coordinate,
                        record.pending_slot,
                        record.pending_generation,
                    );
                }
                let completed_graphics = unsafe {
                    handles
                        .gpu
                        .device
                        .get_semaphore_counter_value(handles.gpu.graphics_timeline)
                        .unwrap_or(0)
                };
                let safe_frame = completed_graphics.max(requested_frame);
                self.retiring_graphics_slots
                    .push(CoarseRetiringGraphicsSlot {
                        storage_slot_index: record.storage_slot_index,
                        release_frame_value: safe_frame + (self.config.frames_in_flight as u64),
                    });
            }
        }
    }

    fn claim_and_submit(
        &mut self,
        shared: &VoxelEngineShared,
        handles: &WorkerGpuHandles,
        active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
        camera_chunk: ChunkCoordinate,
        world_edits: &WorldEditStore,
        mut vegetation: Option<&mut VegetationManager>,
    ) {
        if self.priority_task_head >= self.priority_tasks.len() && self.pending_task_count == 0 {
            return;
        }
        if self.pending_task_count > 0
            && (!self.task_bucket_initialized || self.task_bucket_center != camera_chunk)
        {
            self.pending_tasks_rebucket(camera_chunk);
        }

        let completed_coarse = unsafe {
            handles
                .gpu
                .device
                .get_semaphore_counter_value(handles.gpu.coarse_timeline)
                .unwrap_or(0)
        };

        for _ in 0..COARSE_BATCHES_IN_FLIGHT {
            if self.submitted_batch_count >= (COARSE_BATCHES_IN_FLIGHT as u64)
                && self.submitted_batch_count - (COARSE_BATCHES_IN_FLIGHT as u64) + 1
                    > completed_coarse
            {
                break;
            }
            if self.priority_task_head >= self.priority_tasks.len() && self.pending_task_count == 0
            {
                break;
            }

            let timeline_value = self.submitted_batch_count + 1;
            let mut tasks = Vec::with_capacity(COARSE_CHUNKS_PER_BATCH);

            while tasks.len() < COARSE_CHUNKS_PER_BATCH
                && self.priority_task_head < self.priority_tasks.len()
            {
                let mut task = self.priority_tasks[self.priority_task_head];
                task.source_full_slot = regeneration_source(active_chunks, task.coordinate);
                self.priority_task_head += 1;
                if self.task_is_valid(task) {
                    tasks.push(task);
                }
            }
            if !self.priority_tasks.is_empty()
                && self.priority_task_head >= self.priority_tasks.len()
            {
                self.priority_tasks.clear();
                self.priority_task_head = 0;
            }

            for bucket_index in 0..COARSE_TASK_BUCKET_COUNT {
                if tasks.len() >= COARSE_CHUNKS_PER_BATCH {
                    break;
                }
                let mut head = self.task_bucket_heads[bucket_index];
                let bucket_len = self.task_buckets[bucket_index].len();
                while tasks.len() < COARSE_CHUNKS_PER_BATCH && head < bucket_len {
                    let task = self.task_buckets[bucket_index][head];
                    head += 1;
                    self.pending_task_count = self.pending_task_count.saturating_sub(1);
                    if self.task_is_valid(task) {
                        tasks.push(task);
                    }
                }
                if head >= bucket_len {
                    if bucket_len > 0 {
                        self.task_buckets[bucket_index].clear();
                    }
                    self.task_bucket_heads[bucket_index] = 0;
                } else {
                    self.task_bucket_heads[bucket_index] = head;
                }
            }

            if tasks.is_empty() {
                continue;
            }

            let ring_index = (self.submitted_batch_count as usize) % COARSE_BATCHES_IN_FLIGHT;
            let job_offset = ring_index * COARSE_CHUNKS_PER_BATCH;
            for (index, task) in tasks.iter().enumerate() {
                let edits = world_edits
                    .chunk(task.coordinate)
                    .filter(|_| task.source_full_slot == SLOT_INDEX_INVALID);
                if let Some(edits) = edits {
                    let _mask_zone = vox_tracy::zone_span("lod_edit_mask");
                    let edit_mask = build_edit_mask(edits);
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            edit_mask.as_ptr(),
                            handles.coarse_stamp_cells_ptr.add(
                                COARSE_EDIT_MASK_WORD_BASE
                                    + (job_offset + index) * COARSE_EDIT_MASK_WORDS_PER_JOB,
                            ),
                            COARSE_EDIT_MASK_WORDS_PER_JOB,
                        );
                    }
                }
                unsafe {
                    *handles.coarse_generation_jobs_ptr.add(job_offset + index) =
                        CoarseGenerationJob {
                            chunk_world_origin: [
                                task.coordinate[0] * CHUNK_SIZE,
                                task.coordinate[1] * CHUNK_SIZE,
                                task.coordinate[2] * CHUNK_SIZE,
                            ],
                            storage_slot_index: task.storage_slot_index,
                            revision: task.revision,
                            generation: task.generation,
                            source_full_slot: if edits.is_some() {
                                COARSE_SOURCE_EDITED_WORLDGEN
                            } else {
                                task.source_full_slot
                            },
                            reserved: 0,
                        };
                }
            }

            let stamp_inputs: Vec<(ChunkCoordinate, u32, u32)> = tasks
                .iter()
                .map(|t| (t.coordinate, t.storage_slot_index, t.source_full_slot))
                .collect();
            let coarse_chunk_coords: Vec<ChunkCoordinate> =
                tasks.iter().map(|t| t.coordinate).collect();
            let missing_cells = shared
                .multiblock
                .lock()
                .collect_missing_cell_columns(&coarse_chunk_coords);
            if !missing_cells.is_empty() {
                let query_coords: Vec<[i32; 2]> = missing_cells.iter().map(|&(_, xz)| xz).collect();
                let probed_values = handles.probe_worldgen_columns(&query_coords);
                let probed_entries: Vec<(StructureCell, u32, u32)> = missing_cells
                    .into_iter()
                    .zip(probed_values)
                    .map(|((cell_coord, _), (height, biome))| (cell_coord, height, biome))
                    .collect();
                shared
                    .multiblock
                    .lock()
                    .insert_probed_cell_columns(&probed_entries);
            }
            prepare_large_areas(&shared.multiblock, &coarse_chunk_coords);
            let vegetation_structures: Vec<Vec<VegetationStructure>> = match &mut vegetation {
                Some(vegetation) => tasks
                    .iter()
                    .map(|task| {
                        if task.source_full_slot == SLOT_INDEX_INVALID {
                            vegetation.coarse_structures(task.coordinate)
                        } else {
                            Vec::new()
                        }
                    })
                    .collect(),
                None => Vec::new(),
            };
            let coarse_stamp_job_count = shared.multiblock.lock().build_coarse_batch_stamps(
                ring_index,
                &stamp_inputs,
                &vegetation_structures,
                handles.coarse_stamp_jobs_ptr,
                handles.coarse_stamp_cells_ptr,
                world_edits,
            );

            let command_buffer = handles.coarse_command_buffers[ring_index];
            let dynamic_offsets = [0u32, 0u32];
            let push_constants = VoxelPushConstants {
                batch_job_offset: job_offset as u32,
                edit_job_offset: job_offset as u32,
                visible_chunk_capacity: self.config.visible_capacity,
                stamp_job_count: coarse_stamp_job_count,
                ..Default::default()
            };

            unsafe {
                let _ = handles
                    .gpu
                    .device
                    .reset_command_buffer(command_buffer, vk::CommandBufferResetFlags::empty());
                let begin_info = vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
                let _ = handles
                    .gpu
                    .device
                    .begin_command_buffer(command_buffer, &begin_info);
                handles.gpu.device.cmd_bind_descriptor_sets(
                    command_buffer,
                    vk::PipelineBindPoint::COMPUTE,
                    handles.gpu.compute_pipeline_layout,
                    0,
                    &[handles.descriptor_set],
                    &dynamic_offsets,
                );
                handles.gpu.device.cmd_push_constants(
                    command_buffer,
                    handles.gpu.compute_pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    bytemuck::bytes_of(&push_constants),
                );
                handles.gpu.device.cmd_bind_pipeline(
                    command_buffer,
                    vk::PipelineBindPoint::COMPUTE,
                    handles.lod_generate_pipeline,
                );
                handles
                    .gpu
                    .device
                    .cmd_dispatch(command_buffer, tasks.len() as u32, 1, 1);
                if coarse_stamp_job_count > 0 {
                    let stamp_barrier = [vk::MemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                        .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                        .dst_access_mask(
                            vk::AccessFlags2::SHADER_STORAGE_READ
                                | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                        )];
                    let _lod_stamp_zone = vox_tracy::zone_span("lod_stamp");
                    let dep_stamp = vk::DependencyInfo::default().memory_barriers(&stamp_barrier);
                    handles
                        .gpu
                        .device
                        .cmd_pipeline_barrier2(command_buffer, &dep_stamp);
                    handles.gpu.device.cmd_bind_pipeline(
                        command_buffer,
                        vk::PipelineBindPoint::COMPUTE,
                        handles.coarse_stamp_pipeline,
                    );
                    handles
                        .gpu
                        .device
                        .cmd_dispatch(command_buffer, coarse_stamp_job_count, 1, 1);
                }
                let _ = handles.gpu.device.end_command_buffer(command_buffer);
            }

            let command_infos =
                [vk::CommandBufferSubmitInfo::default().command_buffer(command_buffer)];
            let signal_infos = [vk::SemaphoreSubmitInfo::default()
                .semaphore(handles.gpu.coarse_timeline)
                .value(timeline_value)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
            let submit_info = [vk::SubmitInfo2::default()
                .command_buffer_infos(&command_infos)
                .signal_semaphore_infos(&signal_infos)];
            let _ = handles.gpu.queues.submit_compute(
                &handles.gpu.device,
                &submit_info,
                vk::Fence::null(),
            );

            self.submitted_batch_count += 1;
            self.submitted_batches.push_back(CoarseSubmittedBatch {
                compute_timeline_value: timeline_value,
                batch_ring_index: ring_index,
                tasks,
            });
        }
    }

    fn update_transitions(
        &mut self,
        active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
        camera_chunk: ChunkCoordinate,
    ) {
        self.last_now_ms = self.init_instant.elapsed().as_millis() as u32;
        let full_radius_squared =
            (self.config.lod_radius_full as i64) * (self.config.lod_radius_full as i64);

        if self.last_camera_initialized
            && calculate_squared_distance(camera_chunk, self.last_camera) > full_radius_squared
        {
            let transition_coordinates: Vec<ChunkCoordinate> =
                self.transitions.keys().copied().collect();
            for coordinate in transition_coordinates {
                self.visible_mark_dirty(coordinate);
            }
            self.transitions.clear();
            self.level_sticky.clear();
            self.last_drawn.clear();
        }
        self.last_camera = camera_chunk;
        self.last_camera_initialized = true;

        let sticky_limit = (self.config.full_radius_vision as i64) + 2;
        let sticky_limit_squared = sticky_limit * sticky_limit;
        let hysteresis = (self.config.lod_hysteresis_half_chunks as f64) * 0.5;
        let full = self.config.lod_radius_full as f64;
        let high_squared = (full + hysteresis).powi(2);
        let prune_inner_squared = (full - hysteresis - 2.0).max(0.0).powi(2);
        let prune_outer_squared = (full + hysteresis + 2.0).min(sticky_limit as f64).powi(2);

        let expired: Vec<ChunkCoordinate> = self
            .transitions
            .iter()
            .filter_map(|(&coordinate, transition)| {
                (self.last_now_ms.wrapping_sub(transition.start_ms)
                    >= self.config.lod_transition_ms)
                    .then_some(coordinate)
            })
            .collect();
        for coordinate in expired {
            if let Some(transition) = self.transitions.remove(&coordinate) {
                let distance = calculate_squared_distance(camera_chunk, coordinate) as f64;
                if (!transition.to_coarse && distance <= prune_inner_squared)
                    || (transition.to_coarse && distance > prune_outer_squared)
                {
                    self.last_drawn.remove(&coordinate);
                    self.level_sticky.remove(&coordinate);
                } else {
                    self.last_drawn
                        .insert(coordinate, if transition.to_coarse { 1 } else { 0 });
                    if transition.to_coarse && distance > high_squared {
                        self.level_sticky.remove(&coordinate);
                    }
                }
                self.visible_mark_dirty(coordinate);
            }
        }

        let mut candidates: Vec<ChunkCoordinate> =
            Vec::with_capacity(self.level_sticky.len() + self.last_drawn.len());
        candidates.extend(self.level_sticky.keys().copied());
        for &coordinate in self.last_drawn.keys() {
            if !self.level_sticky.contains_key(&coordinate) {
                candidates.push(coordinate);
            }
        }

        for coordinate in candidates {
            let distance_squared = calculate_squared_distance(camera_chunk, coordinate);
            if distance_squared > sticky_limit_squared
                && !self.transitions.contains_key(&coordinate)
            {
                self.level_sticky.remove(&coordinate);
                self.last_drawn.remove(&coordinate);
                continue;
            }
            let distance = distance_squared as f64;
            let level: u8 = if self.is_coarse_level(coordinate, distance_squared) {
                1
            } else {
                0
            };
            let Some(&last) = self.last_drawn.get(&coordinate) else {
                if level == 0 || distance <= high_squared {
                    self.last_drawn.insert(coordinate, level);
                }
                continue;
            };

            if let Some(&transition) = self.transitions.get(&coordinate) {
                let transition_target = if transition.to_coarse { 1 } else { 0 };
                if level != transition_target {
                    let elapsed = self.last_now_ms.wrapping_sub(transition.start_ms);
                    let start_ms = if elapsed < self.config.lod_transition_ms {
                        self.last_now_ms
                            .wrapping_sub(self.config.lod_transition_ms - elapsed)
                    } else {
                        self.last_now_ms
                    };
                    self.transitions.insert(
                        coordinate,
                        CoarseTransition {
                            start_ms,
                            to_coarse: level == 1,
                        },
                    );
                    self.visible_mark_dirty(coordinate);
                }
                continue;
            }

            if level == last {
                if level == 0 && distance <= prune_inner_squared {
                    self.last_drawn.remove(&coordinate);
                    self.level_sticky.remove(&coordinate);
                } else if level == 1 && distance > high_squared {
                    self.level_sticky.remove(&coordinate);
                    if distance > prune_outer_squared {
                        self.last_drawn.remove(&coordinate);
                    }
                }
                continue;
            }

            let full_ready = active_chunks
                .get(&coordinate)
                .is_some_and(|record| record.state == ChunkState::Renderable);
            if full_ready && self.ready(coordinate) {
                self.transitions.insert(
                    coordinate,
                    CoarseTransition {
                        start_ms: self.last_now_ms,
                        to_coarse: level == 1,
                    },
                );
                self.visible_mark_dirty(coordinate);
            } else if (distance <= prune_inner_squared && !self.ready(coordinate))
                || (distance > prune_outer_squared && !full_ready)
            {
                self.last_drawn.remove(&coordinate);
                self.level_sticky.remove(&coordinate);
            }
        }
    }

    fn report(&mut self) {
        let cached = self.cached_entries.len();
        let priority_pending = self
            .priority_tasks
            .len()
            .saturating_sub(self.priority_task_head);
        let total_pending = priority_pending + self.pending_task_count;
        let should_log = self.last_log_instant.elapsed().as_secs_f64() >= 5.0
            || (!self.logged_first_activity && cached > 0 && self.last_published_count > 0);
        if should_log {
            self.last_log_instant = Instant::now();
            self.logged_first_activity = true;
            info!(
                "coarse cached={} vazios={} gerando={} pendentes={} slots_livres={} economizados={} lotes={} stale={} visíveis_publicados={}",
                cached,
                self.empty_chunks_active,
                self.records
                    .len()
                    .saturating_sub(cached + self.empty_chunks_active),
                total_pending,
                self.free_slots.len(),
                self.slots_saved_total,
                self.submitted_batch_count,
                self.stale_count,
                self.last_published_count
            );
        }
    }

    fn transition_weight(&self, transition: CoarseTransition) -> u32 {
        if self.config.lod_transition_ms == 0 {
            return 255;
        }
        let elapsed = self.last_now_ms.wrapping_sub(transition.start_ms);
        ((elapsed as u64 * 255) / (self.config.lod_transition_ms as u64)).min(255) as u32
    }

    fn task_is_valid(&self, task: CoarseTask) -> bool {
        let Some(record) = self.records.get(&task.coordinate) else {
            return false;
        };
        let is_regeneration = record.regenerating
            && record.pending_slot == task.storage_slot_index
            && record.pending_generation == task.generation;
        let is_first_generation = record.state == CoarseChunkState::Generating
            && record.storage_slot_index == task.storage_slot_index
            && record.generation == task.generation;
        is_regeneration || is_first_generation
    }

    fn retire_or_free_slot(
        &mut self,
        coordinate: ChunkCoordinate,
        slot_index: u32,
        generation: u32,
    ) {
        for batch in &self.submitted_batches {
            for task in &batch.tasks {
                if task.coordinate == coordinate
                    && task.storage_slot_index == slot_index
                    && task.generation == generation
                {
                    self.retiring_compute_slots.push(CoarseRetiringSlot {
                        storage_slot_index: slot_index,
                        release_timeline_value: batch.compute_timeline_value,
                    });
                    return;
                }
            }
        }
        self.free_slots.push(slot_index);
    }

    fn pending_tasks_enqueue(&mut self, task: CoarseTask, center: ChunkCoordinate) {
        if !self.task_bucket_initialized {
            self.task_bucket_center = center;
            self.task_bucket_initialized = true;
        }
        let bucket_index = coarse_task_bucket_index(task.coordinate, self.task_bucket_center);
        self.task_buckets[bucket_index].push(task);
        self.pending_task_count += 1;
    }

    fn pending_tasks_rebucket(&mut self, center: ChunkCoordinate) {
        if self.task_bucket_initialized && self.task_bucket_center == center {
            return;
        }
        let mut recollected = Vec::with_capacity(self.pending_task_count);
        for bucket_index in 0..COARSE_TASK_BUCKET_COUNT {
            let head = self.task_bucket_heads[bucket_index];
            for task in self.task_buckets[bucket_index].iter().skip(head).copied() {
                if self.task_is_valid(task) {
                    recollected.push(task);
                }
            }
            self.task_buckets[bucket_index].clear();
            self.task_bucket_heads[bucket_index] = 0;
        }
        self.pending_task_count = 0;
        self.task_bucket_center = center;
        self.task_bucket_initialized = true;
        for task in recollected {
            self.pending_tasks_enqueue(task, center);
        }
    }

    fn cached_add(&mut self, coordinate: ChunkCoordinate, storage_slot_index: u32) {
        if let Some(&index) = self.cached_index.get(&coordinate) {
            self.cached_entries[index].storage_slot_index = storage_slot_index;
            return;
        }
        self.cached_index
            .insert(coordinate, self.cached_entries.len());
        self.cached_entries.push(CoarseCachedEntry {
            coordinate,
            storage_slot_index,
        });
    }

    fn cached_remove(&mut self, coordinate: ChunkCoordinate) {
        let Some(index) = self.cached_index.remove(&coordinate) else {
            return;
        };
        self.cached_entries.swap_remove(index);
        if let Some(moved_entry) = self.cached_entries.get(index) {
            self.cached_index.insert(moved_entry.coordinate, index);
        }
    }

    fn visible_mark_dirty(&mut self, coordinate: ChunkCoordinate) {
        if self.visible_cache_initialized {
            self.visible_cache_dirty.insert(coordinate);
        }
    }

    fn visible_mark_dirty_with_neighbors(&mut self, coordinate: ChunkCoordinate) {
        if !self.visible_cache_initialized {
            return;
        }
        self.visible_cache_dirty.insert(coordinate);
        for offset in NEIGHBOR_OFFSETS {
            let neighbor = [
                coordinate[0] + offset[0],
                coordinate[1] + offset[1],
                coordinate[2] + offset[2],
            ];
            if self.records.contains_key(&neighbor)
                || self.visible_cache_index.contains_key(&neighbor)
            {
                self.visible_cache_dirty.insert(neighbor);
            }
        }
    }

    fn mark_border_faces_dirty(&mut self, coordinate: ChunkCoordinate, includes_neighbors: bool) {
        if !self.visible_cache_initialized {
            return;
        }
        self.border_faces_dirty.insert(coordinate);
        if !includes_neighbors {
            return;
        }
        for offset in NEIGHBOR_OFFSETS {
            self.border_faces_dirty.insert([
                coordinate[0] + offset[0],
                coordinate[1] + offset[1],
                coordinate[2] + offset[2],
            ]);
        }
    }

    fn visible_remove(&mut self, coordinate: ChunkCoordinate) {
        let Some(index) = self.visible_cache_index.remove(&coordinate) else {
            return;
        };
        self.mark_border_faces_dirty(coordinate, true);
        if index < self.visible_cache.len() && index < self.visible_cache_coordinates.len() {
            self.visible_cache.swap_remove(index);
            self.visible_cache_coordinates.swap_remove(index);
            if let Some(&moved_coordinate) = self.visible_cache_coordinates.get(index) {
                self.visible_cache_index.insert(moved_coordinate, index);
            }
        }
    }

    fn visible_sync_entry(
        &mut self,
        coordinate: ChunkCoordinate,
        active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
        camera_chunk: ChunkCoordinate,
        coarse_radius_squared: i64,
    ) {
        let Some(record) = self.records.get(&coordinate).copied() else {
            self.visible_remove(coordinate);
            return;
        };
        if record.state != CoarseChunkState::Cached {
            self.visible_remove(coordinate);
            return;
        }
        let distance_squared = calculate_squared_distance(camera_chunk, coordinate);
        if distance_squared > coarse_radius_squared {
            self.visible_remove(coordinate);
            return;
        }
        let Some((mode, weight)) =
            self.coarse_draw_transition(coordinate, &record, active_chunks, distance_squared)
        else {
            self.visible_remove(coordinate);
            return;
        };
        if let Some(&existing_index) = self.visible_cache_index.get(&coordinate) {
            let previous_mode = self.visible_cache[existing_index].transition_flags;
            self.visible_cache[existing_index] =
                self.visible_entry(coordinate, record.storage_slot_index, mode, weight);
            self.mark_border_faces_dirty(coordinate, (previous_mode == 0) != (mode == 0));
        } else {
            self.mark_border_faces_dirty(coordinate, true);
            self.visible_append(coordinate, record.storage_slot_index, mode, weight);
        }
    }

    fn visible_append(
        &mut self,
        coordinate: ChunkCoordinate,
        storage_slot_index: u32,
        mode: u32,
        weight: u32,
    ) {
        let entry = self.visible_entry(coordinate, storage_slot_index, mode, weight);
        self.visible_cache_index
            .insert(coordinate, self.visible_cache.len());
        self.visible_cache.push(entry);
        self.visible_cache_coordinates.push(coordinate);
    }

    fn visible_entry(
        &self,
        coordinate: ChunkCoordinate,
        storage_slot_index: u32,
        mode: u32,
        weight: u32,
    ) -> VisibleCoarseChunk {
        VisibleCoarseChunk {
            chunk_world_origin: [
                coordinate[0] * CHUNK_SIZE,
                coordinate[1] * CHUNK_SIZE,
                coordinate[2] * CHUNK_SIZE,
            ],
            storage_slot_index,
            neighbor_slots: self.slot_neighbors[storage_slot_index as usize],
            transition_flags: mode,
            transition_param: weight,
        }
    }

    fn coarse_draw_transition(
        &mut self,
        coordinate: ChunkCoordinate,
        record: &CoarseChunkRecord,
        active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
        distance_squared: i64,
    ) -> Option<(u32, u32)> {
        if self.is_always_coarse(coordinate, distance_squared) {
            return Some((0, 0));
        }
        let is_coarse = self.is_coarse_level(coordinate, distance_squared);
        if !full_chunk_covers(active_chunks, coordinate) {
            self.hold_coarse_until_full_is_ready(coordinate, distance_squared);
            return Some((0, 0));
        }
        if record.regenerating {
            return None;
        }
        self.coarse_transition(coordinate)
            .or_else(|| is_coarse.then_some((0, 0)))
    }

    fn hold_coarse_until_full_is_ready(
        &mut self,
        coordinate: ChunkCoordinate,
        distance_squared: i64,
    ) {
        self.transitions.remove(&coordinate);
        let hysteresis = (self.config.lod_hysteresis_half_chunks as f64) * 0.5;
        let high_radius = (self.config.lod_radius_full as f64) + hysteresis;
        if (distance_squared as f64) > high_radius * high_radius {
            return;
        }
        self.last_drawn.insert(coordinate, 1);
        if let Some(level) = self.level_sticky.get_mut(&coordinate) {
            *level = 1;
        }
    }

    fn cancel_transition(&mut self, coordinate: ChunkCoordinate) {
        if self.transitions.remove(&coordinate).is_some() {
            self.last_drawn.insert(coordinate, 0);
            self.visible_mark_dirty(coordinate);
        }
    }

    fn expose_faces_toward_full_chunks(&mut self, index: usize, camera_chunk: ChunkCoordinate) {
        let border_radius = (self.config.full_radius_vision as i64) + 3;
        let coordinate = self.visible_cache_coordinates[index];
        if calculate_squared_distance(camera_chunk, coordinate) > border_radius * border_radius {
            return;
        }
        let slot_index = self.visible_cache[index].storage_slot_index;
        let mut neighbor_slots = self.slot_neighbors[slot_index as usize];
        for (neighbor_slot, offset) in neighbor_slots.iter_mut().zip(NEIGHBOR_OFFSETS) {
            if *neighbor_slot == NEIGHBOR_SLOT_INVALID {
                continue;
            }
            let neighbor = [
                coordinate[0] + offset[0],
                coordinate[1] + offset[1],
                coordinate[2] + offset[2],
            ];
            let is_neighbor_only_coarse = self
                .visible_cache_index
                .get(&neighbor)
                .is_some_and(|&neighbor| self.visible_cache[neighbor].transition_flags == 0);
            if !is_neighbor_only_coarse {
                *neighbor_slot = NEIGHBOR_SLOT_INVALID;
            }
        }
        self.visible_cache[index].neighbor_slots = neighbor_slots;
    }

    fn link_slot_neighbors(&mut self, coordinate: ChunkCoordinate, slot_index: u32) {
        self.slot_neighbors[slot_index as usize] = [NEIGHBOR_SLOT_INVALID; 6];
        for (direction, offset) in NEIGHBOR_OFFSETS.iter().enumerate() {
            let neighbor_coordinate = [
                coordinate[0] + offset[0],
                coordinate[1] + offset[1],
                coordinate[2] + offset[2],
            ];
            let Some(neighbor_record) = self.records.get(&neighbor_coordinate).copied() else {
                continue;
            };
            if neighbor_record.state != CoarseChunkState::Cached {
                continue;
            }
            self.slot_neighbors[slot_index as usize][direction] =
                neighbor_record.storage_slot_index;
            self.slot_neighbors[neighbor_record.storage_slot_index as usize]
                [OPPOSITE_NEIGHBOR_INDEX[direction]] = slot_index;
        }
    }

    fn unlink_slot_neighbors(&mut self, coordinate: ChunkCoordinate, slot_index: u32) {
        for (direction, offset) in NEIGHBOR_OFFSETS.iter().enumerate() {
            let neighbor_coordinate = [
                coordinate[0] + offset[0],
                coordinate[1] + offset[1],
                coordinate[2] + offset[2],
            ];
            let Some(neighbor_record) = self.records.get(&neighbor_coordinate).copied() else {
                continue;
            };
            if neighbor_record.state != CoarseChunkState::Cached {
                continue;
            }
            let opposite = OPPOSITE_NEIGHBOR_INDEX[direction];
            if self.slot_neighbors[neighbor_record.storage_slot_index as usize][opposite]
                == slot_index
            {
                self.slot_neighbors[neighbor_record.storage_slot_index as usize][opposite] =
                    NEIGHBOR_SLOT_INVALID;
            }
        }
        self.slot_neighbors[slot_index as usize] = [NEIGHBOR_SLOT_INVALID; 6];
    }
}

fn full_chunk_covers(
    active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
    coordinate: ChunkCoordinate,
) -> bool {
    active_chunks
        .get(&coordinate)
        .is_some_and(|record| matches!(record.state, ChunkState::Renderable | ChunkState::Empty))
}

fn regeneration_source(
    active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
    coordinate: ChunkCoordinate,
) -> u32 {
    match active_chunks.get(&coordinate) {
        Some(record) if record.state == ChunkState::Empty => COARSE_SOURCE_EMPTY_SLOT,
        Some(record) if record.state != ChunkState::Generating => record.storage_slot_index,
        _ => SLOT_INDEX_INVALID,
    }
}

fn build_edit_mask(edits: &ChunkEdits) -> [u32; COARSE_EDIT_MASK_WORDS_PER_JOB] {
    let mut edit_mask = [0u32; COARSE_EDIT_MASK_WORDS_PER_JOB];
    for (voxel_index, _) in edits.iter() {
        // indice denso: x | (z << 5) | (y << 10); bit x da palavra z | (y << 5)
        edit_mask[(voxel_index >> 5) as usize] |= 1 << (voxel_index & 31);
    }
    edit_mask
}

fn coarse_task_bucket_index(coordinate: ChunkCoordinate, center: ChunkCoordinate) -> usize {
    let distance_squared = calculate_squared_distance(coordinate, center);
    let radial_bucket = ((distance_squared >> COARSE_TASK_BUCKET_SHIFT) as usize)
        .min((COARSE_TASK_BUCKET_COUNT / 2) - 1);
    if (coordinate[1] - center[1]).abs() <= COARSE_SURFACE_BAND_Y {
        radial_bucket
    } else {
        (COARSE_TASK_BUCKET_COUNT / 2) + radial_bucket
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_engine::RetiringSlot;

    fn derived_config() -> Config {
        Config::parse_from_str("", "teste").unwrap()
    }

    fn full_record(state: ChunkState) -> ChunkRecord {
        ChunkRecord {
            state,
            storage_slot_index: 42,
            generation: 1,
        }
    }

    fn insert_cached(
        manager: &mut CoarseLodManager,
        coordinate: ChunkCoordinate,
        slot_index: u32,
        regenerating: bool,
    ) {
        manager.records.insert(
            coordinate,
            CoarseChunkRecord {
                state: CoarseChunkState::Cached,
                storage_slot_index: slot_index,
                generation: 1,
                revision: 0,
                regenerating,
                dirty_pending: false,
                pending_slot: 0,
                pending_generation: 0,
            },
        );
        manager.cached_add(coordinate, slot_index);
        manager.link_slot_neighbors(coordinate, slot_index);
    }

    fn published(
        manager: &mut CoarseLodManager,
        active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
        camera: ChunkCoordinate,
    ) -> Vec<ChunkCoordinate> {
        manager.publish_visible(&mut [], active_chunks, camera);
        let mut coordinates = manager.visible_cache_coordinates.clone();
        coordinates.sort_unstable();
        coordinates
    }

    #[test]
    fn coarse_bucket_prioritizes_surface_band() {
        let surface_near = coarse_task_bucket_index([4, 1, 0], [0, 0, 0]);
        let sky_near = coarse_task_bucket_index([4, 10, 0], [0, 0, 0]);
        assert!(surface_near < COARSE_TASK_BUCKET_COUNT / 2);
        assert!(sky_near >= COARSE_TASK_BUCKET_COUNT / 2);
    }

    #[test]
    fn coarse_hysteresis_and_transition_weight() {
        let mut config = Config::default();
        config.full_radius_vision = 10;
        config.lod_radius_full = 8;
        config.lod_hysteresis_half_chunks = 2;
        config.lod_transition_ms = 250;
        let mut manager = CoarseLodManager::new(&config);
        assert!(!manager.is_coarse_level([4, 0, 0], 16));
        assert!(manager.is_coarse_level([12, 0, 0], 144));
        manager.last_now_ms = 125;
        let weight = manager.transition_weight(CoarseTransition {
            start_ms: 0,
            to_coarse: true,
        });
        assert_eq!(weight, 127);
    }

    #[test]
    fn full_slot_waits_for_the_last_coarse_batch_that_reads_it() {
        let mut manager = CoarseLodManager::new(&Config::default());
        assert_eq!(manager.full_slot_release_value(100), None);
        for compute_timeline_value in [3, 4] {
            manager.submitted_batches.push_back(CoarseSubmittedBatch {
                compute_timeline_value,
                batch_ring_index: 0,
                tasks: vec![CoarseTask {
                    coordinate: [1, 0, 0],
                    storage_slot_index: 5,
                    generation: 1,
                    revision: 0,
                    source_full_slot: 100,
                }],
            });
        }
        assert_eq!(manager.full_slot_release_value(100), Some(4));
        assert_eq!(manager.full_slot_release_value(101), None);

        let retiring = RetiringSlot {
            storage_slot_index: 100,
            release_frame_value: 2,
            release_coarse_value: manager.full_slot_release_value(100),
        };
        assert!(!retiring.is_released(9, 3));
        assert!(!retiring.is_released(1, 4));
        assert!(retiring.is_released(2, 4));
    }

    #[test]
    fn regeneration_reads_the_full_chunk_only_while_it_is_loaded() {
        let coordinate = [1, 2, 3];
        let mut active_chunks = HashMap::new();
        assert_eq!(
            regeneration_source(&active_chunks, coordinate),
            SLOT_INDEX_INVALID
        );
        for (state, expected_source) in [
            (ChunkState::Generating, SLOT_INDEX_INVALID),
            (ChunkState::Cached, 42),
            (ChunkState::Renderable, 42),
            (ChunkState::Empty, COARSE_SOURCE_EMPTY_SLOT),
        ] {
            active_chunks.insert(coordinate, full_record(state));
            assert_eq!(
                regeneration_source(&active_chunks, coordinate),
                expected_source
            );
        }
    }

    #[test]
    fn edit_mask_marks_the_dense_voxel_bits() {
        let mut edits = ChunkEdits::default();
        edits.set(0, 0);
        edits.set(31 | (2 << 5) | (3 << 10), 0);
        edits.set(32767, 7);
        let edit_mask = build_edit_mask(&edits);
        assert_eq!(edit_mask[0], 1);
        assert_eq!(edit_mask[2 | (3 << 5)], 1 << 31);
        assert_eq!(edit_mask[1023], 1 << 31);
        assert_eq!(
            edit_mask.iter().map(|word| word.count_ones()).sum::<u32>(),
            3
        );
        assert_eq!(COARSE_EDIT_MASK_WORDS_PER_JOB, 1024);
        assert_eq!(COARSE_EDIT_MASK_WORD_BASE, 131_072);
    }

    #[test]
    fn coarse_covers_hysteresis_chunk_that_full_cannot_draw() {
        let camera = [0, 0, 0];
        let coordinate = [8, 1, 0];
        let mut manager = CoarseLodManager::new(&derived_config());
        insert_cached(&mut manager, coordinate, 0, false);
        manager.level_sticky.insert(coordinate, 0);
        let mut active_chunks = HashMap::from([(coordinate, full_record(ChunkState::Cached))]);
        assert_eq!(
            published(&mut manager, &active_chunks, camera),
            vec![coordinate]
        );

        active_chunks.insert(coordinate, full_record(ChunkState::Renderable));
        manager.full_chunk_changed(coordinate);
        assert_eq!(
            published(&mut manager, &active_chunks, camera),
            vec![coordinate]
        );
        assert_eq!(manager.full_draw_transition(coordinate, 65), None);
    }

    #[test]
    fn coarse_keeps_the_previous_mesh_while_regenerating_without_full_chunk() {
        let camera = [0, 0, 0];
        let coordinate = [9, 0, 0];
        let mut manager = CoarseLodManager::new(&derived_config());
        insert_cached(&mut manager, coordinate, 0, true);
        assert_eq!(
            published(&mut manager, &HashMap::new(), camera),
            vec![coordinate]
        );

        let active_chunks = HashMap::from([(coordinate, full_record(ChunkState::Renderable))]);
        manager.full_chunk_changed(coordinate);
        assert!(published(&mut manager, &active_chunks, camera).is_empty());
        assert_eq!(manager.full_draw_transition(coordinate, 81), Some((0, 0)));
    }

    #[test]
    fn coarse_border_exposes_faces_toward_full_chunks_only() {
        let camera = [0, 0, 0];
        let mut manager = CoarseLodManager::new(&derived_config());
        for (slot_index, chunk_x) in (7..=10).enumerate() {
            insert_cached(&mut manager, [chunk_x, 0, 0], slot_index as u32, false);
        }
        let active_chunks = HashMap::from([([7, 0, 0], full_record(ChunkState::Renderable))]);
        assert_eq!(
            published(&mut manager, &active_chunks, camera),
            vec![[8, 0, 0], [9, 0, 0], [10, 0, 0]]
        );
        let neighbors_of = |chunk_x: i32| {
            manager.visible_cache[manager.visible_cache_index[&[chunk_x, 0, 0]]].neighbor_slots
        };
        assert_eq!(neighbors_of(8)[..2], [2, NEIGHBOR_SLOT_INVALID]);
        assert_eq!(neighbors_of(9)[..2], [3, 1]);
    }

    #[test]
    fn border_faces_updated_incrementally_match_a_full_rebuild() {
        let camera = [0, 0, 0];
        let mut manager = CoarseLodManager::new(&derived_config());
        let mut coordinates = Vec::new();
        for chunk_x in -13..=13 {
            for chunk_z in -13..=13 {
                for chunk_y in -1..=1 {
                    coordinates.push([chunk_x, chunk_y, chunk_z]);
                }
            }
        }
        for (slot_index, &coordinate) in coordinates.iter().enumerate() {
            insert_cached(&mut manager, coordinate, slot_index as u32, false);
        }
        let mut active_chunks = HashMap::new();
        published(&mut manager, &active_chunks, camera);
        let snapshot = |manager: &CoarseLodManager| {
            let mut entries: Vec<_> = manager
                .visible_cache_coordinates
                .iter()
                .zip(&manager.visible_cache)
                .map(|(&coordinate, entry)| (coordinate, entry.neighbor_slots))
                .collect();
            entries.sort_unstable();
            entries
        };
        let mut seed = 86u32;
        let mut exposed_faces = 0;
        for step in 0..60 {
            for _ in 0..40 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let coordinate = coordinates[(seed >> 8) as usize % coordinates.len()];
                match seed >> 30 {
                    0 => {
                        active_chunks.remove(&coordinate);
                    }
                    1 | 2 => {
                        active_chunks.insert(coordinate, full_record(ChunkState::Renderable));
                    }
                    _ => {
                        manager.transitions.insert(
                            coordinate,
                            CoarseTransition {
                                start_ms: 0,
                                to_coarse: seed & 1 == 0,
                            },
                        );
                    }
                }
                manager.full_chunk_changed(coordinate);
            }
            if step % 5 == 0 {
                for coordinate in manager.transitions.keys().copied().collect::<Vec<_>>() {
                    manager.cancel_transition(coordinate);
                }
            }
            published(&mut manager, &active_chunks, camera);
            let incremental = snapshot(&manager);
            exposed_faces += incremental
                .iter()
                .flat_map(|(_, neighbors)| neighbors)
                .filter(|&&neighbor| neighbor == NEIGHBOR_SLOT_INVALID)
                .count();
            manager.invalidate_visible_cache();
            published(&mut manager, &active_chunks, camera);
            assert_eq!(incremental, snapshot(&manager), "passo {step}");
        }
        assert!(exposed_faces > 0);
    }

    #[test]
    fn every_loaded_chunk_is_drawn_while_the_camera_moves() {
        let config = derived_config();
        let vision_squared = (config.full_radius_vision as i64).pow(2);
        let coarse_squared = (config.lod_radius_coarse as i64).pow(2);
        let mut manager = CoarseLodManager::new(&config);
        let mut coordinates = Vec::new();
        for chunk_x in -14..=30 {
            for chunk_z in -14..=14 {
                coordinates.push([chunk_x, 0, chunk_z]);
            }
        }
        for (slot_index, &coordinate) in coordinates.iter().enumerate() {
            insert_cached(
                &mut manager,
                coordinate,
                slot_index as u32,
                slot_index % 7 == 0,
            );
        }
        for step in 0..60 {
            let camera = [step % 17, step % 3, (step * 5) % 4];
            let mut active_chunks = HashMap::new();
            for (index, &coordinate) in coordinates.iter().enumerate() {
                let distance_squared = calculate_squared_distance(camera, coordinate);
                if distance_squared > vision_squared + 20 || (index as i32 + step) % 11 == 0 {
                    continue;
                }
                let state = if distance_squared <= vision_squared {
                    ChunkState::Renderable
                } else {
                    ChunkState::Cached
                };
                active_chunks.insert(coordinate, full_record(state));
            }
            for &coordinate in &coordinates {
                manager.full_chunk_changed(coordinate);
            }
            manager.update_transitions(&active_chunks, camera);
            let drawn_by_full: HashSet<ChunkCoordinate> = active_chunks
                .iter()
                .filter(|(_, record)| record.state == ChunkState::Renderable)
                .filter(|&(&coordinate, _)| {
                    let distance_squared = calculate_squared_distance(camera, coordinate);
                    manager
                        .full_draw_transition(coordinate, distance_squared)
                        .is_some()
                })
                .map(|(&coordinate, _)| coordinate)
                .collect();
            let drawn_by_coarse: HashSet<ChunkCoordinate> =
                published(&mut manager, &active_chunks, camera)
                    .into_iter()
                    .collect();
            for &coordinate in &coordinates {
                let distance_squared = calculate_squared_distance(camera, coordinate);
                if distance_squared <= coarse_squared {
                    assert!(
                        drawn_by_full.contains(&coordinate)
                            || drawn_by_coarse.contains(&coordinate),
                        "{coordinate:?} sem desenho no passo {step}"
                    );
                }
            }
        }
    }

    #[test]
    fn coarse_ready_accepts_cached_and_empty_when_not_regenerating() {
        let config = Config::default();
        let mut manager = CoarseLodManager::new(&config);
        manager.records.insert(
            [1, 0, 0],
            CoarseChunkRecord {
                state: CoarseChunkState::Cached,
                storage_slot_index: 0,
                generation: 1,
                revision: 0,
                regenerating: false,
                dirty_pending: false,
                pending_slot: 0,
                pending_generation: 0,
            },
        );
        manager.records.insert(
            [2, 0, 0],
            CoarseChunkRecord {
                state: CoarseChunkState::Empty,
                storage_slot_index: SLOT_INDEX_INVALID,
                generation: 1,
                revision: 0,
                regenerating: false,
                dirty_pending: false,
                pending_slot: 0,
                pending_generation: 0,
            },
        );
        assert!(manager.ready([1, 0, 0]));
        assert!(manager.ready([2, 0, 0]));
        manager.records.get_mut(&[2, 0, 0]).unwrap().regenerating = true;
        assert!(!manager.ready([2, 0, 0]));
    }

    #[test]
    fn world_edits_coarse_regeneration_without_full_slot_stays_valid_and_queued() {
        let mut manager = CoarseLodManager::new(&Config::default());
        let coordinate = [20, 0, 0];
        manager.records.insert(
            coordinate,
            CoarseChunkRecord {
                state: CoarseChunkState::Cached,
                storage_slot_index: 1,
                generation: 1,
                revision: 0,
                regenerating: true,
                dirty_pending: false,
                pending_slot: 2,
                pending_generation: 3,
            },
        );
        assert!(manager.task_is_valid(CoarseTask {
            coordinate,
            storage_slot_index: 2,
            generation: 3,
            revision: 0,
            source_full_slot: SLOT_INDEX_INVALID,
        }));

        manager.mark_dirty(coordinate);
        manager.drain_dirty_retry();

        assert!(manager.records[&coordinate].dirty_pending);
        assert_eq!(manager.dirty_retry, vec![coordinate]);
    }

    #[test]
    fn coarse_generation_radius_cap_excludes_unload_hysteresis_shell() {
        let mut config = Config::default();
        config.lod_radius_full = 8;
        config.lod_radius_coarse = 24;
        config.lod_radius_coarse_unload = 26;
        let generate_radius_squared =
            (config.lod_radius_coarse as i64) * (config.lod_radius_coarse as i64);
        let unload_radius_squared =
            (config.lod_radius_coarse_unload as i64) * (config.lod_radius_coarse_unload as i64);
        let dist_shell = calculate_squared_distance([0, 0, 0], [25, 0, 0]);
        assert!(dist_shell > generate_radius_squared);
        assert!(dist_shell <= unload_radius_squared);
    }
}
