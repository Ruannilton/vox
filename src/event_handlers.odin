package main

import "core:log"
import "engine"
import "vendor:glfw"


setup_events :: proc() {
	engine.setup_glfw_callbacks()
	engine.events_register({.KeyPress, .KeyRelease}, key_handler)
	engine.events_register({.MouseMove}, mouse_handler)
	engine.events_register({.MouseButton}, mouse_handler)
	engine.events_register({.CloseRequested}, close_handler)
	engine.events_register(
		{.TeleportTo, .LookAt, .AddBlock, .RemoveBlock, .ToggleTelemetry, .TelemetrySnapshot},
		proc(e: engine.Event) {
			#partial switch p in e.payload {
			case engine.Vec3fPayload:
				if e.type == .TeleportTo {
					engine.player_set_position(&player, p.v)
					engine.gameplay_clear_target(voxel_engine)
				} else {
					engine.camera_look_at(&player.camera, p.v)
				}
			case engine.Vec3iPayload:
				block_id := e.type == .AddBlock ? p.block_id : u32(0)
				engine.ve_request_voxel_edit(voxel_engine, p.v, block_id)
			case struct{}:
				if e.type == .ToggleTelemetry {
					engine.telemetry_toggle()
				} else {
					engine.telemetry_snapshot()
				}
			}
		},
	)

	engine.events_reset_clock()
}


@(private)
key_handler :: proc(e: engine.Event) {
	p, _ := e.payload.(engine.KeyPayload)
	#partial switch e.type {
	case .KeyPress:
		switch p.key {
		case glfw.KEY_F1:
			engine.ui_hud_toggle_mode()
		case glfw.KEY_ESCAPE:
			engine.events_emit(.CloseRequested, struct{}{})
		case glfw.KEY_F3:
			engine.config.lighting_direct_restir = !engine.config.lighting_direct_restir
			engine.voxel_entity_light_invalidate()
			log.infof(
				"CONFIG: ReSTIR DI {}",
				"ON" if engine.config.lighting_direct_restir else "OFF",
			)
		case glfw.KEY_F4:
			engine.config.occlusion_hiz = !engine.config.occlusion_hiz
			log.infof("CONFIG: Hi-Z {}", "ON" if engine.config.occlusion_hiz else "OFF")
		case glfw.KEY_F8:
			engine.telemetry_toggle()
		case glfw.KEY_F9:
			engine.telemetry_snapshot()
		case glfw.KEY_F10:
			engine.voxel_rt.gi_enabled = !engine.voxel_rt.gi_enabled
			log.infof("CONFIG: GI {}", "ON" if engine.voxel_rt.gi_enabled else "OFF")
		case glfw.KEY_F11:
			engine.voxel_rt.gi_debug_view = (engine.voxel_rt.gi_debug_view + 1) % 3
			log.infof("CONFIG: debug composite {}", engine.voxel_rt.gi_debug_view)
		case glfw.KEY_F7:
			engine.debug_validate_run(voxel_engine)
			engine.debug_heights_parity(voxel_engine)
		case glfw.KEY_F5:
			debug_light_mode = (debug_light_mode + 1) % 5
			log.infof("CONFIG: DEBUG modo {}", debug_light_mode)
		case glfw.KEY_F6:
			torch_enabled = !torch_enabled
			log.infof("CONFIG: tocha dinâmica {}", "ON" if torch_enabled else "OFF")
		case glfw.KEY_SPACE:
			if !engine.ui_hud_capture_keyboard() {
				engine.player_on_space(&player, voxel_engine, true)
			}
		}
	case .KeyRelease:
		if p.key == glfw.KEY_SPACE {
			engine.player_on_space(&player, voxel_engine, false)
		}
	}
}

@(private)
mouse_handler :: proc(e: engine.Event) {
	#partial switch p in e.payload {
	case engine.MouseMovePayload:
		if !engine.ui_hud_capture_mouse() {
			engine.player_on_mouse_move(&player, p.dx, p.dy)
		}
	case engine.MouseButtonPayload:
		if !engine.ui_hud_capture_mouse() {
			engine.player_on_mouse_button(&player, voxel_engine, p.button, p.press)
		}
	}
}

@(private)
close_handler :: proc(e: engine.Event) {
	glfw.SetWindowShouldClose(engine.app.glfwWindow, true)
}
