package engine

import "base:runtime"
import "core:sync"
import "core:thread"
import "core:time"
import vk "vendor:vulkan"

worker_thread_process :: proc(worker_thread: ^thread.Thread) {
	context = app.runtimeContext
	worker_temp_allocator: runtime.Default_Temp_Allocator
	runtime.default_temp_allocator_init(&worker_temp_allocator, 4 * runtime.Megabyte, context.allocator)
	context.temp_allocator = runtime.default_temp_allocator(&worker_temp_allocator)
	defer runtime.default_temp_allocator_destroy(&worker_temp_allocator)
	ve := active_ve
	submitted_batch_count: u64 = 0

	SetThreadName("voxel_worker")

	for {
		if sync.atomic_load(&ve.worker_stop_requested) == 1 do break
		worker_service_frame(ve)
		submitted_full := worker_try_submit_full_batch(ve, &submitted_batch_count)
		free_all(context.temp_allocator)

		camera_chunk := unpack_chunk_coordinate(sync.atomic_load(&ve.requested_camera_packed))
		full_cursor_active :=
			!ve.streaming_cursor.center_initialized ||
			ve.streaming_cursor.center != camera_chunk ||
			len(ve.streaming_cursor.pending_unload) > 0 ||
			ve.streaming_cursor.position < len(ve.streaming_cursor.offsets)
		coarse_active := coarse_lod_has_work(camera_chunk)
		if submitted_full || full_cursor_active || coarse_active || light_needs_staging(ve) {
			continue
		}
		has_gpu_in_flight :=
			len(ve.submitted_batches) > 0 ||
			len(ve.retiring_compute_slots) > 0 ||
			coarse_lod_has_in_flight_batches() ||
			len(coarse_lod.transitions) > 0 ||
			len(ve.retiring_slots) > 0 ||
			len(ve.retiring_light_slots) > 0
		if has_gpu_in_flight {
			worker_wait_for_work(ve, time.Millisecond, false)
			continue
		}
		worker_wait_for_work(ve, 2 * time.Millisecond, true)
	}
}

@(private="file")
worker_wait_for_work :: proc(ve: ^VoxelEngine, timeout: time.Duration, check_empty_queues: bool) {
	tracing_mutex_lock(&ve.queue_mutex, &tracing_queue_lock)
	can_wait := sync.atomic_load(&ve.worker_stop_requested) == 0
	if check_empty_queues {
		can_wait = can_wait && ve.pending_task_count == 0 && len(ve.pending_export_tasks) == 0
	}
	if can_wait {
		sync.atomic_store(&ve.worker_sleeping, 1)
		if sync.atomic_exchange(&ve.worker_wake_pending, 0) == 0 {
			sync.cond_wait_with_timeout(&ve.queue_condition, &ve.queue_mutex, timeout)
		}
		sync.atomic_store(&ve.worker_sleeping, 0)
	}
	tracing_mutex_unlock(&ve.queue_mutex, &tracing_queue_lock)
}

@(private="file")
worker_try_submit_full_batch :: proc(ve: ^VoxelEngine, submitted_batch_count: ^u64) -> bool {
	if submitted_batch_count^ >= u64(config.batches_in_flight) {
		completed_compute: u64
		vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.computeTimelineSemaphore, &completed_compute))
		required_value := submitted_batch_count^ - u64(config.batches_in_flight) + 1
		if completed_compute < required_value {
			return false
		}
		tracing_gpu_collect_compute()
	}

	claimed_batch: SubmittedBatch
	export_only := false
	assigned_timeline: u64

	ZoneN("worker_iteration")
	{
		ZoneN("claim_batch")
		tracing_mutex_lock(&ve.queue_mutex, &tracing_queue_lock)
		if ve.pending_task_count == 0 && len(ve.pending_export_tasks) == 0 {
			tracing_mutex_unlock(&ve.queue_mutex, &tracing_queue_lock)
			return false
		}

		claimed_batch = SubmittedBatch {
			compute_timeline_value = submitted_batch_count^ + 1,
		}

		if len(ve.pending_export_tasks) > 0 {
			append(&claimed_batch.tasks, pop(&ve.pending_export_tasks))
			export_only = true
		} else {
			pending_tasks_rebucket(ve, ve.priority_camera_chunk)
			target_batch_size := int(config.chunks_per_batch)
			for bucket_index in 0 ..< TASK_DISTANCE_BUCKET_COUNT {
				bucket := &ve.task_buckets[bucket_index]
				for len(bucket^) > 0 && len(claimed_batch.tasks) < target_batch_size {
					append(&claimed_batch.tasks, pop(bucket))
					ve.pending_task_count -= 1
				}
				if len(claimed_batch.tasks) >= target_batch_size do break
			}
		}

		assigned_timeline = claimed_batch.compute_timeline_value
		append(&ve.submitted_batches, claimed_batch)
		if TracingIsConnected() {
			oldest_task_ms: i64 = 0
			now_tick := time.tick_now()
			for &bucket in ve.task_buckets {
				if len(bucket) > 0 {
					age_ms := i64(time.duration_milliseconds(time.tick_diff(bucket[0].enqueued_tick, now_tick)))
					if age_ms > oldest_task_ms {
						oldest_task_ms = age_ms
					}
				}
			}
			PlotInt("full_pending_tasks", i64(ve.pending_task_count))
			PlotInt("full_oldest_task_ms", oldest_task_ms)
			PlotInt("full_export_pending", i64(len(ve.pending_export_tasks)))
			PlotInt("full_batches_in_flight", i64(len(ve.submitted_batches)))
			PlotInt("full_queue_depth", i64(submitted_batch_count^) - i64(ve.highest_completed_compute_value))
		}
		tracing_mutex_unlock(&ve.queue_mutex, &tracing_queue_lock)
	}

	{
		ZoneN("submit_batch")
		ring_index := int(submitted_batch_count^ % u64(config.batches_in_flight))

		if submitted_batch_count^ >= u64(config.batches_in_flight) {
			telemetry_collect_compute(ring_index)
		}
		job_offset := ring_index * int(config.chunks_per_batch)

		{
			ZoneN("build_jobs")
			for task, i in claimed_batch.tasks {
				voxel_gpu.generation_jobs_mapped[job_offset + i] = ChunkGenerationJob {
					chunk_world_origin = task.coordinate * CHUNK_SIZE,
					storage_slot_index = task.storage_slot_index,
					mirror_ring_slot   = task.mirror_ring_slot,
				}
			}
		}

		stamp_job_count := multiblock_build_full_batch_stamps(ve, ring_index, claimed_batch.tasks[:])

		cmd := voxel_gpu.compute_command_buffers[ring_index]
		vk_check(vk.ResetCommandBuffer(cmd, {}))
		vk_check(
			vk.BeginCommandBuffer(
				cmd,
				&vk.CommandBufferBeginInfo {
					sType = .COMMAND_BUFFER_BEGIN_INFO,
					flags = {.ONE_TIME_SUBMIT},
				},
			),
		)

		dynamic_offsets := [2]u32{0, 0}
		vk.CmdBindDescriptorSets(
			cmd,
			.COMPUTE,
			app.computePipelineLayout,
			0,
			1,
			&voxel_gpu.descriptor_set,
			2,
			&dynamic_offsets[0],
		)

		push_constants := VoxelPushConstants {
			batch_job_offset       = u32(job_offset),
			edit_job_offset        = u32(job_offset),
			visible_chunk_capacity = config.visible_capacity,
			stamp_job_count        = stamp_job_count,
		}
		vk.CmdPushConstants(
			cmd,
			app.computePipelineLayout,
			{.COMPUTE},
			0,
			size_of(VoxelPushConstants),
			&push_constants,
		)

		tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_COMPUTE)

		compute_pool := telemetry.compute_pools[ring_index]
		telemetry_reset_pool(cmd, compute_pool, TELEMETRY_COMPUTE_QUERY_COUNT)
		telemetry_timestamp_begin(cmd, compute_pool, 0)
		telemetry_begin_label(cmd, "generate")
		generate_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_COMPUTE, "generate")
		vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.generation_pipeline)
		vk.CmdDispatch(cmd, 4, 4, 4 * u32(len(claimed_batch.tasks)))
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_COMPUTE, generate_query)
		telemetry_end_label(cmd)
		telemetry_timestamp_end(cmd, compute_pool, 1)

		if stamp_job_count > 0 {
			vk.CmdPipelineBarrier2(
				cmd,
				&vk.DependencyInfo {
					sType              = .DEPENDENCY_INFO,
					memoryBarrierCount = 1,
					pMemoryBarriers    = &vk.MemoryBarrier2 {
						sType         = .MEMORY_BARRIER_2,
						srcStageMask  = {.COMPUTE_SHADER},
						srcAccessMask = {.SHADER_STORAGE_WRITE},
						dstStageMask  = {.COMPUTE_SHADER},
						dstAccessMask = {.SHADER_STORAGE_READ, .SHADER_STORAGE_WRITE},
					},
				},
			)
			telemetry_begin_label(cmd, "stamp_voxels")
			stamp_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_COMPUTE, "stamp_voxels")
			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.stamp_pipeline)
			vk.CmdDispatch(cmd, stamp_job_count, 1, 1)
			tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_COMPUTE, stamp_query)
			telemetry_end_label(cmd)
		}

		if !export_only {
			vk.CmdPipelineBarrier2(
				cmd,
				&vk.DependencyInfo {
					sType              = .DEPENDENCY_INFO,
					memoryBarrierCount = 1,
					pMemoryBarriers    = &vk.MemoryBarrier2 {
						sType         = .MEMORY_BARRIER_2,
						srcStageMask  = {.COMPUTE_SHADER},
						srcAccessMask = {.SHADER_STORAGE_WRITE},
						dstStageMask  = {.COMPUTE_SHADER},
						dstAccessMask = {.SHADER_STORAGE_READ},
					},
				},
			)

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.packing_pipeline)
			telemetry_timestamp_begin(cmd, compute_pool, 2)
			telemetry_begin_label(cmd, "pack")
			pack_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_COMPUTE, "pack")
			vk.CmdDispatch(cmd, u32(len(claimed_batch.tasks)), 1, 1)
			tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_COMPUTE, pack_query)
			telemetry_end_label(cmd)
			telemetry_timestamp_end(cmd, compute_pool, 3)
		}

		vk_check(vk.EndCommandBuffer(cmd))

		submitted_batch_count^ += 1
		if TracingIsConnected() {
			PlotInt("full_batches_submitted", i64(submitted_batch_count^))
		}

		compute_submit_info := vk.SubmitInfo2 {
			sType                  = .SUBMIT_INFO_2,
			commandBufferInfoCount = 1,
			pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
				sType         = .COMMAND_BUFFER_SUBMIT_INFO,
				commandBuffer = cmd,
			},
			signalSemaphoreInfoCount = 1,
			pSignalSemaphoreInfos    = &vk.SemaphoreSubmitInfo {
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = app.computeTimelineSemaphore,
				value     = assigned_timeline,
				stageMask = {.ALL_COMMANDS},
			},
		}
		vk_check(gpu_queue_submit2(.Compute, &compute_submit_info))
	}
	return true
}

@(private)
worker_service_frame :: proc(ve: ^VoxelEngine) {
	frame_value := sync.atomic_load(&ve.requested_frame)
	if frame_value == 0 do return
	camera_chunk := unpack_chunk_coordinate(sync.atomic_load(&ve.requested_camera_packed))

	voxel_engine_update(ve, {f32(camera_chunk.x * CHUNK_SIZE), f32(camera_chunk.y * CHUNK_SIZE), f32(camera_chunk.z * CHUNK_SIZE)})
	edit_update(ve)
	light_service_grid(ve, camera_chunk)
	light_stage_jobs(ve)
	if TracingIsConnected() {
		PlotInt("ram_mirror_pages_live", i64(ve.mirror.stats_pages_live))
	}

	coarse_lod_worker_service(ve, camera_chunk)

	if ve.has_published && ve.published_camera_chunk == camera_chunk && frame_value == ve.last_published_request_frame {
		return
	}

	current_bump := sync.atomic_load(&ve.publish_bump)
	publish_required :=
		!ve.has_published ||
		ve.published_camera_chunk != camera_chunk ||
		ve.published_revision != ve.world_revision ||
		ve.published_coarse_revision != coarse_lod.world_revision ||
		ve.consumed_publish_bump != current_bump ||
		len(coarse_lod.transitions) > 0
	if !publish_required do return

	slot_index := -1
	tracing_mutex_lock(&ve.frame_mutex, &tracing_frame_lock)
	for i in 0 ..< PUBLISH_SNAPSHOT_SLOT_COUNT {
		if i != ve.latest_snapshot_slot && sync.atomic_load(&ve.publish_slots[i].active_leases) == 0 {
			slot_index = i
			break
		}
	}
	tracing_mutex_unlock(&ve.frame_mutex, &tracing_frame_lock)
	if slot_index < 0 do return

	snapshot := &ve.publish_slots[slot_index]
	{
		ZoneN("publish_world")
		coarse_lod_update_transitions(ve, camera_chunk)
		visible_count: u32
		{
			ZoneN("publish_full")
			visible_count = voxel_engine_publish_visible(ve, snapshot.visible_entries)
		}
		coarse_visible_count: u32
		{
			ZoneN("publish_coarse")
			coarse_visible_count = coarse_lod_publish_visible(ve, snapshot.coarse_entries, camera_chunk)
		}
		publish_id := ve.next_publish_id
		ve.next_publish_id += 1
		snapshot.meta = WorldSnapshotMeta {
			publish_id           = publish_id,
			published_frame      = frame_value,
			visible_count        = visible_count,
			coarse_visible_count = coarse_visible_count,
			loaded_count         = u32(len(ve.active_chunks)),
			compute_value        = ve.highest_completed_compute_value,
			coarse_compute_value = coarse_lod.highest_completed_value,
			camera_chunk         = camera_chunk,
			light_grid_min       = ve.light_grid_min,
			world_revision       = ve.world_revision,
		}
	}

	tracing_mutex_lock(&ve.frame_mutex, &tracing_frame_lock)
	ve.latest_snapshot_slot = slot_index
	tracing_mutex_unlock(&ve.frame_mutex, &tracing_frame_lock)

	ve.published_camera_chunk = camera_chunk
	ve.published_revision = ve.world_revision
	ve.published_coarse_revision = coarse_lod.world_revision
	ve.consumed_publish_bump = current_bump
	ve.last_published_request_frame = frame_value
	ve.has_published = true
}

@(private)
wait_for_compute_timeline :: proc(target_value: u64) {
	ZoneN("wait_compute_timeline")
	semaphore := app.computeTimelineSemaphore
	value := target_value
	wait_start: time.Tick
	if TracingIsConnected() {
		completed_before: u64
		vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, semaphore, &completed_before))
		pending_delta := i64(target_value) - i64(completed_before)
		if pending_delta < 0 do pending_delta = 0
		PlotInt("wait_compute_timeline_delta", pending_delta)
		wait_start = time.tick_now()
	}
	vk_check(
		vk.WaitSemaphores(
			app.vkDevice,
			&vk.SemaphoreWaitInfo {
				sType          = .SEMAPHORE_WAIT_INFO,
				semaphoreCount = 1,
				pSemaphores    = &semaphore,
				pValues        = &value,
			},
			max(u64),
		),
	)
	if TracingIsConnected() {
		PlotInt("wait_compute_timeline_us", i64(time.duration_microseconds(time.tick_since(wait_start))))
	}
}
