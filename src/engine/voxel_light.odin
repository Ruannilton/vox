package engine


LIGHT_RELIGHT_NEIGHBORS :: [27]ChunkCoordinate{
	{0, 0, 0},
	{1, 0, 0}, {-1, 0, 0}, {0, 1, 0}, {0, -1, 0}, {0, 0, 1}, {0, 0, -1},
	{1, 1, 0}, {1, -1, 0}, {-1, 1, 0}, {-1, -1, 0},
	{1, 0, 1}, {1, 0, -1}, {-1, 0, 1}, {-1, 0, -1}, {0, 1, 1}, {0, 1, -1}, {0, -1, 1}, {0, -1, -1},
	{1, 1, 1}, {1, 1, -1}, {1, -1, 1}, {1, -1, -1},
	{-1, 1, 1}, {-1, 1, -1}, {-1, -1, 1}, {-1, -1, -1},
}

light_manager_init :: proc(ve: ^VoxelEngine) {
	ve.light_dirty = make(map[ChunkCoordinate]struct{})
	ve.light_job_counts = [MAX_FRAMES_IN_FLIGHT]u32{}
	// Sentinela: força a primeira recentralização a reescrever o grid inteiro.
	ve.light_grid_min = ChunkCoordinate{max(i32), max(i32), max(i32)}
}

light_manager_destroy :: proc(ve: ^VoxelEngine) {
	delete(ve.light_dirty)
}

@(private)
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

@(private)
light_grid_publish :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate, slot: u32) {
	index, ok := light_grid_cell_index(ve.light_grid_min, coord)
	if !ok do return
	voxel_gpu.chunk_grid_mapped[index] = slot
}

@(private)
light_service_grid :: proc(ve: ^VoxelEngine, camera_chunk: ChunkCoordinate) {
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

light_mark_dirty :: proc(ve: ^VoxelEngine, coord: ChunkCoordinate) {
	ve.light_dirty[coord] = {}
}

// VS-23 (mitigação de relight, ajuste aprovado pelo mantenedor): seleção por
// distância — os dirty mais próximos da câmera são processados primeiro, com
// orçamento de jobs por frame (lighting.max_jobs_per_frame). Dirtys não
// selecionados PERMANECEM no set e convergem nos frames seguintes (a expansão
// 27× por dirty é atômica: um dirty só sai do set quando sua vizinhança coube
// no orçamento). MAX_LIGHT_JOBS_PER_FLUSH segue como teto de segurança do ring.
light_build_jobs :: proc(ve: ^VoxelEngine, frame_index: u32) -> u32 {
	ZoneN("light.jobs_build")
	frame_idx := int(frame_index % config.frames_in_flight)
	budget := min(config.light_max_jobs_per_frame, MAX_LIGHT_JOBS_PER_FLUSH)
	vision_radius2 := i64(config.radius_vision) * i64(config.radius_vision)
	near_count: i64 = 0
	far_count: i64 = 0

	dirty_list := make([dynamic]ChunkCoordinate, 0, len(ve.light_dirty), context.temp_allocator)
	for coord in ve.light_dirty {
		append(&dirty_list, coord)
	}

	count: u32 = 0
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
		if count > 0 && count + u32(len(LIGHT_RELIGHT_NEIGHBORS)) > budget do break
		dirty := dirty_list[nearest_index]
		unordered_remove(&dirty_list, nearest_index)
		for offset in LIGHT_RELIGHT_NEIGHBORS {
			if count >= budget do break
			coord := dirty + offset
			if coord in selected do continue
			record, found := ve.active_chunks[coord]
			if !found do continue
			if record.state != .CACHED && record.state != .RENDERABLE do continue
			selected[coord] = {}
			voxel_gpu.light_jobs_mapped[frame_idx * MAX_LIGHT_JOBS_PER_FLUSH + int(count)] = LightJob{
				chunk_world_origin = coord * CHUNK_SIZE,
				storage_slot_index = record.storage_slot_index,
			}
			if calculate_squared_distance(coord, ve.last_camera_chunk) <= vision_radius2 {
				near_count += 1
			} else {
				far_count += 1
			}
			count += 1
		}
		delete_key(&ve.light_dirty, dirty)
	}
	ve.light_job_counts[frame_idx] = count
	if TracingIsConnected() {
		PlotInt("light_jobs_pending", i64(len(ve.light_dirty)))
		PlotInt("light_jobs_selected", i64(count))
		PlotInt("light_jobs_near", near_count)
		PlotInt("light_jobs_far", far_count)
	}
	return count
}


light_update_globals :: proc(
	ve: ^VoxelEngine,
	frame_index: u32,
	camera_position: [3]f32,
	debug_mode: u32,
	torch_enabled: bool,
) {
	ZoneN("light.globals_update")
	frame_idx := int(frame_index % config.frames_in_flight)
	grid_min := ve.published_light_grid_min if ve.has_published else ChunkCoordinate{max(i32), max(i32), max(i32)}
	globals := LightGlobals{
		sun_direction = LIGHT_SUN_DIRECTION,
		sun_color = LIGHT_SUN_COLOR,
		sky_zenith = LIGHT_SKY_ZENITH,
		sky_horizon = LIGHT_SKY_HORIZON,
		grid_min_chunk = {grid_min.x, grid_min.y, grid_min.z, 0},
		grid_dim_chunks = {LIGHT_GRID_DIM_X, LIGHT_GRID_DIM_Y, LIGHT_GRID_DIM_Z, 0},
		params = {f32(config.shadow_distance) * f32(CHUNK_SIZE), LIGHT_AO_STRENGTH, LIGHT_BLOCK_LIGHT_STRENGTH, 0},
		counts = {0, debug_mode, 0, 0},
	}
	if torch_enabled {
		globals.counts[0] = 1
		globals.dynamic_light_position_radius[0] = {
			camera_position.x, camera_position.y - 0.25, camera_position.z, LIGHT_TORCH_RADIUS,
		}
		globals.dynamic_light_color[0] = LIGHT_TORCH_COLOR
	}
	slot := voxel_gpu.light_globals_ubo_mapped[frame_idx * int(voxel_gpu.light_globals_alignment):]
	(cast(^LightGlobals)&slot[0])^ = globals
}

// Directional fixa (values iniciais sugeridos pela referência de design).
LIGHT_SUN_DIRECTION :: [4]f32{0.5016, 0.8025, 0.3010, 0} // normalize(0.5, 0.8, 0.3)
LIGHT_SUN_COLOR :: [4]f32{1.0, 0.98, 0.92, 0}
LIGHT_SKY_ZENITH :: [4]f32{0.35, 0.5, 0.8, 0}
LIGHT_SKY_HORIZON :: [4]f32{0.22, 0.22, 0.24, 0}
LIGHT_AO_STRENGTH :: f32(1.0)
LIGHT_BLOCK_LIGHT_STRENGTH :: f32(1.0)
LIGHT_TORCH_RADIUS :: f32(14)
LIGHT_TORCH_COLOR :: [4]f32{1.0, 0.75, 0.45, 0}
