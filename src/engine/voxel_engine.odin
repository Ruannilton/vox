package engine

import "core:log"
import "core:math"
import "core:slice"
import "core:sync"
import "core:thread"
import "core:time"
import vma "shared:vma"
import vk "vendor:vulkan"

STREAMING_SLICE_BUDGET_MS   :: 6.0
STREAMING_TICK_INTERVAL     :: 64
PUBLISH_SNAPSHOT_SLOT_COUNT :: 3
TASK_DISTANCE_BUCKET_COUNT  :: 64
TASK_DISTANCE_BUCKET_SHIFT  :: 4
OPPOSITE_NEIGHBOR_INDEX     :: [6]int{1, 0, 3, 2, 5, 4}

ChunkState :: enum {
	GENERATING,
	CACHED,
	RENDERABLE,
	EMPTY, 
}

ChunkRecord :: struct {
	state:              ChunkState,
	storage_slot_index: u32,
	generation:         u32,
}

VisibleSetEntry :: struct {
	coordinate:         ChunkCoordinate,
	storage_slot_index: u32,
}

WorldSnapshotMeta :: struct {
	publish_id:           u64,
	published_frame:      u64,
	visible_count:        u32,
	coarse_visible_count: u32,
	loaded_count:         u32,
	compute_value:        u64,
	coarse_compute_value: u64,
	camera_chunk:         ChunkCoordinate,
	light_grid_min:       ChunkCoordinate,
	world_revision:       u64,
}

PublishSnapshotSlot :: struct {
	meta:            WorldSnapshotMeta,
	visible_entries: []VisibleChunk,
	coarse_entries:  []VisibleCoarseChunk,
	active_leases:   i32,
}

GenerationTask :: struct {
	coordinate:         ChunkCoordinate,
	storage_slot_index: u32,
	generation:         u32,
	mirror_ring_slot:   i32,
	export_only:        bool,
	enqueued_tick:      time.Tick,
}

SubmittedBatch :: struct {
	compute_timeline_value: u64,
	tasks:                  [dynamic]GenerationTask, 
}

RetiringSlot :: struct {
	storage_slot_index:  u32,
	release_frame_value: u64,
}

RetiringComputeSlot :: struct {
	storage_slot_index:     u32,
	release_timeline_value: u64,
}

StreamingCursor :: struct {
	center:             ChunkCoordinate,
	offsets:            [dynamic]ChunkCoordinate,
	position:           int,
	pending_unload:     [dynamic]ChunkCoordinate,
	center_initialized: bool,
}

VoxelEngine :: struct {
	active_chunks:                  map[ChunkCoordinate]ChunkRecord,
	free_storage_slots:             [dynamic]u32,
	retiring_slots:                 [dynamic]RetiringSlot,
	retiring_compute_slots:         [dynamic]RetiringComputeSlot,
	slot_generations:               []u32,
	last_camera_chunk:              ChunkCoordinate,
	streaming_cursor:               StreamingCursor,
	visible_set:                    [dynamic]VisibleSetEntry,
	visible_membership:             map[ChunkCoordinate]int,
	visible_set_camera:             ChunkCoordinate,
	visible_set_initialized:        bool,
	update_appended_tasks:          int,   
	slots_starved:                  bool,
	first_update:                   bool,
	highest_completed_compute_value: u64,
	empty_chunks_active:            int,   
	slots_saved_total:              u64,   
	last_empty_log_time:            time.Tick,
	edit:                           EditManager,
	mirror:                         MirrorManager,
	physics:                        PhysicsManager, 
	gameplay:                       GameplayManager, 
	multiblock:                     MultiblockRegistry,
	light_dirty:                    map[ChunkCoordinate]struct{},
	light_slots:                    map[ChunkCoordinate]u32,
	free_light_slots:               [dynamic]u32,
	retiring_light_slots:           [dynamic]RetiringLightSlot,
	last_light_camera_chunk:        ChunkCoordinate,
	light_slots_starved:            bool,
	light_grid_min:                 ChunkCoordinate,
	light_stage_mutex:              sync.Mutex,
	staged_light_jobs:              [dynamic]LightJob,
	last_mirror_camera_chunk:       ChunkCoordinate,
	last_mirror_world_revision:     u64,
	slot_neighbors:                 [][6]u32,
	view_camera:                    ^Camera,

	queue_mutex:             sync.Mutex,
	queue_condition:         sync.Cond,
	task_buckets:            [TASK_DISTANCE_BUCKET_COUNT][dynamic]GenerationTask,
	pending_task_count:      int,
	task_bucket_center:      ChunkCoordinate,
	task_bucket_initialized: bool,
	pending_export_tasks:    [dynamic]GenerationTask,
	submitted_batches:       [dynamic]SubmittedBatch,
	priority_camera_chunk:   ChunkCoordinate,
	worker_stop_requested:   u32,
	worker_wake_pending:     u32,
	worker_sleeping:         u32,

	worker: ^thread.Thread,

	frame_mutex:             sync.Mutex,
	publish_slots:           [PUBLISH_SNAPSHOT_SLOT_COUNT]PublishSnapshotSlot,
	latest_snapshot_slot:    int,
	next_publish_id:         u64,
	gpu_ring_publish_id:     [MAX_FRAMES_IN_FLIGHT]u64,
	requested_camera_packed: u64,
	requested_frame:         u64,
	last_published_request_frame: u64,
	published_camera_chunk:  ChunkCoordinate,
	world_revision:          u64,
	published_revision:      u64,
	published_coarse_revision: u64,
	has_published:           bool,
	publish_bump:            u64,
	consumed_publish_bump:   u64,
}

active_ve: ^VoxelEngine

calculate_squared_distance :: proc "contextless" (a, b: ChunkCoordinate) -> i64 {
	dx := i64(a.x) - i64(b.x)
	dy := i64(a.y) - i64(b.y)
	dz := i64(a.z) - i64(b.z)
	return dx * dx + dy * dy + dz * dz
}

floor_div_i32 :: proc "contextless" (value, divisor: i32) -> i32 {
	q := value / divisor
	if value % divisor != 0 && (value < 0) != (divisor < 0) {
		q -= 1
	}
	return q
}

task_matches :: proc "contextless" (task: GenerationTask, coord: ChunkCoordinate, record: ChunkRecord) -> bool {
	return task.coordinate == coord &&
		task.storage_slot_index == record.storage_slot_index &&
		task.generation == record.generation
}

voxel_engine_init :: proc() -> ^VoxelEngine {
	ve := new(VoxelEngine)
	ve^ = VoxelEngine {
		active_chunks         = make(map[ChunkCoordinate]ChunkRecord),
		visible_membership    = make(map[ChunkCoordinate]int),
		free_storage_slots    = make([dynamic]u32, 0, config.resident_slots),
		slot_generations      = make([]u32, config.resident_slots),
		slot_neighbors        = make([][6]u32, config.resident_slots),
		pending_export_tasks  = make([dynamic]GenerationTask),
		submitted_batches     = make([dynamic]SubmittedBatch),
		last_camera_chunk          = {max(i32), max(i32), max(i32)},
		last_mirror_camera_chunk   = {max(i32), max(i32), max(i32)},
		last_mirror_world_revision = max(u64),
		latest_snapshot_slot       = -1,
		next_publish_id       = 1,
		requested_camera_packed = pack_chunk_coordinate({i32(max(i16)), i32(max(i16)), i32(max(i16))}),
	}
	for i in 0 ..< config.resident_slots {
		append(&ve.free_storage_slots, u32(i))
		ve.slot_neighbors[i] = {
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
			NEIGHBOR_SLOT_INVALID,
		}
	}
	for i in 0 ..< PUBLISH_SNAPSHOT_SLOT_COUNT {
		ve.publish_slots[i].visible_entries = make([]VisibleChunk, config.visible_capacity)
		ve.publish_slots[i].coarse_entries = make([]VisibleCoarseChunk, config.coarse_visible_capacity)
	}
	edit_manager_init(ve)
	mirror_init(ve)
	physics_init(ve)
	gameplay_init(ve)
	multiblock_init(ve)
	structure_tree_register(ve)
	light_manager_init(ve)
	streaming_cursor_init(ve)
	coarse_lod_init()

	voxel_gpu_init()

	active_ve = ve
	ve.worker = thread.create(worker_thread_process)
	thread.start(ve.worker)

	log.infof("Voxel engine inicializada: {} slots de chunk", config.resident_slots)
	return ve
}

voxel_engine_stop_workers :: proc(ve: ^VoxelEngine) {
	if ve == nil do return
	if ve.worker != nil {
		sync.atomic_store(&ve.worker_stop_requested, 1)
		worker_wake(ve)
		tracing_mutex_lock(&ve.queue_mutex, &tracing_queue_lock)
		sync.cond_broadcast(&ve.queue_condition)
		tracing_mutex_unlock(&ve.queue_mutex, &tracing_queue_lock)
		thread.join(ve.worker)
		thread.destroy(ve.worker)
		ve.worker = nil
	}
	physics_stop_worker(ve)
}

voxel_engine_destroy :: proc(ve: ^VoxelEngine) {
	voxel_engine_stop_workers(ve)

	gpu_queue_wait_idle(.Compute)
	gpu_queue_wait_idle(.Graphics)
	gpu_device_wait_idle()
	voxel_gpu_destroy()

	delete(ve.active_chunks)
	delete(ve.visible_set)
	delete(ve.visible_membership)
	delete(ve.free_storage_slots)
	delete(ve.retiring_slots)
	delete(ve.retiring_compute_slots)
	delete(ve.slot_generations)
	delete(ve.slot_neighbors)
	for &bucket in ve.task_buckets {
		delete(bucket)
	}
	for slot in ve.publish_slots {
		delete(slot.visible_entries)
		delete(slot.coarse_entries)
	}
	delete(ve.pending_export_tasks)
	delete(ve.submitted_batches)
	delete(ve.streaming_cursor.offsets)
	delete(ve.streaming_cursor.pending_unload)
	edit_manager_destroy(ve)
	mirror_destroy(ve)
	physics_destroy(ve)
	gameplay_destroy(ve)
	multiblock_destroy(ve)
	light_manager_destroy(ve)
	coarse_lod_destroy()
	active_ve = nil
	free(ve)
}

voxel_engine_service_completions :: proc(ve: ^VoxelEngine) {
	if len(ve.submitted_batches) > 0 || len(ve.retiring_compute_slots) > 0 {
		completed_compute: u64
		vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.computeTimelineSemaphore, &completed_compute))

		if len(ve.submitted_batches) > 0 && ve.submitted_batches[0].compute_timeline_value <= completed_compute {
			activated_coords := make([dynamic]ChunkCoordinate, context.temp_allocator)
			tracing_mutex_lock(&ve.queue_mutex, &tracing_queue_lock)

			vk_check(
				vma.InvalidateAllocation(
					app.vmaAllocator,
					voxel_gpu.chunk_result_flags.allocation,
					0,
					vk.DeviceSize(voxel_gpu.chunk_result_flags.size),
				),
			)
			completed_count := 0
			for b in ve.submitted_batches {
				if b.compute_timeline_value > completed_compute do break
				for task in b.tasks {
					to_empty := false
					activated := false
					if task.coordinate in ve.active_chunks {
						rec := &ve.active_chunks[task.coordinate]
						if rec.state == .GENERATING &&
						   rec.storage_slot_index == task.storage_slot_index &&
						   rec.generation == task.generation {
							flags := voxel_gpu.chunk_result_flags_mapped[task.storage_slot_index]
							_, has_pending := ve.edit.pending[task.coordinate]
							if (flags & CHUNK_FLAG_EMPTY) != 0 && !has_pending {
								to_empty = true
								activated = true
							} else {
								rec.state = .CACHED
								activated = true
								full_link_slot_neighbors(ve, task.coordinate, task.storage_slot_index)
								light_radius2 := i64(config.light_radius) * i64(config.light_radius)
								if calculate_squared_distance(ve.last_camera_chunk, task.coordinate) <= light_radius2 {
									if light_slot_ensure(ve, task.coordinate, task.storage_slot_index) {
										light_mark_dirty(ve, task.coordinate)
									}
								}
								light_grid_publish(ve, task.coordinate, task.storage_slot_index)
								vision_radius2 := i64(config.full_radius_vision) * i64(config.full_radius_vision)
								if calculate_squared_distance(ve.last_camera_chunk, task.coordinate) <= vision_radius2 {
									rec.state = .RENDERABLE
									visible_set_add(ve, task.coordinate, task.storage_slot_index)
								}
							}
						}
					}

					if task.mirror_ring_slot >= 0 {
						mirror_materialize_from_ring(ve, task, b.compute_timeline_value)
					}

					if to_empty {
						rec := &ve.active_chunks[task.coordinate]
						rec.state = .EMPTY
						rec.storage_slot_index = SLOT_INDEX_INVALID
						append(&ve.free_storage_slots, task.storage_slot_index)
						ve.empty_chunks_active += 1
						ve.slots_saved_total += 1
					}

					if activated {
						append(&activated_coords, task.coordinate)
					}
				}
				ve.highest_completed_compute_value = max(ve.highest_completed_compute_value, b.compute_timeline_value)
				completed_count += 1
			}
			for &b in ve.submitted_batches[0:completed_count] {
				delete(b.tasks)
			}
			remove_range(&ve.submitted_batches, 0, completed_count)
			if completed_count > 0 do ve.world_revision += 1
			tracing_mutex_unlock(&ve.queue_mutex, &tracing_queue_lock)

			for coord in activated_coords {
				multiblock_on_chunk_activated(ve, coord)
			}
		}

		for i := len(ve.retiring_compute_slots) - 1; i >= 0; i -= 1 {
			if ve.retiring_compute_slots[i].release_timeline_value <= completed_compute {
				append(&ve.free_storage_slots, ve.retiring_compute_slots[i].storage_slot_index)
				unordered_remove(&ve.retiring_compute_slots, i)
			}
		}
	}

	if len(ve.retiring_slots) > 0 || len(ve.retiring_light_slots) > 0 {
		completed_graphics: u64
		vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics))
		for i := len(ve.retiring_slots) - 1; i >= 0; i -= 1 {
			if ve.retiring_slots[i].release_frame_value <= completed_graphics {
				append(&ve.free_storage_slots, ve.retiring_slots[i].storage_slot_index)
				unordered_remove(&ve.retiring_slots, i)
			}
		}
		light_recycle_retiring_slots(ve, completed_graphics)
	}
}

voxel_engine_request_frame :: proc(ve: ^VoxelEngine, frame_value: u64, frame_index: u32, camera_chunk: ChunkCoordinate) {
	packed_camera := pack_chunk_coordinate(camera_chunk)
	previous_camera := sync.atomic_exchange(&ve.requested_camera_packed, packed_camera)
	sync.atomic_store(&ve.requested_frame, frame_value + 1)
	if previous_camera != packed_camera {
		worker_wake(ve)
	}
}

voxel_engine_consume_snapshot :: proc(
	ve: ^VoxelEngine,
	frame_value: u64,
	frame_index: u32,
	camera_chunk: ChunkCoordinate,
) -> WorldSnapshotMeta {
	slot_index := -1
	{
		ZoneN("wait_published_lock")
		lock_start := time.tick_now()
		tracing_mutex_lock(&ve.frame_mutex, &tracing_frame_lock)
		if TracingIsConnected() {
			PlotInt("wait_published_lock_us", i64(time.duration_microseconds(time.tick_since(lock_start))))
		}
		slot_index = ve.latest_snapshot_slot
		if slot_index >= 0 {
			sync.atomic_add(&ve.publish_slots[slot_index].active_leases, 1)
		}
		tracing_mutex_unlock(&ve.frame_mutex, &tracing_frame_lock)
	}
	if slot_index < 0 {
		return WorldSnapshotMeta{light_grid_min = ChunkCoordinate{max(i32), max(i32), max(i32)}}
	}

	snapshot := &ve.publish_slots[slot_index]
	meta := snapshot.meta
	if meta.camera_chunk != camera_chunk || frame_value > meta.published_frame + 2 {
		sync.atomic_add(&ve.publish_bump, 1)
		worker_wake(ve)
	}

	ring_slot := int(frame_index % config.frames_in_flight)
	if ve.gpu_ring_publish_id[ring_slot] != meta.publish_id {
		ZoneN("copy_published_ring")
		if meta.visible_count > 0 {
			destination_offset := ring_slot * int(config.visible_capacity)
			copy(
				voxel_gpu.visible_chunks_mapped[destination_offset:destination_offset + int(meta.visible_count)],
				snapshot.visible_entries[:meta.visible_count],
			)
		}
		if meta.coarse_visible_count > 0 {
			coarse_offset := ring_slot * int(config.coarse_visible_capacity)
			copy(
				voxel_gpu.coarse_visible_chunks_mapped[coarse_offset:coarse_offset + int(meta.coarse_visible_count)],
				snapshot.coarse_entries[:meta.coarse_visible_count],
			)
		}
		ve.gpu_ring_publish_id[ring_slot] = meta.publish_id
	}

	sync.atomic_sub(&snapshot.active_leases, 1)
	return meta
}

voxel_engine_publish_visible :: proc(ve: ^VoxelEngine, destination: []VisibleChunk) -> u32 {
	count: u32 = 0
	vision_radius2 := i64(config.full_radius_vision) * i64(config.full_radius_vision)
	if !ve.visible_set_initialized || ve.visible_set_camera != ve.last_camera_chunk {
		clear(&ve.visible_set)
		clear(&ve.visible_membership)
		for coord, record in ve.active_chunks {
			if record.state != .CACHED && record.state != .RENDERABLE do continue
			chunk_record := &ve.active_chunks[coord]
			if calculate_squared_distance(ve.last_camera_chunk, coord) <= vision_radius2 {
				chunk_record.state = .RENDERABLE
				visible_set_add(ve, coord, chunk_record.storage_slot_index)
			} else {
				chunk_record.state = .CACHED
			}
		}
		sort_visible_set_by_distance(ve.visible_set[:], ve.last_camera_chunk)
		for entry, index in ve.visible_set {
			ve.visible_membership[entry.coordinate] = index
		}
		ve.visible_set_camera = ve.last_camera_chunk
		ve.visible_set_initialized = true
	}
	coarse_active := coarse_lod.initialized
	full_inner_limit_squared: i64 = 0
	if coarse_active {
		hysteresis := f64(config.lod_hysteresis_half_chunks) * 0.5
		inner_radius := max(f64(config.lod_radius_full) - hysteresis, 0.0)
		full_inner_limit_squared = i64(inner_radius * inner_radius)
	}
	transitions_active := len(coarse_lod.transitions) > 0
	for entry in ve.visible_set {
		if int(count) >= len(destination) do break

		transition_mode: u32 = 0
		transition_weight: u32 = 0
		if coarse_active {
			chunk_distance_squared := calculate_squared_distance(ve.last_camera_chunk, entry.coordinate)
			if chunk_distance_squared > full_inner_limit_squared {
				in_transition := false
				if transitions_active {
					transition_mode, transition_weight, in_transition = coarse_lod_full_transition(entry.coordinate)
				}
				if !in_transition && coarse_lod_is_coarse_level(entry.coordinate, chunk_distance_squared) && coarse_lod_ready(entry.coordinate) {
					continue
				}
			}
		}

		destination[count] = VisibleChunk {
			chunk_world_origin = {entry.coordinate.x * CHUNK_SIZE, entry.coordinate.y * CHUNK_SIZE, entry.coordinate.z * CHUNK_SIZE},
			storage_slot_index = entry.storage_slot_index,
			neighbor_slots     = ve.slot_neighbors[entry.storage_slot_index],
			padding            = {transition_mode, transition_weight},
		}
		count += 1
	}
	return count
}

voxel_engine_update :: proc(ve: ^VoxelEngine, camera_position: [3]f32) {
	{
		ZoneN("service_completions")
		voxel_engine_service_completions(ve)
	}
	ve.update_appended_tasks = 0

	camera_chunk := chunk_coordinate_from_world(camera_position)
	ve.last_camera_chunk = camera_chunk
	tracing_mutex_lock(&ve.queue_mutex, &tracing_queue_lock)
	ve.priority_camera_chunk = camera_chunk
	tracing_mutex_unlock(&ve.queue_mutex, &tracing_queue_lock)
	{
		ZoneN("streaming_slice")
		streaming_cursor_advance(ve, camera_chunk)
	}

	{
		ZoneN("mirror_service")
		if camera_chunk != ve.last_mirror_camera_chunk ||
		   ve.update_appended_tasks > 0 ||
		   ve.world_revision != ve.last_mirror_world_revision {
			mirror_update_bubble(ve, camera_chunk)
			ve.last_mirror_camera_chunk = camera_chunk
			ve.last_mirror_world_revision = ve.world_revision
		}
		mirror_service_retries(ve)
		physics_drain_requests(ve)
	}

	if time.duration_seconds(time.tick_since(ve.last_empty_log_time)) >= 5.0 {
		ve_log_empty_stats(ve)
	}
}

voxel_engine_set_view_camera :: proc(ve: ^VoxelEngine, camera: ^Camera) {
	ve.view_camera = camera
}

@(private)
worker_wake :: proc(ve: ^VoxelEngine) {
	sync.atomic_store(&ve.worker_wake_pending, 1)
	if sync.atomic_load(&ve.worker_sleeping) == 1 {
		sync.cond_signal(&ve.queue_condition)
	}
}

@(private)
streaming_cursor_init :: proc(ve: ^VoxelEngine) {
	radius := i32(config.full_radius_unload)
	for x in -radius ..= radius {
		for y in -radius ..= radius {
			for z in -radius ..= radius {
				append(&ve.streaming_cursor.offsets, ChunkCoordinate{x, y, z})
			}
		}
	}
	slice.sort_by(ve.streaming_cursor.offsets[:], proc(a, b: ChunkCoordinate) -> bool {
		distance_a := calculate_squared_distance({}, a)
		distance_b := calculate_squared_distance({}, b)
		if distance_a != distance_b do return distance_a < distance_b
		if a.x != b.x do return a.x < b.x
		if a.y != b.y do return a.y < b.y
		return a.z < b.z
	})
}

@(private)
streaming_cursor_advance :: proc(ve: ^VoxelEngine, camera_chunk: ChunkCoordinate) {
	cursor := &ve.streaming_cursor
	if !cursor.center_initialized {
		cursor.center = camera_chunk
		cursor.center_initialized = true
	}
	start := time.tick_now()
	new_tasks := make([dynamic]GenerationTask, context.temp_allocator)
	slots_exhausted := false
	generation_radius2 := i64(config.full_radius_generation) * i64(config.full_radius_generation)
	unload_radius2 := i64(config.full_radius_unload) * i64(config.full_radius_unload)

	unload_count := 0
	for len(cursor.pending_unload) > 0 {
		coord := pop(&cursor.pending_unload)
		streaming_unload_chunk(ve, coord)
		unload_count += 1
		if time.duration_milliseconds(time.tick_since(start)) >= STREAMING_SLICE_BUDGET_MS {
			break
		}
	}

	for len(cursor.pending_unload) == 0 && cursor.position < len(cursor.offsets) {
		offset := cursor.offsets[cursor.position]
		cursor.position += 1
		coord := cursor.center + offset
		distance2 := calculate_squared_distance({}, offset)
		if distance2 <= generation_radius2 && coord not_in ve.active_chunks {
			if len(ve.free_storage_slots) == 0 {
				slots_exhausted = true
			} else {
				slot := pop(&ve.free_storage_slots)
				ve.slot_generations[slot] += 1
				generation := ve.slot_generations[slot]
				ve.active_chunks[coord] = ChunkRecord{.GENERATING, slot, generation}
				append(&new_tasks, GenerationTask{
					coordinate         = coord,
					storage_slot_index = slot,
					generation         = generation,
					mirror_ring_slot   = -1,
					enqueued_tick      = time.tick_now(),
				})
			}
		} else if distance2 > unload_radius2 && coord in ve.active_chunks {
			streaming_unload_chunk(ve, coord)
		}
		if cursor.position % STREAMING_TICK_INTERVAL == 0 &&
		   time.duration_milliseconds(time.tick_since(start)) >= STREAMING_SLICE_BUDGET_MS {
			break
		}
	}

	if len(cursor.pending_unload) == 0 {
		if cursor.center != camera_chunk {
			for coord in ve.active_chunks {
				if calculate_squared_distance(camera_chunk, coord) > unload_radius2 {
					append(&cursor.pending_unload, coord)
				}
			}
			cursor.center = camera_chunk
			cursor.position = 0
		} else if cursor.position == len(cursor.offsets) && ve.slots_starved && len(ve.free_storage_slots) > 0 {
			cursor.position = 0
		}
	}

	if slots_exhausted && !ve.slots_starved {
		log.warn("Pool de slots de chunk esgotado; novas requisições aguardam reciclagem")
	}
	ve.slots_starved = slots_exhausted
	if len(new_tasks) > 0 {
		tracing_mutex_lock(&ve.queue_mutex, &tracing_queue_lock)
		if !ve.task_bucket_initialized {
			ve.task_bucket_center = camera_chunk
			ve.task_bucket_initialized = true
		}
		for task in new_tasks {
			pending_tasks_enqueue(ve, task)
		}
		sync.cond_signal(&ve.queue_condition)
		tracing_mutex_unlock(&ve.queue_mutex, &tracing_queue_lock)
	}
	ve.update_appended_tasks = len(new_tasks)
}

@(private)
streaming_unload_chunk :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate) {
	record := ve.active_chunks[coord]
	mirror_forget_chunk(ve, coord, record)
	light_grid_publish(ve, coord, SLOT_INDEX_INVALID)
	light_release_chunk(ve, coord)
	zero_offset := ChunkCoordinate{0, 0, 0}
	for offset in LIGHT_RELIGHT_NEIGHBORS {
		if offset == zero_offset {
			continue
		}
		neighbor := coord + offset
		if neighbor in ve.active_chunks {
			light_mark_dirty(ve, neighbor)
		}
	}
	if record.state == .CACHED || record.state == .RENDERABLE {
		full_unlink_slot_neighbors(ve, coord, record.storage_slot_index)
	}
	if record.state == .RENDERABLE {
		ve.world_revision += 1
	}
	if record.state == .GENERATING {
		retire_generating_slot(ve, coord, record)
	} else if record.state != .EMPTY {
		completed_graphics: u64
		vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics))
		safe_frame := max(completed_graphics, sync.atomic_load(&ve.requested_frame))
		append(&ve.retiring_slots, RetiringSlot{record.storage_slot_index, safe_frame + u64(config.frames_in_flight)})
	}
	visible_set_remove(ve, coord)
	multiblock_on_chunk_unloaded(ve, coord)
	delete_key(&ve.active_chunks, coord)
}

@(private="file")
sort_visible_set_by_distance :: proc(entries: []VisibleSetEntry, camera_chunk: ChunkCoordinate) {
	count := len(entries)
	gap := count / 2
	for gap > 0 {
		for index := gap; index < count; index += 1 {
			current := entries[index]
			current_distance := calculate_squared_distance(camera_chunk, current.coordinate)
			scan := index
			for scan >= gap && calculate_squared_distance(camera_chunk, entries[scan - gap].coordinate) > current_distance {
				entries[scan] = entries[scan - gap]
				scan -= gap
			}
			entries[scan] = current
		}
		gap /= 2
	}
}

@(private="file")
visible_set_add :: proc(ve: ^VoxelEngine, coordinate: ChunkCoordinate, storage_slot_index: u32) {
	if existing_index, found := ve.visible_membership[coordinate]; found {
		ve.visible_set[existing_index].storage_slot_index = storage_slot_index
		return
	}
	ve.visible_membership[coordinate] = len(ve.visible_set)
	append(&ve.visible_set, VisibleSetEntry{coordinate, storage_slot_index})
}

@(private)
visible_set_remove :: proc(ve: ^VoxelEngine, coordinate: ChunkCoordinate) {
	index, found := ve.visible_membership[coordinate]
	if !found do return
	last_entry := pop(&ve.visible_set)
	if index < len(ve.visible_set) {
		ve.visible_set[index] = last_entry
		ve.visible_membership[last_entry.coordinate] = index
	}
	delete_key(&ve.visible_membership, coordinate)
}

chunk_coordinate_from_world :: proc "contextless" (position: [3]f32) -> ChunkCoordinate {
	return {
		floor_div_i32(i32(math.floor(position.x)), CHUNK_SIZE),
		floor_div_i32(i32(math.floor(position.y)), CHUNK_SIZE),
		floor_div_i32(i32(math.floor(position.z)), CHUNK_SIZE),
	}
}

@(private)
retire_generating_slot :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, record: ChunkRecord) {
	tracing_mutex_lock(&ve.queue_mutex, &tracing_queue_lock)
	defer tracing_mutex_unlock(&ve.queue_mutex, &tracing_queue_lock)

	for &bucket in ve.task_buckets {
		for task, index in bucket {
			if task_matches(task, coord, record) {
				unordered_remove(&bucket, index)
				ve.pending_task_count -= 1
				append(&ve.free_storage_slots, record.storage_slot_index)
				return
			}
		}
	}

	for batch in ve.submitted_batches {
		for task in batch.tasks {
			if task_matches(task, coord, record) {
				append(
					&ve.retiring_compute_slots,
					RetiringComputeSlot{record.storage_slot_index, batch.compute_timeline_value},
				)
				return
			}
		}
	}

	append(&ve.free_storage_slots, record.storage_slot_index)
}

@(private)
pending_tasks_enqueue :: proc(ve: ^VoxelEngine, task: GenerationTask) {
	bucket_index := task_bucket_index(task.coordinate, ve.task_bucket_center)
	append(&ve.task_buckets[bucket_index], task)
	ve.pending_task_count += 1
}

@(private)
pending_tasks_rebucket :: proc(ve: ^VoxelEngine, new_center: ChunkCoordinate) {
	if ve.task_bucket_initialized && ve.task_bucket_center == new_center do return
	recollected := make([dynamic]GenerationTask, 0, ve.pending_task_count, context.temp_allocator)
	for &bucket in ve.task_buckets {
		if len(bucket) > 0 {
			append(&recollected, ..bucket[:])
			clear(&bucket)
		}
	}
	ve.task_bucket_center = new_center
	ve.task_bucket_initialized = true
	for task in recollected {
		bucket_index := task_bucket_index(task.coordinate, new_center)
		append(&ve.task_buckets[bucket_index], task)
	}
}

@(private="file")
task_bucket_index :: proc "contextless" (coordinate, center: ChunkCoordinate) -> int {
	distance_squared := calculate_squared_distance(coordinate, center)
	bucket := int(distance_squared >> TASK_DISTANCE_BUCKET_SHIFT)
	if bucket >= TASK_DISTANCE_BUCKET_COUNT {
		bucket = TASK_DISTANCE_BUCKET_COUNT - 1
	}
	return bucket
}

@(private="file")
full_link_slot_neighbors :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, slot_index: u32) {
	ve.slot_neighbors[slot_index] = {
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
		neighbor_record, found := ve.active_chunks[neighbor_coord]
		if !found || (neighbor_record.state != .CACHED && neighbor_record.state != .RENDERABLE) {
			continue
		}
		ve.slot_neighbors[slot_index][direction] = neighbor_record.storage_slot_index
		ve.slot_neighbors[neighbor_record.storage_slot_index][opposite_map[direction]] = slot_index
	}
}

@(private="file")
full_unlink_slot_neighbors :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, slot_index: u32) {
	opposite_map := OPPOSITE_NEIGHBOR_INDEX
	for offset, direction in NEIGHBOR_OFFSETS {
		neighbor_coord := coord + offset
		neighbor_record, found := ve.active_chunks[neighbor_coord]
		if !found || (neighbor_record.state != .CACHED && neighbor_record.state != .RENDERABLE) {
			continue
		}
		opposite_direction := opposite_map[direction]
		if ve.slot_neighbors[neighbor_record.storage_slot_index][opposite_direction] == slot_index {
			ve.slot_neighbors[neighbor_record.storage_slot_index][opposite_direction] = NEIGHBOR_SLOT_INVALID
		}
	}
	ve.slot_neighbors[slot_index] = {
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
		NEIGHBOR_SLOT_INVALID,
	}
}

@(private="file")
// bits 0..15 = x (i16) | bits 16..31 = y (i16) | bits 32..47 = z (i16)
pack_chunk_coordinate :: proc "contextless" (coord: ChunkCoordinate) -> u64 {
	return u64(u16(i16(coord.x))) | (u64(u16(i16(coord.y))) << 16) | (u64(u16(i16(coord.z))) << 32)
}

@(private)
// bits 0..15 = x (i16) | bits 16..31 = y (i16) | bits 32..47 = z (i16)
unpack_chunk_coordinate :: proc "contextless" (packed: u64) -> ChunkCoordinate {
	return ChunkCoordinate{
		i32(i16(u16(packed))),
		i32(i16(u16(packed >> 16))),
		i32(i16(u16(packed >> 32))),
	}
}

@(private)
ve_log_empty_stats :: proc(ve: ^VoxelEngine) {
	actives := 0
	for _, record in ve.active_chunks {
		if record.state == .EMPTY do actives += 1
	}
	ve.empty_chunks_active = actives
	ve.last_empty_log_time = time.tick_now()
	log.infof(
		"VS-10: chunks EMPTY ativos={} (slots economizados acumulados={}, slots livres={})",
		actives,
		ve.slots_saved_total,
		len(ve.free_storage_slots),
	)
}
