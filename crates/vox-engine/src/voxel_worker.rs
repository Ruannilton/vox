use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ash::vk;
use tracing::{info, warn};

use crate::voxel_engine::{
    ChunkRecord, ChunkState, GenerationTask, PUBLISH_SNAPSHOT_SLOT_COUNT, RetiringComputeSlot,
    RetiringSlot, STREAMING_SLICE_BUDGET_MS, STREAMING_TICK_INTERVAL, SubmittedBatch,
    TASK_DISTANCE_BUCKET_COUNT, VisibleSetEntry, VoxelEngineShared, WorkerGpuHandles, WorkerState,
    WorldSnapshotMeta, calculate_squared_distance, full_link_slot_neighbors,
    full_unlink_slot_neighbors, light_grid_publish, light_grid_recenter, task_bucket_index,
    task_matches, unpack_chunk_coordinate,
};
use crate::voxel_mirror::{MirrorPageState, VoxelEditRequest};
use crate::voxel_types::{
    CHUNK_FLAG_EMPTY, CHUNK_SIZE, CHUNK_VOXEL_COUNT, ChunkCoordinate, ChunkGenerationJob,
    SLOT_INDEX_INVALID, VisibleChunk, VoxelPushConstants,
};

pub(crate) fn worker_thread_process(
    shared: Arc<VoxelEngineShared>,
    handles: WorkerGpuHandles,
    mut state: WorkerState,
) {
    vox_tracy::set_thread_name("voxel_worker");
    let mut submitted_batch_count: u64 = 0;

    loop {
        if shared.worker_stop_requested.load(Ordering::Acquire) {
            break;
        }
        worker_service_frame(&shared, &handles, &mut state);
        let submitted_full = worker_try_submit_full_batch(
            &shared,
            &handles,
            &mut state,
            &mut submitted_batch_count,
        );

        let camera_chunk =
            unpack_chunk_coordinate(shared.requested_camera_packed.load(Ordering::Acquire));
        let full_cursor_active = !state.streaming_cursor.center_initialized
            || state.streaming_cursor.center != camera_chunk
            || !state.streaming_cursor.pending_unload.is_empty()
            || state.streaming_cursor.position < state.streaming_cursor.offsets.len();
        if submitted_full || full_cursor_active || state.coarse_lod.has_work(camera_chunk) {
            continue;
        }
        let has_gpu_in_flight = !state.submitted_batches.is_empty()
            || !state.retiring_compute_slots.is_empty()
            || !state.retiring_slots.is_empty()
            || state.coarse_lod.has_in_flight_batches();
        if has_gpu_in_flight {
            worker_wait_for_work(&shared, Duration::from_millis(1), false, &state);
        } else {
            worker_wait_for_work(&shared, Duration::from_millis(2), true, &state);
        }
    }
    state.coarse_lod.wait_all_in_flight(&handles);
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
        can_wait =
            can_wait && state.pending_task_count == 0 && state.pending_export_tasks.is_empty();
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
) {
    let frame_value = shared.requested_frame.load(Ordering::Acquire);
    if frame_value == 0 {
        return;
    }
    let camera_chunk =
        unpack_chunk_coordinate(shared.requested_camera_packed.load(Ordering::Acquire));

    {
        let _zone = vox_tracy::zone_span("service_completions");
        service_completions(shared, handles, state);
    }

    state.last_camera_chunk = camera_chunk;
    light_grid_recenter(state, handles.chunk_grid_ptr, camera_chunk);

    {
        let _zone = vox_tracy::zone_span("streaming_slice");
        streaming_cursor_advance(shared, handles, state, camera_chunk);
    }

    {
        let _zone = vox_tracy::zone_span("mirror_service");
        if camera_chunk != state.last_mirror_camera_chunk
            || state.world_revision != state.last_mirror_world_revision
        {
            mirror_update_bubble(shared, state, camera_chunk);
            state.last_mirror_camera_chunk = camera_chunk;
            state.last_mirror_world_revision = state.world_revision;
        }
        mirror_service_retries(shared, state);
        drain_physics_mirror_requests(shared, state);
    }

    edit_service(shared, handles, state);

    state
        .coarse_lod
        .update(shared, handles, &state.active_chunks, frame_value, camera_chunk);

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
        let coarse_visible_count = state
            .coarse_lod
            .publish_visible(&mut slot_guard.coarse_visible_entries, camera_chunk);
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
        while let Some(batch) = state.submitted_batches.front() {
            if batch.compute_timeline_value > completed_compute {
                break;
            }
            let batch = state.submitted_batches.pop_front().unwrap();
            let vision_radius_squared = (state.config.full_radius_vision as i64)
                * (state.config.full_radius_vision as i64);

            for task in &batch.tasks {
                let mut to_empty = false;
                if let Some(record) = state.active_chunks.get_mut(&task.coordinate) {
                    if record.state == ChunkState::Generating
                        && record.storage_slot_index == task.storage_slot_index
                        && record.generation == task.generation
                    {
                        let flags = unsafe {
                            *handles
                                .chunk_result_flags_ptr
                                .add(task.storage_slot_index as usize)
                        };
                        if (flags & CHUNK_FLAG_EMPTY) != 0 {
                            to_empty = true;
                        } else {
                            record.state = ChunkState::Cached;
                            let in_vision = calculate_squared_distance(
                                state.last_camera_chunk,
                                task.coordinate,
                            ) <= vision_radius_squared;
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
                        }
                    }
                }

                if task.mirror_ring_slot >= 0 {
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
                    shared.mirror.lock().materialize_from_ring(
                        task.coordinate,
                        task.generation,
                        task.mirror_ring_slot,
                        active_matches,
                        export_slice,
                        &shared.solid_table,
                    );
                }

                if to_empty {
                    if let Some(record) = state.active_chunks.get_mut(&task.coordinate) {
                        record.state = ChunkState::Empty;
                        record.storage_slot_index = SLOT_INDEX_INVALID;
                    }
                    state.free_storage_slots.push(task.storage_slot_index);
                    state.empty_chunks_active += 1;
                    state.slots_saved_total += 1;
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
        let mut index = state.retiring_slots.len();
        while index > 0 {
            index -= 1;
            if state.retiring_slots[index].release_frame_value <= completed_graphics {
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
    let generation_radius_squared = (state.config.full_radius_generation as i64)
        * (state.config.full_radius_generation as i64);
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

        if state.streaming_cursor.position % STREAMING_TICK_INTERVAL == 0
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

fn streaming_unload_chunk(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
    coordinate: ChunkCoordinate,
) {
    let Some(record) = state.active_chunks.remove(&coordinate) else {
        return;
    };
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
        retire_generating_slot(state, coordinate, &record);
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
        });
    }
    visible_set_remove(state, coordinate);
}

fn retire_generating_slot(
    state: &mut WorkerState,
    coordinate: ChunkCoordinate,
    record: &ChunkRecord,
) {
    for bucket in &mut state.task_buckets {
        if let Some(index) = bucket
            .iter()
            .position(|task| task_matches(task, coordinate, record))
        {
            bucket.swap_remove(index);
            state.pending_task_count -= 1;
            state.free_storage_slots.push(record.storage_slot_index);
            return;
        }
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

fn worker_try_submit_full_batch(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
    submitted_batch_count: &mut u64,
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

    if state.pending_task_count == 0 && state.pending_export_tasks.is_empty() {
        return false;
    }

    let _iteration_zone = vox_tracy::zone_span("worker_iteration");
    let mut export_only = false;
    let mut claimed_tasks = Vec::new();
    if let Some(export_task) = state.pending_export_tasks.pop() {
        claimed_tasks.push(export_task);
        export_only = true;
    } else {
        pending_tasks_rebucket(state, state.last_camera_chunk);
        let target_batch_size = state.config.chunks_per_batch as usize;
        claimed_tasks.reserve(target_batch_size);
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
            padding: [0; 3],
        };
        unsafe {
            *handles.generation_jobs_ptr.add(job_offset + index) = job;
        }
    }

    let stamp_job_count = shared.multiblock.lock().build_full_batch_stamps(
        ring_index,
        state.config.chunks_per_batch as usize,
        &claimed_tasks,
        handles.full_stamp_jobs_ptr,
        handles.full_stamp_edits_ptr,
    );

    let task_count = claimed_tasks.len() as u32;
    let command_buffer = handles.compute_command_buffers[ring_index];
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
        };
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
            handles.generation_pipeline,
        );
        handles
            .gpu
            .device
            .cmd_dispatch(command_buffer, 4, 4, 4 * task_count);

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
            handles.gpu.device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                handles.stamp_pipeline,
            );
            handles
                .gpu
                .device
                .cmd_dispatch(command_buffer, stamp_job_count, 1, 1);
        }

        if !export_only {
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

            handles.gpu.device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                handles.packing_pipeline,
            );
            handles
                .gpu
                .device
                .cmd_dispatch(command_buffer, task_count, 1, 1);
        }

        handles
            .gpu
            .device
            .end_command_buffer(command_buffer)
            .expect("falha em end_command_buffer compute");
    }

    *submitted_batch_count += 1;
    state.submitted_batches.push_back(SubmittedBatch {
        compute_timeline_value: assigned_timeline,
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
        let (transition_flags, transition_param) =
            if let Some((mode, weight)) = state.coarse_lod.full_transition(entry.coordinate) {
                (mode, weight)
            } else {
                if state
                    .coarse_lod
                    .is_coarse_level(entry.coordinate, distance_squared)
                    && state.coarse_lod.ready(entry.coordinate)
                {
                    continue;
                }
                (0, 0)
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

fn visible_set_add(
    state: &mut WorkerState,
    coordinate: ChunkCoordinate,
    storage_slot_index: u32,
) {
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
    let last_entry = state.visible_set.pop().unwrap();
    if index < state.visible_set.len() {
        state.visible_set[index] = last_entry;
        state.visible_membership.insert(last_entry.coordinate, index);
    }
}

fn mirror_update_bubble(
    shared: &VoxelEngineShared,
    state: &mut WorkerState,
    camera_chunk: ChunkCoordinate,
) {
    let sim_radius = state.config.radius_simulation as i32;
    let sim_radius_squared = (sim_radius as i64) * (sim_radius as i64);
    let mut mirror = shared.mirror.lock();
    let to_forget: Vec<ChunkCoordinate> = mirror
        .pages
        .keys()
        .copied()
        .filter(|&coord| calculate_squared_distance(camera_chunk, coord) > sim_radius_squared)
        .collect();
    for coord in to_forget {
        mirror.release_page(coord);
    }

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
                    request_mirror_page_locked(&mut mirror, state, &shared.solid_table, coord, record);
                }
            }
        }
    }
}

fn mirror_service_retries(shared: &VoxelEngineShared, state: &mut WorkerState) {
    let mut mirror = shared.mirror.lock();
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
    let mut mirror = shared.mirror.lock();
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
                    enqueued_instant: Instant::now(),
                });
            } else {
                mirror.pending_retry_count.fetch_add(1, Ordering::AcqRel);
            }
        }
    }
}

fn edit_service(
    shared: &VoxelEngineShared,
    handles: &WorkerGpuHandles,
    state: &mut WorkerState,
) {
    let completed_graphics = unsafe {
        handles
            .gpu
            .device
            .get_semaphore_counter_value(handles.gpu.graphics_timeline)
            .unwrap_or(0)
    };
    let mut rejected_items: Vec<(ChunkCoordinate, VoxelEditRequest)> = Vec::new();
    let mut staged_mirror_updates: Vec<(ChunkCoordinate, [i32; 3], u32)> = Vec::new();
    {
        let mut edit = shared.edit.lock();
        edit.collect_feedback(
            state.config.frames_in_flight,
            completed_graphics,
            handles.edit_results_ptr,
            handles.edit_jobs_ptr,
            handles.voxel_edits_ptr,
            |storage_slot_index, packed_edit| {
                if let Some((&coord, _)) = state
                    .active_chunks
                    .iter()
                    .find(|(_, rec)| rec.storage_slot_index == storage_slot_index)
                {
                    let voxel_index = packed_edit & 0x7FFF;
                    let world_voxel = [
                        coord[0] * CHUNK_SIZE + (voxel_index & 31) as i32,
                        coord[1] * CHUNK_SIZE + (voxel_index >> 10) as i32,
                        coord[2] * CHUNK_SIZE + ((voxel_index >> 5) & 31) as i32,
                    ];
                    rejected_items.push((
                        coord,
                        VoxelEditRequest {
                            world_voxel,
                            block_id: packed_edit >> 16,
                        },
                    ));
                }
            },
        );
        if edit.flush_due() {
            let dirty = edit.stage_flush(
                |coord| {
                    state.active_chunks.get(&coord).and_then(|rec| {
                        (rec.state == ChunkState::Cached || rec.state == ChunkState::Renderable)
                            .then_some(rec.storage_slot_index)
                    })
                },
                |chunk, world_voxel, block_id| {
                    staged_mirror_updates.push((chunk, world_voxel, block_id));
                },
            );
            if !dirty.is_empty() {
                for coord in dirty {
                    state.coarse_lod.mark_dirty(coord);
                }
                state.world_revision += 1;
            }
        }
    }

    if !staged_mirror_updates.is_empty() || !rejected_items.is_empty() {
        let mut mirror = shared.mirror.lock();
        for (chunk, world_voxel, block_id) in staged_mirror_updates {
            mirror.journal_apply(chunk, world_voxel, block_id, &shared.solid_table);
        }
        for (coord, rejected) in rejected_items {
            if let Some(&page_idx) = mirror.pages.get(&coord) {
                mirror.pool[page_idx].rejected_log.push(rejected);
                mirror.pool[page_idx].state = MirrorPageState::PendingReadback;
                if let Some(&record) = state.active_chunks.get(&coord) {
                    attach_or_schedule_mirror(&mut mirror, state, &shared.solid_table, coord, record);
                }
            }
        }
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
        "VS-10: chunks EMPTY ativos={} (slots economizados acumulados={}, slots livres={})",
        actives,
        state.slots_saved_total,
        state.free_storage_slots.len()
    );
}
