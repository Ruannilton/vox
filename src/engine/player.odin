package engine

import "core:log"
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
	physics_body:       ^PhysicsBody,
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
		physics_body       = physics_body_get(voxel_engine, body_handle),
	}
}

player_destroy :: proc(voxel_engine: ^VoxelEngine, player_pointer: ^Player) {
	if player_pointer.physic_body_handle != PHYSICS_HANDLE_INVALID {
		physics_body_remove(voxel_engine, player_pointer.physic_body_handle)
		player_pointer.physic_body_handle = PHYSICS_HANDLE_INVALID
		player_pointer.physics_body       = nil
	}
}

player_set_position :: proc(player_pointer: ^Player, position: glm.vec3) {
	if player_pointer.physics_body != nil {
		player_pointer.physics_body.position = position - glm.vec3{PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH}
		player_pointer.physics_body.velocity = {}
		player_sync_camera(player_pointer)
	}
}

player_get_position :: proc(player_pointer: ^Player) -> glm.vec3 {
	return player_pointer.physics_body.position + glm.vec3{PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH}
}

player_update :: proc(player_pointer: ^Player, delta_time: f32) {
	body := player_pointer.physics_body
	if body == nil do return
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

	body.velocity.x = wish_direction.x * speed
	body.velocity.z = wish_direction.z * speed
}

player_sync_camera :: proc(player_pointer: ^Player) {
	body := player_pointer.physics_body
	if body == nil do return

	player_pointer.camera.position = body.position + glm.vec3{PLAYER_HALF_WIDTH, PLAYER_EYE_HEIGHT, PLAYER_HALF_WIDTH}
	player_pointer.camera.target = player_pointer.camera.position + player_pointer.camera.direction
}

player_track_jump_apex :: proc(player_pointer: ^Player, voxel_engine: ^VoxelEngine) {
	body := player_pointer.physics_body
	if body == nil do return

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
		gameplay_jump(voxel_engine, player_pointer.physics_body)
	}
}

player_on_mouse_move :: proc(player_pointer: ^Player, delta_x, delta_y: f32) {
	camera_rotate(&player_pointer.camera, glm.vec3{delta_y * PLAYER_MOUSE_SENSITIVITY, delta_x * PLAYER_MOUSE_SENSITIVITY, 0})
}

player_on_mouse_button :: proc(player_pointer: ^Player, voxel_engine: ^VoxelEngine, button: i32, pressed: bool) {
	if pressed {
		gameplay_mouse_press(voxel_engine, button, player_pointer.physics_body)
	}
}
