package engine

import "core:log"
import glm "core:math/linalg/glsl"

OPENGL_TO_VULKAN_CLIP_CORRECTION :: matrix[4, 4]f32{
	1, 0, 0, 0,
	0, -1, 0, 0,
	0, 0, 0.5, 0.5,
	0, 0, 0, 1,
}

Camera :: struct {
	position:   glm.vec3,
	rotation:   glm.vec3,
	fov:        f32,
	target:     glm.vec3,
	direction:  glm.vec3,
	up:         glm.vec3,
	right:      glm.vec3,
	projection: glm.mat4,
}

camera_create :: proc(position: glm.vec3, rotation: glm.vec3, field_of_view: f32) -> Camera {
	max_render_chunks := max(config.radius_vision, config.lod_radius_coarse)
	far_plane := max(f32(500.0), f32(max_render_chunks + 3) * f32(CHUNK_SIZE))
	projection := glm.mat4Perspective(
		glm.radians(field_of_view),
		f32(app.presentation.width) / f32(app.presentation.height),
		0.5,
		far_plane,
	)
	log.infof("Camera projection matrix: {},{}", app.presentation.width, app.presentation.height)
	created_camera := Camera {
		position   = position,
		rotation   = rotation,
		fov        = field_of_view,
		projection = projection,
	}
	camera_rotate(&created_camera, {0, 0, 0})
	return created_camera
}

camera_view :: proc(camera: ^Camera) -> glm.mat4 {
	return glm.mat4LookAt(camera.position, camera.target, camera.up)
}

camera_move :: proc(camera: ^Camera, forward_amount: f32, right_amount: f32) {
	camera.position += camera.direction * forward_amount
	camera.position += camera.right * right_amount
	camera.target = camera.position + camera.direction
}

camera_look_at :: proc(camera: ^Camera, target_position: glm.vec3) {
	camera.target = target_position
	camera.direction = glm.normalize(camera.target - camera.position)
	camera.right = glm.normalize(glm.cross(camera.direction, glm.vec3{0, 1, 0}))
	camera.up = glm.cross(camera.right, camera.direction)
}

camera_rotate :: proc(camera: ^Camera, delta_rotation: glm.vec3) {
	camera.rotation += delta_rotation

	if camera.rotation.x > 89.0 {
		camera.rotation.x = 89.0
	} else if camera.rotation.x < -89.0 {
		camera.rotation.x = -89.0
	}

	radians_pitch := glm.radians(camera.rotation.x)
	radians_yaw := glm.radians(camera.rotation.y)

	camera.direction = glm.normalize(
		glm.vec3 {
			glm.cos(radians_yaw) * glm.cos(radians_pitch),
			glm.sin(radians_pitch),
			glm.sin(radians_yaw) * glm.cos(radians_pitch),
		},
	)

	camera.target = camera.position + camera.direction
	camera.right = glm.normalize(glm.cross(camera.direction, glm.vec3{0, 1, 0}))
	camera.up = glm.cross(camera.right, camera.direction)
}

camera_get_view_projection :: proc(camera: ^Camera) -> glm.mat4 {
	return OPENGL_TO_VULKAN_CLIP_CORRECTION * camera.projection * camera_view(camera)
}
