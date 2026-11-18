package engine

import "core:log"
import "core:math"
import "core:sync"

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
	pending_requests:    map[ChunkCoordinate]struct {},
	stats_steps:         u64,
	stats_contacts:      u64,
	stats_voxels:        u64,
	stats_frozen_frames: u64,
	unknown_hits:        u64,
}

physics_init :: proc(voxel_engine: ^VoxelEngine) {
	voxel_engine.physics.bodies = make([dynamic]PhysicsBody, 0, 16)
	voxel_engine.physics.free_handles = make([dynamic]PhysicsHandle, 0, 16)
	voxel_engine.physics.pending_requests = make(map[ChunkCoordinate]struct {})
}

physics_destroy :: proc(voxel_engine: ^VoxelEngine) {
	delete(voxel_engine.physics.bodies)
	delete(voxel_engine.physics.free_handles)
	delete(voxel_engine.physics.pending_requests)
}

physics_body_create :: proc(voxel_engine: ^VoxelEngine, position: [3]f32, size: [3]f32, allow_step_up := true) -> PhysicsHandle {
	body := PhysicsBody {
		position      = position,
		size          = size,
		allow_step_up = allow_step_up,
	}
	if len(voxel_engine.physics.free_handles) > 0 {
		handle := pop(&voxel_engine.physics.free_handles)
		voxel_engine.physics.bodies[int(handle)] = body
		return handle
	}
	append(&voxel_engine.physics.bodies, body)
	return PhysicsHandle(len(voxel_engine.physics.bodies) - 1)
}

physics_body_remove :: proc(voxel_engine: ^VoxelEngine, handle: PhysicsHandle) {
	body_index := int(handle)
	if body_index < 0 || body_index >= len(voxel_engine.physics.bodies) do return
	voxel_engine.physics.bodies[body_index] = {}
	append(&voxel_engine.physics.free_handles, handle)
}

physics_body_get :: proc(voxel_engine: ^VoxelEngine, handle: PhysicsHandle) -> ^PhysicsBody {
	body_index := int(handle)
	if body_index < 0 || body_index >= len(voxel_engine.physics.bodies) do return nil
	return &voxel_engine.physics.bodies[body_index]
}

physics_tick :: proc(voxel_engine: ^VoxelEngine, frame_delta_time: f32) {
	ZoneN("physics_tick")
	voxel_engine.physics.accumulator += min(frame_delta_time, PHYSICS_MAX_FRAME_DELTA_TIME)
	step_count := 0
	for voxel_engine.physics.accumulator >= PHYSICS_FIXED_DELTA_TIME && step_count < PHYSICS_MAX_STEPS_PER_FRAME {
		for &body in voxel_engine.physics.bodies {
			if body.size.x <= 0 do continue
			ZoneN("physics_body_step")
			physics_step(voxel_engine, &body)
		}
		voxel_engine.physics.accumulator -= PHYSICS_FIXED_DELTA_TIME
		step_count += 1
	}
	if voxel_engine.physics.accumulator >= PHYSICS_FIXED_DELTA_TIME {
		voxel_engine.physics.dropped_steps += u64(math.floor(voxel_engine.physics.accumulator / PHYSICS_FIXED_DELTA_TIME))
		voxel_engine.physics.accumulator = 0
	}
	voxel_engine.physics.stats_steps += u64(step_count)
	if TracingIsConnected() {
		PlotInt("physics_steps", i64(step_count))
		PlotInt("physics_bodies", i64(len(voxel_engine.physics.bodies) - len(voxel_engine.physics.free_handles)))
		PlotInt("physics_contacts", i64(voxel_engine.physics.stats_contacts))
		PlotInt("physics_voxels", i64(voxel_engine.physics.stats_voxels))
	}
}

physics_drain_requests :: proc(voxel_engine: ^VoxelEngine) {
	for coordinate in voxel_engine.physics.pending_requests {
		if record, is_active := voxel_engine.active_chunks[coordinate]; is_active {
			mirror_request_page(voxel_engine, coordinate, record)
		}
	}
	clear(&voxel_engine.physics.pending_requests)
}

physics_request_chunk :: proc(voxel_engine: ^VoxelEngine, coordinate: ChunkCoordinate) {
	sync.mutex_lock(&voxel_engine.mirror.mutex)
	voxel_engine.physics.pending_requests[coordinate] = {}
	sync.mutex_unlock(&voxel_engine.mirror.mutex)
}

physics_voxel_query :: proc(voxel_engine: ^VoxelEngine, voxel_position: [3]i32) -> (is_blocking: bool, is_known: bool, block_id: u16) {
	sample, ok := voxel_get(voxel_engine, voxel_position)
	if !ok do return false, false, 0
	return block_is_blocking(u32(sample.block_id)), true, sample.block_id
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
	physics_request_chunk(voxel_engine, chunk_coordinate)
}

@(private)
physics_aabb_free :: proc(voxel_engine: ^VoxelEngine, body: ^PhysicsBody, test_position: [3]f32) -> bool {
	lower_bounds, upper_bounds := physics_aabb_voxels(test_position, body.size)
	for x in lower_bounds.x ..= upper_bounds.x {
		for y in lower_bounds.y ..= upper_bounds.y {
			for z in lower_bounds.z ..= upper_bounds.z {
				voxel_engine.physics.stats_voxels += 1
				is_blocking, is_known, _ := physics_voxel_query(voxel_engine, {x, y, z})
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
	contact_list: ^[dynamic][3]i32,
) -> (moved_distance: f32, is_blocked: bool) {
	remaining_distance := delta
	current_position := &body.position
	for math.abs(remaining_distance) > 1e-9 {
		substep := math.clamp(remaining_distance, -PHYSICS_MAX_SUBSTEP, PHYSICS_MAX_SUBSTEP)
		candidate_coordinate := current_position[axis] + substep
		clamped_position: f32 = 0
		has_clamping := false
		contact_voxel: [3]i32
		test_position := current_position^
		test_position[axis] = candidate_coordinate
		lower_bounds, upper_bounds := physics_aabb_voxels(test_position, body.size)
		for x in lower_bounds.x ..= upper_bounds.x {
			for y in lower_bounds.y ..= upper_bounds.y {
				for z in lower_bounds.z ..= upper_bounds.z {
					voxel_engine.physics.stats_voxels += 1
					voxel_coordinate := [3]i32{x, y, z}
					is_blocking, is_known, _ := physics_voxel_query(voxel_engine, voxel_coordinate)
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
						contact_voxel = voxel_coordinate
						has_clamping = true
					}
				}
			}
		}
		if has_clamping {
			moved_distance += clamped_position - current_position[axis]
			current_position[axis] = clamped_position
			if contact_list != nil do append(contact_list, contact_voxel)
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
				is_blocking, is_known, _ := physics_voxel_query(voxel_engine, {x, y, z})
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
			ok, height := mirror_height_get(voxel_engine, {chunk_x0, chunk_y, chunk_z0}, local_x, local_z)
			if !ok || height == 0xFFFF {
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
	contacts: [dynamic][3]i32
	defer delete(contacts)
	for axis in 0 ..= 2 {
		delta := body.velocity[axis] * delta_seconds
		if math.abs(delta) < 1e-9 do continue
		contacts_count_before := len(contacts)
		moved_distance, is_blocked := physics_sweep_axis(voxel_engine, body, axis, delta, &contacts)
		if !is_blocked do continue
		if len(contacts) == contacts_count_before {
			continue
		}
		contact_voxel := contacts[len(contacts) - 1]
		_, _, block_id := physics_voxel_query(voxel_engine, contact_voxel)
		restitution := voxel_physics[u32(block_id)].restitution
		if restitution > 0 && math.abs(body.velocity[axis]) > 1.0 {
			body.velocity[axis] = -body.velocity[axis] * restitution
		} else {
			body.velocity[axis] = 0
		}
		if body.allow_step_up && axis != 1 && math.abs(moved_distance) < math.abs(delta) && grounded {
			body.position[axis] = initial_position[axis] + moved_distance
			if physics_step_up(voxel_engine, body, axis, delta - moved_distance) {
				unordered_remove(&contacts, len(contacts) - 1)
				continue
			}
			body.position[axis] = initial_position[axis] + moved_distance
		}
	}
	body.grounded = physics_ground_probe(voxel_engine, body)
	if body.grounded && body.velocity.y < 0 do body.velocity.y = 0

	if voxel_engine.physics.unknown_hits > unknown_hits_before {
		ZoneN("physics_freeze")
		body.position = initial_position
		body.velocity = initial_velocity
		body.grounded = initial_grounded
		body.frozen = true
		voxel_engine.physics.stats_frozen_frames += 1
		return
	}
	body.frozen = false
}
