package engine

import "core:log"
import "core:time"
import glm "core:math/linalg/glsl"
import "vendor:glfw"

PLAYER_SIZE :: glm.vec3{0.6, 2, 0.6}
PLAYER_HALF_WIDTH :: f32(0.3)
PLAYER_EYE_HEIGHT :: f32(2)
PLAYER_WALK_SPEED :: f32(6.0)
PLAYER_SPRINT_FACTOR :: f32(2.0)
PLAYER_MOUSE_SENSITIVITY :: f32(0.07)

Player :: struct {
	camera:             Camera,
	physic_body_handle: PhysicsHandle,
	voxel_engine:       ^VoxelEngine,
	space_pressed:      bool,
	jump_tracking:      bool,
	jump_base_y:        f32,
	jump_apex_y:        f32,
}

player_create :: proc(voxel_engine: ^VoxelEngine, position: glm.vec3) -> Player {
	created_camera := camera_create(position, glm.vec3{-50, -90, 0}, 45.0)
	body_handle := physics_body_create(
		voxel_engine,
		created_camera.position - glm.vec3{PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH},
		PLAYER_SIZE,
	)
	return Player {
		camera             = created_camera,
		physic_body_handle = body_handle,
		voxel_engine       = voxel_engine,
	}
}

player_destroy :: proc(voxel_engine: ^VoxelEngine, player_pointer: ^Player) {
	if player_pointer.physic_body_handle != PHYSICS_HANDLE_INVALID {
		physics_body_remove(voxel_engine, player_pointer.physic_body_handle)
		player_pointer.physic_body_handle = PHYSICS_HANDLE_INVALID
	}
}

player_set_position :: proc(player_pointer: ^Player, position: glm.vec3) {
	if player_pointer.physic_body_handle == PHYSICS_HANDLE_INVALID do return
	physics_command_set_position(
		player_pointer.voxel_engine,
		player_pointer.physic_body_handle,
		position - glm.vec3{PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH},
	)
	player_pointer.camera.position = position
	player_pointer.camera.target = player_pointer.camera.position + player_pointer.camera.direction
}

player_get_position :: proc(player_pointer: ^Player) -> glm.vec3 {
	snapshot := physics_body_snapshot(player_pointer.voxel_engine, player_pointer.physic_body_handle)
	return snapshot.position + glm.vec3{PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH}
}

player_update :: proc(player_pointer: ^Player, delta_time: f32) {
	if player_pointer.physic_body_handle == PHYSICS_HANDLE_INVALID do return
	speed: f32 = PLAYER_WALK_SPEED
	if events_is_pressed(glfw.KEY_LEFT_SHIFT) do speed *= PLAYER_SPRINT_FACTOR

	forward_input, right_input: f32
	if events_is_pressed(glfw.KEY_W) do forward_input += 1
	if events_is_pressed(glfw.KEY_S) do forward_input -= 1
	if events_is_pressed(glfw.KEY_D) do right_input += 1
	if events_is_pressed(glfw.KEY_A) do right_input -= 1

	if forward_input != 0 && right_input != 0 {
		forward_input *= 0.70710678
		right_input *= 0.70710678
	}

	radians_yaw := glm.radians(player_pointer.camera.rotation.y)
	forward_vector := glm.vec3{glm.cos(radians_yaw), 0, glm.sin(radians_yaw)}
	right_vector := glm.vec3{-glm.sin(radians_yaw), 0, glm.cos(radians_yaw)}
	wish_direction := forward_vector * forward_input + right_vector * right_input

	physics_command_set_velocity_xz(
		player_pointer.voxel_engine,
		player_pointer.physic_body_handle,
		wish_direction.x * speed,
		wish_direction.z * speed,
	)
}

// VS-19 ETAPA 2: a câmera interpola entre o snapshot anterior e o atual pelo
// tempo desde o último step (60 Hz), suavizando acima da taxa da física.
player_sync_camera :: proc(player_pointer: ^Player) {
	if player_pointer.physic_body_handle == PHYSICS_HANDLE_INVALID do return
	snapshot := physics_body_snapshot(player_pointer.voxel_engine, player_pointer.physic_body_handle)
	alpha := f32(clamp(
		time.duration_seconds(time.tick_since(snapshot.last_step_tick)) / f64(PHYSICS_FIXED_DELTA_TIME),
		0.0, 1.0,
	))
	interpolated := snapshot.previous_position + (snapshot.position - snapshot.previous_position) * alpha
	player_pointer.camera.position = interpolated + glm.vec3{PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH}
	player_pointer.camera.target = player_pointer.camera.position + player_pointer.camera.direction
}

player_track_jump_apex :: proc(player_pointer: ^Player, voxel_engine: ^VoxelEngine) {
	if player_pointer.physic_body_handle == PHYSICS_HANDLE_INVALID do return
	body := physics_body_snapshot(voxel_engine, player_pointer.physic_body_handle)

	if !player_pointer.jump_tracking {
		if voxel_engine.gameplay.stats_jumps > 0 &&
		   voxel_engine.gameplay.stats_jumps != voxel_engine.gameplay.stats_jumps_logged &&
		   !body.grounded {
			player_pointer.jump_tracking = true
			player_pointer.jump_base_y = body.position.y
			player_pointer.jump_apex_y = body.position.y
			voxel_engine.gameplay.stats_jumps_logged = voxel_engine.gameplay.stats_jumps
		}
		return
	}
	player_pointer.jump_apex_y = max(player_pointer.jump_apex_y, body.position.y)
	if body.grounded {
		log.infof(
			"VS-20 PULO ápice: base={:.3f} apex={:.3f} delta={:.3f} voxels",
			player_pointer.jump_base_y, player_pointer.jump_apex_y, player_pointer.jump_apex_y - player_pointer.jump_base_y,
		)
		player_pointer.jump_tracking = false
	}
}

player_on_space :: proc(player_pointer: ^Player, voxel_engine: ^VoxelEngine, pressed: bool) {
	if pressed == player_pointer.space_pressed do return
	player_pointer.space_pressed = pressed
	if pressed {
		gameplay_jump(voxel_engine, player_pointer.physic_body_handle)
	}
}

player_on_mouse_move :: proc(player_pointer: ^Player, delta_x, delta_y: f32) {
	camera_rotate(&player_pointer.camera, glm.vec3{delta_y * PLAYER_MOUSE_SENSITIVITY, delta_x * PLAYER_MOUSE_SENSITIVITY, 0})
}

player_on_mouse_button :: proc(player_pointer: ^Player, voxel_engine: ^VoxelEngine, button: i32, pressed: bool) {
	if pressed {
		gameplay_mouse_press(voxel_engine, button, player_pointer.physic_body_handle)
	}
}
