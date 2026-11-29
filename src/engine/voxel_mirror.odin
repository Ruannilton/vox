package engine

import "core:log"
import tracy "../../vendor/tracy"
import "core:sync"
import vma "shared:vma"
import vk "vendor:vulkan"

MirrorManager :: struct {
	mutex: sync.Mutex,

	pool:       []MirrorChunkPage,
	stats_materialized_total: u64,
	free_pages: [dynamic]u32,
	pages:      map[ChunkCoordinate]^MirrorChunkPage,
	ring:       []MirrorRingEntry,
	stats_pages_live:    int,
	stats_pool_misses:   u64,
	stats_ring_misses:   u64,
	pending_retry_count: i32,
}



mirror_bit_test :: proc "contextless" (mask: []u32, index: u32) -> bool {
	return (mask[index >> 5] >> (index & 31)) & 1 != 0
}

mirror_page_acquire :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate) -> ^MirrorChunkPage {
	if len(ve.mirror.free_pages) == 0 {
		ve.mirror.stats_pool_misses += 1
		return nil
	}
	pool_index := pop(&ve.mirror.free_pages)
	page := &ve.mirror.pool[pool_index]
	page.coord = coord
	page.edit_seq = 0
	page.state = .PENDING_READBACK
	page.ring_slot = -1
	for &h in page.heights do h = 0xFFFF
	page.pending = nil
	page.applied_log = nil
	page.rejected_log = nil
	ve.mirror.pages[coord] = page
	ve.mirror.stats_pages_live += 1
	return page
}

mirror_service_retries :: proc(ve: ^VoxelEngine) {
	if sync.atomic_load(&ve.mirror.pending_retry_count) == 0 do return
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	remaining_retries: i32 = 0
	for coord, page in ve.mirror.pages {
		if page.state != .PENDING_READBACK || page.ring_slot >= 0 do continue
		record, active := ve.active_chunks[coord]
		if !active {
			remaining_retries += 1
			continue
		}
		#partial switch record.state {
		case .GENERATING:
			mirror_try_attach_to_generation(ve, coord, record, page)
		case .EMPTY:
			mirror_page_fill_empty(ve, coord, page)
		case:
			mirror_schedule_export(ve, coord, record)
		}
		if page.state == .PENDING_READBACK && page.ring_slot < 0 {
			remaining_retries += 1
		}
	}
	sync.atomic_store(&ve.mirror.pending_retry_count, remaining_retries)
}


mirror_page_fill_empty :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, page: ^MirrorChunkPage) {
	for &id in page.ids do id = 0
	for &word in page.solid do word = 0
	for &h in page.heights do h = 0xFFFF
	for edit in page.pending {
		mirror_page_apply(page, edit.world_voxel, edit.block_id)
		append(&page.applied_log, edit)
	}
	clear(&page.pending)
	page.state = .MATERIALIZED
	page.ring_slot = -1
	page.edit_seq += 1
	ve.mirror.stats_materialized_total += 1
}

mirror_request :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	if coord in ve.mirror.pages do return
	record, found := ve.active_chunks[coord]
	if !found do return
	mirror_request_page_locked(ve, coord, record)
}

mirror_forget_chunk :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, record: ChunkRecord) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	mirror_forget_chunk_locked(ve, coord, record)
}

@(private)
mirror_forget_chunk_locked :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, record: ChunkRecord) {
	sync.mutex_lock(&ve.queue_mutex)
	for i := len(ve.pending_export_tasks) - 1; i >= 0; i -= 1 {
		task := ve.pending_export_tasks[i]
		if task_matches(task, coord, record) {
			if task.mirror_ring_slot >= 0 {
				mirror_ring_release(ve, task.mirror_ring_slot, coord, record.generation)
			}
			unordered_remove(&ve.pending_export_tasks, i)
		}
	}
	for &bucket in ve.task_buckets {
		for &task in bucket {
			if task_matches(task, coord, record) && task.mirror_ring_slot >= 0 {
				mirror_ring_release(ve, task.mirror_ring_slot, coord, record.generation)
				task.mirror_ring_slot = -1
			}
		}
	}

	in_flight := false
	for batch in ve.submitted_batches {
		for task in batch.tasks {
			if task_matches(task, coord, record) && task.mirror_ring_slot >= 0 {
				in_flight = true
			}
		}
	}
	if !in_flight {
		for &entry in ve.mirror.ring {
			if entry.used && entry.coord == coord && entry.generation == record.generation {
				entry.used = false
			}
		}
	}
	sync.mutex_unlock(&ve.queue_mutex)
	mirror_page_release(ve, coord)
}

mirror_journal_apply :: proc(ve: ^VoxelEngine, chunk: ChunkCoordinate, world_voxel: [3]i32, block_id: u32) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	page, found := ve.mirror.pages[chunk]
	if !found do return
	if page.state == .PENDING_READBACK {
		for &existing in page.pending {
			if existing.world_voxel == world_voxel {
				existing.block_id = block_id
				return
			}
		}
		append(&page.pending, VoxelEditRequest{world_voxel, block_id})
		return
	}
	mirror_page_apply(page, world_voxel, block_id)
	append(&page.applied_log, VoxelEditRequest{world_voxel, block_id})
	page.edit_seq += 1
}

mirror_reconcile_rejection :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, rejected: VoxelEditRequest) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	page, found := ve.mirror.pages[coord]
	if !found do return
	if page.state == .PENDING_READBACK && len(page.rejected_log) == 0 {
		for i := len(page.pending) - 1; i >= 0; i -= 1 {
			if page.pending[i] == rejected {
				ordered_remove(&page.pending, i)
				break
			}
		}
		return
	}

	append(&page.rejected_log, rejected)
	page.state = .PENDING_READBACK
	if record, active := ve.active_chunks[coord]; active {
		mirror_schedule_export(ve, coord, record)
	}
	if page.state == .PENDING_READBACK && page.ring_slot < 0 {
		sync.atomic_add(&ve.mirror.pending_retry_count, 1)
	}
}

voxel_get :: proc(ve: ^VoxelEngine, world_voxel: [3]i32) -> (sample: VoxelSample, ok: bool) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	return voxel_get_locked(ve, world_voxel)
}

voxel_get_locked :: proc(ve: ^VoxelEngine, world_voxel: [3]i32) -> (sample: VoxelSample, ok: bool) {
	chunk, local := mirror_chunk_and_local(world_voxel)
	page, found := ve.mirror.pages[chunk]
	if !found || page.state != .MATERIALIZED { return {}, false }
	index := mirror_index_from_local(local)
	return VoxelSample{page.ids[index], mirror_bit_test(page.solid[:], index)}, true
}

voxel_is_solid :: proc(ve: ^VoxelEngine, world_voxel: [3]i32) -> (solid: bool, ok: bool) {
	sample, valid := voxel_get(ve, world_voxel)
	return sample.solid, valid
}

mirror_column_ground :: proc(ve: ^VoxelEngine, world_x, world_z, y_from: i32) -> (ground_y: i32, ok: bool) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	y := y_from
	for {
		chunk := ChunkCoordinate{
			floor_div_i32(world_x, CHUNK_SIZE),
			floor_div_i32(y, CHUNK_SIZE),
			floor_div_i32(world_z, CHUNK_SIZE),
		}
		page, found := ve.mirror.pages[chunk]
		if !found || page.state != .MATERIALIZED { return 0, false }
		local_x := u32(world_x - chunk.x * CHUNK_SIZE)
		local_z := u32(world_z - chunk.z * CHUNK_SIZE)
		local_y := i32(y - chunk.y * CHUNK_SIZE)
		base := (local_x << 10) | (local_z << 5)
		for ly := local_y; ly >= 0; ly -= 1 {
			if mirror_bit_test(page.solid[:], base + u32(ly)) {
				return chunk.y * CHUNK_SIZE + ly, true
			}
		}
		y = chunk.y * CHUNK_SIZE - 1
	}
}


mirror_height_get :: proc(ve: ^VoxelEngine, chunk_coord: ChunkCoordinate, x, z: u32) -> (ok: bool, height: u16) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	return mirror_height_get_locked(ve, chunk_coord, x, z)
}

mirror_height_get_locked :: proc(ve: ^VoxelEngine, chunk_coord: ChunkCoordinate, x, z: u32) -> (ok: bool, height: u16) {
	page, found := ve.mirror.pages[chunk_coord]
	if !found || page.state != .MATERIALIZED {
		return false, 0
	}
	return true, page.heights[x | (z << 5)]
}

mirror_materialize_from_ring :: proc(ve: ^VoxelEngine, task: GenerationTask, batch_timeline_value: u64) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	ring_slot := task.mirror_ring_slot
	entry := &ve.mirror.ring[ring_slot]

	page, page_found := ve.mirror.pages[task.coordinate]
	record, active := ve.active_chunks[task.coordinate]

	valid := page_found && entry.used &&
		page.ring_slot == ring_slot &&
		entry.coord == task.coordinate && entry.generation == task.generation &&
		active && record.generation == task.generation &&
		record.storage_slot_index == task.storage_slot_index

	if !valid {
		entry.used = false
		return
	}

	semaphore := app.computeTimelineSemaphore
	value := batch_timeline_value
	vk_check(
		vk.WaitSemaphores(
			app.vkDevice,
			&vk.SemaphoreWaitInfo {
				sType          = .SEMAPHORE_WAIT_INFO,
				semaphoreCount = 1,
				pSemaphores    = &semaphore,
				pValues        = &value,
			},
			0,
		),
	)

	vk_check(
		vma.InvalidateAllocation(
			app.vmaAllocator,
			voxel_gpu.mirror_export_ring.allocation,
			vk.DeviceSize(uint(ring_slot) * CHUNK_VOXEL_COUNT * size_of(u16)),
			vk.DeviceSize(CHUNK_VOXEL_COUNT * size_of(u16)),
		),
	)


	base := int(ring_slot) * CHUNK_VOXEL_COUNT
	src := voxel_gpu.mirror_export_ring_mapped[base:base + CHUNK_VOXEL_COUNT]
	for id, i in src {
		page.ids[i] = id
		mirror_bit_write(page.solid[:], u32(i), block_is_solid(u32(id)))
	}

	for z in 0 ..< CHUNK_SIZE {
		for x in 0 ..< CHUNK_SIZE {
			column := u32(x) | (u32(z) << 5)
			column_base := column << 5
			top: u16 = 0xFFFF
			for ly in 0 ..< CHUNK_SIZE {
				if mirror_bit_test(page.solid[:], column_base + u32(ly)) {
					top = u16(ly)
					break
				}
			}
			page.heights[column] = top
		}
	}
	if len(page.rejected_log) > 0 {

		for rejected in page.rejected_log {
			for i := len(page.applied_log) - 1; i >= 0; i -= 1 {
				if page.applied_log[i] == rejected {
					ordered_remove(&page.applied_log, i)
					break
				}
			}
		}
		clear(&page.rejected_log)
		for edit in page.applied_log {
			mirror_page_apply(page, edit.world_voxel, edit.block_id)
		}
	}

	for edit in page.pending {
		mirror_page_apply(page, edit.world_voxel, edit.block_id)
		append(&page.applied_log, edit)
	}
	clear(&page.pending)
	page.state = .MATERIALIZED
	page.ring_slot = -1
	page.edit_seq += 1
	ve.mirror.stats_materialized_total += 1
	entry.used = false
}

mirror_update_bubble :: proc(ve: ^VoxelEngine, camera_chunk: ChunkCoordinate) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	sim_radius2 := i64(config.radius_simulation) * i64(config.radius_simulation)
	to_forget := make([dynamic]ChunkCoordinate, context.temp_allocator)
	for coord in ve.mirror.pages {
		if calculate_squared_distance(camera_chunk, coord) > sim_radius2 {
			append(&to_forget, coord)
		}
	}
	for coord in to_forget {
		record, active := ve.active_chunks[coord]
		if active {
			mirror_forget_chunk_locked(ve, coord, record)
		} else {
			mirror_page_release(ve, coord)
		}
	}
	sim_radius := i32(config.radius_simulation)
	for dx in -sim_radius ..= sim_radius {
		for dy in -sim_radius ..= sim_radius {
			for dz in -sim_radius ..= sim_radius {
				if calculate_squared_distance({}, {dx, dy, dz}) > sim_radius2 do continue
				coord := camera_chunk + ChunkCoordinate{dx, dy, dz}
				if coord in ve.mirror.pages do continue
				record, active := ve.active_chunks[coord]
				if !active do continue
				mirror_request_page_locked(ve, coord, record)
			}
		}
	}
}

mirror_log_stats :: proc(ve: ^VoxelEngine, prefix: string) {
	log.infof(
		"{} páginas vivas={} (pool {}), ring misses={}, pool misses={}",
		prefix,
		ve.mirror.stats_pages_live,
		config.mirror_pages,
		ve.mirror.stats_ring_misses,
		ve.mirror.stats_pool_misses,
	)
}

debug_heights_parity :: proc(ve: ^VoxelEngine) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	pages_checked := 0
	errors := 0
	for coord, page in ve.mirror.pages {
		if page.state != .MATERIALIZED do continue
		pages_checked += 1
		for z in 0 ..< CHUNK_SIZE {
			for x in 0 ..< CHUNK_SIZE {
				column := u32(x) | (u32(z) << 5)
				expect: u16 = 0xFFFF
				for ly in 0 ..< CHUNK_SIZE {
					if mirror_bit_test(page.solid[:], (column << 5) + u32(ly)) {
						expect = u16(ly)
						break
					}
				}
				if page.heights[column] != expect do errors += 1
			}
		}
	}
	if errors == 0 {
		log.infof("DEBUG HEIGHTS PARITY OK: {} páginas × 1.024 colunas — heights == topo sólido do bitmask", pages_checked)
	} else {
		log.errorf("DEBUG HEIGHTS PARITY FALHOU: {} divergências em {} páginas", errors, pages_checked)
	}
}

@(private)


mirror_chunk_and_local :: proc "contextless" (world_voxel: [3]i32) -> (chunk: ChunkCoordinate, local: [3]i32) {
	chunk = ChunkCoordinate{
		floor_div_i32(world_voxel.x, CHUNK_SIZE),
		floor_div_i32(world_voxel.y, CHUNK_SIZE),
		floor_div_i32(world_voxel.z, CHUNK_SIZE),
	}
	local = [3]i32{
		world_voxel.x - chunk.x * CHUNK_SIZE,
		world_voxel.y - chunk.y * CHUNK_SIZE,
		world_voxel.z - chunk.z * CHUNK_SIZE,
	}
	return
}

@(private)
mirror_index_from_local :: proc "contextless" (local: [3]i32) -> u32 {
	return u32(local.y) | (u32(local.z) << 5) | (u32(local.x) << 10)
}

@(private)
mirror_bit_write :: proc "contextless" (mask: []u32, index: u32, value: bool) {
	bit := u32(1) << (index & 31)
	if value {
		mask[index >> 5] |= bit
	} else {
		mask[index >> 5] &= ~bit
	}
}

@(private)
mirror_page_release :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate) {
	page, found := ve.mirror.pages[coord]
	if !found do return
	delete(page.pending)
	delete(page.applied_log)
	delete(page.rejected_log)
	page.pending = nil
	page.applied_log = nil
	page.rejected_log = nil
	delete_key(&ve.mirror.pages, coord)
	pool_index := u32((uintptr(page) - uintptr(raw_data(ve.mirror.pool))) / size_of(MirrorChunkPage))
	append(&ve.mirror.free_pages, pool_index)
	ve.mirror.stats_pages_live -= 1
}

@(private)
mirror_ring_try_reserve :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, generation: u32) -> i32 {
	for &entry, i in ve.mirror.ring {
		if !entry.used {
			entry.used = true
			entry.coord = coord
			entry.generation = generation
			return i32(i)
		}
	}
	ve.mirror.stats_ring_misses += 1
	return -1
}

@(private)
mirror_ring_release :: proc(ve: ^VoxelEngine, ring_slot: i32, coord: ChunkCoordinate, generation: u32) {
	entry := &ve.mirror.ring[ring_slot]
	if entry.used && entry.coord == coord && entry.generation == generation {
		entry.used = false
	}
}

@(private)
mirror_try_attach_to_generation :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, record: ChunkRecord, page: ^MirrorChunkPage) -> bool {
	sync.mutex_lock(&ve.queue_mutex)
	defer sync.mutex_unlock(&ve.queue_mutex)
	for &bucket in ve.task_buckets {
		for &task in bucket {
			if task_matches(task, coord, record) && !task.export_only {
				ring := mirror_ring_try_reserve(ve, coord, record.generation)
				if ring < 0 do return false
				task.mirror_ring_slot = ring
				page.ring_slot = ring
				return true
			}
		}
	}
	return false
}

@(private)
mirror_schedule_export :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, record: ChunkRecord) -> bool {
	page, found := ve.mirror.pages[coord]
	if !found || page.state != .PENDING_READBACK || page.ring_slot >= 0 do return false
	ring := mirror_ring_try_reserve(ve, coord, record.generation)
	if ring < 0 do return false
	page.ring_slot = ring
	task := GenerationTask {
		coordinate         = coord,
		storage_slot_index = record.storage_slot_index,
		generation         = record.generation,
		mirror_ring_slot   = ring,
		export_only        = true,
	}
	sync.mutex_lock(&ve.queue_mutex)
	append(&ve.pending_export_tasks, task)
	sync.cond_signal(&ve.queue_condition)
	sync.mutex_unlock(&ve.queue_mutex)
	return true
}

mirror_request_page :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, record: ChunkRecord) {
	tracing_mutex_lock(&ve.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&ve.mirror.mutex, &tracing_mirror_lock)
	mirror_request_page_locked(ve, coord, record)
}

@(private)
mirror_request_page_locked :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, record: ChunkRecord) {
	page := mirror_page_acquire(ve, coord)
	if page == nil do return
	#partial switch record.state {
	case .GENERATING:
		mirror_try_attach_to_generation(ve, coord, record, page)
	case .EMPTY:

		mirror_page_fill_empty(ve, coord, page)
	case:
		mirror_schedule_export(ve, coord, record)
	}
	if page.state == .PENDING_READBACK && page.ring_slot < 0 {
		sync.atomic_add(&ve.mirror.pending_retry_count, 1)
	}
}

@(private)
mirror_page_apply :: proc(page: ^MirrorChunkPage, world_voxel: [3]i32, block_id: u32) {
	_, local := mirror_chunk_and_local(world_voxel)
	index := mirror_index_from_local(local)
	page.ids[index] = u16(block_id)
	solid := block_is_solid(block_id)
	mirror_bit_write(page.solid[:], index, solid)

	column := u32(local.x) | (u32(local.z) << 5)
	if solid {
		if page.heights[column] == 0xFFFF || u32(local.y) > u32(page.heights[column]) {
			page.heights[column] = u16(local.y)
		}
	} else if page.heights[column] == u16(local.y) {

		new_top: u16 = 0xFFFF
		for ly := local.y - 1; ly >= 0; ly -= 1 {
			if mirror_bit_test(page.solid[:], mirror_index_from_local({local.x, ly, local.z})) {
				new_top = u16(ly)
				break
			}
		}
		page.heights[column] = new_top
	}

}

@(private)
mirror_init :: proc(ve: ^VoxelEngine) {
	ve.mirror.pool = make([]MirrorChunkPage, config.mirror_pages)
	ve.mirror.free_pages = make([dynamic]u32, 0, config.mirror_pages)
	ve.mirror.ring = make([]MirrorRingEntry, config.mirror_ring_slots)
	ve.mirror.pages = make(map[ChunkCoordinate]^MirrorChunkPage)
	for &entry in ve.mirror.ring {
		entry.used = false
	}
	for i in 0 ..< config.mirror_pages {
		append(&ve.mirror.free_pages, u32(i))
	}
}

@(private)
mirror_destroy :: proc(ve: ^VoxelEngine) {
	for _, page in ve.mirror.pages {
		delete(page.pending)
		delete(page.applied_log)
		delete(page.rejected_log)
	}
	delete(ve.mirror.pages)
	delete(ve.mirror.free_pages)
	delete(ve.mirror.ring)
	delete(ve.mirror.pool)
}
