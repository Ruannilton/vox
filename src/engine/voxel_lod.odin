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

CoarseLodManager :: struct {
	records:                 map[ChunkCoordinate]CoarseChunkRecord,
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
	pending_tasks:           [dynamic]CoarseTask,
	submitted_batches:       [dynamic]CoarseSubmittedBatch,
	submitted_batch_count:   u64,
	highest_completed_value: u64,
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
	coarse_lod.level_sticky = make(map[ChunkCoordinate]u32)
	coarse_lod.transitions = make(map[ChunkCoordinate]CoarseTransition)
	coarse_lod.last_drawn = make(map[ChunkCoordinate]u32)
	coarse_lod.stale_notified = make(map[ChunkCoordinate]struct{})
	coarse_lod.init_tick = time.tick_now()
	coarse_lod.free_slots = make([dynamic]u32, 0, config.coarse_resident_slots)
	coarse_lod.slot_generations = make([]u32, config.coarse_resident_slots)
	for i in 0 ..< config.coarse_resident_slots {
		append(&coarse_lod.free_slots, u32(i))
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
	delete(coarse_lod.level_sticky)
	delete(coarse_lod.transitions)
	delete(coarse_lod.last_drawn)
	delete(coarse_lod.dirty_retry)
	delete(coarse_lod.stale_notified)
	delete(coarse_lod.free_slots)
	delete(coarse_lod.slot_generations)
	delete(coarse_lod.retiring_compute_slots)
	delete(coarse_lod.retiring_graphics_slots)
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
				// VS-27/T3.2: conclusão de regeneração E1 — swap atômico do slot.
				if record.regenerating && record.pending_generation == task.generation {
					full_valid := false
					if full_record, full_found := active_ve.active_chunks[task.coordinate]; full_found &&
					   full_record.storage_slot_index == task.source_full_slot &&
					   full_record.state != .GENERATING {
						full_valid = true
					}
					if full_valid {
						current_revision := record.revision
						completed_graphics: u64
						vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics))
						append(&coarse_lod.retiring_graphics_slots, CoarseRetiringGraphicsSlot{
							storage_slot_index  = record.storage_slot_index,
							release_frame_value = completed_graphics,
						})
						record.storage_slot_index = task.storage_slot_index
						record.generation = task.generation
						record.revision = task.revision
						record.regenerating = false
						record.dirty_pending = false
						if current_revision != task.revision {
							// edições chegaram durante a regen: coalesce re-enfileirando a última
							record.dirty_pending = true
							append(&coarse_lod.dirty_retry, task.coordinate)
						}
					} else {
						// full sumiu/trocou durante a regen: descarta o resultado e
						// regenera por worldgen (sem journal para coarse-only nesta fatia).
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
	if completed_count > 0 {
		tracing_mutex_lock(&active_ve.frame_mutex, &tracing_frame_lock)
		active_ve.publish_bump += 1
		tracing_mutex_unlock(&active_ve.frame_mutex, &tracing_frame_lock)
	}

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
		coarse_lod_unload_chunk(coord, unload_radius2)
		unload_count += 1
		if time.duration_milliseconds(time.tick_since(start)) >= COARSE_STREAM_SLICE_BUDGET_MS {
			break
		}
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

	if len(cursor.pending_unload) == 0 && cursor.position == len(cursor.offsets) {
		for coord in coarse_lod.records {
			if calculate_squared_distance(camera_chunk, coord) > unload_radius2 {
				append(&cursor.pending_unload, coord)
			}
		}
		cursor.center = camera_chunk
		cursor.position = 0
	}

	if slots_exhausted && !coarse_lod.slots_starved {
		log.warn("VS-27: pool de slots coarse esgotado; novas requisições aguardam reciclagem")
	}
	coarse_lod.slots_starved = slots_exhausted
}

@(private)
coarse_lod_unload_chunk :: proc(coord: ChunkCoordinate, unload_radius2: i64) {
	record, found := coarse_lod.records[coord]
	if !found do return
	if calculate_squared_distance(coarse_lod.cursor.center, coord) <= unload_radius2 do return

	delete_key(&coarse_lod.records, coord)
	delete_key(&coarse_lod.level_sticky, coord)
	for task, i in coarse_lod.pending_tasks {
		if task.coordinate == coord {
			unordered_remove(&coarse_lod.pending_tasks, i)
			break
		}
	}
	if record.state == .GENERATING {
		append(&coarse_lod.retiring_compute_slots, CoarseRetiringSlot{
			storage_slot_index     = record.storage_slot_index,
			release_timeline_value = coarse_lod.submitted_batch_count,
		})
	} else {
		// VS-27/T2.1 (guard B1 gráfico): slot publicado só aposenta quando nenhum
		// frame em voo o referencia — mesmo padrão do streaming full.
		completed_graphics: u64
		vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics))
		append(&coarse_lod.retiring_graphics_slots, CoarseRetiringGraphicsSlot{
			storage_slot_index  = record.storage_slot_index,
			release_frame_value = completed_graphics,
		})
	}
}

@(private)
coarse_lod_claim_and_submit :: proc() {
	if len(coarse_lod.pending_tasks) == 0 do return

	if coarse_lod.submitted_batch_count >= u64(config.batches_in_flight) {
		ZoneN("lod_wait_batch_slot")
		wait_for_coarse_timeline(coarse_lod.submitted_batch_count - u64(config.batches_in_flight) + 1)
	}
	ring_index := int(coarse_lod.submitted_batch_count % u64(config.batches_in_flight))
	job_offset := ring_index * int(config.chunks_per_batch)

	batch: CoarseSubmittedBatch
	batch.compute_timeline_value = coarse_lod.submitted_batch_count + 1
	for len(batch.tasks) < int(config.chunks_per_batch) && len(coarse_lod.pending_tasks) > 0 {
		append(&batch.tasks, pop(&coarse_lod.pending_tasks))
	}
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

@(private)
coarse_lod_report :: proc(camera_chunk: ChunkCoordinate) {
	cached := 0
	for _, record in coarse_lod.records {
		if record.state == .CACHED do cached += 1
	}
	if TracingIsConnected() {
		oldest_task_ms: i64 = 0
		now_tick := time.tick_now()
		for task in coarse_lod.pending_tasks {
			age_ms := i64(time.duration_milliseconds(time.tick_diff(task.enqueued_tick, now_tick)))
			if age_ms > oldest_task_ms {
				oldest_task_ms = age_ms
			}
		}
		PlotInt("lod_chunks_cached", i64(cached))
		PlotInt("lod_chunks_generating", i64(len(coarse_lod.records) - cached))
		PlotInt("lod_pending_tasks", i64(len(coarse_lod.pending_tasks)))
		PlotInt("coarse_pending_tasks", i64(len(coarse_lod.pending_tasks)))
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
			len(coarse_lod.pending_tasks),
			len(coarse_lod.free_slots),
			coarse_lod.submitted_batch_count,
			coarse_lod.stale_count,
			coarse_lod.last_published_count,
		)
	}
}

// VS-27/T2.1: seleção de nível com histerese sticky na banda full ± h/2.
// Chamada apenas na worker (publish full e publish coarse usam a MESMA função
// e o MESMO mapa, garantindo conjuntos complementares no mesmo publish).
coarse_lod_is_coarse_level :: proc(coord: ChunkCoordinate, distance2: i64) -> bool {
	hysteresis := f64(config.lod_hysteresis_half_chunks) * 0.5
	full := f64(config.lod_radius_full)
	low2 := (full - hysteresis) * (full - hysteresis)
	high2 := (full + hysteresis) * (full + hysteresis)
	distance := f64(distance2)
	if distance <= low2 {
		delete_key(&coarse_lod.level_sticky, coord)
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

// VS-27/T3.2: E1 aplicado no full — revisão nova, dirty e regeneração a partir
// do slot full (contém as edições). Transição ativa do chunk é cancelada e o
// full volta a ser autoritativo até o swap concluir.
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

// VS-27/T3.2: edição endereçada a chunk coarse-only — permanece pendente no E1
// e é reportada como stale (nunca aplica ID direto nas células).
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
		source := full_slot if full_valid else SLOT_INDEX_INVALID
		append(&coarse_lod.pending_tasks, CoarseTask{coord, slot, generation, record.revision, source, time.tick_now()})
	}
	clear(&coarse_lod.dirty_retry)
	for coord in retry {
		append(&coarse_lod.dirty_retry, coord)
	}
}

// VS-27/T3.1: máquina de transições FULL↔COARSE. Roda na worker antes dos dois
// publishes do frame; pesos são escritos nos rings por frame em voo.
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
				// reversão dentro da banda: reinicia no sentido oposto mantendo o progresso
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

// Modo/peso do nível FULL em transição (1 = saindo, 2 = entrando).
coarse_lod_full_transition :: proc(coord: ChunkCoordinate) -> (mode: u32, weight: u32, active: bool) {
	transition, found := coarse_lod.transitions[coord]
	if !found do return 0, 0, false
	mode = 1 if transition.to_coarse else 2
	return mode, coarse_lod_transition_weight(transition), true
}

// Modo/peso do nível COARSE em transição (2 = entrando, 1 = saindo).
coarse_lod_coarse_transition :: proc(coord: ChunkCoordinate) -> (mode: u32, weight: u32, active: bool) {
	transition, found := coarse_lod.transitions[coord]
	if !found do return 0, 0, false
	mode = 2 if transition.to_coarse else 1
	return mode, coarse_lod_transition_weight(transition), true
}

// Publica o conjunto visível coarse do frame no ring (mesma disciplina do
// publish full: escrito na worker, consumido pelo frame_index correspondente).
coarse_lod_publish_visible :: proc(ve: ^VoxelEngine, frame_index: u32, camera_chunk: ChunkCoordinate) -> u32 {
	if !coarse_lod.initialized do return 0
	ZoneN("lod_publish")
	offset := int(frame_index) * int(config.coarse_visible_capacity)
	coarse_radius2 := i64(config.lod_radius_coarse) * i64(config.lod_radius_coarse)
	count: u32 = 0
	for coord, record in coarse_lod.records {
		if record.state != .CACHED do continue
		if record.regenerating do continue // full autoritativo até o swap (T3.2)
		if count >= config.coarse_visible_capacity do break
		distance2 := calculate_squared_distance(camera_chunk, coord)
		if distance2 > coarse_radius2 do continue
		mode, weight, in_transition := coarse_lod_coarse_transition(coord)
		if !coarse_lod_is_coarse_level(coord, distance2) && !in_transition do continue

		entry := VisibleCoarseChunk {
			chunk_world_origin = {coord.x * CHUNK_SIZE, coord.y * CHUNK_SIZE, coord.z * CHUNK_SIZE},
			storage_slot_index = record.storage_slot_index,
		}
		if in_transition {
			entry.transition_flags = mode
			entry.transition_param = weight
		}
		for neighbor_offset, i in NEIGHBOR_OFFSETS {
			entry.neighbor_slots[i] = NEIGHBOR_SLOT_INVALID
			neighbor_coord := coord + neighbor_offset
			if neighbor_record, found := coarse_lod.records[neighbor_coord]; found && neighbor_record.state == .CACHED {
				entry.neighbor_slots[i] = neighbor_record.storage_slot_index
			}
		}
		voxel_gpu.coarse_visible_chunks_mapped[offset + int(count)] = entry
		count += 1
	}
	coarse_lod.last_published_count = count
	return count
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
