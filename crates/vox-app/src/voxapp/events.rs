use std::time::Instant;

use glam::Vec3;
use tracing::{error, info, warn};
use vox_engine::event_handlers::FrameEventActions;
use vox_engine::events::{
    EventPayload, EventType, KeyPayload, MouseButtonPayload, MouseMovePayload, winit_key_to_glfw,
    winit_mouse_button_to_glfw,
};
use vox_engine::player::PLAYER_EYE_HEIGHT;
use vox_engine::vulkan::SwapchainState;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::PhysicalKey;
use winit::window::{CursorGrabMode, Window, WindowId};

use crate::voxapp::VoxApp;
use crate::voxapp::engine_state::EngineState;

impl ApplicationHandler for VoxApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.engine_state.is_some() {
            return;
        }

        let Ok(engine_state) = EngineState::new(self, event_loop) else {
            error!("Falha ao inicializar EngineState");
            event_loop.exit();
            return;
        };

        self.spawn_player(&engine_state);

        if self.cli.replay_path.is_none() {
            self.cursor_captured =
                apply_cursor_capture(&engine_state.window, !self.ui_hud.mode_active());
        }

        vox_tracy::tracing_startup();
        self.engine_state = Some(engine_state);
        self.events.reset_clock();
        self.start_instant = Instant::now();
        self.last_frame_instant = Instant::now();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if let Some(engine_state) = self.engine_state.as_mut() {
            let window = &engine_state.window;
            let ui_system = &mut engine_state.ui_system;

            ui_system.on_window_event(window, &event);
        }

        match event {
            WindowEvent::CloseRequested => self.handle_close_requested_event(event_loop),
            WindowEvent::Focused(focused) => self.handle_window_focus_change_event(focused),
            WindowEvent::Resized(new_size) => self.handle_window_resize_event(new_size),
            WindowEvent::KeyboardInput {
                event: key_event, ..
            } => self.handle_key_event_event(key_event),
            WindowEvent::MouseInput { state, button, .. } => {
                self.handle_mouse_input_event(state, button)
            }
            WindowEvent::MouseWheel { delta, .. } => self.handle_mouse_wheel_event(delta),
            WindowEvent::RedrawRequested => self.handle_redraw_event(event_loop),
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.window_focused
            && !self.ui_hud.mode_active()
            && !self.events.is_replay_active()
            && self.cli.replay_path.is_none()
        {
            self.events.push_now(
                EventType::MouseMove,
                EventPayload::MouseMove(MouseMovePayload {
                    dx: delta.0 as f32,
                    dy: -(delta.1 as f32),
                }),
            );
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(engine_state) = self.engine_state.as_ref() {
            engine_state.window.request_redraw();
        }
    }
}

impl VoxApp {
    fn handle_close_requested_event(&mut self, event_loop: &ActiveEventLoop) {
        self.shutdown();
        event_loop.exit();
    }

    fn handle_window_focus_change_event(&mut self, focused: bool) {
        self.window_focused = focused;
        if self.events.is_replay_active() {
            return;
        }
        if !focused {
            self.events.clear_pressed_keys();
        }
        if self.cli.replay_path.is_none()
            && let Some(engine_state) = self.engine_state.as_ref()
        {
            let window = &engine_state.window;
            self.cursor_captured =
                apply_cursor_capture(window, focused && !self.ui_hud.mode_active());
        }
    }

    fn handle_window_resize_event(&mut self, new_size: winit::dpi::PhysicalSize<u32>) {
        if new_size.width > 0 && new_size.height > 0 {
            let Some(engine_state) = self.engine_state.as_mut() else {
                return;
            };

            let gpu = &engine_state.gpu;
            let swapchain = &mut engine_state.swapchain;
            let voxel_gpu = &mut engine_state.voxel_gpu;
            let render_targets = &mut engine_state.render_targets;
            let hiz = &mut engine_state.voxel_hiz;
            let light = &mut engine_state.voxel_entity_light;
            let rt = &mut engine_state.voxel_rt;

            {
                unsafe {
                    let _ = gpu.device.device_wait_idle();
                }
                let old_format = swapchain.format;
                swapchain.destroy(gpu);
                match SwapchainState::create(gpu, new_size.width, new_size.height) {
                    Ok(new_swapchain) => {
                        *swapchain = new_swapchain;
                        for targets in render_targets {
                            let _ = targets.recreate(
                                gpu,
                                gpu.frames[0].command_buffer,
                                swapchain.extent,
                            );
                        }

                        let _ =
                            hiz.recreate_pyramid(gpu, gpu.frames[0].command_buffer, swapchain.extent);

                        let _ = light.recreate_screen_buffers(
                            gpu,
                            gpu.frames[0].command_buffer,
                            swapchain.extent,
                        );

                        let _ =
                            rt.recreate_history(gpu, gpu.frames[0].command_buffer, swapchain.extent);

                        self.ecs.resize_camera(
                            swapchain.extent.width,
                            swapchain.extent.height,
                            &self.config,
                        );
                        if swapchain.format != old_format {
                            let _ = voxel_gpu.recreate_composite_pipeline(gpu, swapchain.format);
                        }
                    }
                    Err(err) => {
                        warn!("Falha ao recriar swapchain: {}", err);
                    }
                }
            }
        }
    }

    fn handle_key_event_event(&mut self, key_event: winit::event::KeyEvent) {
        if self.events.is_replay_active() || key_event.repeat {
            return;
        }
        if let PhysicalKey::Code(code) = key_event.physical_key
            && let Some(glfw_key) = winit_key_to_glfw(code)
        {
            let event_type = match key_event.state {
                ElementState::Pressed => EventType::KeyPress,
                ElementState::Released => EventType::KeyRelease,
            };
            self.events.push_now(
                event_type,
                EventPayload::Key(KeyPayload {
                    key: glfw_key,
                    scancode: 0,
                    duration: -1.0,
                }),
            );
        }
    }

    fn handle_mouse_input_event(&mut self, state: ElementState, button: winit::event::MouseButton) {
        if self.events.is_replay_active() {
            return;
        }
        let press = matches!(state, ElementState::Pressed);
        if press
            && self.window_focused
            && !self.ui_hud.mode_active()
            && self.cli.replay_path.is_none()
            && !self.cursor_captured
            && let Some(engine_state) = self.engine_state.as_ref()
        {
            let window = &engine_state.window;
            self.cursor_captured = apply_cursor_capture(window, true);
        }
        if let Some(glfw_button) = winit_mouse_button_to_glfw(button) {
            self.events.push_now(
                EventType::MouseButton,
                EventPayload::MouseButton(MouseButtonPayload {
                    button: glfw_button,
                    press,
                }),
            );
        }
    }

    fn handle_mouse_wheel_event(&mut self, delta: MouseScrollDelta) {
        if self.events.is_replay_active() {
            return;
        }
        if !self.ui_hud.mode_active() {
            let offset_y = match delta {
                MouseScrollDelta::LineDelta(_, y) => y,
                MouseScrollDelta::PixelDelta(pos) => pos.y as f32,
            };
            if offset_y > 0.0 {
                self.ecs.trigger_cycle_selected_block(1, true);
            } else if offset_y < 0.0 {
                self.ecs.trigger_cycle_selected_block(-1, true);
            }
        }
    }

    fn handle_redraw_event(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let delta_seconds = now.duration_since(self.last_frame_instant).as_secs_f64();
        self.last_frame_instant = now;
        self.ui_hud.record_frame_delta(delta_seconds);
        let event_time = self.events.time_now();
        self.events.replay_feed(event_time);
        let ui_capture = self.ui_hud.mode_active();

        let actions = self
            .ecs
            .ingest_event_bus(&mut self.events, ui_capture, ui_capture);

        self.handle_frame_event_actions(&actions, event_loop);

        self.render_frame(delta_seconds as f32);

        if self.events.should_exit_after_replay() {
            self.shutdown();
            event_loop.exit();
            return;
        }

        if let Some(engine_state) = self.engine_state.as_ref() {
            let window = &engine_state.window;
            window.request_redraw();
        }
    }

    fn spawn_player(&mut self, engine_state: &EngineState) {
        let surface_height = engine_state
            .voxel_gpu
            .probe_worldgen_columns(&engine_state.gpu, &[[0, 0]])
            .first()
            .map(|&(height, _)| height)
            .unwrap_or(32);

        let spawn_position = Vec3::new(0.5, surface_height as f32 + PLAYER_EYE_HEIGHT + 2.0, 0.5);

        self.ecs.spawn_player(
            &engine_state.voxel_engine,
            spawn_position,
            engine_state.swapchain.extent.width,
            engine_state.swapchain.extent.height,
            &self.config,
        );
    }

    fn handle_frame_event_actions(
        &mut self,
        actions: &FrameEventActions,
        event_loop: &ActiveEventLoop,
    ) {
        if actions.should_exit {
            self.shutdown();
            event_loop.exit();
            return;
        }

        if let Some(engine_state) = self.engine_state.as_mut() {
            let window = &engine_state.window;
            let light = &mut engine_state.voxel_entity_light;
            let telemetry = &mut engine_state.telemetry;
            let rt = &mut engine_state.voxel_rt;
            let gpu = &engine_state.gpu;

            if actions.toggle_ui_mode {
                self.ui_hud.toggle_mode();
                if self.cli.replay_path.is_none() {
                    self.cursor_captured = apply_cursor_capture(
                        window,
                        self.window_focused && !self.ui_hud.mode_active(),
                    );
                }
            }

            if actions.toggle_restir_di {
                self.config.lighting_direct_restir = !self.config.lighting_direct_restir;

                light.invalidate();

                info!(
                    "CONFIG: ReSTIR DI {}",
                    if self.config.lighting_direct_restir {
                        "ON"
                    } else {
                        "OFF"
                    }
                );
            }
            if actions.toggle_hiz {
                self.config.occlusion_hiz = !self.config.occlusion_hiz;
                info!(
                    "CONFIG: Hi-Z {}",
                    if self.config.occlusion_hiz {
                        "ON"
                    } else {
                        "OFF"
                    }
                );
            }
            if actions.cycle_debug_light_mode {
                self.debug_light_mode = (self.debug_light_mode + 1) % 5;
                info!("CONFIG: DEBUG modo {}", self.debug_light_mode);
            }
            if actions.toggle_torch {
                self.torch_enabled = !self.torch_enabled;
                info!(
                    "CONFIG: tocha dinâmica {}",
                    if self.torch_enabled { "ON" } else { "OFF" }
                );
            }
            if actions.toggle_telemetry {
                telemetry.toggle();
            }
            if actions.take_telemetry_snapshot {
                telemetry.snapshot(
                    gpu,
                    self.total_frames,
                    self.last_snapshot.empty_chunks_active,
                    self.last_snapshot.slots_saved_total,
                );
            }
            if actions.toggle_gi {
                rt.gi_enabled = !rt.gi_enabled;
                info!("CONFIG: GI {}", if rt.gi_enabled { "ON" } else { "OFF" });
            }
            if actions.cycle_gi_debug_view {
                rt.gi_debug_view = (rt.gi_debug_view + 1) % 3;
                info!("CONFIG: debug composite {}", rt.gi_debug_view);
            }
        }
    }
}

fn apply_cursor_capture(window: &Window, capture: bool) -> bool {
    if capture {
        let grabbed = window
            .set_cursor_grab(CursorGrabMode::Locked)
            .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
        window.set_cursor_visible(false);
        grabbed.is_ok()
    } else {
        let _ = window.set_cursor_grab(CursorGrabMode::None);
        window.set_cursor_visible(true);
        false
    }
}
