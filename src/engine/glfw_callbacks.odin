package engine

import "vendor:glfw"

@(private)
last_cursor_position_x: f64
@(private)
last_cursor_position_y: f64
@(private)
is_first_cursor_event: bool

setup_glfw_callbacks :: proc() {
	last_cursor_position_x, last_cursor_position_y = glfw.GetCursorPos(app.glfwWindow)
	is_first_cursor_event = true

	glfw.SetKeyCallback(
		app.glfwWindow,
		proc "c" (window: glfw.WindowHandle, key: i32, scancode: i32, action: i32, modifier_keys: i32) {
			switch action {
			case glfw.PRESS:
				events_push_now(.KeyPress, KeyPayload{key = key, scancode = scancode, duration = -1})
			case glfw.RELEASE:
				events_push_now(.KeyRelease, KeyPayload{key = key, scancode = scancode, duration = -1})
			}
		},
	)

	glfw.SetCursorPosCallback(
		app.glfwWindow,
		proc "c" (window: glfw.WindowHandle, cursor_x: f64, cursor_y: f64) {
			if is_first_cursor_event {
				is_first_cursor_event = false
				last_cursor_position_x = cursor_x
				last_cursor_position_y = cursor_y
				return
			}

			delta_x := f32(cursor_x - last_cursor_position_x)
			delta_y := f32(last_cursor_position_y - cursor_y)
			last_cursor_position_x = cursor_x
			last_cursor_position_y = cursor_y
			events_push_now(.MouseMove, MouseMovePayload{dx = delta_x, dy = delta_y})
		},
	)

	glfw.SetMouseButtonCallback(
		app.glfwWindow,
		proc "c" (window: glfw.WindowHandle, button: i32, action: i32, modifier_keys: i32) {
			switch action {
			case glfw.PRESS:
				events_push_now(.MouseButton, MouseButtonPayload{button = button, press = true})
			case glfw.RELEASE:
				events_push_now(.MouseButton, MouseButtonPayload{button = button, press = false})
			}
		},
	)

	glfw.SetScrollCallback(
		app.glfwWindow,
		proc "c" (window: glfw.WindowHandle, offset_x: f64, offset_y: f64) {
			context = app.runtimeContext
			if ui_hud_capture_mouse() {
				ui_hud_on_scroll(offset_x, offset_y)
			} else {
				gameplay_on_scroll(offset_y)
			}
		},
	)

	glfw.SetWindowCloseCallback(
		app.glfwWindow,
		proc "c" (window: glfw.WindowHandle) {
			events_push_now(.CloseRequested, struct {}{})
		},
	)
}
