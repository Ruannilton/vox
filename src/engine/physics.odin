package engine

import "core:log"
import "core:math"
import "core:sync"
import "core:thread"
import "core:time"

PHYSICS_FIXED_DELTA_TIME :: 1.0 / 60.0
PHYSICS_MAX_STEPS_PER_FRAME :: 5
PHYSICS_MAX_FRAME_DELTA_TIME :: f32(0.25)
PHYSICS_GRAVITY :: f32(-24.0)
PHYSICS_TERMINAL_VELOCITY :: f32(-60.0)
PHYSICS_MAX_SUBSTEP :: f32(0.4)
PHYSICS_STEP_UP_HEIGHT :: f32(1.0)
PHYSICS_GROUND_EPSILON :: f32(0.0001)
PHYSICS_FRICTION_DAMPING :: f32(10.0)

PhysicsHandle :: distinct u32
PHYSICS_HANDLE_INVALID :: PhysicsHandle(max(u32))

PhysicsRayResult :: enum u8 {
	HIT,
	MISS,
	UNKNOWN,
}

PhysicsBody :: struct {
	position:      [3]f32,
	size:          [3]f32,
	velocity:      [3]f32,
	grounded:      bool,
	frozen:        bool,
	allow_step_up: bool,
	frozen_materialized_snapshot: u64,
}

PhysicsBodySnapshot :: struct {
	position:          [3]f32,
	previous_position: [3]f32,
	velocity:          [3]f32,
	size:              [3]f32,
	grounded:          bool,
	frozen:            bool,
	last_step_tick:    time.Tick,
}

PhysicsCommandType :: enum u8 {
	SET_VELOCITY_XZ,
	SET_POSITION,
	JUMP,
}

PhysicsCommand :: struct {
	type:   PhysicsCommandType,
	handle: PhysicsHandle,
	vector: [3]f32,
}

PhysicsContact :: struct {
	voxel:    [3]i32,
	block_id: u16,
}

PhysicsRayHit :: struct {
	result:        PhysicsRayResult,
	voxel:         [3]i32,
	block_id:      u16,
	distance:      f32,
	normal:        [3]i32,
	unknown_chunk: ChunkCoordinate,
}

PhysicsManager :: struct {
	bodies:              [dynamic]PhysicsBody,
	free_handles:        [dynamic]PhysicsHandle,
	accumulator:         f32,
	dropped_steps:       u64,
	pending_requests:       map[ChunkCoordinate]struct {},
	pending_requests_count: i32,
	stats_steps:         u64,
	stats_contacts:      u64,
	stats_voxels:        u64,
	stats_frozen_frames: u64,
	unknown_hits:        u64,
	cached_chunk:        ChunkCoordinate,
	cached_page:         ^MirrorChunkPage,
	cache_valid:         bool,
	worker_thread:       ^thread.Thread,
	stop_requested:      u32,
	command_mutex:       sync.Mutex,
	commands:            [dynamic]PhysicsCommand,
	published:           [dynamic]PhysicsBodySnapshot,
	last_step_tick:      time.Tick,
}

physics_init :: proc(voxel_engine: ^VoxelEngine) {
	voxel_engine.physics.bodies = make([dynamic]PhysicsBody, 0, 16)
	voxel_engine.physics.free_handles = make([dynamic]PhysicsHandle, 0, 16)
	voxel_engine.physics.pending_requests = make(map[ChunkCoordinate]struct {})
	voxel_engine.physics.commands = make([dynamic]PhysicsCommand, 0, 16)
	voxel_engine.physics.published = make([dynamic]PhysicsBodySnapshot, 0, 16)
	voxel_engine.physics.last_step_tick = time.tick_now()
	voxel_engine.physics.worker_thread = thread.create(physics_thread_process)
	voxel_engine.physics.worker_thread.data = voxel_engine
	thread.start(voxel_engine.physics.worker_thread)
}

physics_destroy :: proc(voxel_engine: ^VoxelEngine) {
	physics_stop_worker(voxel_engine)
	delete(voxel_engine.physics.bodies)
	delete(voxel_engine.physics.free_handles)
	delete(voxel_engine.physics.pending_requests)
	delete(voxel_engine.physics.commands)
	delete(voxel_engine.physics.published)
}

physics_body_create :: proc(voxel_engine: ^VoxelEngine, position: [3]f32, size: [3]f32, allow_step_up := true) -> PhysicsHandle {
	tracing_mutex_lock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	defer tracing_mutex_unlock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	body := PhysicsBody {
		position      = position,
		size          = size,
		allow_step_up = allow_step_up,
	}
	snapshot := PhysicsBodySnapshot{position = position, previous_position = position, size = size}
	handle: PhysicsHandle
	if len(voxel_engine.physics.free_handles) > 0 {
		handle = pop(&voxel_engine.physics.free_handles)
		voxel_engine.physics.bodies[int(handle)] = body
		voxel_engine.physics.published[int(handle)] = snapshot
		return handle
	}
	append(&voxel_engine.physics.bodies, body)
	append(&voxel_engine.physics.published, snapshot)
	handle = PhysicsHandle(len(voxel_engine.physics.bodies) - 1)
	return handle
}

physics_body_remove :: proc(voxel_engine: ^VoxelEngine, handle: PhysicsHandle) {
	tracing_mutex_lock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	defer tracing_mutex_unlock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	body_index := int(handle)
	if body_index < 0 || body_index >= len(voxel_engine.physics.bodies) do return
	voxel_engine.physics.bodies[body_index] = {}
	voxel_engine.physics.published[body_index] = {}
	append(&voxel_engine.physics.free_handles, handle)
}

physics_body_snapshot :: proc(voxel_engine: ^VoxelEngine, handle: PhysicsHandle) -> PhysicsBodySnapshot {
	tracing_mutex_lock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	defer tracing_mutex_unlock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	body_index := int(handle)
	if body_index < 0 || body_index >= len(voxel_engine.physics.published) do return {}
	snapshot := voxel_engine.physics.published[body_index]
	snapshot.last_step_tick = voxel_engine.physics.last_step_tick
	return snapshot
}

physics_command_set_velocity_xz :: proc(voxel_engine: ^VoxelEngine, handle: PhysicsHandle, velocity_x, velocity_z: f32) {
	tracing_mutex_lock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	append(&voxel_engine.physics.commands, PhysicsCommand{.SET_VELOCITY_XZ, handle, {velocity_x, 0, velocity_z}})
	tracing_mutex_unlock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
}

physics_command_set_position :: proc(voxel_engine: ^VoxelEngine, handle: PhysicsHandle, position: [3]f32) {
	tracing_mutex_lock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	append(&voxel_engine.physics.commands, PhysicsCommand{.SET_POSITION, handle, position})
	body_index := int(handle)
	if body_index >= 0 && body_index < len(voxel_engine.physics.published) {
		voxel_engine.physics.published[body_index].position = position
		voxel_engine.physics.published[body_index].previous_position = position
		voxel_engine.physics.published[body_index].velocity = {}
	}
	voxel_engine.physics.last_step_tick = time.tick_now()
	tracing_mutex_unlock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
}

physics_command_jump :: proc(voxel_engine: ^VoxelEngine, handle: PhysicsHandle) {
	tracing_mutex_lock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	append(&voxel_engine.physics.commands, PhysicsCommand{.JUMP, handle, {}})
	tracing_mutex_unlock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
}

PHYSICS_THREAD_TICK_SECONDS :: f64(1.0 / 60.0)

@(private)
physics_stop_worker :: proc(voxel_engine: ^VoxelEngine) {
	if voxel_engine == nil do return
	sync.atomic_store(&voxel_engine.physics.stop_requested, 1)
	if voxel_engine.physics.worker_thread != nil {
		thread.join(voxel_engine.physics.worker_thread)
		thread.destroy(voxel_engine.physics.worker_thread)
		voxel_engine.physics.worker_thread = nil
	}
}

@(private)
physics_thread_process :: proc(worker_thread: ^thread.Thread) {
	context = app.runtimeContext
	SetThreadName("physics")
	voxel_engine := cast(^VoxelEngine)worker_thread.data
	last_tick := time.tick_now()
	for sync.atomic_load(&voxel_engine.physics.stop_requested) == 0 {
		elapsed := time.duration_seconds(time.tick_since(last_tick))
		if elapsed < PHYSICS_THREAD_TICK_SECONDS {
			remaining := PHYSICS_THREAD_TICK_SECONDS - elapsed
			if remaining > 0.004 {
				time.sleep(time.Duration((remaining - 0.003) * f64(time.Second)))
			} else {
				time.sleep(0)
			}
			continue
		}
		last_tick = time.tick_now()
		physics_tick(voxel_engine, f32(min(elapsed, f64(PHYSICS_MAX_FRAME_DELTA_TIME))))
	}
}

@(private)
physics_apply_commands :: proc(voxel_engine: ^VoxelEngine) {
	for command in voxel_engine.physics.commands {
		body_index := int(command.handle)
		if body_index < 0 || body_index >= len(voxel_engine.physics.bodies) do continue
		body := &voxel_engine.physics.bodies[body_index]
		if body.size.x <= 0 do continue
		#partial switch command.type {
		case .SET_VELOCITY_XZ:
			body.velocity.x = command.vector.x
			body.velocity.z = command.vector.z
		case .SET_POSITION:
			body.position = command.vector
			body.velocity = {}
		case .JUMP:
			if body.grounded && !body.frozen {
				body.velocity.y = math.sqrt_f32(2.0 * math.abs(PHYSICS_GRAVITY) * JUMP_HEIGHT_VOXELS)
				log.infof("VS-20 PULO: impulso v0={:.3f} u/s em y={:.2f}", body.velocity.y, body.position.y)
			}
		}
	}
	clear(&voxel_engine.physics.commands)
}

@(private)
physics_publish_snapshots :: proc(voxel_engine: ^VoxelEngine) {
	voxel_engine.physics.last_step_tick = time.tick_now()
	for body, index in voxel_engine.physics.bodies {
		snapshot := &voxel_engine.physics.published[index]
		snapshot.previous_position = snapshot.position
		snapshot.position = body.position
		snapshot.velocity = body.velocity
		snapshot.size = body.size
		snapshot.grounded = body.grounded
		snapshot.frozen = body.frozen
	}
}

physics_tick :: proc(voxel_engine: ^VoxelEngine, frame_delta_time: f32) {
	ZoneN("physics_tick")
	tracing_mutex_lock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	defer tracing_mutex_unlock(&voxel_engine.physics.command_mutex, &tracing_command_lock)
	physics_apply_commands(voxel_engine)
	voxel_engine.physics.accumulator += min(frame_delta_time, PHYSICS_MAX_FRAME_DELTA_TIME)
	step_count := 0
	queries_before := voxel_engine.physics.stats_voxels
	if voxel_engine.physics.accumulator >= PHYSICS_FIXED_DELTA_TIME {
		tracing_mutex_lock(&voxel_engine.mirror.mutex, &tracing_mirror_lock)
		voxel_engine.physics.cache_valid = false
	}
	for voxel_engine.physics.accumulator >= PHYSICS_FIXED_DELTA_TIME && step_count < PHYSICS_MAX_STEPS_PER_FRAME {
		for &body in voxel_engine.physics.bodies {
			if body.size.x <= 0 do continue
			if body.frozen && body.frozen_materialized_snapshot == voxel_engine.mirror.stats_materialized_total do continue
			ZoneN("physics_body_step")
			physics_step(voxel_engine, &body)
		}
		voxel_engine.physics.accumulator -= PHYSICS_FIXED_DELTA_TIME
		step_count += 1
	}
	if step_count > 0 {
		tracing_mutex_unlock(&voxel_engine.mirror.mutex, &tracing_mirror_lock)
	}
	if voxel_engine.physics.accumulator >= PHYSICS_FIXED_DELTA_TIME {
		voxel_engine.physics.dropped_steps += u64(math.floor(voxel_engine.physics.accumulator / PHYSICS_FIXED_DELTA_TIME))
		voxel_engine.physics.accumulator = 0
	}
	if step_count > 0 {
		physics_publish_snapshots(voxel_engine)
	}
	voxel_engine.physics.stats_steps += u64(step_count)
	if TracingIsConnected() {
		PlotInt("physics_steps", i64(step_count))
		PlotInt("physics_bodies", i64(len(voxel_engine.physics.bodies) - len(voxel_engine.physics.free_handles)))
		PlotInt("physics_contacts", i64(voxel_engine.physics.stats_contacts))
		PlotInt("physics_voxel_queries", i64(voxel_engine.physics.stats_voxels - queries_before))
	}
}

physics_drain_requests :: proc(voxel_engine: ^VoxelEngine) {
	if sync.atomic_load(&voxel_engine.physics.pending_requests_count) == 0 {
		if TracingIsConnected() {
			PlotInt("physics_pending_requests", 0)
		}
		return
	}
	tracing_mutex_lock(&voxel_engine.mirror.mutex, &tracing_mirror_lock)
	defer tracing_mutex_unlock(&voxel_engine.mirror.mutex, &tracing_mirror_lock)
	if TracingIsConnected() {
		PlotInt("physics_pending_requests", i64(len(voxel_engine.physics.pending_requests)))
	}
	for coordinate in voxel_engine.physics.pending_requests {
		if record, is_active := voxel_engine.active_chunks[coordinate]; is_active {
			mirror_request_page_locked(voxel_engine, coordinate, record)
		}
	}
	clear(&voxel_engine.physics.pending_requests)
	sync.atomic_store(&voxel_engine.physics.pending_requests_count, 0)
}

physics_request_chunk :: proc(voxel_engine: ^VoxelEngine, coordinate: ChunkCoordinate) {
	tracing_mutex_lock(&voxel_engine.mirror.mutex, &tracing_mirror_lock)
	physics_request_chunk_locked(voxel_engine, coordinate)
	tracing_mutex_unlock(&voxel_engine.mirror.mutex, &tracing_mirror_lock)
}

@(private)
physics_request_chunk_locked :: proc(voxel_engine: ^VoxelEngine, coordinate: ChunkCoordinate) {
	if coordinate not_in voxel_engine.physics.pending_requests {
		voxel_engine.physics.pending_requests[coordinate] = {}
		sync.atomic_add(&voxel_engine.physics.pending_requests_count, 1)
	}
}

@(private)
physics_page_for :: proc(voxel_engine: ^VoxelEngine, chunk_coordinate: ChunkCoordinate) -> ^MirrorChunkPage {
	if voxel_engine.physics.cache_valid && voxel_engine.physics.cached_chunk == chunk_coordinate {
		return voxel_engine.physics.cached_page
	}
	page, found := voxel_engine.mirror.pages[chunk_coordinate]
	voxel_engine.physics.cached_chunk = chunk_coordinate
	voxel_engine.physics.cached_page = found ? page : nil
	voxel_engine.physics.cache_valid = true
	return voxel_engine.physics.cached_page
}

@(private)
physics_voxel_query_locked :: proc(voxel_engine: ^VoxelEngine, voxel_position: [3]i32) -> (is_blocking: bool, is_known: bool, block_id: u16) {
	chunk_coordinate, local := mirror_chunk_and_local(voxel_position)
	page := physics_page_for(voxel_engine, chunk_coordinate)
	if page == nil || page.state != .MATERIALIZED do return false, false, 0
	index := mirror_index_from_local(local)
	return block_is_blocking(u32(page.ids[index])), true, page.ids[index]
}

physics_raycast :: proc(voxel_engine: ^VoxelEngine, origin: [3]f32, direction: [3]f32, max_distance: f32) -> PhysicsRayHit {
	ZoneN("physics_raycast")
	if max_distance <= 0 do return PhysicsRayHit{result = .MISS}
	length := math.sqrt(direction.x * direction.x + direction.y * direction.y + direction.z * direction.z)
	if length < 1e-9 do return PhysicsRayHit{result = .MISS}
	normalized_direction := direction / length

	cell := [3]i32 {
		i32(math.floor(origin.x)),
		i32(math.floor(origin.y)),
		i32(math.floor(origin.z)),
	}
	step_direction := [3]i32{1, 1, 1}
	t_max: [3]f32
	t_delta: [3]f32
	for axis in 0 ..= 2 {
		if normalized_direction[axis] < 0 do step_direction[axis] = -1
		if normalized_direction[axis] != 0 {
			boundary := f32(cell[axis]) + (step_direction[axis] > 0 ? 1.0 : 0.0)
			t_max[axis] = (boundary - origin[axis]) / normalized_direction[axis]
			t_delta[axis] = math.abs(1.0 / normalized_direction[axis])
		} else {
			t_max[axis] = max(f32) / 4
			t_delta[axis] = max(f32) / 4
		}
	}

	traveled_distance: f32 = 0
	hit_normal := [3]i32{0, 0, 0}
	for {
		voxel_engine.physics.stats_voxels += 1
		sample, ok := voxel_get(voxel_engine, cell)
		if !ok {
			chunk_coordinate, _ := mirror_chunk_and_local(cell)
			physics_request_chunk(voxel_engine, chunk_coordinate)
			return PhysicsRayHit{result = .UNKNOWN, unknown_chunk = chunk_coordinate, distance = traveled_distance}
		}
		if block_is_hittable(u32(sample.block_id)) {
			return PhysicsRayHit {
				result   = .HIT,
				voxel    = cell,
				block_id = sample.block_id,
				distance = traveled_distance,
				normal   = hit_normal,
			}
		}

		stepping_axis := 0
		if t_max.y < t_max.x do stepping_axis = 1
		if t_max[stepping_axis] > t_max.z do stepping_axis = 2
		traveled_distance = t_max[stepping_axis]
		if traveled_distance > max_distance do break
		t_max[stepping_axis] += t_delta[stepping_axis]
		cell[stepping_axis] += step_direction[stepping_axis]
		hit_normal = {0, 0, 0}
		hit_normal[stepping_axis] = -step_direction[stepping_axis]
	}
	return PhysicsRayHit{result = .MISS}
}

@(private)
physics_aabb_voxels :: proc "contextless" (position: [3]f32, size: [3]f32) -> ([3]i32, [3]i32) {
	epsilon: f32 = PHYSICS_GROUND_EPSILON
	lower_bounds := [3]i32 {
		i32(math.floor(position.x)),
		i32(math.floor(position.y)),
		i32(math.floor(position.z)),
	}
	upper_bounds := [3]i32 {
		i32(math.floor(position.x + size.x - epsilon)),
		i32(math.floor(position.y + size.y - epsilon)),
		i32(math.floor(position.z + size.z - epsilon)),
	}
	return lower_bounds, upper_bounds
}

@(private)
physics_unknown :: proc(voxel_engine: ^VoxelEngine, voxel_position: [3]i32) {
	chunk_coordinate, _ := mirror_chunk_and_local(voxel_position)
	voxel_engine.physics.unknown_hits += 1
	physics_request_chunk_locked(voxel_engine, chunk_coordinate)
}

@(private)
physics_aabb_free :: proc(voxel_engine: ^VoxelEngine, body: ^PhysicsBody, test_position: [3]f32) -> bool {
	lower_bounds, upper_bounds := physics_aabb_voxels(test_position, body.size)
	for x in lower_bounds.x ..= upper_bounds.x {
		for y in lower_bounds.y ..= upper_bounds.y {
			for z in lower_bounds.z ..= upper_bounds.z {
				voxel_engine.physics.stats_voxels += 1
				is_blocking, is_known, _ := physics_voxel_query_locked(voxel_engine, {x, y, z})
				if !is_known {
					physics_unknown(voxel_engine, {x, y, z})
					return false
				}
				if is_blocking do return false
			}
		}
	}
	return true
}

@(private)
physics_sweep_axis :: proc(
	voxel_engine: ^VoxelEngine,
	body: ^PhysicsBody,
	axis: int,
	delta: f32,
	contact_list: ^[dynamic]PhysicsContact,
) -> (moved_distance: f32, is_blocked: bool) {
	remaining_distance := delta
	current_position := &body.position
	for math.abs(remaining_distance) > 1e-9 {
		substep := math.clamp(remaining_distance, -PHYSICS_MAX_SUBSTEP, PHYSICS_MAX_SUBSTEP)
		candidate_coordinate := current_position[axis] + substep
		clamped_position: f32 = 0
		has_clamping := false
		contact: PhysicsContact
		test_position := current_position^
		test_position[axis] = candidate_coordinate
		lower_bounds, upper_bounds := physics_aabb_voxels(test_position, body.size)
		for x in lower_bounds.x ..= upper_bounds.x {
			for y in lower_bounds.y ..= upper_bounds.y {
				for z in lower_bounds.z ..= upper_bounds.z {
					voxel_engine.physics.stats_voxels += 1
					voxel_coordinate := [3]i32{x, y, z}
					is_blocking, is_known, block_id := physics_voxel_query_locked(voxel_engine, voxel_coordinate)
					if !is_known {
						physics_unknown(voxel_engine, voxel_coordinate)
						return moved_distance, true
					}
					if !is_blocking do continue
					clamped_candidate: f32
					if substep > 0 {
						clamped_candidate = f32(voxel_coordinate[axis]) - body.size[axis]
						if clamped_candidate < current_position[axis] do clamped_candidate = current_position[axis]
					} else {
						clamped_candidate = f32(voxel_coordinate[axis]) + 1.0
						if clamped_candidate > current_position[axis] do clamped_candidate = current_position[axis]
					}
					if !has_clamping ||
					   (substep > 0 && clamped_candidate < clamped_position) ||
					   (substep < 0 && clamped_candidate > clamped_position) {
						clamped_position = clamped_candidate
						contact = PhysicsContact{voxel = voxel_coordinate, block_id = block_id}
						has_clamping = true
					}
				}
			}
		}
		if has_clamping {
			moved_distance += clamped_position - current_position[axis]
			current_position[axis] = clamped_position
			if contact_list != nil do append(contact_list, contact)
			voxel_engine.physics.stats_contacts += 1
			return moved_distance, true
		}
		current_position[axis] = candidate_coordinate
		moved_distance += substep
		remaining_distance -= substep
	}
	return moved_distance, false
}

@(private)
physics_support_probe :: proc(voxel_engine: ^VoxelEngine, body: ^PhysicsBody) -> bool {
	probe_position := body.position
	probe_position.y -= PHYSICS_GROUND_EPSILON * 2
	lower_bounds, upper_bounds := physics_aabb_voxels(probe_position, body.size)
	for x in lower_bounds.x ..= upper_bounds.x {
		for y in lower_bounds.y ..= upper_bounds.y {
			for z in lower_bounds.z ..= upper_bounds.z {
				voxel_engine.physics.stats_voxels += 1
				is_blocking, is_known, _ := physics_voxel_query_locked(voxel_engine, {x, y, z})
				if !is_known {
					physics_unknown(voxel_engine, {x, y, z})
					return false
				}
				if is_blocking do return true
			}
		}
	}
	return false
}

@(private)
physics_ground_probe :: proc(voxel_engine: ^VoxelEngine, body: ^PhysicsBody) -> bool {
	ZoneN("physics_ground_probe")
	if body.velocity.y > 0 do return physics_support_probe(voxel_engine, body)
	epsilon := f32(PHYSICS_GROUND_EPSILON)
	min_x := i32(math.floor(body.position.x))
	min_z := i32(math.floor(body.position.z))
	max_x := i32(math.floor(body.position.x + body.size.x - epsilon))
	max_z := i32(math.floor(body.position.z + body.size.z - epsilon))
	chunk_y := floor_div_i32(i32(math.floor(body.position.y)), CHUNK_SIZE)
	chunk_x0 := floor_div_i32(min_x, CHUNK_SIZE)
	chunk_x1 := floor_div_i32(max_x, CHUNK_SIZE)
	chunk_z0 := floor_div_i32(min_z, CHUNK_SIZE)
	chunk_z1 := floor_div_i32(max_z, CHUNK_SIZE)

	if chunk_x0 != chunk_x1 || chunk_z0 != chunk_z1 do return physics_support_probe(voxel_engine, body)
	topmost_height := f32(min(i32) / 2)
	is_usable := true
	ZoneN("physics_fastpath_scan")
	for x in min_x ..= max_x {
		for z in min_z ..= max_z {
			local_x := u32(x - chunk_x0 * CHUNK_SIZE)
			local_z := u32(z - chunk_z0 * CHUNK_SIZE)
			voxel_engine.physics.stats_voxels += 1
			page := physics_page_for(voxel_engine, {chunk_x0, chunk_y, chunk_z0})
			if page == nil || page.state != .MATERIALIZED {
				is_usable = false
				break
			}
			height := page.heights[local_x | (local_z << 5)]
			if height == 0xFFFF {
				is_usable = false
				break
			}
			world_top := f32(chunk_y * CHUNK_SIZE + i32(height) + 1)
			topmost_height = max(topmost_height, world_top)
		}
	}
	if !is_usable do return physics_support_probe(voxel_engine, body)
	if body.position.y + epsilon < topmost_height do return physics_support_probe(voxel_engine, body)
	if math.abs(body.position.y - topmost_height) <= epsilon * 2 {
		return true
	}
	return physics_support_probe(voxel_engine, body)
}

@(private)
physics_step_up :: proc(voxel_engine: ^VoxelEngine, body: ^PhysicsBody, axis: int, delta: f32) -> bool {
	initial_position := body.position
	elevated_position := body.position
	elevated_position.y += PHYSICS_STEP_UP_HEIGHT
	if !physics_aabb_free(voxel_engine, body, elevated_position) do return false
	body.position = elevated_position
	moved_distance, is_blocked := physics_sweep_axis(voxel_engine, body, axis, delta, nil)
	if is_blocked || math.abs(moved_distance) < math.abs(delta) * 0.5 {
		body.position = initial_position
		return false
	}
	_, down_blocked := physics_sweep_axis(voxel_engine, body, 1, -PHYSICS_STEP_UP_HEIGHT, nil)
	if !down_blocked {
		body.position = initial_position
		return false
	}
	return true
}

@(private)
physics_step :: proc(voxel_engine: ^VoxelEngine, body: ^PhysicsBody) {
	delta_seconds := f32(PHYSICS_FIXED_DELTA_TIME)
	initial_position := body.position
	initial_velocity := body.velocity
	initial_grounded := body.grounded

	unknown_hits_before := voxel_engine.physics.unknown_hits

	body.velocity.y = max(body.velocity.y + PHYSICS_GRAVITY * delta_seconds, PHYSICS_TERMINAL_VELOCITY)
	grounded := physics_ground_probe(voxel_engine, body)
	if grounded && body.velocity.y < 0 do body.velocity.y = 0
	if grounded {
		friction := f32(PHYSICS_DEFAULT_FRICTION)
		damping := max(0.0, 1.0 - friction * PHYSICS_FRICTION_DAMPING * delta_seconds)
		body.velocity.x *= damping
		body.velocity.z *= damping
	}
	contacts: [dynamic]PhysicsContact
	defer delete(contacts)
	vertical_moved := false
	for axis in 0 ..= 2 {
		delta := body.velocity[axis] * delta_seconds
		if math.abs(delta) < 1e-9 do continue
		if axis == 1 do vertical_moved = true
		contacts_count_before := len(contacts)
		moved_distance, is_blocked := physics_sweep_axis(voxel_engine, body, axis, delta, &contacts)
		if !is_blocked do continue
		if len(contacts) == contacts_count_before {
			continue
		}
		contact := contacts[len(contacts) - 1]
		restitution := voxel_physics[u32(contact.block_id)].restitution
		if restitution > 0 && math.abs(body.velocity[axis]) > 1.0 {
			body.velocity[axis] = -body.velocity[axis] * restitution
		} else {
			body.velocity[axis] = 0
		}
		if body.allow_step_up && axis != 1 && math.abs(moved_distance) < math.abs(delta) && grounded {
			body.position[axis] = initial_position[axis] + moved_distance
			if physics_step_up(voxel_engine, body, axis, delta - moved_distance) {
				unordered_remove(&contacts, len(contacts) - 1)
				vertical_moved = true
				continue
			}
			body.position[axis] = initial_position[axis] + moved_distance
		}
	}
	if vertical_moved {
		body.grounded = physics_ground_probe(voxel_engine, body)
		if body.grounded && body.velocity.y < 0 do body.velocity.y = 0
	} else {
		body.grounded = grounded
	}

	if voxel_engine.physics.unknown_hits > unknown_hits_before {
		ZoneN("physics_freeze")
		body.position = initial_position
		body.velocity = initial_velocity
		body.grounded = initial_grounded
		body.frozen = true
		body.frozen_materialized_snapshot = voxel_engine.mirror.stats_materialized_total
		voxel_engine.physics.stats_frozen_frames += 1
		return
	}
	body.frozen = false
}
