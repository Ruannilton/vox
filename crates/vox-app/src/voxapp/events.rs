use std::time::Instant;

use glam::Vec3;
use tracing::{error, info, warn};
use vox_engine::audio_runtime::{AudioFrame, GameAudio};
#[cfg(debug_assertions)]
use vox_engine::debug::api::DebugApi;
use vox_engine::event_handlers::FrameEventActions;
use vox_engine::events::{
    EventPayload, EventType, KeyPayload, MouseButtonPayload, MouseMovePayload, winit_key_to_glfw,
    winit_mouse_button_to_glfw,
};
use vox_engine::performance_recorder::PerformanceRecorder;
use vox_engine::player::PLAYER_EYE_HEIGHT;
use vox_engine::vulkan::SwapchainState;
use vox_engine::world_save::restore_ecs_state;
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::voxapp::VoxApp;
use crate::voxapp::engine_state::{EngineState, recreate_render_resources, resolve_render_extent};

impl ApplicationHandler for VoxApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.engine_state.is_some() {
            return;
        }

        let Ok(mut engine_state) = EngineState::new(self, event_loop) else {
            error!("Falha ao inicializar EngineState");
            self.record_failure();
            event_loop.exit();
            return;
        };

        self.ecs
            .configure_job_system(std::sync::Arc::clone(&engine_state.job_system));
        self.ecs.apply_scheduler_config(&self.config.scheduler);
        engine_state
            .atmosphere
            .apply_scheduler_config(&self.config.scheduler);
        engine_state
            .job_system
            .set_background_worker_limit(self.config.scheduler.background_workers);
        self.active_scheduler_config = self.config.scheduler.clone();
        self.ecs
            .load_wasm_mods(&engine_state.voxel_engine, &engine_state.voxel_assets);
        self.ecs.configure_mob_species(&engine_state.voxel_assets);
        self.spawn_player(&engine_state);
        if let Some(restored) = self.restored_world.take() {
            restore_ecs_state(
                &mut self.ecs,
                &restored,
                &engine_state.voxel_assets.block_names,
            );
        }

        if self.cli.replay_path.is_none() {
            self.cursor_capture_desired = !self.is_ui_blocking_input();
            (self.cursor_captured, self.cursor_grab_locked) =
                apply_cursor_capture(&engine_state.window, self.cursor_capture_desired);
        }

        if self.cli.tracy {
            vox_tracy::tracing_startup();
            if let Some(capture) = self.tracy_capture.as_mut() {
                capture.mark_connected_phase();
            }
        }
        #[cfg(debug_assertions)]
        if self.cli.debug_api_enabled {
            let world = engine_state.voxel_engine.debug_port();
            match DebugApi::start(self.cli.debug_api_port, world) {
                Ok(debug_api) => self.debug_api = Some(debug_api),
                Err(err) => warn!(
                    "API de depuração desativada: porta {} indisponível: {}",
                    self.cli.debug_api_port, err
                ),
            }
        }
        self.performance = self.cli.performance_measurements_path().map(|path| {
            PerformanceRecorder::new(
                path.to_path_buf(),
                engine_state.gpu.device_name(),
                crate::ENGINE_VERSION.to_owned(),
            )
        });
        if self.cli.bench_enabled {
            let output_path = self
                .cli
                .bench_output_path
                .clone()
                .unwrap_or_else(|| self.telemetry_dir.join("bench_summary.json"));
            self.bench_runner = Some(vox_engine::bench_runner::BenchRunner::new(
                output_path,
                engine_state.gpu.device_name(),
                crate::ENGINE_VERSION.to_owned(),
                engine_state.swapchain.extent.width,
                engine_state.swapchain.extent.height,
                self.cli.bench_warmup_frames,
                self.cli.bench_frames,
            ));
        }
        self.audio = Some(GameAudio::new(
            &engine_state.voxel_assets,
            Some(std::sync::Arc::clone(&engine_state.job_system)),
            self.cli.replay_path.is_none() && !self.cli.bench_enabled,
        ));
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
        let is_pointer_event = matches!(
            event,
            WindowEvent::CursorMoved { .. }
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::CursorLeft { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
        );
        let is_tab_key = matches!(
            &event,
            WindowEvent::KeyboardInput { event: key_event, .. }
                if key_event.physical_key == PhysicalKey::Code(KeyCode::Tab)
        );
        if (!self.cursor_captured || !is_pointer_event)
            && !is_tab_key
            && let Some(engine_state) = self.engine_state.as_mut()
        {
            let window = &engine_state.window;
            let ui_system = &mut engine_state.ui_system;

            ui_system.on_window_event(window, &event);
        }

        match event {
            WindowEvent::CloseRequested => self.handle_close_requested_event(event_loop),
            WindowEvent::Focused(focused) => self.handle_window_focus_change_event(focused),
            WindowEvent::Resized(new_size) => {
                let unchanged = self.engine_state.as_ref().is_some_and(|state| {
                    state.swapchain.extent.width == new_size.width
                        && state.swapchain.extent.height == new_size.height
                });
                if !unchanged {
                    self.recreate_swapchain_for_size(new_size);
                }
            }
            WindowEvent::KeyboardInput {
                event: key_event, ..
            } => self.handle_key_event_event(key_event),
            WindowEvent::CursorMoved { position, .. } => {
                self.handle_cursor_moved_event(position)
            }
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
            && self.cursor_captured
            && !self.is_ui_blocking_input()
            && !self.events.is_replay_active()
            && self.cli.replay_path.is_none()
        {
            self.pending_mouse_delta.0 += delta.0 as f32;
            self.pending_mouse_delta.1 -= delta.1 as f32;
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(engine_state) = self.engine_state.as_ref() {
            engine_state.window.request_redraw();
        }
    }
}

impl VoxApp {
    fn is_ui_blocking_input(&self) -> bool {
        self.ui_hud.ui_blocking_input()
            || self
                .engine_state
                .as_ref()
                .is_some_and(|state| state.ui_system.runtime_blocks_input())
    }

    fn handle_close_requested_event(&mut self, event_loop: &ActiveEventLoop) {
        self.shutdown();
        event_loop.exit();
    }

    pub(crate) fn recreate_swapchain_for_size(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width > 0 && new_size.height > 0 {
            let Some(engine_state) = self.engine_state.as_mut() else {
                return;
            };

            let gpu = &engine_state.gpu;
            let swapchain = &mut engine_state.swapchain;
            let voxel_gpu = &mut engine_state.voxel_gpu;
            let render_targets = &mut engine_state.render_targets;
            let transient_pool = &mut engine_state.transient_pool;
            let hiz = &mut engine_state.voxel_hiz;
            let light = &mut engine_state.voxel_entity_light;
            let rt = &mut engine_state.voxel_rt;

            {
                let _ = gpu.wait_idle();
                {
                    let allocator_guard = gpu.allocator.lock();
                    if let Some(allocator) = allocator_guard.as_ref() {
                        transient_pool.destroy_vulkan(&gpu.device, allocator);
                    }
                }
                let old_format = swapchain.format;
                swapchain.destroy(gpu);
                match SwapchainState::create(gpu, new_size.width, new_size.height) {
                    Ok(new_swapchain) => {
                        *swapchain = new_swapchain;
                        recreate_render_resources(
                            gpu,
                            resolve_render_extent(swapchain, self.config.render_scale_percent),
                            render_targets,
                            hiz,
                            light,
                            rt,
                        );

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

            if self.cursor_captured
                && self.window_focused
                && self.cli.replay_path.is_none()
                && let Some(engine_state) = self.engine_state.as_ref()
            {
                (self.cursor_captured, self.cursor_grab_locked) =
                    apply_cursor_capture(&engine_state.window, true);
            }
        }
    }

    fn handle_window_focus_change_event(&mut self, focused: bool) {
        self.window_focused = focused;
        if self.events.is_replay_active() {
            return;
        }
        if !focused {
            self.events.clear_pressed_keys();
            self.pending_mouse_delta = (0.0, 0.0);
        }
        if self.cli.replay_path.is_none()
            && let Some(engine_state) = self.engine_state.as_ref()
        {
            let window = &engine_state.window;
            let should_capture = focused && self.cursor_capture_desired && !self.is_ui_blocking_input();
            (self.cursor_captured, self.cursor_grab_locked) =
                apply_cursor_capture(window, should_capture);
        }
    }

    fn handle_cursor_moved_event(&mut self, position: PhysicalPosition<f64>) {
        if self.cursor_captured
            && !self.cursor_grab_locked
            && self.window_focused
            && self.cli.replay_path.is_none()
            && let Some(engine_state) = self.engine_state.as_ref()
        {
            let inner_size = engine_state.window.inner_size();
            if inner_size.width > 0 && inner_size.height > 0 {
                let center_x = (inner_size.width / 2) as f64;
                let center_y = (inner_size.height / 2) as f64;
                if (position.x - center_x).abs() > 2.0 || (position.y - center_y).abs() > 2.0 {
                    center_cursor(&engine_state.window);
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
        if self.cli.replay_path.is_none() && !self.is_ui_blocking_input() && !self.cursor_captured
        {
            if press
                && self.window_focused
                && let Some(engine_state) = self.engine_state.as_ref()
            {
                let window = &engine_state.window;
                self.cursor_capture_desired = true;
                self.pending_mouse_delta = (0.0, 0.0);
                (self.cursor_captured, self.cursor_grab_locked) =
                    apply_cursor_capture(window, true);
            }
            return;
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
        if !self.is_ui_blocking_input()
            && (self.cursor_captured || self.cli.replay_path.is_some())
        {
            let offset_y = match delta {
                MouseScrollDelta::LineDelta(_, y) => y,
                MouseScrollDelta::PixelDelta(pos) => pos.y as f32,
            };
            if offset_y < 0.0 {
                self.ecs.trigger_cycle_selected_block(1, true);
            } else if offset_y > 0.0 {
                self.ecs.trigger_cycle_selected_block(-1, true);
            }
        }
    }

    fn handle_redraw_event(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let raw_delta_seconds = now.duration_since(self.last_frame_instant).as_secs_f64();
        let delta_seconds = self
            .cli
            .fixed_dt
            .map(f64::from)
            .unwrap_or(raw_delta_seconds);
        self.last_frame_instant = now;
        self.ui_hud.record_frame_delta(delta_seconds);

        let (delta_x, delta_y) = std::mem::take(&mut self.pending_mouse_delta);
        if delta_x != 0.0 || delta_y != 0.0 {
            self.events.push_now(
                EventType::MouseMove,
                EventPayload::MouseMove(MouseMovePayload {
                    dx: delta_x,
                    dy: delta_y,
                }),
            );
        }

        let streaming_idle = self
            .engine_state
            .as_ref()
            .is_none_or(|state| state.voxel_engine.is_streaming_idle());
        let event_time = if let Some(fixed_dt) = self.cli.fixed_dt {
            self.simulated_elapsed_seconds += f64::from(fixed_dt);
            self.simulated_elapsed_seconds
        } else {
            self.events.time_now()
        };
        self.events
            .replay_feed_with_streaming(event_time, streaming_idle);
        let ui_capture_keyboard = self.is_ui_blocking_input();
        let ui_capture_mouse = ui_capture_keyboard
            || (!self.cursor_captured
                && !self.events.is_replay_active()
                && self.cli.replay_path.is_none());

        let actions =
            self.ecs
                .ingest_event_bus(&mut self.events, ui_capture_mouse, ui_capture_keyboard);

        self.handle_frame_event_actions(&actions, event_loop);

        self.render_frame(delta_seconds as f32);
        self.update_audio(delta_seconds as f32);
        self.update_world_save();

        if self.exit_requested || self.events.should_exit_after_replay() {
            self.shutdown();
            event_loop.exit();
        }
    }

    fn update_audio(&mut self, delta_seconds: f32) {
        if self.shutting_down {
            return;
        }
        if let Some(audio) = self.audio.as_mut() {
            audio.update(AudioFrame {
                world: &mut self.ecs.world,
                player: self.ecs.player_entity,
                config: &self.config.audio,
                delta_seconds,
            });
        }
    }

    fn update_world_save(&mut self) {
        if self.total_frames == 0 || self.shutting_down {
            return;
        }
        let (Some(world_save), Some(engine_state)) =
            (self.world_save.as_mut(), self.engine_state.as_ref())
        else {
            return;
        };
        world_save.update(
            self.config.autosave_minutes,
            &mut self.ecs,
            &engine_state.voxel_engine,
            &engine_state.voxel_assets.block_names,
        );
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

        if let Some(marker) = actions.marker
            && let Some(bench_runner) = self.bench_runner.as_mut()
        {
            bench_runner.set_phase(marker.as_str());
        }

        if (actions.toggle_restir_di || actions.toggle_hiz || actions.toggle_gi)
            && let Some(performance) = self.performance.as_mut()
        {
            performance.interrupt();
        }

        if let Some(engine_state) = self.engine_state.as_mut() {
            let window = &engine_state.window;
            let light = &mut engine_state.voxel_entity_light;
            let telemetry = &mut engine_state.telemetry;
            let rt = &mut engine_state.voxel_rt;
            let gpu = &engine_state.gpu;

            if actions.release_cursor
                && self.cli.replay_path.is_none()
                && self.cursor_captured
            {
                self.cursor_capture_desired = false;
                self.pending_mouse_delta = (0.0, 0.0);
                (self.cursor_captured, self.cursor_grab_locked) =
                    apply_cursor_capture(window, false);
            }

            if actions.toggle_fullscreen {
                let next_fullscreen = if window.fullscreen().is_some() {
                    None
                } else {
                    Some(Fullscreen::Borderless(window.current_monitor()))
                };
                window.set_fullscreen(next_fullscreen.clone());
                info!(
                    "CONFIG: modo tela {}",
                    if next_fullscreen.is_some() {
                        "CHEIA"
                    } else {
                        "JANELA"
                    }
                );
            }

            if actions.toggle_ui_mode {
                let ui_active = self.ui_hud.toggle_mode();
                if self.cli.replay_path.is_none() {
                    self.cursor_capture_desired = !ui_active;
                    self.pending_mouse_delta = (0.0, 0.0);
                    (self.cursor_captured, self.cursor_grab_locked) = apply_cursor_capture(
                        window,
                        self.window_focused && self.cursor_capture_desired,
                    );
                }
            }

            if actions.toggle_selector_modal {
                self.ui_hud.toggle_selector_modal();
                let ui_active = self.ui_hud.ui_blocking_input()
                    || engine_state.ui_system.runtime_blocks_input();
                if self.cli.replay_path.is_none() {
                    self.cursor_capture_desired = !ui_active;
                    self.pending_mouse_delta = (0.0, 0.0);
                    (self.cursor_captured, self.cursor_grab_locked) = apply_cursor_capture(
                        window,
                        self.window_focused && self.cursor_capture_desired,
                    );
                }
            }

            if actions.toggle_metrics {
                self.ui_hud.toggle_metrics();
            }

            if actions.toggle_restir_di {
                let next_mode = if self.config.render_features.direct_restir_active() {
                    vox_engine::config::DirectLightMode::Off
                } else {
                    vox_engine::config::DirectLightMode::RestirDi
                };
                self.config.render_features.direct_light_mode = next_mode;
                self.config.lighting_direct_restir =
                    self.config.render_features.direct_restir_active();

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
                let next_gi = match self.config.render_features.gi_mode {
                    vox_engine::config::GiMode::Off => vox_engine::config::GiMode::SurfaceCacheGi,
                    vox_engine::config::GiMode::SurfaceCacheGi => {
                        vox_engine::config::GiMode::WavefrontPtRestirGi
                    }
                    vox_engine::config::GiMode::WavefrontPtRestirGi => {
                        vox_engine::config::GiMode::Off
                    }
                };
                self.config.render_features.gi_mode = next_gi;
                rt.invalidate_history();
                info!("CONFIG: GI {:?}", self.config.render_features.gi_mode);
            }
            if actions.cycle_gi_debug_view {
                rt.gi_debug_view = (rt.gi_debug_view + 1) % 3;
                info!("CONFIG: debug composite {}", rt.gi_debug_view);
            }
        }
    }
}

pub(crate) fn apply_cursor_capture_pub(window: &Window, capture: bool) -> (bool, bool) {
    apply_cursor_capture(window, capture)
}

fn apply_cursor_capture(window: &Window, capture: bool) -> (bool, bool) {
    if capture {
        window.set_cursor_visible(false);
        if window.set_cursor_grab(CursorGrabMode::Locked).is_ok() {
            return (true, true);
        }
        center_cursor(window);
        if window.set_cursor_grab(CursorGrabMode::Confined).is_err() {
            window.set_cursor_visible(true);
            return (false, false);
        }
        (true, false)
    } else {
        let _ = window.set_cursor_grab(CursorGrabMode::None);
        window.set_cursor_visible(true);
        (false, false)
    }
}

fn center_cursor(window: &Window) {
    let inner_size = window.inner_size();
    if inner_size.width > 0 && inner_size.height > 0 {
        let center = PhysicalPosition::new(
            (inner_size.width / 2) as f64,
            (inner_size.height / 2) as f64,
        );
        let _ = window.set_cursor_position(center);
    }
}
