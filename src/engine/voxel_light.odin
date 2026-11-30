package engine

import "core:log"
import "core:sync"
import vk "vendor:vulkan"

LIGHT_RELIGHT_NEIGHBORS :: [27]ChunkCoordinate{
	{0, 0, 0},
	{1, 0, 0}, {-1, 0, 0}, {0, 1, 0}, {0, -1, 0}, {0, 0, 1}, {0, 0, -1},
	{1, 1, 0}, {1, -1, 0}, {-1, 1, 0}, {-1, -1, 0},
	{1, 0, 1}, {1, 0, -1}, {-1, 0, 1}, {-1, 0, -1}, {0, 1, 1}, {0, 1, -1}, {0, -1, 1}, {0, -1, -1},
	{1, 1, 1}, {1, 1, -1}, {1, -1, 1}, {1, -1, -1},
	{-1, 1, 1}, {-1, 1, -1}, {-1, -1, 1}, {-1, -1, -1},
}

LIGHT_SUN_DIRECTION :: [4]f32{0.5016, 0.8025, 0.3010, 0}
LIGHT_SUN_COLOR :: [4]f32{1.0, 0.98, 0.92, 0}
LIGHT_SKY_ZENITH :: [4]f32{0.35, 0.5, 0.8, 0}
LIGHT_SKY_HORIZON :: [4]f32{0.22, 0.22, 0.24, 0}
LIGHT_AO_STRENGTH :: f32(1.0)
LIGHT_BLOCK_LIGHT_STRENGTH :: f32(1.0)
LIGHT_TORCH_RADIUS :: f32(14)
LIGHT_TORCH_COLOR :: [4]f32{1.0, 0.75, 0.45, 0}

RetiringLightSlot :: struct {
	light_slot_index:    u32,
	release_frame_value: u64,
}

@(private)
light_manager_init :: proc(ve: ^VoxelEngine) {
	ve.light_dirty = make(map[ChunkCoordinate]struct{})
	ve.light_slots = make(map[ChunkCoordinate]u32)
	ve.free_light_slots = make([dynamic]u32, 0, config.light_resident_slots)
	ve.retiring_light_slots = make([dynamic]RetiringLightSlot)
	for slot_index in 0 ..< config.light_resident_slots {
		append(&ve.free_light_slots, u32(slot_index))
	}
	ve.staged_light_jobs = make([dynamic]LightJob, 0, MAX_LIGHT_JOBS_PER_FLUSH)
	ve.light_grid_min = ChunkCoordinate{max(i32), max(i32), max(i32)}
	ve.last_light_camera_chunk = ChunkCoordinate{max(i32), max(i32), max(i32)}
}

@(private)
light_manager_destroy :: proc(ve: ^VoxelEngine) {
	delete(ve.light_dirty)
	delete(ve.light_slots)
	delete(ve.free_light_slots)
	delete(ve.retiring_light_slots)
	delete(ve.staged_light_jobs)
}

light_ring_write :: proc(ve: ^VoxelEngine, frame_index: u32) -> u32 {
	if !config.legacy_block_light do return 0
	tracing_mutex_lock(&ve.light_stage_mutex, &tracing_light_lock)
	defer tracing_mutex_unlock(&ve.light_stage_mutex, &tracing_light_lock)
	frame_slot := int(frame_index % config.frames_in_flight)
	count := min(len(ve.staged_light_jobs), MAX_LIGHT_JOBS_PER_FLUSH)
	if count > 0 {
		base_offset := frame_slot * MAX_LIGHT_JOBS_PER_FLUSH
		copy(voxel_gpu.light_jobs_mapped[base_offset:base_offset + count], ve.staged_light_jobs[:count])
		clear(&ve.staged_light_jobs)
		worker_wake(ve)
	}
	return u32(count)
}

light_update_globals :: proc(
	ve: ^VoxelEngine,
	frame_index: u32,
	camera_position: [3]f32,
	debug_mode: u32,
	torch_enabled: bool,
	published_light_grid_min: ChunkCoordinate,
	has_published: bool,
) {
	ZoneN("light.globals_update")
	frame_idx := int(frame_index % config.frames_in_flight)
	grid_min := published_light_grid_min if has_published else ChunkCoordinate{max(i32), max(i32), max(i32)}

	voxel_entity_light_begin_frame(frame_index, camera_position)
	if torch_enabled {
		// bits 0..3 = light_type | bits 4..11 = flags | bits 12..31 = stable_id
		torch_meta := u32(LIGHT_TYPE_POINT) | LIGHT_FLAG_CAST_SHADOWS | (u32(1) << 12)
		voxel_light_submit_entity(LightInstance{
			position        = {camera_position.x, camera_position.y - 0.25, camera_position.z},
			range           = LIGHT_TORCH_RADIUS,
			color_intensity = {LIGHT_TORCH_COLOR.x * 4.5, LIGHT_TORCH_COLOR.y * 4.5, LIGHT_TORCH_COLOR.z * 4.5},
			packed_meta     = torch_meta,
			param_vec       = {0, 1, 0},
			param_scalar    = 0.35,
			emitter_voxel   = {min(i32), min(i32), min(i32)},
			packed_extra    = 0,
		})
	}

	entity_light_flags: u32 = ENTITY_LIGHT_GLOBAL_FLAG_ENABLED
	if config.lighting_direct_restir do entity_light_flags |= ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR
	if config.legacy_block_light do entity_light_flags |= ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT
	if voxel_entity_light.history_valid do entity_light_flags |= ENTITY_LIGHT_GLOBAL_FLAG_DI_HISTORY_VALID
	if voxel_entity_light.history_index != 0 do entity_light_flags |= ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG

	origin_cell := [4]i32{
		floor_div_i32(i32(camera_position.x), ENTITY_LIGHT_GRID_CELL_SIZE) - ENTITY_LIGHT_GRID_DIM_X / 2,
		floor_div_i32(i32(camera_position.y), ENTITY_LIGHT_GRID_CELL_SIZE) - ENTITY_LIGHT_GRID_DIM_Y / 2,
		floor_div_i32(i32(camera_position.z), ENTITY_LIGHT_GRID_CELL_SIZE) - ENTITY_LIGHT_GRID_DIM_Z / 2,
		ENTITY_LIGHT_GRID_CELL_SIZE,
	}

	globals := LightGlobals{
		sun_direction = LIGHT_SUN_DIRECTION,
		sun_color = LIGHT_SUN_COLOR,
		sky_zenith = LIGHT_SKY_ZENITH,
		sky_horizon = LIGHT_SKY_HORIZON,
		grid_min_chunk = {grid_min.x, grid_min.y, grid_min.z, 0},
		grid_dim_chunks = {LIGHT_GRID_DIM_X, LIGHT_GRID_DIM_Y, LIGHT_GRID_DIM_Z, 0},
		params = {f32(config.shadow_distance) * f32(CHUNK_SIZE), LIGHT_AO_STRENGTH, LIGHT_BLOCK_LIGHT_STRENGTH, f32(app.currentTime)},
		counts = {voxel_entity_light.submitted_entity_count[frame_idx], debug_mode, entity_light_flags, config.max_light_instances},
		entity_grid_origin_cell = origin_cell,
		entity_grid_dims = {ENTITY_LIGHT_GRID_DIM_X, ENTITY_LIGHT_GRID_DIM_Y, ENTITY_LIGHT_GRID_DIM_Z, ENTITY_LIGHT_GRID_CELL_COUNT},
		viewport_and_frame = {app.presentation.width, app.presentation.height, u32(app.tick), frame_index % config.frames_in_flight},
	}
	slot := voxel_gpu.light_globals_ubo_mapped[frame_idx * int(voxel_gpu.light_globals_alignment):]
	(cast(^LightGlobals)&slot[0])^ = globals
}

@(private)
light_grid_publish :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, storage_slot_index: u32) {
	index, ok := light_grid_cell_index(ve.light_grid_min, coord)
	if !ok do return
	light_slot_index := u32(GRID_SLOT_INVALID)
	if storage_slot_index != SLOT_INDEX_INVALID {
		if existing_slot, has_light := ve.light_slots[coord]; has_light {
			light_slot_index = existing_slot
		}
	}
	voxel_gpu.chunk_grid_mapped[index] = light_pack_grid_slots(storage_slot_index, light_slot_index)
}

@(private)
light_service_grid :: proc(ve: ^VoxelEngine, camera_chunk: ChunkCoordinate) {
	light_service_bubble(ve, camera_chunk)
	grid_min := ChunkCoordinate{
		camera_chunk.x - LIGHT_GRID_DIM_X / 2,
		camera_chunk.y - LIGHT_GRID_DIM_Y / 2,
		camera_chunk.z - LIGHT_GRID_DIM_Z / 2,
	}
	if grid_min == ve.light_grid_min do return
	ve.light_grid_min = grid_min
	{
		ZoneN("light.grid_recenter")
		for i in 0 ..< LIGHT_GRID_CELL_COUNT {
			voxel_gpu.chunk_grid_mapped[i] = NEIGHBOR_SLOT_INVALID
		}
		for coord, record in ve.active_chunks {
			if record.state == .CACHED || record.state == .RENDERABLE {
				light_grid_publish(ve, coord, record.storage_slot_index)
			}
		}
	}
}

@(private)
light_slot_ensure :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, storage_slot_index: u32) -> bool {
	if !config.legacy_block_light do return false
	if coord in ve.light_slots do return true
	if len(ve.free_light_slots) == 0 {
		if !ve.light_slots_starved {
			log.warn("Pool de slots de luz esgotado; novos chunks aguardam reciclagem")
		}
		ve.light_slots_starved = true
		return false
	}
	light_slot_index := pop(&ve.free_light_slots)
	ve.light_slots[coord] = light_slot_index
	light_grid_publish(ve, coord, storage_slot_index)
	return true
}

@(private)
light_release_chunk :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate) {
	delete_key(&ve.light_dirty, coord)
	light_slot_index, found := ve.light_slots[coord]
	if !found do return
	completed_graphics: u64
	vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics))
	safe_frame := max(completed_graphics, sync.atomic_load(&ve.requested_frame))
	append(&ve.retiring_light_slots, RetiringLightSlot{
		light_slot_index    = light_slot_index,
		release_frame_value = safe_frame + u64(config.frames_in_flight),
	})
	delete_key(&ve.light_slots, coord)
}

@(private)
light_recycle_retiring_slots :: proc(ve: ^VoxelEngine, completed_graphics: u64) {
	for index := len(ve.retiring_light_slots) - 1; index >= 0; index -= 1 {
		if ve.retiring_light_slots[index].release_frame_value <= completed_graphics {
			append(&ve.free_light_slots, ve.retiring_light_slots[index].light_slot_index)
			unordered_remove(&ve.retiring_light_slots, index)
		}
	}
}

@(private)
light_mark_dirty :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate) {
	if !config.legacy_block_light do return
	if coord in ve.light_slots {
		ve.light_dirty[coord] = {}
	}
}

@(private)
light_needs_staging :: proc(ve: ^VoxelEngine) -> bool {
	if len(ve.light_dirty) == 0 do return false
	tracing_mutex_lock(&ve.light_stage_mutex, &tracing_light_lock)
	needs_staging := len(ve.staged_light_jobs) == 0
	tracing_mutex_unlock(&ve.light_stage_mutex, &tracing_light_lock)
	return needs_staging
}

@(private)
light_stage_jobs :: proc(ve: ^VoxelEngine) {
	if !config.legacy_block_light do return
	ZoneN("light.jobs_build")
	if TracingIsConnected() {
		PlotInt("light_slots_used", i64(len(ve.light_slots)))
		PlotInt("light_slots_free", i64(len(ve.free_light_slots)))
	}
	if len(ve.light_dirty) == 0 {
		if TracingIsConnected() {
			PlotInt("light_jobs_pending", 0)
			PlotInt("light_jobs_selected", 0)
			PlotInt("light_jobs_near", 0)
			PlotInt("light_jobs_far", 0)
		}
		return
	}

	tracing_mutex_lock(&ve.light_stage_mutex, &tracing_light_lock)
	already_staged := len(ve.staged_light_jobs) > 0
	tracing_mutex_unlock(&ve.light_stage_mutex, &tracing_light_lock)
	if already_staged do return

	budget := min(config.light_max_jobs_per_frame, MAX_LIGHT_JOBS_PER_FLUSH)
	vision_radius2 := i64(config.full_radius_vision) * i64(config.full_radius_vision)
	near_count: i64 = 0
	far_count: i64 = 0

	dirty_list := make([dynamic]ChunkCoordinate, 0, len(ve.light_dirty), context.temp_allocator)
	for coord in ve.light_dirty {
		append(&dirty_list, coord)
	}

	built_jobs := make([dynamic]LightJob, 0, int(budget), context.temp_allocator)
	selected := make(map[ChunkCoordinate]struct{}, context.temp_allocator)
	for len(dirty_list) > 0 {
		nearest_index := 0
		nearest_distance := max(i64)
		for coord, i in dirty_list {
			distance := calculate_squared_distance(coord, ve.last_camera_chunk)
			if distance < nearest_distance {
				nearest_distance = distance
				nearest_index = i
			}
		}
		dirty := dirty_list[nearest_index]
		if dirty not_in ve.light_slots {
			unordered_remove(&dirty_list, nearest_index)
			delete_key(&ve.light_dirty, dirty)
			continue
		}
		if len(built_jobs) > 0 && u32(len(built_jobs)) + u32(len(LIGHT_RELIGHT_NEIGHBORS)) > budget do break
		unordered_remove(&dirty_list, nearest_index)
		for offset in LIGHT_RELIGHT_NEIGHBORS {
			if u32(len(built_jobs)) >= budget do break
			coord := dirty + offset
			if coord in selected do continue
			record, found := ve.active_chunks[coord]
			if !found do continue
			if record.state != .CACHED && record.state != .RENDERABLE do continue
			light_slot_index, has_light := ve.light_slots[coord]
			if !has_light do continue
			selected[coord] = {}
			append(&built_jobs, LightJob{
				chunk_world_origin = coord * CHUNK_SIZE,
				packed_slots       = light_pack_grid_slots(record.storage_slot_index, light_slot_index),
			})
			if calculate_squared_distance(coord, ve.last_camera_chunk) <= vision_radius2 {
				near_count += 1
			} else {
				far_count += 1
			}
		}
		delete_key(&ve.light_dirty, dirty)
	}
	if len(built_jobs) > 0 {
		tracing_mutex_lock(&ve.light_stage_mutex, &tracing_light_lock)
		append(&ve.staged_light_jobs, ..built_jobs[:])
		tracing_mutex_unlock(&ve.light_stage_mutex, &tracing_light_lock)
	}
	if TracingIsConnected() {
		PlotInt("light_jobs_pending", i64(len(ve.light_dirty)))
		PlotInt("light_jobs_selected", i64(len(built_jobs)))
		PlotInt("light_jobs_near", near_count)
		PlotInt("light_jobs_far", far_count)
	}
}

@(private="file")
light_grid_cell_index :: proc "contextless" (grid_min: ChunkCoordinate, coord: ChunkCoordinate) -> (u32, bool) {
	rel := coord - grid_min
	if rel.x < 0 || rel.y < 0 || rel.z < 0 ||
	   rel.x >= LIGHT_GRID_DIM_X || rel.y >= LIGHT_GRID_DIM_Y || rel.z >= LIGHT_GRID_DIM_Z {
		return 0, false
	}
	dx := u32(LIGHT_GRID_DIM_X)
	dz := u32(LIGHT_GRID_DIM_Z)
	return u32(rel.x) + dx * (u32(rel.z) + dz * u32(rel.y)), true
}

@(private="file")
light_pack_grid_slots :: proc "contextless" (storage_slot_index: u32, light_slot_index: u32) -> u32 {
	packed_storage := storage_slot_index if storage_slot_index < GRID_SLOT_INVALID else u32(GRID_SLOT_INVALID)
	packed_light := light_slot_index if light_slot_index < GRID_SLOT_INVALID else u32(GRID_SLOT_INVALID)
	return packed_storage | (packed_light << 16)
}

@(private="file")
light_service_bubble :: proc(ve: ^VoxelEngine, camera_chunk: ChunkCoordinate) {
	if !config.legacy_block_light do return
	if camera_chunk == ve.last_light_camera_chunk && !ve.light_slots_starved do return

	light_radius2 := i64(config.light_radius) * i64(config.light_radius)
	light_unload_radius2 := i64(config.light_unload_radius) * i64(config.light_unload_radius)

	if camera_chunk != ve.last_light_camera_chunk {
		to_retire := make([dynamic]ChunkCoordinate, context.temp_allocator)
		for coord in ve.light_slots {
			if calculate_squared_distance(camera_chunk, coord) > light_unload_radius2 {
				append(&to_retire, coord)
			}
		}
		if len(to_retire) > 0 {
			completed_graphics: u64
			vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics))
			safe_frame := max(completed_graphics, sync.atomic_load(&ve.requested_frame))
			release_frame_value := safe_frame + u64(config.frames_in_flight)
			for coord in to_retire {
				light_slot_index := ve.light_slots[coord]
				append(&ve.retiring_light_slots, RetiringLightSlot{
					light_slot_index    = light_slot_index,
					release_frame_value = release_frame_value,
				})
				delete_key(&ve.light_slots, coord)
				delete_key(&ve.light_dirty, coord)
				if record, active := ve.active_chunks[coord]; active && (record.state == .CACHED || record.state == .RENDERABLE) {
					light_grid_publish(ve, coord, record.storage_slot_index)
				}
			}
		}
	}

	starved := false
	for coord, record in ve.active_chunks {
		if record.state != .CACHED && record.state != .RENDERABLE do continue
		if calculate_squared_distance(camera_chunk, coord) > light_radius2 do continue
		if coord in ve.light_slots do continue
		if len(ve.free_light_slots) == 0 {
			starved = true
			continue
		}
		light_slot_index := pop(&ve.free_light_slots)
		ve.light_slots[coord] = light_slot_index
		light_grid_publish(ve, coord, record.storage_slot_index)
		light_mark_dirty(ve, coord)
	}
	if starved && !ve.light_slots_starved {
		log.warn("Pool de slots de luz esgotado; novos chunks aguardam reciclagem")
	}
	ve.light_slots_starved = starved
	ve.last_light_camera_chunk = camera_chunk
}
