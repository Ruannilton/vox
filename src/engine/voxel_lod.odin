package engine

import "core:log"
import "core:slice"
import "core:sync"
import "core:time"
import vk "vendor:vulkan"

COARSE_STREAM_SLICE_BUDGET_MS :: 4.0
COARSE_STREAM_TICK_INTERVAL :: 64

CoarseChunkState :: enum {
	GENERATING,
	CACHED,
}

CoarseChunkRecord :: struct {
	state:              CoarseChunkState,
	storage_slot_index: u32,
	generation:         u32,
	revision:           u32,
	regenerating:       bool,
	dirty_pending:      bool,
	pending_slot:       u32,
	pending_generation: u32,
}

CoarseTask :: struct {
	coordinate:         ChunkCoordinate,
	storage_slot_index: u32,
	generation:         u32,
	revision:           u32,
	source_full_slot:   u32,
	enqueued_tick:      time.Tick,
}

CoarseTransition :: struct {
	start_ms:   u32,
	to_coarse:  bool,
}

CoarseSubmittedBatch :: struct {
	compute_timeline_value: u64,
	tasks:                  [dynamic]CoarseTask,
}

CoarseRetiringSlot :: struct {
	storage_slot_index:     u32,
	release_timeline_value: u64,
}

CoarseRetiringGraphicsSlot :: struct {
	storage_slot_index:  u32,
	release_frame_value: u64,
}

CoarseStreamingCursor :: struct {
	offsets:            [dynamic]ChunkCoordinate,
	position:           int,
	pending_unload:     [dynamic]ChunkCoordinate,
	center:             ChunkCoordinate,
	center_initialized: bool,
}

CoarseCachedEntry :: struct {
	coordinate:         ChunkCoordinate,
	storage_slot_index: u32,
	regenerating:       bool,
}

CoarseLodManager :: struct {
	records:                 map[ChunkCoordinate]CoarseChunkRecord,
	cached_entries:          [dynamic]CoarseCachedEntry,
	cached_index:            map[ChunkCoordinate]int,
	slot_neighbors:          [][6]u32,
	free_slots:              [dynamic]u32,
	slot_generations:        []u32,
	retiring_compute_slots:  [dynamic]CoarseRetiringSlot,
	retiring_graphics_slots: [dynamic]CoarseRetiringGraphicsSlot,
	level_sticky:            map[ChunkCoordinate]u32,
	transitions:             map[ChunkCoordinate]CoarseTransition,
	last_drawn:              map[ChunkCoordinate]u32,
	dirty_retry:             [dynamic]ChunkCoordinate,
	stale_notified:          map[ChunkCoordinate]struct{},
	stale_edit_count:        u64,
	last_now_ms:             u32,
	last_camera:             ChunkCoordinate,
	last_camera_initialized: bool,
	init_tick:               time.Tick,
	priority_tasks:          [dynamic]CoarseTask,
	pending_tasks:           [dynamic]CoarseTask,
	submitted_batches:       [dynamic]CoarseSubmittedBatch,
	submitted_batch_count:   u64,
	highest_completed_value: u64,
	world_revision:          u64,
	slots_starved:           bool,
	stale_count:             u64,
	last_published_count:    u32,
	last_log_time:           time.Tick,
	cursor:                  CoarseStreamingCursor,
	initialized:             bool,
}

coarse_lod: CoarseLodManager

coarse_lod_init :: proc() {
	coarse_lod.records = make(map[ChunkCoordinate]CoarseChunkRecord)
	coarse_lod.cached_index = make(map[ChunkCoordinate]int)
	coarse_lod.slot_neighbors = make([][6]u32, config.coarse_resident_slots)
	coarse_lod.level_sticky = make(map[ChunkCoordinate]u32)
	coarse_lod.transitions = make(map[ChunkCoordinate]CoarseTransition)
	coarse_lod.last_drawn = make(map[ChunkCoordinate]u32)
	coarse_lod.stale_notified = make(map[ChunkCoordinate]struct{})
	coarse_lod.init_tick = time.tick_now()
	coarse_lod.free_slots = make([dynamic]u32, 0, config.coarse_resident_slots)
	coarse_lod.slot_generations = make([]u32, config.coarse_resident_slots)
	for i in 0 ..< config.coarse_resident_slots {
		append(&coarse_lod.free_slots, u32(i))
		coarse_lod.slot_neighbors[i] = {
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
		}
	}

	full_radius2 := i64(config.lod_radius_full) * i64(config.lod_radius_full)
	coarse_radius2 := i64(config.lod_radius_coarse) * i64(config.lod_radius_coarse)
	coarse_radius := i32(config.lod_radius_coarse)
	for x in -coarse_radius ..= coarse_radius {
		for y in -coarse_radius ..= coarse_radius {
			for z in -coarse_radius ..= coarse_radius {
				offset := ChunkCoordinate{x, y, z}
				distance2 := calculate_squared_distance({}, offset)
				if distance2 > full_radius2 && distance2 <= coarse_radius2 {
					append(&coarse_lod.cursor.offsets, offset)
				}
			}
		}
	}
	slice.sort_by(coarse_lod.cursor.offsets[:], proc(a, b: ChunkCoordinate) -> bool {
		band_a := abs(a.y) <= COARSE_SURFACE_BAND_Y
		band_b := abs(b.y) <= COARSE_SURFACE_BAND_Y
		if band_a != band_b do return band_a
		distance_a := calculate_squared_distance({}, a)
		distance_b := calculate_squared_distance({}, b)
		if distance_a != distance_b do return distance_a < distance_b
		if a.x != b.x do return a.x < b.x
		if a.y != b.y do return a.y < b.y
		return a.z < b.z
	})

	coarse_lod.initialized = true
	log.infof(
		"VS-27: streaming coarse inicializado — {} offsets no anel ({}..{}], {} slots de {} B",
		len(coarse_lod.cursor.offsets),
		config.lod_radius_full,
		config.lod_radius_coarse,
		config.coarse_resident_slots,
		COARSE_OCCUPANCY_WORDS_PER_SLOT * size_of(u32) + COARSE_CELL_COUNT * size_of(u16) + size_of(CoarseChunkHeader),
	)
}

coarse_lod_destroy :: proc() {
	if !coarse_lod.initialized do return
	delete(coarse_lod.records)
	delete(coarse_lod.cached_entries)
	delete(coarse_lod.cached_index)
	delete(coarse_lod.slot_neighbors)
	delete(coarse_lod.level_sticky)
	delete(coarse_lod.transitions)
	delete(coarse_lod.last_drawn)
	delete(coarse_lod.dirty_retry)
	delete(coarse_lod.stale_notified)
	delete(coarse_lod.free_slots)
	delete(coarse_lod.slot_generations)
	delete(coarse_lod.retiring_compute_slots)
	delete(coarse_lod.retiring_graphics_slots)
	delete(coarse_lod.priority_tasks)
	delete(coarse_lod.pending_tasks)
	for &batch in coarse_lod.submitted_batches {
		delete(batch.tasks)
	}
	delete(coarse_lod.submitted_batches)
	delete(coarse_lod.cursor.offsets)
	delete(coarse_lod.cursor.pending_unload)
	coarse_lod = {}
}

coarse_lod_worker_service :: proc(ve: ^VoxelEngine, camera_chunk: ChunkCoordinate) {
	if !coarse_lod.initialized do return

	{
		ZoneN("lod_completion")
		coarse_lod_service_completions()
	}
	{
		ZoneN("lod_streaming")
		coarse_lod_drain_dirty_retry(ve)
		coarse_lod_note_coarse_only_edits(ve)
		coarse_lod_streaming_advance(camera_chunk)
	}
	{
		ZoneN("lod_claim_batch")
		coarse_lod_claim_and_submit()
	}
	{
		ZoneN("lod_publish")
		coarse_lod_report(camera_chunk)
	}
}

@(private)
coarse_lod_service_completions :: proc() {
	completed: u64
	vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, voxel_gpu.coarse_timeline_semaphore, &completed))

	completed_count := 0
	for &batch in coarse_lod.submitted_batches {
		if batch.compute_timeline_value > completed do break
		for task in batch.tasks {
			record, found := coarse_lod.records[task.coordinate]
			if !found {
				coarse_lod.stale_count += 1
				if task.source_full_slot != SLOT_INDEX_INVALID {
					append(&coarse_lod.free_slots, task.storage_slot_index)
				}
				continue
			}
			if task.source_full_slot != SLOT_INDEX_INVALID {
				if record.regenerating && record.pending_generation == task.generation {
					full_valid := false
					if full_record, full_found := active_ve.active_chunks[task.coordinate]; full_found &&
					   full_record.storage_slot_index == task.source_full_slot &&
					   full_record.state != .GENERATING {
						full_valid = true
					}
					if full_valid {
						current_revision := record.revision
						old_slot := record.storage_slot_index
						coarse_unlink_slot_neighbors(task.coordinate, old_slot)
						completed_graphics: u64
						vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics))
						safe_frame := max(completed_graphics, sync.atomic_load(&active_ve.requested_frame))
						append(&coarse_lod.retiring_graphics_slots, CoarseRetiringGraphicsSlot{
							storage_slot_index  = old_slot,
							release_frame_value = safe_frame + u64(config.frames_in_flight),
						})
						record.storage_slot_index = task.storage_slot_index
						record.generation = task.generation
						record.revision = task.revision
						record.regenerating = false
						record.dirty_pending = false
						coarse_cached_set_slot(task.coordinate, task.storage_slot_index, false)
						coarse_link_slot_neighbors(task.coordinate, task.storage_slot_index)
						coarse_lod.world_revision += 1
						if current_revision != task.revision {
							record.dirty_pending = true
							append(&coarse_lod.dirty_retry, task.coordinate)
						}
					} else {
						record.regenerating = false
						record.dirty_pending = true
						coarse_lod.stale_count += 1
						append(&coarse_lod.dirty_retry, task.coordinate)
					}
				} else {
					append(&coarse_lod.free_slots, task.storage_slot_index)
					coarse_lod.stale_count += 1
				}
				coarse_lod.records[task.coordinate] = record
				continue
			}
			if record.state == .GENERATING &&
			   record.storage_slot_index == task.storage_slot_index &&
			   record.generation == task.generation {
				record.state = .CACHED
				record.revision = task.revision
				coarse_lod.records[task.coordinate] = record
				coarse_cached_add(task.coordinate, task.storage_slot_index)
				coarse_link_slot_neighbors(task.coordinate, task.storage_slot_index)
				coarse_lod.world_revision += 1
			} else {
				coarse_lod.stale_count += 1
			}
		}
		coarse_lod.highest_completed_value = max(coarse_lod.highest_completed_value, batch.compute_timeline_value)
		completed_count += 1
	}
	for &batch in coarse_lod.submitted_batches[0:completed_count] {
		delete(batch.tasks)
	}
	remove_range(&coarse_lod.submitted_batches, 0, completed_count)

	for i := len(coarse_lod.retiring_compute_slots) - 1; i >= 0; i -= 1 {
		if coarse_lod.retiring_compute_slots[i].release_timeline_value <= completed {
			append(&coarse_lod.free_slots, coarse_lod.retiring_compute_slots[i].storage_slot_index)
			unordered_remove(&coarse_lod.retiring_compute_slots, i)
		}
	}

	completed_graphics: u64
	vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics))
	for i := len(coarse_lod.retiring_graphics_slots) - 1; i >= 0; i -= 1 {
		if coarse_lod.retiring_graphics_slots[i].release_frame_value <= completed_graphics {
			append(&coarse_lod.free_slots, coarse_lod.retiring_graphics_slots[i].storage_slot_index)
			unordered_remove(&coarse_lod.retiring_graphics_slots, i)
		}
	}
}

@(private)
coarse_lod_streaming_advance :: proc(camera_chunk: ChunkCoordinate) {
	cursor := &coarse_lod.cursor
	if !cursor.center_initialized {
		cursor.center = camera_chunk
		cursor.center_initialized = true
	}
	start := time.tick_now()
	full_radius2 := i64(config.lod_radius_full) * i64(config.lod_radius_full)
	unload_radius2 := i64(config.lod_radius_coarse_unload) * i64(config.lod_radius_coarse_unload)
	slots_exhausted := false

	unload_count := 0
	for len(cursor.pending_unload) > 0 {
		coord := pop(&cursor.pending_unload)
		coarse_lod_unload_chunk(coord, camera_chunk, unload_radius2)
		unload_count += 1
		if time.duration_milliseconds(time.tick_since(start)) >= COARSE_STREAM_SLICE_BUDGET_MS {
			break
		}
	}
	if unload_count > 0 && len(cursor.pending_unload) == 0 && len(coarse_lod.pending_tasks) > len(coarse_lod.records) {
		coarse_compact_pending_tasks()
	}

	for len(cursor.pending_unload) == 0 && cursor.position < len(cursor.offsets) {
		offset := cursor.offsets[cursor.position]
		cursor.position += 1
		coord := cursor.center + offset
		distance2 := calculate_squared_distance({}, offset)
		if distance2 > full_radius2 && coord not_in coarse_lod.records {
			if len(coarse_lod.free_slots) == 0 {
				slots_exhausted = true
			} else {
				slot := pop(&coarse_lod.free_slots)
				coarse_lod.slot_generations[slot] += 1
				generation := coarse_lod.slot_generations[slot]
				coarse_lod.records[coord] = CoarseChunkRecord{
					state              = .GENERATING,
					storage_slot_index = slot,
					generation         = generation,
				}
				append(&coarse_lod.pending_tasks, CoarseTask{coord, slot, generation, 0, SLOT_INDEX_INVALID, time.tick_now()})
			}
		}
		if cursor.position % COARSE_STREAM_TICK_INTERVAL == 0 &&
		   time.duration_milliseconds(time.tick_since(start)) >= COARSE_STREAM_SLICE_BUDGET_MS {
			break
		}
	}

	if len(cursor.pending_unload) == 0 {
		if cursor.center != camera_chunk {
			for coord in coarse_lod.records {
				if calculate_squared_distance(camera_chunk, coord) > unload_radius2 {
					append(&cursor.pending_unload, coord)
				}
			}
			cursor.center = camera_chunk
			cursor.position = 0
		} else if cursor.position == len(cursor.offsets) && coarse_lod.slots_starved && len(coarse_lod.free_slots) > 0 {
			cursor.position = 0
		}
	}

	if slots_exhausted && !coarse_lod.slots_starved {
		log.warn("VS-27: pool de slots coarse esgotado; novas requisições aguardam reciclagem")
	}
	coarse_lod.slots_starved = slots_exhausted
}

@(private)
coarse_lod_unload_chunk :: proc(coord: ChunkCoordinate, camera_chunk: ChunkCoordinate, unload_radius2: i64) {
	record, found := coarse_lod.records[coord]
	if !found do return
	if calculate_squared_distance(camera_chunk, coord) <= unload_radius2 do return

	delete_key(&coarse_lod.records, coord)
	delete_key(&coarse_lod.level_sticky, coord)
	delete_key(&coarse_lod.last_drawn, coord)
	if record.state == .GENERATING {
		coarse_retire_or_free_slot(coord, record.storage_slot_index, record.generation)
	} else {
		coarse_unlink_slot_neighbors(coord, record.storage_slot_index)
		coarse_cached_remove(coord)
		coarse_lod.world_revision += 1
		if record.regenerating {
			coarse_retire_or_free_slot(coord, record.pending_slot, record.pending_generation)
		}
		completed_graphics: u64
		vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics))
		safe_frame := max(completed_graphics, sync.atomic_load(&active_ve.requested_frame))
		append(&coarse_lod.retiring_graphics_slots, CoarseRetiringGraphicsSlot{
			storage_slot_index  = record.storage_slot_index,
			release_frame_value = safe_frame + u64(config.frames_in_flight),
		})
	}
}

@(private)
coarse_lod_claim_and_submit :: proc() {
	if len(coarse_lod.priority_tasks) == 0 && len(coarse_lod.pending_tasks) == 0 do return

	completed_coarse: u64
	vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, voxel_gpu.coarse_timeline_semaphore, &completed_coarse))

	priority_cursor := 0
	pending_cursor := 0
	defer {
		if priority_cursor > 0 {
			remove_range(&coarse_lod.priority_tasks, 0, priority_cursor)
		}
		if pending_cursor > 0 {
			remove_range(&coarse_lod.pending_tasks, 0, pending_cursor)
		}
	}

	for _ in 0 ..< COARSE_BATCHES_IN_FLIGHT {
		if coarse_lod.submitted_batch_count >= COARSE_BATCHES_IN_FLIGHT &&
		   coarse_lod.submitted_batch_count - COARSE_BATCHES_IN_FLIGHT + 1 > completed_coarse {
			break
		}
		if priority_cursor >= len(coarse_lod.priority_tasks) && pending_cursor >= len(coarse_lod.pending_tasks) {
			break
		}

		batch := CoarseSubmittedBatch {
			compute_timeline_value = coarse_lod.submitted_batch_count + 1,
		}
		for len(batch.tasks) < COARSE_CHUNKS_PER_BATCH && priority_cursor < len(coarse_lod.priority_tasks) {
			task := coarse_lod.priority_tasks[priority_cursor]
			priority_cursor += 1
			if coarse_task_is_valid(task) {
				append(&batch.tasks, task)
			}
		}
		for len(batch.tasks) < COARSE_CHUNKS_PER_BATCH && pending_cursor < len(coarse_lod.pending_tasks) {
			task := coarse_lod.pending_tasks[pending_cursor]
			pending_cursor += 1
			if coarse_task_is_valid(task) {
				append(&batch.tasks, task)
			}
		}
		if len(batch.tasks) == 0 {
			delete(batch.tasks)
			continue
		}

		ring_index := int(coarse_lod.submitted_batch_count % COARSE_BATCHES_IN_FLIGHT)
		job_offset := ring_index * COARSE_CHUNKS_PER_BATCH
		for task, i in batch.tasks {
			voxel_gpu.coarse_generation_jobs_mapped[job_offset + i] = CoarseGenerationJob {
				chunk_world_origin = task.coordinate * CHUNK_SIZE,
				storage_slot_index = task.storage_slot_index,
				revision           = task.revision,
				generation         = task.generation,
				source_full_slot   = task.source_full_slot,
			}
		}

		cmd := voxel_gpu.coarse_command_buffers[ring_index]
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
		vk.CmdBindDescriptorSets(cmd, .COMPUTE, app.computePipelineLayout, 0, 1, &voxel_gpu.descriptor_set, 2, &dynamic_offsets[0])
		push_constants := VoxelPushConstants {
			batch_job_offset       = u32(job_offset),
			visible_chunk_capacity = config.visible_capacity,
		}
		vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &push_constants)

		tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_COMPUTE)
		generate_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_COMPUTE, "lod_generate")
		vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.lod_generate_pipeline)
		vk.CmdDispatch(cmd, u32(len(batch.tasks)), 1, 1)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_COMPUTE, generate_query)
		vk_check(vk.EndCommandBuffer(cmd))

		coarse_lod.submitted_batch_count += 1
		if TracingIsConnected() {
			PlotInt("coarse_batches_submitted", i64(coarse_lod.submitted_batch_count))
		}
		append(&coarse_lod.submitted_batches, batch)
		vk_check(
			vk.QueueSubmit2(
				app.queues[.Compute].queue,
				1,
				&vk.SubmitInfo2 {
					sType                  = .SUBMIT_INFO_2,
					commandBufferInfoCount = 1,
					pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
						sType         = .COMMAND_BUFFER_SUBMIT_INFO,
						commandBuffer = cmd,
					},
					signalSemaphoreInfoCount = 1,
					pSignalSemaphoreInfos    = &vk.SemaphoreSubmitInfo {
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = voxel_gpu.coarse_timeline_semaphore,
						value     = batch.compute_timeline_value,
						stageMask = {.ALL_COMMANDS},
					},
				},
				{},
			),
		)
	}
}

@(private)
coarse_lod_report :: proc(camera_chunk: ChunkCoordinate) {
	cached := len(coarse_lod.cached_entries)
	total_pending := len(coarse_lod.priority_tasks) + len(coarse_lod.pending_tasks)
	if TracingIsConnected() {
		oldest_task_ms: i64 = 0
		now_tick := time.tick_now()
		if len(coarse_lod.priority_tasks) > 0 {
			oldest_task_ms = max(
				oldest_task_ms,
				i64(time.duration_milliseconds(time.tick_diff(coarse_lod.priority_tasks[0].enqueued_tick, now_tick))),
			)
		}
		if len(coarse_lod.pending_tasks) > 0 {
			oldest_task_ms = max(
				oldest_task_ms,
				i64(time.duration_milliseconds(time.tick_diff(coarse_lod.pending_tasks[0].enqueued_tick, now_tick))),
			)
		}
		PlotInt("lod_chunks_cached", i64(cached))
		PlotInt("lod_chunks_generating", i64(len(coarse_lod.records) - cached))
		PlotInt("lod_pending_tasks", i64(total_pending))
		PlotInt("coarse_pending_tasks", i64(total_pending))
		PlotInt("coarse_oldest_task_ms", oldest_task_ms)
		PlotInt("lod_slots_free", i64(len(coarse_lod.free_slots)))
		PlotInt("lod_stale_completions", i64(coarse_lod.stale_count))
		PlotInt("lod_queue_depth", i64(coarse_lod.submitted_batch_count) - i64(coarse_lod.highest_completed_value))
		PlotInt("lod_transitions_active", i64(len(coarse_lod.transitions)))
		PlotInt("lod_stale_edits", i64(coarse_lod.stale_edit_count))
	}
	if time.duration_seconds(time.tick_since(coarse_lod.last_log_time)) >= 5.0 {
		coarse_lod.last_log_time = time.tick_now()
		log.infof(
			"VS-27: coarse cached={} gerando={} pendentes={} slots_livres={} lotes={} stale={} visíveis_publicados={}",
			cached,
			len(coarse_lod.records) - cached,
			total_pending,
			len(coarse_lod.free_slots),
			coarse_lod.submitted_batch_count,
			coarse_lod.stale_count,
			coarse_lod.last_published_count,
		)
	}
}

coarse_lod_is_coarse_level :: proc(coord: ChunkCoordinate, distance2: i64) -> bool {
	sticky_limit := i64(config.full_radius_vision + 2)
	if distance2 > sticky_limit * sticky_limit do return true

	hysteresis := f64(config.lod_hysteresis_half_chunks) * 0.5
	full := f64(config.lod_radius_full)
	low2 := (full - hysteresis) * (full - hysteresis)
	high2 := (full + hysteresis) * (full + hysteresis)
	distance := f64(distance2)
	if distance <= low2 {
		if coord in coarse_lod.level_sticky {
			delete_key(&coarse_lod.level_sticky, coord)
		}
		return false
	}
	if distance > high2 {
		coarse_lod.level_sticky[coord] = 1
		return true
	}
	if level, found := coarse_lod.level_sticky[coord]; found {
		return level == 1
	}
	is_coarse := distance > full * full
	coarse_lod.level_sticky[coord] = 1 if is_coarse else 0
	return is_coarse
}

coarse_lod_ready :: proc(coord: ChunkCoordinate) -> bool {
	record, found := coarse_lod.records[coord]
	return found && record.state == .CACHED && !record.regenerating
}

coarse_lod_mark_dirty :: proc(coord: ChunkCoordinate, full_slot: u32) {
	record, found := coarse_lod.records[coord]
	if !found do return
	record.revision += 1
	if coord in coarse_lod.transitions {
		delete_key(&coarse_lod.transitions, coord)
		coarse_lod.last_drawn[coord] = 0
	}
	if !record.regenerating && !record.dirty_pending {
		record.dirty_pending = true
		append(&coarse_lod.dirty_retry, coord)
	}
	coarse_lod.records[coord] = record
}

coarse_lod_note_coarse_only_edits :: proc(ve: ^VoxelEngine) {
	for coord in ve.edit.pending {
		if coord in coarse_lod.records && coord not_in ve.active_chunks {
			if coord not_in coarse_lod.stale_notified {
				coarse_lod.stale_notified[coord] = struct{}{}
				coarse_lod.stale_edit_count += 1
				log.warnf("VS-27: edição pendente em chunk coarse-only {} — view stale até existir full (limitação aceita)", coord)
			}
		}
	}
	for coord in coarse_lod.stale_notified {
		if coord not_in ve.edit.pending {
			delete_key(&coarse_lod.stale_notified, coord)
		}
	}
}

@(private)
coarse_lod_drain_dirty_retry :: proc(ve: ^VoxelEngine) {
	if len(coarse_lod.dirty_retry) == 0 do return
	retry := make([dynamic]ChunkCoordinate, 0, len(coarse_lod.dirty_retry), context.temp_allocator)
	for coord in coarse_lod.dirty_retry {
		record, found := coarse_lod.records[coord]
		if !found || record.regenerating || !record.dirty_pending do continue
		full_slot := SLOT_INDEX_INVALID
		full_valid := false
		if full_record, full_found := ve.active_chunks[coord]; full_found && full_record.state != .GENERATING {
			full_slot = full_record.storage_slot_index
			full_valid = true
		}
		if len(coarse_lod.free_slots) == 0 {
			append(&retry, coord)
			continue
		}
		slot := pop(&coarse_lod.free_slots)
		coarse_lod.slot_generations[slot] += 1
		generation := coarse_lod.slot_generations[slot]
		record.regenerating = true
		record.dirty_pending = false
		record.pending_slot = slot
		record.pending_generation = generation
		coarse_lod.records[coord] = record
		coarse_cached_set_slot(coord, record.storage_slot_index, true)
		source := full_slot if full_valid else SLOT_INDEX_INVALID
		append(&coarse_lod.priority_tasks, CoarseTask{coord, slot, generation, record.revision, source, time.tick_now()})
	}
	clear(&coarse_lod.dirty_retry)
	for coord in retry {
		append(&coarse_lod.dirty_retry, coord)
	}
}

coarse_lod_update_transitions :: proc(ve: ^VoxelEngine, camera_chunk: ChunkCoordinate) {
	coarse_lod.last_now_ms = u32(time.duration_milliseconds(time.tick_since(coarse_lod.init_tick)))

	full_radius2 := i64(config.lod_radius_full) * i64(config.lod_radius_full)
	if coarse_lod.last_camera_initialized &&
	   calculate_squared_distance(camera_chunk, coarse_lod.last_camera) > full_radius2 {
		clear(&coarse_lod.transitions)
	}
	coarse_lod.last_camera = camera_chunk
	coarse_lod.last_camera_initialized = true

	expired := make([dynamic]ChunkCoordinate, 0, 16, context.temp_allocator)
	for coord, transition in coarse_lod.transitions {
		if coarse_lod.last_now_ms - transition.start_ms >= config.lod_transition_ms {
			append(&expired, coord)
		}
	}
	for coord in expired {
		transition := coarse_lod.transitions[coord]
		coarse_lod.last_drawn[coord] = 1 if transition.to_coarse else 0
		delete_key(&coarse_lod.transitions, coord)
	}

	for coord, level in coarse_lod.level_sticky {
		last, seen := coarse_lod.last_drawn[coord]
		if !seen {
			coarse_lod.last_drawn[coord] = level
			continue
		}
		if transition, active := coarse_lod.transitions[coord]; active {
			transition_target := u32(1) if transition.to_coarse else 0
			if level != transition_target {
				elapsed := coarse_lod.last_now_ms - transition.start_ms
				restarted := CoarseTransition{to_coarse = level == 1}
				if elapsed < config.lod_transition_ms {
					restarted.start_ms = coarse_lod.last_now_ms - (config.lod_transition_ms - elapsed)
				} else {
					restarted.start_ms = coarse_lod.last_now_ms
				}
				coarse_lod.transitions[coord] = restarted
			}
			continue
		}
		if level == last do continue
		full_ready := false
		if full_record, full_found := ve.active_chunks[coord]; full_found && full_record.state == .RENDERABLE {
			full_ready = true
		}
		if full_ready && coarse_lod_ready(coord) {
			coarse_lod.transitions[coord] = CoarseTransition{start_ms = coarse_lod.last_now_ms, to_coarse = level == 1}
		}
	}
}

@(private)
coarse_lod_transition_weight :: proc(transition: CoarseTransition) -> u32 {
	if config.lod_transition_ms == 0 do return 255
	elapsed := coarse_lod.last_now_ms - transition.start_ms
	return min(elapsed * 255 / config.lod_transition_ms, 255)
}

coarse_lod_full_transition :: proc(coord: ChunkCoordinate) -> (mode: u32, weight: u32, active: bool) {
	transition, found := coarse_lod.transitions[coord]
	if !found do return 0, 0, false
	mode = 1 if transition.to_coarse else 2
	return mode, coarse_lod_transition_weight(transition), true
}

coarse_lod_coarse_transition :: proc(coord: ChunkCoordinate) -> (mode: u32, weight: u32, active: bool) {
	transition, found := coarse_lod.transitions[coord]
	if !found do return 0, 0, false
	mode = 2 if transition.to_coarse else 1
	return mode, coarse_lod_transition_weight(transition), true
}

coarse_lod_publish_visible :: proc(
	ve: ^VoxelEngine,
	destination: []VisibleCoarseChunk,
	camera_chunk: ChunkCoordinate,
) -> u32 {
	if !coarse_lod.initialized do return 0
	ZoneN("lod_publish")
	coarse_radius2 := i64(config.lod_radius_coarse) * i64(config.lod_radius_coarse)
	transitions_active := len(coarse_lod.transitions) > 0
	count: u32 = 0
	for cached in coarse_lod.cached_entries {
		if cached.regenerating do continue
		if int(count) >= len(destination) do break
		distance2 := calculate_squared_distance(camera_chunk, cached.coordinate)
		if distance2 > coarse_radius2 do continue
		mode: u32 = 0
		weight: u32 = 0
		in_transition := false
		if transitions_active {
			mode, weight, in_transition = coarse_lod_coarse_transition(cached.coordinate)
		}
		if !in_transition && !coarse_lod_is_coarse_level(cached.coordinate, distance2) do continue

		destination[count] = VisibleCoarseChunk {
			chunk_world_origin = {
				cached.coordinate.x * CHUNK_SIZE,
				cached.coordinate.y * CHUNK_SIZE,
				cached.coordinate.z * CHUNK_SIZE,
			},
			storage_slot_index = cached.storage_slot_index,
			neighbor_slots     = coarse_lod.slot_neighbors[cached.storage_slot_index],
			transition_flags   = mode if in_transition else 0,
			transition_param   = weight if in_transition else 0,
		}
		count += 1
	}
	coarse_lod.last_published_count = count
	return count
}

coarse_lod_has_work :: proc(camera_chunk: ChunkCoordinate) -> bool {
	if !coarse_lod.initialized do return false
	if len(coarse_lod.priority_tasks) > 0 || len(coarse_lod.pending_tasks) > 0 do return true
	if len(coarse_lod.cursor.pending_unload) > 0 || !coarse_lod.cursor.center_initialized do return true
	if coarse_lod.cursor.center != camera_chunk || coarse_lod.cursor.position < len(coarse_lod.cursor.offsets) do return true
	return false
}

@(private="file")
coarse_task_is_valid :: proc(task: CoarseTask) -> bool {
	record, found := coarse_lod.records[task.coordinate]
	if !found do return false
	if task.source_full_slot != SLOT_INDEX_INVALID {
		return record.regenerating &&
			record.pending_slot == task.storage_slot_index &&
			record.pending_generation == task.generation
	}
	return record.state == .GENERATING &&
		record.storage_slot_index == task.storage_slot_index &&
		record.generation == task.generation
}

@(private="file")
coarse_retire_or_free_slot :: proc(coord: ChunkCoordinate, slot_index: u32, generation: u32) {
	for batch in coarse_lod.submitted_batches {
		for task in batch.tasks {
			if task.coordinate == coord &&
			   task.storage_slot_index == slot_index &&
			   task.generation == generation {
				append(&coarse_lod.retiring_compute_slots, CoarseRetiringSlot{
					storage_slot_index     = slot_index,
					release_timeline_value = batch.compute_timeline_value,
				})
				return
			}
		}
	}
	append(&coarse_lod.free_slots, slot_index)
}

@(private="file")
coarse_compact_pending_tasks :: proc() {
	write_index := 0
	for task in coarse_lod.pending_tasks {
		if coarse_task_is_valid(task) {
			coarse_lod.pending_tasks[write_index] = task
			write_index += 1
		}
	}
	resize(&coarse_lod.pending_tasks, write_index)
}

@(private="file")
coarse_cached_add :: proc(coord: ChunkCoordinate, slot_index: u32) {
	if existing_index, exists := coarse_lod.cached_index[coord]; exists {
		coarse_lod.cached_entries[existing_index].storage_slot_index = slot_index
		coarse_lod.cached_entries[existing_index].regenerating = false
		return
	}
	coarse_lod.cached_index[coord] = len(coarse_lod.cached_entries)
	append(&coarse_lod.cached_entries, CoarseCachedEntry{
		coordinate         = coord,
		storage_slot_index = slot_index,
		regenerating       = false,
	})
}

@(private="file")
coarse_cached_set_slot :: proc(coord: ChunkCoordinate, slot_index: u32, regenerating: bool) {
	if existing_index, exists := coarse_lod.cached_index[coord]; exists {
		coarse_lod.cached_entries[existing_index].storage_slot_index = slot_index
		coarse_lod.cached_entries[existing_index].regenerating = regenerating
	}
}

@(private="file")
coarse_cached_remove :: proc(coord: ChunkCoordinate) {
	index, found := coarse_lod.cached_index[coord]
	if !found do return
	last_entry := pop(&coarse_lod.cached_entries)
	if index < len(coarse_lod.cached_entries) {
		coarse_lod.cached_entries[index] = last_entry
		coarse_lod.cached_index[last_entry.coordinate] = index
	}
	delete_key(&coarse_lod.cached_index, coord)
}

@(private="file")
coarse_link_slot_neighbors :: proc(coord: ChunkCoordinate, slot_index: u32) {
	coarse_lod.slot_neighbors[slot_index] = {
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
	}
	opposite_map := OPPOSITE_NEIGHBOR_INDEX
	for offset, direction in NEIGHBOR_OFFSETS {
		neighbor_coord := coord + offset
		neighbor_record, found := coarse_lod.records[neighbor_coord]
		if !found || neighbor_record.state != .CACHED {
			continue
		}
		coarse_lod.slot_neighbors[slot_index][direction] = neighbor_record.storage_slot_index
		coarse_lod.slot_neighbors[neighbor_record.storage_slot_index][opposite_map[direction]] = slot_index
	}
}

@(private="file")
coarse_unlink_slot_neighbors :: proc(coord: ChunkCoordinate, slot_index: u32) {
	opposite_map := OPPOSITE_NEIGHBOR_INDEX
	for offset, direction in NEIGHBOR_OFFSETS {
		neighbor_coord := coord + offset
		neighbor_record, found := coarse_lod.records[neighbor_coord]
		if !found || neighbor_record.state != .CACHED {
			continue
		}
		opposite_direction := opposite_map[direction]
		if coarse_lod.slot_neighbors[neighbor_record.storage_slot_index][opposite_direction] == slot_index {
			coarse_lod.slot_neighbors[neighbor_record.storage_slot_index][opposite_direction] = NEIGHBOR_SLOT_INVALID
		}
	}
	coarse_lod.slot_neighbors[slot_index] = {
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
	}
}

@(private)
wait_for_coarse_timeline :: proc(target_value: u64) {
	ZoneN("wait_coarse_timeline")
	semaphore := voxel_gpu.coarse_timeline_semaphore
	value := target_value
	wait_start: time.Tick
	if TracingIsConnected() {
		completed_before: u64
		vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, semaphore, &completed_before))
		pending_delta := i64(target_value) - i64(completed_before)
		if pending_delta < 0 do pending_delta = 0
		PlotInt("wait_coarse_timeline_delta", pending_delta)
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
		PlotInt("wait_coarse_timeline_us", i64(time.duration_microseconds(time.tick_since(wait_start))))
	}
}
