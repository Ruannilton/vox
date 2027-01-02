use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ash::vk;
use tracing::{info, warn};
use vox_save::region_of_chunk;

use crate::voxel_engine::{
    BatchKind, ChunkRecord, ChunkState, GenerationTask, PUBLISH_SNAPSHOT_SLOT_COUNT,
    RetiringComputeSlot, RetiringSlot, STREAMING_SLICE_BUDGET_MS, STREAMING_TICK_INTERVAL,
    SubmittedBatch, TASK_DISTANCE_BUCKET_COUNT, VisibleSetEntry, VoxelEngineShared,
    WorkerGpuHandles, WorkerState, WorldLifecycleEvent, WorldSnapshotMeta,
    calculate_squared_distance, full_link_slot_neighbors, full_unlink_slot_neighbors,
    light_grid_publish, light_grid_recenter, task_bucket_index, task_matches,
    unpack_chunk_coordinate,
};
use crate::voxel_edit::{EditChunkTarget, SubmittedEditJobMeta};
use crate::voxel_hydrology_window::{
    RegionReleaseTimeline, WorkerHydrology, chunk_reads_region,
};
use crate::voxel_mirror::{MirrorManager, MirrorPageState, VoxelEditRequest};
use crate::voxel_multiblock::{StructureCell, prepare_large_areas};
use crate::voxel_types::{
    CHUNK_FLAG_EMPTY, CHUNK_GEN_FLAG_CLEAR_EMPTY, CHUNK_SIZE, CHUNK_VOXEL_COUNT, ChunkCoordinate,
    ChunkGenerationJob, SLOT_INDEX_INVALID, VisibleChunk, VoxelPushConstants,
};
use crate::voxel_vegetation::{ChunkVegetation, VegetationManager, WaitingChunk};
use crate::world_regions::{RegionCommand, STRUCTURE_REACH_CHUNKS, squared_distance_to_region};
use crate::world_save::{VoxelCapture, collect_voxel_capture};

const VEGETATION_APPLY_BUDGET_MS: f64 = 1.5;
const COMPUTE_GPU_QUERY_COUNT: u32 = 14;
const COMPUTE_QUERY_COLUMNS_START: u32 = 0;
const COMPUTE_QUERY_COLUMNS_END: u32 = 1;
const COMPUTE_QUERY_GENERATE_START: u32 = 2;
const COMPUTE_QUERY_GENERATE_END: u32 = 3;
const COMPUTE_QUERY_STAMP_START: u32 = 4;
const COMPUTE_QUERY_STAMP_END: u32 = 5;
const COMPUTE_QUERY_PACK_START: u32 = 6;
const COMPUTE_QUERY_PACK_END: u32 = 7;
const COMPUTE_QUERY_DECORATE_START: u32 = 8;
const COMPUTE_QUERY_DECORATE_END: u32 = 9;
const COMPUTE_QUERY_ORES_START: u32 = 10;
const COMPUTE_QUERY_ORES_END: u32 = 11;
const COMPUTE_QUERY_EXPORT_START: u32 = 12;
const COMPUTE_QUERY_EXPORT_END: u32 = 13;
const MIRROR_EXPORT_VOXELS_PER_GROUP: usize = 1024;
const MIRROR_RETAINED_MIN_SQUARED_DISTANCE: i64 = 3;

struct ComputeGpuTelemetry {
    tracy_gpu: Option<vox_tracy::TracyGpuContext>,
    full_pools: Vec<vk::QueryPool>,
    timestamp_period_ns: f64,
}

impl ComputeGpuTelemetry {
    fn create(handles: &WorkerGpuHandles, batches_in_flight: usize) -> Self {
        if !handles.gpu.compute_timestamps_supported || batches_in_flight == 0 {
            return Self {
                tracy_gpu: None,
                full_pools: Vec::new(),
                timestamp_period_ns: 0.0,
            };
        }
        let mut full_pools = Vec::with_capacity(batches_in_flight);
        for _ in 0..batches_in_flight {
            let pool_info = vk::QueryPoolCreateInfo::default()
                .query_type(vk::QueryType::TIMESTAMP)
                .query_count(COMPUTE_GPU_QUERY_COUNT);
            if let Ok(pool) = unsafe { handles.gpu.device.create_query_pool(&pool_info, None) } {
                full_pools.push(pool);
            }
        }
        let tracy_gpu = handles.initial_gpu_timestamp.map(|initial| {
            vox_tracy::TracyGpuContext::new_vulkan(
                "VulkanCompute",
                initial,
                handles.gpu.timestamp_period_ns as f32,
            )
        });
        Self {
            tracy_gpu,
            full_pools,
            timestamp_period_ns: handles.gpu.timestamp_period_ns,
        }
    }

    fn destroy(&mut self, device: &ash::Device) {
        for pool in self.full_pools.drain(..) {
            unsafe {
                device.destroy_query_pool(pool, None);
            }
        }
        self.tracy_gpu = None;
    }

    fn pool(&self, ring_index: usize) -> Option<vk::QueryPool> {
        self.full_pools.get(ring_index).copied()
    }

    fn begin_span(&self, name: &'static str) -> Option<vox_tracy::TracyGpuSpan> {
        self.tracy_gpu
            .as_ref()
            .map(|context| context.begin_span(name))
    }

    fn collect_batch(
        &mut self,
        device: &ash::Device,
        shared: &VoxelEngineShared,
        batch_slot_index: usize,
        spans: Vec<(u32, u32, vox_tracy::TracyGpuSpan)>,
    ) {
        let Some(&pool) = self.full_pools.get(batch_slot_index) else {
            return;
        };
        let mut raw = [[0u64; 2]; COMPUTE_GPU_QUERY_COUNT as usize];
        let query_result = unsafe {
            device.get_query_pool_results(
                pool,
                0,
                &mut raw,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WITH_AVAILABILITY,
            )
        };
        if !matches!(query_result, Ok(()) | Err(vk::Result::NOT_READY)) {
            return;
        }
        let read_us = |start_q: u32, end_q: u32| -> Option<f64> {
            let start = raw[start_q as usize];
            let end = raw[end_q as usize];
            if start[1] != 0 && end[1] != 0 && end[0] >= start[0] {
                Some((end[0] - start[0]) as f64 * self.timestamp_period_ns / 1000.0)
            } else {
                None
            }
        };
        if let Some(generate_us) = read_us(COMPUTE_QUERY_GENERATE_START, COMPUTE_QUERY_GENERATE_END)
        {
            shared
                .last_generate_us_bits
                .store(generate_us.to_bits(), Ordering::Relaxed);
        }
        if let Some(pack_us) = read_us(COMPUTE_QUERY_PACK_START, COMPUTE_QUERY_PACK_END) {
            shared
                .last_pack_us_bits
                .store(pack_us.to_bits(), Ordering::Relaxed);
        }
        let mut ready_spans = Vec::with_capacity(spans.len());
        let mut max_timestamp: Option<i64> = None;
        for (start_q, end_q, span) in spans {
            let start = raw[start_q as usize];
            let end = raw[end_q as usize];
            if start[1] != 0 && end[1] != 0 && end[0] >= start[0] {
                let start_ts = start[0] as i64;
                let end_ts = end[0] as i64;
                ready_spans.push((span, start_ts, end_ts));
                max_timestamp = Some(max_timestamp.map_or(end_ts, |current| current.max(end_ts)));
            }
        }
        vox_tracy::upload_monotonic_gpu_spans(&ready_spans);
        if let Some(latest_ts) = max_timestamp
            && let Some(context) = self.tracy_gpu.as_ref()
        {
            context.sync_gpu_time(latest_ts);
        }
    }
}

pub(crate) fn worker_thread_process(
    shared: Arc<VoxelEngineShared>,
    handles: WorkerGpuHandles,
    mut state: WorkerState,
) {
    vox_tracy::set_thread_name("voxel_worker");
    let mut submitted_batch_count: u64 = 0;
    let mut compute_telemetry =
        ComputeGpuTelemetry::create(&handles, state.config.batches_in_flight as usize);
    #[cfg(debug_assertions)]
    let mut journal_capture = crate::debug::journal::world_capture::WorldCapture::default();

    loop {
        if shared.worker_stop_requested.load(Ordering::Acquire) {
            break;
        }
        service_region_commands(&shared, &mut state);
        service_biome_probes(&shared, &handles);
        #[cfg(debug_assertions)]
        crate::debug::api::world_queries::service_world_queries(&shared, &state);
        worker_service_frame(&shared, &handles, &mut state, &mut compute_telemetry);
        let submitted_full = worker_try_submit_full_batch(
            &shared,
            &handles,
            &mut state,
            &mut submitted_batch_count,
            &mut compute_telemetry,
        );
        #[cfg(debug_assertions)]
        journal_capture.capture_new_tick(&shared, &state);

        let camera_chunk =
            unpack_chunk_coordinate(shared.requested_camera_packed.load(Ordering::Acquire));
        let full_cursor_active = !state.streaming_cursor.center_initialized
            || state.streaming_cursor.center != camera_chunk
            || !state.streaming_cursor.pending_unload.is_empty()
            || (state.streaming_cursor.position < state.streaming_cursor.offsets.len()
                && !state.free_storage_slots.is_empty());
        let vegetation_has_work = state
            .vegetation
            .as_ref()
            .is_some_and(VegetationManager::has_work);
        if submitted_full
            || full_cursor_active
            || vegetation_has_work
            || shared.biome_probe_bridge.has_pending()
            || state.coarse_lod.has_work(camera_chunk)
        {
            continue;
        }
        let has_full_in_flight = !state.submitted_batches.is_empty()
            || !state.retiring_compute_slots.is_empty()
            || !state.retiring_slots.is_empty();
        let has_coarse_in_flight = state.coarse_lod.has_in_flight_batches();
        let has_vegetation_in_flight = state
            .vegetation
            .as_ref()
            .is_some_and(VegetationManager::has_in_flight);
        if has_full_in_flight || has_vegetation_in_flight {
            shared.streaming_idle.store(false, Ordering::Release);
            worker_wait_for_work(&shared, Duration::from_millis(1), false, &state);
        } else if has_coarse_in_flight {
            shared.streaming_idle.store(false, Ordering::Release);
            worker_wait_for_work(&shared, Duration::from_millis(4), false, &state);
        } else {
            let idle = state.pending_task_count == 0 && state.pending_export_tasks.is_empty();
            shared.streaming_idle.store(idle, Ordering::Release);
            worker_wait_for_work(&shared, Duration::from_millis(2), true, &state);
        }
    }
    if let Some(last_batch) = state.submitted_batches.back() {
        let semaphores = [handles.gpu.compute_timeline];
        let values = [last_batch.compute_timeline_value];
        let wait_info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let _ = unsafe {
            handles
                .gpu
                .device
                .wait_semaphores(&wait_info, 5_000_000_000)
        };
    }
    shared.region_commands.lock().clear();
    #[cfg(debug_assertions)]
    journal_capture.capture_final(&shared, &state);
    state.coarse_lod.wait_all_in_flight(&handles);
    if let Some(vegetation) = &state.vegetation {
        vegetation.wait_all_in_flight();
    }
    compute_telemetry.destroy(&handles.gpu.device);
}

fn service_biome_probes(shared: &VoxelEngineShared, handles: &WorkerGpuHandles) {
    let tiles = shared.biome_probe_bridge.take_pending(2);
    if tiles.is_empty() {
        return;
    }
    let _zone = vox_tracy::zone_span("biome_probe_service");
    let tile_size = crate::biome_lookup::BIOME_TILE_SIZE;
    let stride = crate::biome_lookup::BIOME_SAMPLE_STRIDE;
    let mut coords = Vec::with_capacity(tiles.len() * 64);
    for tile in &tiles {
        let origin_x = tile[0] * tile_size;
        let origin_z = tile[1] * tile_size;
        for gz in 0..8i32 {
            for gx in 0..8i32 {
                coords.push([origin_x + gx * stride, origin_z + gz * stride]);
            }
        }
    }
    let probed = handles.probe_worldgen_columns(&coords);
    for (tile_index, tile) in tiles.into_iter().enumerate() {
        let base = tile_index * 64;
        let mut samples = Box::new(
            [crate::biome_lookup::BiomeColumnSample {
                height: 0,
                biome_index: 0,
            }; 64],
        );
        for sample_index in 0..64 {
            if let Some(&(height, biome_index)) = probed.get(base + sample_index) {
                samples[sample_index] = crate::biome_lookup::BiomeColumnSample {
                    height,
                    biome_index,
                };
            }
        }
        shared.biome_probe_bridge.publish_result(tile, samples);
    }
}

fn service_region_commands(shared: &VoxelEngineShared, state: &mut WorkerState) {
    let commands = std::mem::take(&mut *shared.region_commands.lock());
    let mut has_new_regions = false;
    for command in commands {
        match command {
            RegionCommand::Restore {
                region,
                edits,
                player_blocks,
                spawned_structures,
            } => {
                let _zone = vox_tracy::zone_span("save_region_restore");
                state.world_edits.restore(edits);
                if !player_blocks.is_empty() {
                    state.block_provenance.restore(player_blocks);
                    *shared.provenance_snapshot.write() =
                        state.block_provenance.published_snapshot();
                    state.block_provenance.publish_telemetry();
                }
                if !spawned_structures.is_empty() {
                    shared
                        .multiblock
                        .lock()
                        .restore_spawned_structures(&spawned_structures);
                }
                state.region_gate.open(region);
                has_new_regions = true;
            }
            RegionCommand::Close { region } => state.region_gate.begin_closing(region),
            RegionCommand::Reopen { region } => {
                state.region_gate.open(region);
                has_new_regions = true;
            }
            RegionCommand::Extract { region, reply } => {
                let _zone = vox_tracy::zone_span("save_region_extract");
                state.region_gate.close(region);
                let _ = reply.send(VoxelCapture {
                    chunks: state.world_edits.extract_region(region),
                    player_blocks: state.block_provenance.extract_region(region),
                    spawned_structures: shared.multiblock.lock().extract_spawned_structures(region),
                });
                *shared.provenance_snapshot.write() =
                    state.block_provenance.published_snapshot();
                state.block_provenance.publish_telemetry();
            }
            RegionCommand::Capture { reply } => {
                let capture = collect_voxel_capture(
                    &state.world_edits,
                    &shared.edit,
                    &shared.multiblock,
                    &state.block_provenance,
                );
                let _ = reply.send(capture);
            }
        }
    }
    if has_new_regions {
        state.streaming_cursor.position = 0;
        state.coarse_lod.restart_streaming();
    }
    report_quiet_regions(shared, state);
}

fn report_quiet_regions(shared: &VoxelEngineShared, state: &mut WorkerState) {
    let is_unloading = !state.streaming_cursor.pending_unload.is_empty()
        || state.streaming_cursor.center != state.last_camera_chunk
        || !state.coarse_lod.is_streamed_around(state.last_camera_chunk);
    if !state.region_gate.has_closing() || is_unloading {
        return;
    }
    let active_chunks = &state.active_chunks;
    let coarse_lod = &state.coarse_lod;
    let reach = i64::from(STRUCTURE_REACH_CHUNKS);
    let quiet_regions = state.region_gate.take_quiet(|region| {
        !active_chunks
            .keys()
            .any(|&chunk| squared_distance_to_region(chunk, region) <= 3 * reach * reach)
            && !coarse_lod.has_records_in(|chunk| region_of_chunk(chunk) == region)
    });
    if !quiet_regions.is_empty() {
        shared.quiet_regions.lock().extend(quiet_regions);
    }
}

fn worker_wait_for_work(
    shared: &VoxelEngineShared,
    timeout: Duration,
    check_empty_queues: bool,
    state: &WorkerState,
) {
    let mut guard = shared.wake_mutex.lock();
    let mut can_wait = !shared.worker_stop_requested.load(Ordering::Acquire);
    if check_empty_queues {
        can_wait = can_wait
            && state.pending_task_count == 0
            && state.pending_export_tasks.is_empty()
            && state.pending_empty_transitions.is_empty();
    }
    if can_wait {
        shared.worker_sleeping.store(true, Ordering::Release);
        if !shared.worker_wake_pending.swap(false, Ordering::AcqRel) {
            let _ = shared.wake_condvar.wait_for(&mut guard, timeout);
        }
        shared.worker_sleeping.store(false, Ordering::Release);
    }
}

fn worker_service_frame(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
    compute_telemetry: &mut ComputeGpuTelemetry,
) {
    let frame_value = shared.requested_frame.load(Ordering::Acquire);
    if frame_value == 0 {
        return;
    }
    let camera_chunk =
        unpack_chunk_coordinate(shared.requested_camera_packed.load(Ordering::Acquire));

    {
        let _zone = vox_tracy::zone_span("service_completions");
        service_completions(shared, handles, state, compute_telemetry);
    }

    if state.last_camera_chunk != camera_chunk {
        state.visible_set_initialized = false;
        state.coarse_lod.invalidate_visible_cache();
    }
    state.last_camera_chunk = camera_chunk;
    light_grid_recenter(state, handles.chunk_grid_ptr, camera_chunk);

    {
        let _zone = vox_tracy::zone_span("streaming_slice");
        streaming_cursor_advance(shared, handles, state, camera_chunk);
    }

    service_hydrology(shared, handles, state, camera_chunk);
    service_large_areas(shared, state);

    if let Some(vegetation) = &mut state.vegetation {
        let settled_water = state
            .hydrology
            .as_ref()
            .map(WorkerHydrology::settled_water)
            .unwrap_or_default();
        vegetation.update(
            &shared.multiblock,
            camera_chunk,
            &settled_water,
            |coordinate| {
                state
                    .hydrology
                    .as_ref()
                    .is_none_or(|hydrology| hydrology.is_water_ready(coordinate))
                    && state.large_areas.is_ready(&shared.multiblock, coordinate)
            },
        );
        for coordinate in vegetation.take_dirty_coarse() {
            state.coarse_lod.mark_dirty(coordinate);
        }
    }

    {
        let _zone = vox_tracy::zone_span("mirror_service");
        #[cfg(debug_assertions)]
        let pins_expired = shared
            .debug_port
            .mirror_pins
            .remove_expired(std::time::Instant::now());
        #[cfg(not(debug_assertions))]
        let pins_expired = false;
        if pins_expired
            || camera_chunk != state.last_mirror_camera_chunk
            || state.world_revision != state.last_mirror_world_revision
        {
            mirror_update_bubble(shared, state, camera_chunk);
            state.last_mirror_camera_chunk = camera_chunk;
            state.last_mirror_world_revision = state.world_revision;
        }
        mirror_service_retries(shared, state);
        drain_physics_mirror_requests(shared, state);
    }

    apply_ready_vegetation(shared, state);
    apply_cave_life(shared, state, camera_chunk);
    edit_service(shared, handles, state);

    if state.coarse_lod.should_update(handles, camera_chunk) {
        state.coarse_lod.update(
            shared,
            handles,
            &state.active_chunks,
            frame_value,
            camera_chunk,
            &state.world_edits,
            state.vegetation.as_mut(),
            |coordinate| {
                is_terrain_ready(state.hydrology.as_ref(), coordinate)
                    && state.large_areas.is_ready(&shared.multiblock, coordinate)
                    && state.region_gate.is_chunk_open(coordinate)
            },
        );
    }

    if state.last_empty_log_instant.elapsed().as_secs_f64() >= 5.0 {
        log_empty_stats(state);
    }

    if state.has_published
        && state.published_camera_chunk == camera_chunk
        && frame_value == state.last_published_request_frame
        && !state.coarse_lod.has_active_transitions()
    {
        return;
    }

    let current_bump = shared.publish_bump.load(Ordering::Acquire);
    let publish_required = !state.has_published
        || state.published_camera_chunk != camera_chunk
        || state.published_revision != state.world_revision
        || state.published_coarse_revision != state.coarse_lod.world_revision
        || state.coarse_lod.has_active_transitions()
        || state.consumed_publish_bump != current_bump;
    if !publish_required {
        return;
    }

    let chosen_slot = {
        let latest_guard = shared.frame_mutex.lock();
        let mut found = None;
        for slot_index in 0..PUBLISH_SNAPSHOT_SLOT_COUNT {
            if Some(slot_index) != *latest_guard {
                let slot_guard = shared.publish_slots[slot_index].lock();
                if slot_guard.active_leases.load(Ordering::Acquire) == 0 {
                    found = Some(slot_index);
                    break;
                }
            }
        }
        found
    };

    let Some(slot_index) = chosen_slot else {
        return;
    };

    {
        let _zone = vox_tracy::zone_span("publish_world");
        let mut slot_guard = shared.publish_slots[slot_index].lock();
        let visible_count = publish_visible(state, &mut slot_guard.visible_entries);
        let coarse_visible_count = state.coarse_lod.publish_visible(
            &mut slot_guard.coarse_visible_entries,
            &state.active_chunks,
            camera_chunk,
        );
        let publish_id = state.next_publish_id;
        state.next_publish_id += 1;
        slot_guard.meta = WorldSnapshotMeta {
            publish_id,
            published_frame: frame_value,
            visible_count,
            coarse_visible_count,
            loaded_count: state.active_chunks.len() as u32,
            compute_value: state.highest_completed_compute_value,
            coarse_compute_value: state.coarse_lod.highest_completed_value,
            camera_chunk,
            light_grid_min: state.light_grid_min,
            world_revision: state.world_revision,
            empty_chunks_active: state.empty_chunks_active as u32,
            slots_saved_total: state.slots_saved_total,
        };
    }

    {
        let mut latest_guard = shared.frame_mutex.lock();
        *latest_guard = Some(slot_index);
    }

    state.published_camera_chunk = camera_chunk;
    state.published_revision = state.world_revision;
    state.published_coarse_revision = state.coarse_lod.world_revision;
    state.consumed_publish_bump = current_bump;
    state.last_published_request_frame = frame_value;
    state.has_published = true;
}

fn service_completions(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
    compute_telemetry: &mut ComputeGpuTelemetry,
) {
    if !state.submitted_batches.is_empty() || !state.retiring_compute_slots.is_empty() {
        let completed_compute = unsafe {
            handles
                .gpu
                .device
                .get_semaphore_counter_value(handles.gpu.compute_timeline)
                .unwrap_or(0)
        };

        let mut completed_count = 0usize;
        while state
            .submitted_batches
            .front()
            .is_some_and(|batch| batch.compute_timeline_value <= completed_compute)
        {
            let Some(batch) = state.submitted_batches.pop_front() else {
                break;
            };
            compute_telemetry.collect_batch(
                &handles.gpu.device,
                shared,
                batch.batch_slot_index,
                batch.gpu_spans,
            );
            let vision_radius_squared =
                (state.config.full_radius_vision as i64) * (state.config.full_radius_vision as i64);
            let mut activated_chunks: Vec<ChunkCoordinate> = Vec::new();

            for task in &batch.tasks {
                let mut to_empty = false;
                if let Some(record) = state.active_chunks.get_mut(&task.coordinate)
                    && record.state == ChunkState::Generating
                    && record.storage_slot_index == task.storage_slot_index
                    && record.generation == task.generation
                {
                    let flags = unsafe {
                        *handles
                            .chunk_result_flags_ptr
                            .add(task.storage_slot_index as usize)
                    };
                    if (flags & CHUNK_FLAG_EMPTY) != 0 && !task.keep_slot_if_empty {
                        to_empty = true;
                    } else {
                        record.state = ChunkState::Cached;
                        #[cfg(debug_assertions)]
                        crate::debug::journal::vram_capture::mark_changed_slots([
                            task.storage_slot_index,
                        ]);
                        if task.keep_slot_if_empty {
                            shared.edit.lock().force_next_flush = true;
                        }
                        shared.lifecycle_events.lock().push_back(
                            WorldLifecycleEvent::ChunkLoaded {
                                coordinate: task.coordinate,
                            },
                        );
                        let in_vision =
                            calculate_squared_distance(state.last_camera_chunk, task.coordinate)
                                <= vision_radius_squared;
                        if in_vision {
                            record.state = ChunkState::Renderable;
                        }
                        full_link_slot_neighbors(state, task.coordinate, task.storage_slot_index);
                        light_grid_publish(
                            state.light_grid_min,
                            handles.chunk_grid_ptr,
                            task.coordinate,
                            task.storage_slot_index,
                        );
                        if in_vision {
                            visible_set_add(state, task.coordinate, task.storage_slot_index);
                        }
                        activated_chunks.push(task.coordinate);
                        state.coarse_lod.full_chunk_changed(task.coordinate);
                    }
                }

                if task.mirror_ring_slot >= 0 {
                    handles.invalidate_mirror_export_ring();
                    let active_matches = state
                        .active_chunks
                        .get(&task.coordinate)
                        .map(|rec| {
                            rec.generation == task.generation
                                && rec.storage_slot_index == task.storage_slot_index
                        })
                        .unwrap_or(false);
                    let base = (task.mirror_ring_slot as usize) * CHUNK_VOXEL_COUNT;
                    let export_slice = unsafe {
                        std::slice::from_raw_parts(
                            handles.mirror_export_ring_ptr.add(base),
                            CHUNK_VOXEL_COUNT,
                        )
                    };
                    shared.mirror.write().materialize_from_ring(
                        task.coordinate,
                        task.generation,
                        task.mirror_ring_slot,
                        active_matches,
                        export_slice,
                        &shared.solid_table,
                    );
                    if active_matches {
                        shared.fluid_bridge.enqueue_rehydrate(task.coordinate);
                    }
                }

                if to_empty {
                    if let Some(record) = state.active_chunks.get_mut(&task.coordinate) {
                        record.state = ChunkState::Empty;
                        record.storage_slot_index = SLOT_INDEX_INVALID;
                    }
                    state.coarse_lod.full_chunk_changed(task.coordinate);
                    state.free_storage_slots.push(task.storage_slot_index);
                    state.empty_chunks_active += 1;
                    state.slots_saved_total += 1;
                }
            }

            if !activated_chunks.is_empty() {
                let mut pending_mutations = Vec::new();
                {
                    let mut multiblock = shared.multiblock.lock();
                    for coordinate in activated_chunks {
                        pending_mutations.extend(multiblock.on_chunk_activated(coordinate));
                        multiblock.reactivate_spawned_structures(coordinate, &state.world_edits);
                    }
                }
                if !pending_mutations.is_empty() {
                    let mut edit_guard = shared.edit.lock();
                    for mutation in pending_mutations {
                        edit_guard.enqueue(mutation.world_voxel, mutation.block_id as u32);
                    }
                    edit_guard.force_next_flush = true;
                }
            }

            state.highest_completed_compute_value = state
                .highest_completed_compute_value
                .max(batch.compute_timeline_value);
            completed_count += 1;
        }

        if completed_count > 0 {
            state.world_revision += 1;
        }

        let mut index = state.retiring_compute_slots.len();
        while index > 0 {
            index -= 1;
            if state.retiring_compute_slots[index].release_timeline_value <= completed_compute {
                let retired = state.retiring_compute_slots.swap_remove(index);
                state.free_storage_slots.push(retired.storage_slot_index);
            }
        }
    }

    if !state.retiring_slots.is_empty() {
        let completed_graphics = unsafe {
            handles
                .gpu
                .device
                .get_semaphore_counter_value(handles.gpu.graphics_timeline)
                .unwrap_or(0)
        };
        let completed_coarse = unsafe {
            handles
                .gpu
                .device
                .get_semaphore_counter_value(handles.gpu.coarse_timeline)
                .unwrap_or(0)
        };
        let mut index = state.retiring_slots.len();
        while index > 0 {
            index -= 1;
            if state.retiring_slots[index].is_released(completed_graphics, completed_coarse) {
                let retired = state.retiring_slots.swap_remove(index);
                state.free_storage_slots.push(retired.storage_slot_index);
            }
        }
    }
}

fn streaming_cursor_advance(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
    camera_chunk: ChunkCoordinate,
) {
    if !state.streaming_cursor.center_initialized {
        state.streaming_cursor.center = camera_chunk;
        state.streaming_cursor.center_initialized = true;
    }

    let slice_start = Instant::now();
    let mut new_tasks = Vec::new();
    let mut slots_exhausted = false;
    let generation_radius_squared =
        (state.config.full_radius_generation as i64) * (state.config.full_radius_generation as i64);
    let unload_radius_squared =
        (state.config.full_radius_unload as i64) * (state.config.full_radius_unload as i64);

    while let Some(coordinate) = state.streaming_cursor.pending_unload.pop() {
        streaming_unload_chunk(shared, handles, state, coordinate);
        if slice_start.elapsed().as_secs_f64() * 1000.0 >= STREAMING_SLICE_BUDGET_MS {
            break;
        }
    }

    while state.streaming_cursor.pending_unload.is_empty()
        && state.streaming_cursor.position < state.streaming_cursor.offsets.len()
    {
        let offset = state.streaming_cursor.offsets[state.streaming_cursor.position];
        state.streaming_cursor.position += 1;
        let coordinate = [
            state.streaming_cursor.center[0] + offset[0],
            state.streaming_cursor.center[1] + offset[1],
            state.streaming_cursor.center[2] + offset[2],
        ];
        let distance_squared = calculate_squared_distance([0, 0, 0], offset);
        if distance_squared <= generation_radius_squared
            && !state.active_chunks.contains_key(&coordinate)
            && is_terrain_ready(state.hydrology.as_ref(), coordinate)
            && state.large_areas.is_ready(&shared.multiblock, coordinate)
            && state.region_gate.is_structure_reach_open(coordinate)
        {
            if let Some(slot) = state.free_storage_slots.pop() {
                state.slot_generations[slot as usize] =
                    state.slot_generations[slot as usize].wrapping_add(1);
                let generation = state.slot_generations[slot as usize];
                state.active_chunks.insert(
                    coordinate,
                    ChunkRecord {
                        state: ChunkState::Generating,
                        storage_slot_index: slot,
                        generation,
                    },
                );
                new_tasks.push(GenerationTask {
                    coordinate,
                    storage_slot_index: slot,
                    generation,
                    mirror_ring_slot: -1,
                    export_only: false,
                    clear_empty: false,
                    keep_slot_if_empty: false,
                    enqueued_instant: Instant::now(),
                });
            } else {
                slots_exhausted = true;
            }
        } else if distance_squared > unload_radius_squared
            && state.active_chunks.contains_key(&coordinate)
        {
            streaming_unload_chunk(shared, handles, state, coordinate);
        }

        if state
            .streaming_cursor
            .position
            .is_multiple_of(STREAMING_TICK_INTERVAL)
            && slice_start.elapsed().as_secs_f64() * 1000.0 >= STREAMING_SLICE_BUDGET_MS
        {
            break;
        }
    }

    if state.streaming_cursor.pending_unload.is_empty() {
        if state.streaming_cursor.center != camera_chunk {
            let to_unload: Vec<ChunkCoordinate> = state
                .active_chunks
                .keys()
                .copied()
                .filter(|&coord| {
                    calculate_squared_distance(camera_chunk, coord) > unload_radius_squared
                })
                .collect();
            state.streaming_cursor.pending_unload.extend(to_unload);
            state.streaming_cursor.center = camera_chunk;
            state.streaming_cursor.position = 0;
        } else if state.streaming_cursor.position == state.streaming_cursor.offsets.len()
            && state.slots_starved
            && !state.free_storage_slots.is_empty()
        {
            state.streaming_cursor.position = 0;
        }
    }

    if slots_exhausted && !state.slots_starved {
        warn!("Pool de slots de chunk esgotado; novas requisicoes aguardam reciclagem");
    }
    state.slots_starved = slots_exhausted;

    if !new_tasks.is_empty() {
        if !state.task_bucket_initialized {
            state.task_bucket_center = camera_chunk;
            state.task_bucket_initialized = true;
        }
        for task in new_tasks {
            let bucket_index = task_bucket_index(task.coordinate, state.task_bucket_center);
            state.task_buckets[bucket_index].push(task);
            state.pending_task_count += 1;
        }
    }
}

fn service_hydrology(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
    camera_chunk: ChunkCoordinate,
) {
    let Some(hydrology) = &mut state.hydrology else {
        return;
    };
    if !hydrology.needs_update(camera_chunk) {
        return;
    }
    let _zone = vox_tracy::zone_span("hydrology_window_update");
    let is_streamed = state.streaming_cursor.center == camera_chunk
        && state.streaming_cursor.pending_unload.is_empty()
        && state.coarse_lod.is_streamed_around(camera_chunk);
    let completed_graphics = unsafe {
        handles
            .gpu
            .device
            .get_semaphore_counter_value(handles.gpu.graphics_timeline)
            .unwrap_or(0)
    };
    let requested_frame = shared.requested_frame.load(Ordering::Acquire);
    let timeline = RegionReleaseTimeline {
        completed_value: completed_graphics,
        next_release_value: completed_graphics.max(requested_frame)
            + u64::from(state.config.frames_in_flight),
    };
    let change = hydrology.update(camera_chunk, timeline, &shared.multiblock, |region| {
        is_streamed
            && !state.coarse_lod.reads_region(region)
            && !state
                .vegetation
                .as_ref()
                .is_some_and(|vegetation| vegetation.reads_region(region))
            && !state
                .submitted_batches
                .iter()
                .flat_map(|batch| &batch.tasks)
                .any(|task| chunk_reads_region(task.coordinate, region))
    });
    if change.has_new_terrain {
        state.streaming_cursor.position = 0;
        state.coarse_lod.restart_streaming();
    }
    if (change.has_new_terrain || change.has_new_water)
        && let Some(vegetation) = &mut state.vegetation
    {
        vegetation.restart();
    }
}

fn service_large_areas(shared: &VoxelEngineShared, state: &mut WorkerState) {
    if !state.large_areas.collect(&shared.multiblock) {
        return;
    }
    state.streaming_cursor.position = 0;
    state.coarse_lod.restart_streaming();
    if let Some(vegetation) = &mut state.vegetation {
        vegetation.restart();
    }
}

fn is_terrain_ready(hydrology: Option<&WorkerHydrology>, coordinate: ChunkCoordinate) -> bool {
    hydrology.is_none_or(|hydrology| hydrology.is_chunk_ready(coordinate))
}

fn streaming_unload_chunk(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
    coordinate: ChunkCoordinate,
) {
    let Some(record) = state.active_chunks.remove(&coordinate) else {
        return;
    };
    state.coarse_lod.full_chunk_changed(coordinate);
    if record.state == ChunkState::Cached || record.state == ChunkState::Renderable {
        shared
            .lifecycle_events
            .lock()
            .push_back(WorldLifecycleEvent::ChunkUnloaded { coordinate });
        shared.multiblock.lock().on_chunk_unloaded(coordinate);
    }
    light_grid_publish(
        state.light_grid_min,
        handles.chunk_grid_ptr,
        coordinate,
        SLOT_INDEX_INVALID,
    );
    if record.state == ChunkState::Cached || record.state == ChunkState::Renderable {
        full_unlink_slot_neighbors(state, coordinate, record.storage_slot_index);
    }
    if record.state == ChunkState::Renderable {
        state.world_revision += 1;
    }
    if record.state == ChunkState::Generating {
        retire_generating_slot(shared, state, coordinate, &record);
    } else if record.state != ChunkState::Empty {
        let completed_graphics = unsafe {
            handles
                .gpu
                .device
                .get_semaphore_counter_value(handles.gpu.graphics_timeline)
                .unwrap_or(0)
        };
        let requested_frame = shared.requested_frame.load(Ordering::Acquire);
        let safe_frame = completed_graphics.max(requested_frame);
        state.retiring_slots.push(RetiringSlot {
            storage_slot_index: record.storage_slot_index,
            release_frame_value: safe_frame + state.config.frames_in_flight as u64,
            release_coarse_value: state
                .coarse_lod
                .full_slot_release_value(record.storage_slot_index),
        });
    }
    visible_set_remove(state, coordinate);
}

fn retire_generating_slot(
    shared: &VoxelEngineShared,
    state: &mut WorkerState,
    coordinate: ChunkCoordinate,
    record: &ChunkRecord,
) {
    if let Some(discarded) = take_queued_task(&mut state.task_buckets, coordinate, record) {
        if discarded.mirror_ring_slot >= 0 {
            release_discarded_ring(&mut shared.mirror.write(), &discarded);
        }
        state.pending_task_count -= 1;
        state.free_storage_slots.push(record.storage_slot_index);
        return;
    }

    for batch in &state.submitted_batches {
        if batch
            .tasks
            .iter()
            .any(|task| task_matches(task, coordinate, record))
        {
            state.retiring_compute_slots.push(RetiringComputeSlot {
                storage_slot_index: record.storage_slot_index,
                release_timeline_value: batch.compute_timeline_value,
            });
            return;
        }
    }

    state.free_storage_slots.push(record.storage_slot_index);
}

fn take_queued_task(
    task_buckets: &mut [Vec<GenerationTask>],
    coordinate: ChunkCoordinate,
    record: &ChunkRecord,
) -> Option<GenerationTask> {
    task_buckets.iter_mut().find_map(|bucket| {
        let index = bucket
            .iter()
            .position(|task| task_matches(task, coordinate, record))?;
        Some(bucket.swap_remove(index))
    })
}

fn next_batch_kind(
    last_kind: Option<BatchKind>,
    pending_exports: usize,
    pending_generation: usize,
) -> Option<BatchKind> {
    match (pending_exports > 0, pending_generation > 0) {
        (false, false) => None,
        (true, false) => Some(BatchKind::MirrorExport),
        (false, true) => Some(BatchKind::Generation),
        (true, true) if last_kind == Some(BatchKind::MirrorExport) => Some(BatchKind::Generation),
        (true, true) => Some(BatchKind::MirrorExport),
    }
}

fn mirror_retained_squared_distance(radius_simulation: u32) -> i64 {
    let radius = i64::from(radius_simulation);
    (radius * radius).max(MIRROR_RETAINED_MIN_SQUARED_DISTANCE)
}

fn discard_unwanted_exports(pending_exports: &mut Vec<GenerationTask>, mirror: &mut MirrorManager) {
    pending_exports.retain(|task| {
        let is_wanted = mirror
            .pages
            .get(&task.coordinate)
            .is_some_and(|&page_index| mirror.pool[page_index].ring_slot == task.mirror_ring_slot);
        if !is_wanted {
            mirror.release_ring(task.mirror_ring_slot, task.coordinate, task.generation);
        }
        is_wanted
    });
}

fn release_discarded_ring(mirror: &mut MirrorManager, discarded: &GenerationTask) {
    let ring_slot = discarded.mirror_ring_slot;
    mirror.release_ring(ring_slot, discarded.coordinate, discarded.generation);
    if let Some(&page_index) = mirror.pages.get(&discarded.coordinate)
        && mirror.pool[page_index].ring_slot == ring_slot
    {
        mirror.pool[page_index].ring_slot = -1;
        mirror.pending_retry_count.fetch_add(1, Ordering::AcqRel);
    }
}

fn worker_try_submit_full_batch(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
    submitted_batch_count: &mut u64,
    compute_telemetry: &mut ComputeGpuTelemetry,
) -> bool {
    if *submitted_batch_count >= state.config.batches_in_flight as u64 {
        let completed_compute = unsafe {
            handles
                .gpu
                .device
                .get_semaphore_counter_value(handles.gpu.compute_timeline)
                .unwrap_or(0)
        };
        let required_value = *submitted_batch_count - state.config.batches_in_flight as u64 + 1;
        if completed_compute < required_value {
            return false;
        }
    }

    let Some(batch_kind) = next_batch_kind(
        state.last_batch_kind,
        state.pending_export_tasks.len(),
        state.pending_task_count,
    ) else {
        return false;
    };

    let _iteration_zone = vox_tracy::zone_span("worker_iteration");
    let export_only = batch_kind == BatchKind::MirrorExport;
    let target_batch_size = state.config.chunks_per_batch as usize;
    let mut claimed_tasks = Vec::with_capacity(target_batch_size);
    if export_only {
        claimed_tasks.extend(
            std::iter::from_fn(|| state.pending_export_tasks.pop()).take(target_batch_size),
        );
    } else {
        pending_tasks_rebucket(state, state.last_camera_chunk);
        for bucket_index in 0..TASK_DISTANCE_BUCKET_COUNT {
            let bucket = &mut state.task_buckets[bucket_index];
            while let Some(task) = bucket.pop() {
                claimed_tasks.push(task);
                state.pending_task_count -= 1;
                if claimed_tasks.len() >= target_batch_size {
                    break;
                }
            }
            if claimed_tasks.len() >= target_batch_size {
                break;
            }
        }
    }
    if claimed_tasks.is_empty() {
        return false;
    }
    state.last_batch_kind = Some(batch_kind);

    let assigned_timeline = *submitted_batch_count + 1;
    let ring_index = (*submitted_batch_count % state.config.batches_in_flight as u64) as usize;
    let job_offset = ring_index * (state.config.chunks_per_batch as usize);

    for (index, task) in claimed_tasks.iter().enumerate() {
        let job = ChunkGenerationJob {
            chunk_world_origin: [
                task.coordinate[0] * CHUNK_SIZE,
                task.coordinate[1] * CHUNK_SIZE,
                task.coordinate[2] * CHUNK_SIZE,
            ],
            storage_slot_index: task.storage_slot_index,
            mirror_ring_slot: task.mirror_ring_slot,
            generation_flags: if task.clear_empty {
                CHUNK_GEN_FLAG_CLEAR_EMPTY
            } else {
                0
            },
            padding: [0; 2],
        };
        unsafe {
            *handles.generation_jobs_ptr.add(job_offset + index) = job;
        }
    }

    let batch_chunk_coords: Vec<ChunkCoordinate> = claimed_tasks
        .iter()
        .filter(|task| !task.clear_empty)
        .map(|task| task.coordinate)
        .collect();
    let missing_cells = shared
        .multiblock
        .lock()
        .collect_missing_cell_columns(&batch_chunk_coords);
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

    prepare_large_areas(&shared.multiblock, &batch_chunk_coords);
    let batch_vegetation = claim_batch_vegetation(state, &claimed_tasks);
    let stamp_job_count = shared.multiblock.lock().build_full_batch_stamps(
        ring_index,
        state.config.chunks_per_batch as usize,
        &claimed_tasks,
        &batch_vegetation,
        handles.full_stamp_jobs_ptr,
        handles.full_stamp_edits_ptr,
        &state.world_edits,
    );

    let task_count = claimed_tasks.len() as u32;
    let command_buffer = handles.compute_command_buffers[ring_index];
    let query_pool = compute_telemetry.pool(ring_index);
    let mut gpu_spans = Vec::with_capacity(4);
    unsafe {
        handles
            .gpu
            .device
            .reset_command_buffer(command_buffer, vk::CommandBufferResetFlags::empty())
            .expect("falha em reset_command_buffer compute");
        let begin_info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        handles
            .gpu
            .device
            .begin_command_buffer(command_buffer, &begin_info)
            .expect("falha em begin_command_buffer compute");

        if let Some(pool) = query_pool {
            handles.gpu.device.cmd_reset_query_pool(
                command_buffer,
                pool,
                0,
                COMPUTE_GPU_QUERY_COUNT,
            );
        }

        let dynamic_offsets = [0u32, 0u32];
        handles.gpu.device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            handles.gpu.compute_pipeline_layout,
            0,
            &[handles.descriptor_set],
            &dynamic_offsets,
        );

        let push_constants = VoxelPushConstants {
            view_projection_matrix: [[0.0; 4]; 4],
            camera_position: [0.0; 3],
            visible_chunk_offset: 0,
            batch_job_offset: job_offset as u32,
            edit_job_offset: job_offset as u32,
            visible_chunk_capacity: state.config.visible_capacity,
            stamp_job_count,
            geometry_address: 0,
        };
        handles.gpu.device.cmd_push_constants(
            command_buffer,
            handles.gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(&push_constants),
        );

        let mut columns_span = None;
        if let Some(pool) = query_pool {
            columns_span = compute_telemetry.begin_span("WorldgenColumns2D");
            handles.gpu.device.cmd_write_timestamp2(
                command_buffer,
                vk::PipelineStageFlags2::TOP_OF_PIPE,
                pool,
                COMPUTE_QUERY_COLUMNS_START,
            );
        }

        handles.gpu.device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            handles.worldgen_columns_pipeline,
        );
        handles
            .gpu
            .device
            .cmd_dispatch(command_buffer, 5, 5, task_count);

        if let Some(pool) = query_pool {
            handles.gpu.device.cmd_write_timestamp2(
                command_buffer,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                pool,
                COMPUTE_QUERY_COLUMNS_END,
            );
            if let Some(mut span) = columns_span {
                span.end_zone();
                gpu_spans.push((COMPUTE_QUERY_COLUMNS_START, COMPUTE_QUERY_COLUMNS_END, span));
            }
        }

        let columns_barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)];
        let dep_columns = vk::DependencyInfo::default().memory_barriers(&columns_barrier);
        handles
            .gpu
            .device
            .cmd_pipeline_barrier2(command_buffer, &dep_columns);

        let mut generate_span = None;
        if let Some(pool) = query_pool {
            generate_span = compute_telemetry.begin_span("GenerateVoxels");
            handles.gpu.device.cmd_write_timestamp2(
                command_buffer,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                pool,
                COMPUTE_QUERY_GENERATE_START,
            );
        }

        handles.gpu.device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            handles.generation_pipeline,
        );
        handles
            .gpu
            .device
            .cmd_dispatch(command_buffer, 4, 4, 4 * task_count);

        if let Some(pool) = query_pool {
            handles.gpu.device.cmd_write_timestamp2(
                command_buffer,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                pool,
                COMPUTE_QUERY_GENERATE_END,
            );
            if let Some(mut span) = generate_span {
                span.end_zone();
                gpu_spans.push((
                    COMPUTE_QUERY_GENERATE_START,
                    COMPUTE_QUERY_GENERATE_END,
                    span,
                ));
            }
        }

        if handles.has_underground_biomes {
            let decorate_barrier = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(
                    vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                )];
            let dep_decorate = vk::DependencyInfo::default().memory_barriers(&decorate_barrier);
            handles
                .gpu
                .device
                .cmd_pipeline_barrier2(command_buffer, &dep_decorate);
            let mut decorate_span = None;
            if let Some(pool) = query_pool {
                decorate_span = compute_telemetry.begin_span("DecorateUnderground");
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_DECORATE_START,
                );
            }
            handles.gpu.device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                handles.decorate_underground_pipeline,
            );
            handles
                .gpu
                .device
                .cmd_dispatch(command_buffer, 4, 4, 4 * task_count);
            if let Some(pool) = query_pool {
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_DECORATE_END,
                );
                if let Some(mut span) = decorate_span {
                    span.end_zone();
                    gpu_spans.push((
                        COMPUTE_QUERY_DECORATE_START,
                        COMPUTE_QUERY_DECORATE_END,
                        span,
                    ));
                }
            }
        }

        if handles.has_ore_rules {
            let ores_barrier = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(
                    vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                )];
            let dep_ores = vk::DependencyInfo::default().memory_barriers(&ores_barrier);
            handles
                .gpu
                .device
                .cmd_pipeline_barrier2(command_buffer, &dep_ores);
            let mut ores_span = None;
            if let Some(pool) = query_pool {
                ores_span = compute_telemetry.begin_span("GenerateOres");
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_ORES_START,
                );
            }
            handles.gpu.device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                handles.generate_ores_pipeline,
            );
            handles
                .gpu
                .device
                .cmd_dispatch(command_buffer, task_count, 1, 1);
            if let Some(pool) = query_pool {
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_ORES_END,
                );
                if let Some(mut span) = ores_span {
                    span.end_zone();
                    gpu_spans.push((COMPUTE_QUERY_ORES_START, COMPUTE_QUERY_ORES_END, span));
                }
            }
        }

        if stamp_job_count > 0 {
            let stamp_barrier = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(
                    vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                )];
            let _stamp_zone = vox_tracy::zone_span("stamp_voxels");
            let dep_stamp = vk::DependencyInfo::default().memory_barriers(&stamp_barrier);
            handles
                .gpu
                .device
                .cmd_pipeline_barrier2(command_buffer, &dep_stamp);
            let mut stamp_span = None;
            if let Some(pool) = query_pool {
                stamp_span = compute_telemetry.begin_span("StampChunkVoxels");
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_STAMP_START,
                );
            }
            handles.gpu.device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                handles.stamp_pipeline,
            );
            handles
                .gpu
                .device
                .cmd_dispatch(command_buffer, stamp_job_count, 1, 1);
            if let Some(pool) = query_pool {
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_STAMP_END,
                );
                if let Some(mut span) = stamp_span {
                    span.end_zone();
                    gpu_spans.push((COMPUTE_QUERY_STAMP_START, COMPUTE_QUERY_STAMP_END, span));
                }
            }
        }

        let has_mirror_export = claimed_tasks.iter().any(|task| task.mirror_ring_slot >= 0);
        if !export_only || has_mirror_export {
            let memory_barrier = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)];
            let dependency_info = vk::DependencyInfo::default().memory_barriers(&memory_barrier);
            handles
                .gpu
                .device
                .cmd_pipeline_barrier2(command_buffer, &dependency_info);
        }

        if !export_only {
            let mut pack_span = None;
            if let Some(pool) = query_pool {
                pack_span = compute_telemetry.begin_span("PackChunk");
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_PACK_START,
                );
            }
            handles.gpu.device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                handles.packing_pipeline,
            );
            handles
                .gpu
                .device
                .cmd_dispatch(command_buffer, task_count, 1, 1);
            if let Some(pool) = query_pool {
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_PACK_END,
                );
                if let Some(mut span) = pack_span {
                    span.end_zone();
                    gpu_spans.push((COMPUTE_QUERY_PACK_START, COMPUTE_QUERY_PACK_END, span));
                }
            }
        }

        if has_mirror_export {
            let mut export_span = None;
            if let Some(pool) = query_pool {
                export_span = compute_telemetry.begin_span("ExportMirror");
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_EXPORT_START,
                );
            }
            handles.gpu.device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                handles.export_mirror_pipeline,
            );
            handles.gpu.device.cmd_dispatch(
                command_buffer,
                (CHUNK_VOXEL_COUNT / MIRROR_EXPORT_VOXELS_PER_GROUP) as u32,
                task_count,
                1,
            );
            if let Some(pool) = query_pool {
                handles.gpu.device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    pool,
                    COMPUTE_QUERY_EXPORT_END,
                );
                if let Some(mut span) = export_span {
                    span.end_zone();
                    gpu_spans.push((COMPUTE_QUERY_EXPORT_START, COMPUTE_QUERY_EXPORT_END, span));
                }
            }
        }

        let host_barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        let host_dependency = vk::DependencyInfo::default().memory_barriers(&host_barrier);
        handles
            .gpu
            .device
            .cmd_pipeline_barrier2(command_buffer, &host_dependency);

        handles
            .gpu
            .device
            .end_command_buffer(command_buffer)
            .expect("falha em end_command_buffer compute");
    }

    *submitted_batch_count += 1;
    state.submitted_batches.push_back(SubmittedBatch {
        compute_timeline_value: assigned_timeline,
        batch_slot_index: ring_index,
        gpu_spans,
        tasks: claimed_tasks,
    });

    let command_infos = [vk::CommandBufferSubmitInfo::default().command_buffer(command_buffer)];
    let signal_infos = [vk::SemaphoreSubmitInfo::default()
        .semaphore(handles.gpu.compute_timeline)
        .value(assigned_timeline)
        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
    let submit_infos = [vk::SubmitInfo2::default()
        .command_buffer_infos(&command_infos)
        .signal_semaphore_infos(&signal_infos)];
    handles
        .gpu
        .queues
        .submit_compute(&handles.gpu.device, &submit_infos, vk::Fence::null())
        .expect("falha em submit_compute");
    true
}

fn pending_tasks_rebucket(state: &mut WorkerState, new_center: ChunkCoordinate) {
    if state.task_bucket_initialized && state.task_bucket_center == new_center {
        return;
    }
    let mut recollected = Vec::with_capacity(state.pending_task_count);
    for bucket in &mut state.task_buckets {
        recollected.append(bucket);
    }
    state.task_bucket_center = new_center;
    state.task_bucket_initialized = true;
    for task in recollected {
        let bucket_index = task_bucket_index(task.coordinate, new_center);
        state.task_buckets[bucket_index].push(task);
    }
}

fn publish_visible(state: &mut WorkerState, destination: &mut [VisibleChunk]) -> u32 {
    let vision_radius_squared =
        (state.config.full_radius_vision as i64) * (state.config.full_radius_vision as i64);
    if !state.visible_set_initialized || state.visible_set_camera != state.last_camera_chunk {
        state.visible_set.clear();
        state.visible_membership.clear();
        let camera_chunk = state.last_camera_chunk;
        let mut candidates = Vec::new();
        for (&coordinate, record) in &mut state.active_chunks {
            if record.state != ChunkState::Cached && record.state != ChunkState::Renderable {
                continue;
            }
            if calculate_squared_distance(camera_chunk, coordinate) <= vision_radius_squared {
                record.state = ChunkState::Renderable;
                candidates.push(VisibleSetEntry {
                    coordinate,
                    storage_slot_index: record.storage_slot_index,
                });
            } else {
                record.state = ChunkState::Cached;
            }
        }
        candidates.sort_by_key(|entry| calculate_squared_distance(camera_chunk, entry.coordinate));
        for (index, entry) in candidates.iter().enumerate() {
            state.visible_membership.insert(entry.coordinate, index);
        }
        state.visible_set = candidates;
        state.visible_set_camera = camera_chunk;
        state.visible_set_initialized = true;
    }

    let mut count = 0usize;
    let visible_snapshot = state.visible_set.clone();
    for entry in visible_snapshot {
        if count >= destination.len() {
            break;
        }
        let distance_squared =
            calculate_squared_distance(state.last_camera_chunk, entry.coordinate);
        let Some((transition_flags, transition_param)) = state
            .coarse_lod
            .full_draw_transition(entry.coordinate, distance_squared)
        else {
            continue;
        };
        destination[count] = VisibleChunk {
            chunk_world_origin: [
                entry.coordinate[0] * CHUNK_SIZE,
                entry.coordinate[1] * CHUNK_SIZE,
                entry.coordinate[2] * CHUNK_SIZE,
            ],
            storage_slot_index: entry.storage_slot_index,
            neighbor_slots: state.slot_neighbors[entry.storage_slot_index as usize],
            padding: [transition_flags, transition_param],
        };
        count += 1;
    }
    count as u32
}

fn visible_set_add(state: &mut WorkerState, coordinate: ChunkCoordinate, storage_slot_index: u32) {
    if let Some(&existing_index) = state.visible_membership.get(&coordinate) {
        state.visible_set[existing_index].storage_slot_index = storage_slot_index;
        return;
    }
    let index = state.visible_set.len();
    state.visible_membership.insert(coordinate, index);
    state.visible_set.push(VisibleSetEntry {
        coordinate,
        storage_slot_index,
    });
}

fn visible_set_remove(state: &mut WorkerState, coordinate: ChunkCoordinate) {
    let Some(index) = state.visible_membership.remove(&coordinate) else {
        return;
    };
    if index < state.visible_set.len() {
        state.visible_set.swap_remove(index);
        if let Some(moved_entry) = state.visible_set.get(index) {
            state
                .visible_membership
                .insert(moved_entry.coordinate, index);
        }
    }
}

fn mirror_update_bubble(
    shared: &VoxelEngineShared,
    state: &mut WorkerState,
    camera_chunk: ChunkCoordinate,
) {
    let sim_radius = state.config.radius_simulation as i32;
    let sim_radius_squared = (sim_radius as i64) * (sim_radius as i64);
    let retained_squared_distance =
        mirror_retained_squared_distance(state.config.radius_simulation);
    let mut mirror = shared.mirror.write();
    let to_forget: Vec<ChunkCoordinate> = mirror
        .pages
        .keys()
        .copied()
        .filter(|&coord| {
            calculate_squared_distance(camera_chunk, coord) > retained_squared_distance
        })
        .collect();
    #[cfg(debug_assertions)]
    let to_forget = to_forget
        .into_iter()
        .filter(|&coord| !shared.debug_port.mirror_pins.contains(coord));
    for coord in to_forget {
        mirror.release_page(coord);
        shared.fluid_bridge.enqueue_dehydrate(coord);
    }
    discard_unwanted_exports(&mut state.pending_export_tasks, &mut mirror);

    for dx in -sim_radius..=sim_radius {
        for dy in -sim_radius..=sim_radius {
            for dz in -sim_radius..=sim_radius {
                if calculate_squared_distance([0, 0, 0], [dx, dy, dz]) > sim_radius_squared {
                    continue;
                }
                let coord = [
                    camera_chunk[0] + dx,
                    camera_chunk[1] + dy,
                    camera_chunk[2] + dz,
                ];
                if mirror.pages.contains_key(&coord) {
                    continue;
                }
                if let Some(&record) = state.active_chunks.get(&coord) {
                    request_mirror_page_locked(
                        &mut mirror,
                        state,
                        &shared.solid_table,
                        coord,
                        record,
                    );
                    if record.state == ChunkState::Empty {
                        shared.fluid_bridge.enqueue_rehydrate(coord);
                    }
                }
            }
        }
    }
}

fn mirror_service_retries(shared: &VoxelEngineShared, state: &mut WorkerState) {
    let mut mirror = shared.mirror.write();
    if mirror.pending_retry_count.load(Ordering::Acquire) == 0 {
        return;
    }
    let pending_coords: Vec<ChunkCoordinate> = mirror
        .pages
        .iter()
        .filter_map(|(&coord, &page_idx)| {
            let page = &mirror.pool[page_idx];
            (page.state == MirrorPageState::PendingReadback && page.ring_slot < 0).then_some(coord)
        })
        .collect();
    let mut remaining = 0i32;
    for coord in pending_coords {
        if let Some(&record) = state.active_chunks.get(&coord) {
            attach_or_schedule_mirror(&mut mirror, state, &shared.solid_table, coord, record);
        }
        if let Some(&page_idx) = mirror.pages.get(&coord) {
            let page = &mirror.pool[page_idx];
            if page.state == MirrorPageState::PendingReadback && page.ring_slot < 0 {
                remaining += 1;
            }
        }
    }
    mirror.set_pending_retry_count(remaining);
}

fn drain_physics_mirror_requests(shared: &VoxelEngineShared, state: &mut WorkerState) {
    let requests: Vec<ChunkCoordinate> = {
        let mut guard = shared.physics_chunk_requests.lock();
        if guard.is_empty() {
            return;
        }
        std::mem::take(&mut *guard)
    };
    let mut mirror = shared.mirror.write();
    for coord in requests {
        if mirror.pages.contains_key(&coord) {
            continue;
        }
        if let Some(&record) = state.active_chunks.get(&coord) {
            request_mirror_page_locked(&mut mirror, state, &shared.solid_table, coord, record);
        }
    }
}

fn request_mirror_page_locked(
    mirror: &mut crate::voxel_mirror::MirrorManager,
    state: &mut WorkerState,
    solid_table: &[bool],
    coord: ChunkCoordinate,
    record: ChunkRecord,
) {
    if mirror.acquire_page(coord).is_none() {
        return;
    }
    attach_or_schedule_mirror(mirror, state, solid_table, coord, record);
}

fn attach_or_schedule_mirror(
    mirror: &mut crate::voxel_mirror::MirrorManager,
    state: &mut WorkerState,
    solid_table: &[bool],
    coord: ChunkCoordinate,
    record: ChunkRecord,
) {
    let Some(&page_idx) = mirror.pages.get(&coord) else {
        return;
    };
    match record.state {
        ChunkState::Empty => {
            mirror.fill_empty(page_idx, solid_table);
        }
        ChunkState::Generating => {
            let mut attached = false;
            for bucket in &mut state.task_buckets {
                for task in bucket.iter_mut() {
                    if task_matches(task, coord, &record) && !task.export_only {
                        let ring = mirror.try_reserve_ring(coord, record.generation);
                        if ring >= 0 {
                            task.mirror_ring_slot = ring;
                            mirror.pool[page_idx].ring_slot = ring;
                            attached = true;
                        }
                        break;
                    }
                }
                if attached {
                    break;
                }
            }
            if !attached {
                mirror.pending_retry_count.fetch_add(1, Ordering::AcqRel);
            }
        }
        ChunkState::Cached | ChunkState::Renderable => {
            let ring = mirror.try_reserve_ring(coord, record.generation);
            if ring >= 0 {
                mirror.pool[page_idx].ring_slot = ring;
                state.pending_export_tasks.push(GenerationTask {
                    coordinate: coord,
                    storage_slot_index: record.storage_slot_index,
                    generation: record.generation,
                    mirror_ring_slot: ring,
                    export_only: true,
                    clear_empty: false,
                    keep_slot_if_empty: false,
                    enqueued_instant: Instant::now(),
                });
            } else {
                mirror.pending_retry_count.fetch_add(1, Ordering::AcqRel);
            }
        }
    }
}

fn edit_service(shared: &VoxelEngineShared, handles: &WorkerGpuHandles, state: &mut WorkerState) {
    let completed_graphics = unsafe {
        handles
            .gpu
            .device
            .get_semaphore_counter_value(handles.gpu.graphics_timeline)
            .unwrap_or(0)
    };
    let mut rejected_items: Vec<(ChunkCoordinate, VoxelEditRequest)> = Vec::new();
    let mut staged_mirror_updates: Vec<(ChunkCoordinate, [i32; 3], u32, u8)> = Vec::new();
    let mut staged_vegetation: Vec<(ChunkCoordinate, [i32; 3], u32)> = Vec::new();
    let mut emptied_metas: Vec<SubmittedEditJobMeta> = Vec::new();
    let mut applied_chunks: Vec<ChunkCoordinate> = Vec::new();
    {
        let mut edit = shared.edit.lock();
        let recorded_before = (
            state.world_edits.chunk_count(),
            state.world_edits.voxel_count(),
        );
        edit.collect_feedback(
            state.config.frames_in_flight,
            completed_graphics,
            handles.edit_results_ptr,
            handles.edit_jobs_ptr,
            handles.voxel_edits_ptr,
            |meta, packed_edit| {
                state.world_edits.record(
                    meta.coordinate,
                    (packed_edit & 0x7FFF) as u16,
                    (packed_edit >> 16) as u16,
                );
                if applied_chunks.last() != Some(&meta.coordinate) {
                    applied_chunks.push(meta.coordinate);
                }
            },
            |meta, packed_edit| {
                let coord = meta.coordinate;
                let world_voxel = edited_world_voxel(coord, packed_edit);
                rejected_items.push((
                    coord,
                    VoxelEditRequest {
                        world_voxel,
                        block_id: packed_edit >> 16,
                        cause: vox_mod_abi::EDIT_CAUSE_UNKNOWN,
                    },
                ));
            },
            |meta| {
                emptied_metas.push(meta);
            },
        );
        for coordinate in applied_chunks {
            state.coarse_lod.mark_dirty(coordinate);
        }
        let recorded_after = (
            state.world_edits.chunk_count(),
            state.world_edits.voxel_count(),
        );
        if recorded_after != recorded_before {
            vox_tracy::plot_f64("world_edits_chunks", recorded_after.0 as f64);
            vox_tracy::plot_f64("world_edits_voxels", recorded_after.1 as f64);
        }
        for meta in emptied_metas {
            if !state
                .pending_empty_transitions
                .iter()
                .any(|existing| existing.coordinate == meta.coordinate)
            {
                state.pending_empty_transitions.push(meta);
            }
        }
        if edit.flush_due() {
            let mut refused_events = Vec::new();
            let mut kept_queue = Vec::with_capacity(edit.queue.len());
            let queued = std::mem::take(&mut edit.queue);
            for request in queued {
                let is_nature = matches!(
                    request.cause,
                    vox_mod_abi::EDIT_CAUSE_GROWTH
                        | vox_mod_abi::EDIT_CAUSE_SPREAD
                        | vox_mod_abi::EDIT_CAUSE_TICKER
                        | vox_mod_abi::EDIT_CAUSE_MOB
                );
                let mut refused = false;
                if is_nature {
                    let is_player = state.block_provenance.is_player_built(request.world_voxel);
                    let structure_prot = if !is_player {
                        shared.multiblock.lock().structure_at_voxel(request.world_voxel)
                    } else {
                        None
                    };
                    let is_protected = is_player
                        || structure_prot.is_some_and(|prot| !prot.is_weathering);
                    if is_protected {
                        let existing_block_id = shared
                            .mirror
                            .read()
                            .voxel_get(request.world_voxel)
                            .map_or(0, |sample| u32::from(sample.block_id));
                        if !shared
                            .overgrows_catalog
                            .allows(request.block_id, existing_block_id)
                        {
                            refused = true;
                        }
                    }
                }
                if refused {
                    edit.stats_rejected += 1;
                    refused_events.push(WorldLifecycleEvent::VoxelEditRefused {
                        world_voxel: request.world_voxel,
                        attempted_block_id: request.block_id,
                        cause: request.cause,
                    });
                } else {
                    kept_queue.push(request);
                }
            }
            edit.lookup.clear();
            for (index, request) in kept_queue.iter().enumerate() {
                edit.lookup.insert(request.world_voxel, index);
            }
            edit.queue = kept_queue;
            if !refused_events.is_empty() {
                shared.lifecycle_events.lock().extend(refused_events);
            }
            let dirty = edit.stage_flush(
                |coordinate| edit_chunk_target(&state.active_chunks, coordinate),
                |chunk, world_voxel, block_id, cause| {
                    staged_mirror_updates.push((chunk, world_voxel, block_id, cause));
                },
            );
            if !dirty.is_empty() {
                for coord in dirty {
                    state.coarse_lod.mark_dirty(coord);
                }
                state.world_revision += 1;
            }
            let vegetation_dirty = edit.stage_vegetation(
                |coordinate| edit_chunk_target(&state.active_chunks, coordinate),
                |coordinate, voxel_index| {
                    state
                        .world_edits
                        .chunk(coordinate)
                        .is_some_and(|edits| edits.block(voxel_index).is_some())
                },
                |coordinate, packed_edit| {
                    staged_vegetation.push((
                        coordinate,
                        edited_world_voxel(coordinate, packed_edit),
                        packed_edit >> 16,
                    ));
                },
            );
            if !vegetation_dirty.is_empty() {
                for coordinate in vegetation_dirty {
                    state.coarse_lod.mark_dirty(coordinate);
                }
                state.world_revision += 1;
            }
        }
        materialize_pending_empty_chunks(state, &mut edit);
        drain_pending_empty_transitions(shared, handles, state, &edit, completed_graphics);
    }

    #[cfg(debug_assertions)]
    crate::debug::journal::world_capture::record_rejected_edits(&rejected_items);

    if !staged_mirror_updates.is_empty()
        || !staged_vegetation.is_empty()
        || !rejected_items.is_empty()
    {
        let mut mirror = shared.mirror.write();
        for (chunk, world_voxel, block_id) in staged_vegetation {
            let was_solid = mirror
                .voxel_get(world_voxel)
                .is_some_and(|sample| sample.solid);
            mirror.journal_apply(chunk, world_voxel, block_id, &shared.solid_table);
            let is_solid = shared
                .solid_table
                .get(block_id as usize)
                .copied()
                .unwrap_or(false);
            if is_solid != was_solid {
                shared
                    .fluid_bridge
                    .enqueue_vegetation(chunk, world_voxel, is_solid);
            }
        }
        let mut accepted_multiblock_edits = Vec::with_capacity(staged_mirror_updates.len());
        let mut edited_events = Vec::with_capacity(staged_mirror_updates.len());
        let mut provenance_changed = false;
        for (chunk, world_voxel, block_id, cause) in staged_mirror_updates {
            let previous_sample = mirror.voxel_get(world_voxel);
            let old_block_id = previous_sample.map_or(0, |sample| sample.block_id as u32);
            let was_solid = previous_sample.map(|sample| sample.solid);
            mirror.journal_apply_with_cause(
                chunk,
                world_voxel,
                block_id,
                cause,
                &shared.solid_table,
            );
            let (_, dense_index) = crate::voxel_edit::voxel_chunk_and_index(world_voxel);
            if cause == vox_mod_abi::EDIT_CAUSE_PLAYER && block_id != 0 {
                provenance_changed |= state
                    .block_provenance
                    .mark_player_block(chunk, dense_index as u16);
            } else {
                provenance_changed |= state
                    .block_provenance
                    .clear_player_block(chunk, dense_index as u16);
            }
            accepted_multiblock_edits.push((world_voxel, block_id));
            let new_is_solid = shared
                .solid_table
                .get(block_id as usize)
                .copied()
                .unwrap_or(false);
            if was_solid != Some(new_is_solid) {
                shared
                    .fluid_bridge
                    .enqueue_voxel_edit(chunk, world_voxel, new_is_solid);
            }
            edited_events.push(WorldLifecycleEvent::VoxelEdited {
                world_voxel,
                old_block_id,
                new_block_id: block_id,
                cause,
            });
        }
        if provenance_changed {
            *shared.provenance_snapshot.write() = state.block_provenance.published_snapshot();
            state.block_provenance.publish_telemetry();
        }
        if !edited_events.is_empty() {
            shared.lifecycle_events.lock().extend(edited_events);
        }
        for (coord, rejected) in rejected_items {
            if let Some(&page_idx) = mirror.pages.get(&coord) {
                mirror.pool[page_idx].rejected_log.push(rejected);
                mirror.pool[page_idx].state = MirrorPageState::PendingReadback;
                if let Some(&record) = state.active_chunks.get(&coord) {
                    attach_or_schedule_mirror(
                        &mut mirror,
                        state,
                        &shared.solid_table,
                        coord,
                        record,
                    );
                }
            }
        }
        drop(mirror);
        if !accepted_multiblock_edits.is_empty() {
            let mut multiblock = shared.multiblock.lock();
            for (world_voxel, block_id) in accepted_multiblock_edits {
                multiblock.on_external_voxel_edit(world_voxel, block_id);
            }
        }
    }
}

fn edit_chunk_target(
    active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>,
    coordinate: ChunkCoordinate,
) -> EditChunkTarget {
    match active_chunks.get(&coordinate) {
        Some(record)
            if record.state == ChunkState::Cached || record.state == ChunkState::Renderable =>
        {
            EditChunkTarget::Ready {
                storage_slot_index: record.storage_slot_index,
                generation: record.generation,
            }
        }
        Some(record) if record.state == ChunkState::Empty => EditChunkTarget::Empty,
        _ => EditChunkTarget::Unavailable,
    }
}

fn edited_world_voxel(coordinate: ChunkCoordinate, packed_edit: u32) -> [i32; 3] {
    let voxel_index = packed_edit & 0x7FFF;
    [
        coordinate[0] * CHUNK_SIZE + (voxel_index & 31) as i32,
        coordinate[1] * CHUNK_SIZE + (voxel_index >> 10) as i32,
        coordinate[2] * CHUNK_SIZE + ((voxel_index >> 5) & 31) as i32,
    ]
}

fn claim_batch_vegetation(
    state: &mut WorkerState,
    tasks: &[GenerationTask],
) -> Vec<Option<ChunkVegetation>> {
    let Some(vegetation) = &mut state.vegetation else {
        return Vec::new();
    };
    tasks
        .iter()
        .map(|task| {
            let chunk_vegetation = if task.clear_empty {
                None
            } else {
                vegetation.chunk_vegetation(task.coordinate)
            };
            if chunk_vegetation.is_none() && !task.export_only {
                vegetation.wait_for_chunk(WaitingChunk {
                    coordinate: task.coordinate,
                    generation: task.generation,
                });
            }
            chunk_vegetation
        })
        .collect()
}

fn apply_ready_vegetation(shared: &VoxelEngineShared, state: &mut WorkerState) {
    let Some(ready_chunks) = state
        .vegetation
        .as_mut()
        .map(VegetationManager::take_ready_chunks)
        .filter(|chunks| !chunks.is_empty())
    else {
        return;
    };
    let _zone = vox_tracy::zone_span("vegetation_apply");
    let mut postponed = Vec::new();
    let start = Instant::now();
    for chunk in ready_chunks {
        let Some(&record) = state
            .active_chunks
            .get(&chunk.coordinate)
            .filter(|record| record.generation == chunk.generation)
        else {
            continue;
        };
        if record.state == ChunkState::Generating
            || start.elapsed().as_secs_f64() * 1000.0 >= VEGETATION_APPLY_BUDGET_MS
        {
            postponed.push(chunk);
            continue;
        }
        let Some(chunk_vegetation) = state
            .vegetation
            .as_mut()
            .and_then(|vegetation| vegetation.chunk_vegetation(chunk.coordinate))
        else {
            continue;
        };
        let vegetation_edits = shared.multiblock.lock().compose_vegetation_edits(
            chunk.coordinate,
            &chunk_vegetation,
            &state.world_edits,
        );
        if vegetation_edits.is_empty() {
            continue;
        }
        if record.state != ChunkState::Empty {
            shared.edit.lock().enqueue_vegetation(
                chunk.coordinate,
                chunk.generation,
                vegetation_edits,
            );
        } else if !regenerate_empty_chunk(shared, state, chunk.coordinate) {
            postponed.push(chunk);
        }
    }
    if let Some(vegetation) = &mut state.vegetation {
        vegetation.return_ready_chunks(postponed);
    }
}

fn apply_cave_life(
    shared: &VoxelEngineShared,
    state: &mut WorkerState,
    camera_chunk: ChunkCoordinate,
) {
    let Some(cave_life) = &mut state.cave_life else {
        return;
    };
    let settled_water = state
        .hydrology
        .as_ref()
        .map(WorkerHydrology::settled_water);
    let active_chunks = &state.active_chunks;
    let planned = cave_life.update(
        &shared.mirror.read(),
        &shared.multiblock,
        &state.world_edits,
        settled_water.as_ref(),
        camera_chunk,
        state.world_revision,
        |coordinate| {
            active_chunks
                .get(&coordinate)
                .filter(|record| record.state != ChunkState::Generating)
                .map(|record| record.generation)
        },
    );
    if planned.is_empty() {
        return;
    }
    let mut edit = shared.edit.lock();
    for (coordinate, generation, edits) in planned {
        edit.enqueue_vegetation(coordinate, generation, edits);
    }
}

fn regenerate_empty_chunk(
    shared: &VoxelEngineShared,
    state: &mut WorkerState,
    coordinate: ChunkCoordinate,
) -> bool {
    let Some(record) = queue_empty_chunk(state, coordinate, false) else {
        return false;
    };
    let mut mirror = shared.mirror.write();
    if let Some(&page_index) = mirror.pages.get(&coordinate) {
        mirror.pool[page_index].state = MirrorPageState::PendingReadback;
        attach_or_schedule_mirror(&mut mirror, state, &shared.solid_table, coordinate, record);
    }
    true
}

fn queue_empty_chunk(
    state: &mut WorkerState,
    coordinate: ChunkCoordinate,
    clear_empty: bool,
) -> Option<ChunkRecord> {
    let slot = state.free_storage_slots.pop()?;
    state.slot_generations[slot as usize] = state.slot_generations[slot as usize].wrapping_add(1);
    let record = ChunkRecord {
        state: ChunkState::Generating,
        storage_slot_index: slot,
        generation: state.slot_generations[slot as usize],
    };
    state.active_chunks.insert(coordinate, record);
    state.coarse_lod.full_chunk_changed(coordinate);
    state.empty_chunks_active = state.empty_chunks_active.saturating_sub(1);
    state.task_buckets[0].push(GenerationTask {
        coordinate,
        storage_slot_index: slot,
        generation: record.generation,
        mirror_ring_slot: -1,
        export_only: false,
        clear_empty,
        keep_slot_if_empty: clear_empty,
        enqueued_instant: Instant::now(),
    });
    state.pending_task_count += 1;
    Some(record)
}

fn materialize_pending_empty_chunks(
    state: &mut WorkerState,
    edit: &mut crate::voxel_edit::EditManager,
) {
    let coords_to_materialize: Vec<ChunkCoordinate> = edit
        .pending
        .iter()
        .filter_map(|(&coord, requests)| {
            let is_empty = state
                .active_chunks
                .get(&coord)
                .is_some_and(|record| record.state == ChunkState::Empty);
            let has_solid = requests.iter().any(|request| request.block_id != 0);
            (is_empty && has_solid).then_some(coord)
        })
        .collect();
    if coords_to_materialize.is_empty() {
        return;
    }
    let _zone = vox_tracy::zone_span("edit_empty_materialize");
    for coord in coords_to_materialize {
        if queue_empty_chunk(state, coord, true).is_none() {
            break;
        }
    }
}

fn drain_pending_empty_transitions(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
    edit: &crate::voxel_edit::EditManager,
    completed_graphics: u64,
) {
    if state.pending_empty_transitions.is_empty() {
        return;
    }
    let _zone = vox_tracy::zone_span("edit_empty_transition");
    let candidates = std::mem::take(&mut state.pending_empty_transitions);
    let requested_frame = shared.requested_frame.load(Ordering::Acquire);
    let safe_frame = completed_graphics.max(requested_frame);
    for meta in candidates {
        let matches_active = state
            .active_chunks
            .get(&meta.coordinate)
            .is_some_and(|record| {
                (record.state == ChunkState::Cached || record.state == ChunkState::Renderable)
                    && record.storage_slot_index == meta.storage_slot_index
                    && record.generation == meta.generation
            });
        if !matches_active || edit.has_unresolved_edits_for(meta.coordinate) {
            continue;
        }
        full_unlink_slot_neighbors(state, meta.coordinate, meta.storage_slot_index);
        light_grid_publish(
            state.light_grid_min,
            handles.chunk_grid_ptr,
            meta.coordinate,
            SLOT_INDEX_INVALID,
        );
        visible_set_remove(state, meta.coordinate);
        if let Some(record) = state.active_chunks.get_mut(&meta.coordinate) {
            record.state = ChunkState::Empty;
            record.storage_slot_index = SLOT_INDEX_INVALID;
        }
        state.retiring_slots.push(RetiringSlot {
            storage_slot_index: meta.storage_slot_index,
            release_frame_value: safe_frame + state.config.frames_in_flight as u64,
            release_coarse_value: state
                .coarse_lod
                .full_slot_release_value(meta.storage_slot_index),
        });
        state.empty_chunks_active += 1;
        state.slots_saved_total += 1;
        state.world_revision += 1;
        state.coarse_lod.mark_dirty(meta.coordinate);
        state.coarse_lod.full_chunk_changed(meta.coordinate);
    }
}

fn log_empty_stats(state: &mut WorkerState) {
    let actives = state
        .active_chunks
        .values()
        .filter(|record| record.state == ChunkState::Empty)
        .count();
    state.empty_chunks_active = actives;
    state.last_empty_log_instant = Instant::now();
    info!(
        "Chunks EMPTY ativos={} (slots economizados acumulados={}, slots livres={})",
        actives,
        state.slots_saved_total,
        state.free_storage_slots.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discarding_queued_chunks_returns_their_mirror_slots() {
        let ring_slot_count = 4;
        let mut mirror = MirrorManager::new(1, ring_slot_count);
        for generation in 0..ring_slot_count * 3 {
            let coordinate = [generation as i32, 0, 0];
            let record = ChunkRecord {
                storage_slot_index: 7,
                generation,
                state: ChunkState::Generating,
            };
            let page_index = mirror.acquire_page(coordinate).unwrap();
            let ring_slot = mirror.try_reserve_ring(coordinate, generation);
            assert!(ring_slot >= 0);
            mirror.pool[page_index].ring_slot = ring_slot;
            let mut task_buckets = [Vec::new(), Vec::new()];
            task_buckets[1].push(GenerationTask {
                coordinate,
                storage_slot_index: record.storage_slot_index,
                generation,
                mirror_ring_slot: ring_slot,
                export_only: false,
                clear_empty: false,
                keep_slot_if_empty: false,
                enqueued_instant: Instant::now(),
            });

            let discarded = take_queued_task(&mut task_buckets, coordinate, &record).unwrap();
            release_discarded_ring(&mut mirror, &discarded);

            assert_eq!(mirror.pool[page_index].ring_slot, -1);
            assert!(mirror.ring.iter().all(|entry| !entry.used));
            mirror.release_page(coordinate);
        }
    }

    #[test]
    fn endless_exports_do_not_starve_generation() {
        let mut pending_generation = 9;
        let mut last_kind = None;
        let mut claimed_exports = 0;
        for _ in 0..18 {
            let kind = next_batch_kind(last_kind, 1, pending_generation);
            match kind {
                Some(BatchKind::Generation) => pending_generation -= 1,
                Some(BatchKind::MirrorExport) => claimed_exports += 1,
                None => unreachable!(),
            }
            last_kind = kind;
        }
        assert_eq!(pending_generation, 0);
        assert_eq!(claimed_exports, 9);
        assert_eq!(
            next_batch_kind(last_kind, 1, 0),
            Some(BatchKind::MirrorExport)
        );
        assert_eq!(next_batch_kind(last_kind, 0, 0), None);
    }

    #[test]
    fn exports_of_forgotten_pages_leave_the_queue_and_free_their_ring() {
        let mut mirror = MirrorManager::new(2, 2);
        let mut pending_exports = Vec::new();
        for coordinate in [[0, 0, 0], [5, 0, 0]] {
            let page_index = mirror.acquire_page(coordinate).unwrap();
            let ring_slot = mirror.try_reserve_ring(coordinate, 1);
            mirror.pool[page_index].ring_slot = ring_slot;
            pending_exports.push(GenerationTask {
                coordinate,
                storage_slot_index: 0,
                generation: 1,
                mirror_ring_slot: ring_slot,
                export_only: true,
                clear_empty: false,
                keep_slot_if_empty: false,
                enqueued_instant: Instant::now(),
            });
        }
        mirror.release_page([5, 0, 0]);

        discard_unwanted_exports(&mut pending_exports, &mut mirror);

        assert_eq!(pending_exports.len(), 1);
        assert_eq!(pending_exports[0].coordinate, [0, 0, 0]);
        assert_eq!(mirror.ring.iter().filter(|entry| entry.used).count(), 1);
        assert!(mirror.try_reserve_ring([6, 0, 0], 1) >= 0);
    }

    #[test]
    fn mirror_keeps_every_chunk_touching_the_camera_chunk() {
        for radius_simulation in 1..=3 {
            let retained = mirror_retained_squared_distance(radius_simulation);
            assert!(calculate_squared_distance([0, 0, 0], [1, -1, 1]) <= retained);
        }
        assert_eq!(mirror_retained_squared_distance(1), 3);
        assert_eq!(mirror_retained_squared_distance(5), 25);
    }
}
