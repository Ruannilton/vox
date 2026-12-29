mod engine_state;
mod events;
mod tracy_capture;
mod utils;
pub mod vox_app_config;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ash::vk::{self};
use tracing::{error, info, warn};
use vox_engine::atmosphere::AtmosphereInput;
use vox_engine::camera_chunk_tracker::CameraChunkTracker;
use vox_engine::cli::CliOptions;
use vox_engine::config::{Config, StreamingPoolSignature};
#[cfg(debug_assertions)]
use vox_engine::debug::api::{DebugApi, MainView};
use vox_engine::ecs::EcsWorld;
use vox_engine::events::EventBus;
use vox_engine::gpu_crash_dump::{
    BREADCRUMB_APPLY_EDITS, BREADCRUMB_BUILD_WORK_QUEUE, BREADCRUMB_FINALIZE_WORK_QUEUE,
    BREADCRUMB_FRAME_GRAPH_PASS, BREADCRUMB_MESH_DRAW,
};
use vox_engine::logging::LogGuard;
use vox_engine::render_graph_bridge::{
    TELEMETRY_TAG_APPLY_EDITS, TELEMETRY_TAG_BUILD_WORK_QUEUE,
    TELEMETRY_TAG_CLOUD_LAYER, TELEMETRY_TAG_COMPOSITE, TELEMETRY_TAG_DRAW_PARTICLES,
    TELEMETRY_TAG_PARTICLES_UPDATE,
    TELEMETRY_TAG_DIRECT_ATROUS_BEGIN, TELEMETRY_TAG_DIRECT_ATROUS_END,
    TELEMETRY_TAG_DIRECT_INITIAL_TEMPORAL, TELEMETRY_TAG_DIRECT_SPATIAL, TELEMETRY_TAG_DRAW_FLUID,
    TELEMETRY_TAG_DRAW_MESH_P1, TELEMETRY_TAG_DRAW_MESH_P2, TELEMETRY_TAG_DRAW_TRANSLUCENT,
    TELEMETRY_TAG_ENTITY_LIGHT_CLEAR, TELEMETRY_TAG_FINALIZE_WORK_QUEUE,
    TELEMETRY_TAG_FLUID_BUILD_WQ, TELEMETRY_TAG_GI_RESTIR_SPATIAL,
    TELEMETRY_TAG_GI_RESTIR_TEMPORAL, TELEMETRY_TAG_GI_SPATIAL_VISIBILITY,
    TELEMETRY_TAG_HEAVY_WQ_BEGIN, TELEMETRY_TAG_HEAVY_WQ_END,
    TELEMETRY_TAG_HIZ_BUILD_P1, TELEMETRY_TAG_HIZ_BUILD_P2, TELEMETRY_TAG_LIGHT_COLLECT_EMITTERS,
    TELEMETRY_TAG_LIGHT_GRID_ALLOCATE, TELEMETRY_TAG_LIGHT_GRID_COUNT,
    TELEMETRY_TAG_LIGHT_GRID_SCATTER, TELEMETRY_TAG_LOD_WQ_BEGIN, TELEMETRY_TAG_LOD_WQ_END,
    TELEMETRY_TAG_RT_DENOISE_BEGIN, TELEMETRY_TAG_RT_DENOISE_END, TELEMETRY_TAG_SC_DENOISE,
    TELEMETRY_TAG_SC_HIT_SHADE, TELEMETRY_TAG_SC_INTEGRATE, TELEMETRY_TAG_SC_INTERSECT,
    TELEMETRY_TAG_SC_MARK, TELEMETRY_TAG_SC_RAYGEN, TELEMETRY_TAG_SC_SCHEDULE,
    TELEMETRY_TAG_SC_SHADOW, TELEMETRY_TAG_SKY_EXPOSURE, TELEMETRY_TAG_SUBVOXEL_CULL,
    TELEMETRY_TAG_SUBVOXEL_DRAW_OPAQUE, TELEMETRY_TAG_SUBVOXEL_DRAW_TRANSLUCENT,
    TELEMETRY_TAG_SUBVOXEL_HASH_BUILD, TELEMETRY_TAG_UI_PASS, TELEMETRY_TAG_UPSCALE_SCENE,
    TELEMETRY_TAG_WF_HIT_SHADE, TELEMETRY_TAG_WF_INTERSECT, TELEMETRY_TAG_WF_RAYGEN,
    TELEMETRY_TAG_WF_SHADOW_TRAVERSE, WorldFrameInput, record_world_and_ui_frame,
};
use vox_engine::performance_recorder::{FrameSample, PerformanceRecorder};
use vox_engine::telemetry::Telemetry;
use vox_engine::ui_bridge::{UiFrameSnapshot, dispatch_ui_actions, sync_ui_data_store};
use vox_engine::ui_hud::{
    SelectorBlockEntry, SelectorMobEntry, UiHudState, UiMenuActions, UiSelectorActions,
    display_item_name,
};
use vox_engine::voxel_engine::{VoxelEngine, WorldSnapshotMeta, chunk_coordinate_from_world};
use vox_engine::voxel_types::{CHUNK_SIZE, EditChunkJob, VisibleChunk, VisibleCoarseChunk};
use vox_engine::vulkan::GpuContext;
use vox_engine::world_save::{LoadedWorld, RestoredState, WorldSaveController};
use vox_framegraph::ExecutorHooks;
use vox_ui::{UiRenderInfo, UiSystem, icon_array_texture_id};

use crate::voxapp::engine_state::{EngineState, recreate_render_resources, resolve_render_extent};
use crate::voxapp::tracy_capture::TracyCaptureSession;
use crate::voxapp::vox_app_config::VoxAppConfig;

pub struct VoxApp {
    cli: CliOptions,
    config: Config,
    config_path: PathBuf,
    shader_dir: PathBuf,
    telemetry_dir: PathBuf,
    ui_spirv: Vec<u8>,
    events: EventBus,
    _log_guard: LogGuard,
    ui_hud: UiHudState,
    engine_state: Option<EngineState>,
    ecs: EcsWorld,
    camera_chunk_tracker: CameraChunkTracker,
    last_snapshot: WorldSnapshotMeta,
    peak_loaded_chunks: u32,
    peak_visible_chunks: u32,
    peak_coarse_visible_chunks: u32,
    debug_light_mode: u32,
    torch_enabled: bool,
    last_hotbar_drop_slot: i32,
    active_feature_signature: u32,
    active_streaming_signature: StreamingPoolSignature,
    pending_streaming_reconfig: bool,
    start_instant: Instant,
    last_frame_instant: Instant,
    frame_index: usize,
    total_frames: u64,
    shutting_down: bool,
    exit_requested: bool,
    failed: bool,
    window_focused: bool,
    cursor_captured: bool,
    cursor_grab_locked: bool,
    cursor_capture_desired: bool,
    pending_mouse_delta: (f32, f32),
    surface_readback_validated: bool,
    loaded_world: Option<LoadedWorld>,
    restored_world: Option<RestoredState>,
    world_save: Option<WorldSaveController>,
    performance: Option<PerformanceRecorder>,
    tracy_capture: Option<TracyCaptureSession>,
    #[cfg(debug_assertions)]
    debug_api: Option<DebugApi>,
}

impl VoxApp {
    pub fn new(config: VoxAppConfig, loaded_world: Option<LoadedWorld>) -> Self {
        let cursor_capture_desired = config.cli.replay_path.is_none();
        let active_feature_signature = config.config.render_features.topology_signature();
        let active_streaming_signature = config.config.streaming_pool_signature();
        let mut ecs = EcsWorld::new();
        ecs.configure_world_clock(&config.config, &config.cli);
        let tracy_capture = TracyCaptureSession::start(&config.cli, &config.tracy_dir);
        Self {
            cli: config.cli,
            config: config.config,
            config_path: config.config_path,
            shader_dir: config.shader_dir,
            telemetry_dir: config.telemetry_dir,
            ui_spirv: config.ui_spirv,
            events: config.events,
            _log_guard: config.log_guard,
            ui_hud: UiHudState::new(),
            engine_state: None,
            ecs,
            camera_chunk_tracker: CameraChunkTracker::default(),
            last_snapshot: WorldSnapshotMeta::default(),
            peak_loaded_chunks: 0,
            peak_visible_chunks: 0,
            peak_coarse_visible_chunks: 0,
            debug_light_mode: 0,
            torch_enabled: true,
            last_hotbar_drop_slot: -1,
            active_feature_signature,
            active_streaming_signature,
            pending_streaming_reconfig: false,
            start_instant: Instant::now(),
            last_frame_instant: Instant::now(),
            frame_index: 0,
            total_frames: 0,
            shutting_down: false,
            exit_requested: false,
            failed: false,
            window_focused: true,
            cursor_captured: false,
            cursor_grab_locked: false,
            cursor_capture_desired,
            pending_mouse_delta: (0.0, 0.0),
            surface_readback_validated: false,
            loaded_world,
            restored_world: None,
            world_save: None,
            performance: None,
            tracy_capture,
            #[cfg(debug_assertions)]
            debug_api: None,
        }
    }

    pub(crate) fn record_failure(&mut self) {
        self.failed = true;
    }

    pub(crate) fn exit_code(&self) -> i32 {
        i32::from(self.failed)
    }

    pub fn shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        #[cfg(debug_assertions)]
        if let Some(mut debug_api) = self.debug_api.take() {
            debug_api.stop();
        }
        self.events.flush();
        if let Some(mut performance) = self.performance.take() {
            performance.finish();
        }

        let Some(engine_state) = self.engine_state.as_mut() else {
            #[cfg(debug_assertions)]
            vox_engine::debug::journal::finish();
            return;
        };

        let gpu = &mut engine_state.gpu;
        let swapchain = &mut engine_state.swapchain;
        let voxel_gpu = &mut engine_state.voxel_gpu;
        let voxel_hiz = &mut engine_state.voxel_hiz;
        let entity_light = &mut engine_state.voxel_entity_light;
        let voxel_rt = &mut engine_state.voxel_rt;
        let telemetry = &mut engine_state.telemetry;
        let voxel_engine = &mut engine_state.voxel_engine;
        let ui_system = &mut engine_state.ui_system;

        if self.ecs.player_entity.is_some() {
            let pose = self.ecs.render_pose();
            info!(
                "FINAL pose: pos=({:.3}, {:.3}, {:.3}) rot=({:.3}, {:.3}, {:.3})",
                pose.position.x,
                pose.position.y,
                pose.position.z,
                pose.rotation.x,
                pose.rotation.y,
                pose.rotation.z
            );
        }

        let (applied, noop, rejected, deferred) = voxel_engine.edit_stats();
        info!(
            "FINAL edits: applied={} noop={} rejected={} deferred={} (fila=0, pendencias=0)",
            applied, noop, rejected, deferred
        );

        info!(
            "Resumo Fase 5: frames={} peak_loaded_chunks={} peak_visible_chunks={} peak_coarse_visible_chunks={} last_loaded={} last_visible={} last_coarse={}",
            self.total_frames,
            self.peak_loaded_chunks,
            self.peak_visible_chunks,
            self.peak_coarse_visible_chunks,
            self.last_snapshot.loaded_count,
            self.last_snapshot.visible_count,
            self.last_snapshot.coarse_visible_count
        );

        if let Some(mut world_save) = self.world_save.take()
            && let Err(message) = world_save.save_on_exit(
                &mut self.ecs,
                voxel_engine,
                &engine_state.voxel_assets.block_names,
            )
        {
            error!("Falha ao gravar o mundo ao sair: {}", message);
            eprintln!("[ERROR] Falha ao gravar o mundo ao sair: {}", message);
            self.failed = true;
        }
        #[cfg(debug_assertions)]
        vox_engine::debug::journal::capture_final_state(&mut self.ecs.world);

        self.ecs.destroy_player(voxel_engine);
        self.ecs.shutdown_wasm_mods();

        voxel_engine.stop_workers();
        let _ = voxel_engine;
        #[cfg(debug_assertions)]
        {
            if let Some(vram_capture) = engine_state.vram_capture.as_mut() {
                if let Err(err) = gpu.wait_idle() {
                    warn!("Falha em gpu.wait_idle() antes do vram_capture: {}", err);
                }
                vram_capture.collect_all(gpu, self.frame_index);
            }
            vox_engine::debug::journal::finish();
        }

        if self.cli.full_teardown {
            if let Err(err) = gpu.wait_idle() {
                warn!("Falha em gpu.wait_idle() no teardown: {}", err);
            }
            #[cfg(debug_assertions)]
            if let Some(vram_capture) = engine_state.vram_capture.as_mut() {
                vram_capture.destroy(gpu);
            }
            telemetry.destroy(gpu);
            engine_state.atmosphere.destroy(gpu);
            engine_state.voxel_sky_exposure.destroy(gpu);
            engine_state.voxel_surface_cache.destroy(gpu);
            voxel_rt.destroy(gpu);
            entity_light.destroy(gpu);
            voxel_hiz.destroy(gpu);
            engine_state.render_targets.destroy(gpu);
            {
                let allocator_guard = gpu.allocator.lock();
                if let Some(allocator) = allocator_guard.as_ref() {
                    engine_state
                        .transient_pool
                        .destroy_vulkan(&gpu.device, allocator);
                    ui_system.destroy(allocator);
                }
            }
            voxel_gpu.destroy(gpu);
            swapchain.destroy(gpu);

            let gpu_ref = Arc::get_mut(gpu).expect("GpuContext ainda possui referencias ativas");
            gpu_ref.destroy_full();
        }

        let (ram_untracked, vram_untracked, block_untracked) = vox_tracy::tracing_shutdown();
        info!(
            "tracing_memory_on_shutdown: untracked_frees ram={} vram={} vram_blocks={}",
            ram_untracked, vram_untracked, block_untracked
        );
        if let Some(capture) = self.tracy_capture.as_mut() {
            if capture.is_active() {
                info!(
                    "Captura Tracy final sera gravada em {}",
                    capture.output_path().display()
                );
            } else {
                capture.stop_if_unused();
            }
        }
        if !self.cli.full_teardown {
            info!(
                "fast-exit: teardown Vulkan pulado (SO reclaim; use --full-teardown para teardown completo)"
            );
            std::process::exit(self.exit_code());
        }
        self.engine_state = None;
    }

    fn reconfigure_streaming_runtime(&mut self) {
        let _zone = vox_tracy::zone_span("streaming_reconfigure");
        self.pending_streaming_reconfig = false;
        let Some(engine_state) = self.engine_state.as_mut() else {
            return;
        };
        let budget_bytes = engine_state.gpu.device_local_budget_bytes();
        let new_config = match self.config.apply_pending_vision_limit(budget_bytes) {
            Ok(config) => config,
            Err(err) => {
                error!("Falha ao reconfigurar streaming em runtime: {}", err);
                self.config.rollback_pending_vision_limit();
                self.ui_hud.set_save_status(format!("Erro: {err}"));
                return;
            }
        };
        let new_signature = new_config.streaming_pool_signature();
        if new_signature == self.active_streaming_signature {
            self.config = new_config;
            return;
        }

        let preserved_edits = engine_state.voxel_engine.capture_for_reload();
        engine_state.voxel_engine.stop_workers();
        if let Err(err) = engine_state.gpu.wait_idle() {
            warn!(
                "Falha em gpu.wait_idle() ao recarregar streaming: {}",
                err
            );
        }
        self.ecs.prepare_for_streaming_reload();
        {
            let allocator_guard = engine_state.gpu.allocator.lock();
            if let Some(allocator) = allocator_guard.as_ref() {
                engine_state
                    .transient_pool
                    .destroy_vulkan(&engine_state.gpu.device, allocator);
            }
        }
        if let Err(err) = engine_state.voxel_gpu.recreate_streaming_buffers(
            &engine_state.gpu,
            &new_config,
            &engine_state.voxel_assets,
        ) {
            error!("Falha ao recriar buffers de streaming: {}", err);
            self.record_failure();
            self.exit_requested = true;
            return;
        }
        if let Err(err) = engine_state
            .voxel_hiz
            .recreate_rejected_buffers(&engine_state.gpu, &new_config)
        {
            error!("Falha ao recriar buffers de Hi-Z: {}", err);
            self.record_failure();
            self.exit_requested = true;
            return;
        }
        engine_state.voxel_rt.invalidate_history();
        engine_state.voxel_entity_light.invalidate();
        engine_state.voxel_surface_cache.request_global_reset();
        engine_state.voxel_sky_exposure.reset();
        engine_state.atmosphere.reset();
        engine_state.voxel_engine = VoxelEngine::start(
            Arc::clone(&engine_state.gpu),
            &engine_state.voxel_gpu,
            &new_config,
            &engine_state.voxel_assets,
            self.world_save.is_some(),
        );
        let loaded_regions = self
            .world_save
            .as_mut()
            .map(WorldSaveController::loaded_regions_for_reload)
            .unwrap_or_default();
        engine_state
            .voxel_engine
            .restore_from_reload(preserved_edits, loaded_regions);
        #[cfg(debug_assertions)]
        if let Some(debug_api) = self.debug_api.as_ref() {
            debug_api.replace_world_port(engine_state.voxel_engine.debug_port());
        }
        self.config = new_config;
        self.active_streaming_signature = new_signature;
        self.last_snapshot = WorldSnapshotMeta::default();
        let camera_chunk = chunk_coordinate_from_world(self.ecs.render_pose().position.to_array());
        engine_state
            .voxel_engine
            .request_frame(self.total_frames, camera_chunk);
        info!(
            "Streaming reconfigurado em runtime: {}",
            self.config.summary()
        );
    }

    pub fn render_frame(&mut self, delta_seconds: f32) {
        let frame_zone = vox_tracy::zone_span("frame");

        if self.pending_streaming_reconfig {
            self.reconfigure_streaming_runtime();
        }

        let Some(engine_state) = self.engine_state.as_mut() else {
            return;
        };

        let window = &engine_state.window;
        let gpu = &engine_state.gpu;
        let swapchain = &engine_state.swapchain;
        let voxel_gpu = &mut engine_state.voxel_gpu;
        let voxel_hiz = &mut engine_state.voxel_hiz;
        let entity_light = &mut engine_state.voxel_entity_light;
        let voxel_rt = &mut engine_state.voxel_rt;
        let telemetry = &mut engine_state.telemetry;
        let voxel_engine = &mut engine_state.voxel_engine;
        let ui_system = &mut engine_state.ui_system;
        let voxel_assets = &engine_state.voxel_assets;
        let gpu_crash_dump = &engine_state.gpu_crash_dump;

        let render_targets = &mut engine_state.render_targets;
        let transient_pool = &mut engine_state.transient_pool;

        voxel_engine.pump_physics_chunk_requests();
        voxel_engine.multiblock_gameplay_update();
        if self.cli.validate_surface_readback
            && !self.surface_readback_validated
            && self.total_frames >= 30
            && let Ok(report) = voxel_engine.validate_surface_readback()
        {
            info!(
                "BLK-04 surface_readback_validate OK: coord={:?} solid={} air={}",
                report.coord, report.solid_voxels, report.air_voxels
            );
            self.surface_readback_validated = true;
        }
        self.ecs
            .step_and_update(delta_seconds, voxel_engine, voxel_assets);
        #[cfg(debug_assertions)]
        if let Some(debug_api) = self.debug_api.as_ref() {
            debug_api.service_main(&mut MainView {
                ecs: &mut self.ecs,
                config: &self.config,
                snapshot: self.last_snapshot,
                engine_version: crate::ENGINE_VERSION,
                uptime: self.start_instant.elapsed(),
                frame: self.total_frames,
                gpu_milliseconds: telemetry.last_frame_total_ms(),
            });
        }

        let pose = self.ecs.render_pose();
        let camera_position = pose.position.to_array();
        let camera_chunk = self.camera_chunk_tracker.follow(camera_position);
        voxel_engine.request_frame(self.total_frames, camera_chunk);

        let frame = &gpu.frames[self.frame_index];
        let fence_wait_start = Instant::now();
        unsafe {
            if let Err(err) = gpu
                .device
                .wait_for_fences(&[frame.in_flight_fence], true, u64::MAX)
            {
                if err == vk::Result::ERROR_DEVICE_LOST {
                    gpu_crash_dump.write_device_lost_report(
                        gpu,
                        &self.telemetry_dir,
                        self.total_frames,
                        camera_position,
                        "wait_for_fences",
                    );
                }
                error!("Erro em wait_for_fences: {}", err);
                return;
            }
        }
        let mut waiting = fence_wait_start.elapsed();
        telemetry.collect_graphics(gpu, self.frame_index);
        #[cfg(debug_assertions)]
        if let Some(vram_capture) = engine_state.vram_capture.as_mut() {
            vram_capture.collect(gpu, self.frame_index);
        }
        let (generate_us, pack_us) = voxel_engine.last_compute_times_us();
        telemetry.set_compute_times_us(generate_us, pack_us);
        telemetry.service(
            gpu,
            self.total_frames,
            self.last_snapshot.empty_chunks_active,
            self.last_snapshot.slots_saved_total,
        );

        let acquire_start = Instant::now();
        let acquire = unsafe {
            gpu.swapchain_loader.acquire_next_image(
                swapchain.handle,
                100_000_000,
                frame.image_available_semaphore,
                vk::Fence::null(),
            )
        };
        waiting += acquire_start.elapsed();
        let image_index = match acquire {
            Ok((index, _)) => index,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                let current_size = window.inner_size();
                self.recreate_swapchain_for_size(current_size);
                return;
            }
            Err(err) => {
                error!("Erro em acquire_next_image: {}", err);
                return;
            }
        };

        self.ecs
            .update_gameplay_target(voxel_engine, voxel_gpu, self.frame_index as u32);

        let next_graphics_signal = self.total_frames + 1;
        let edit_impact = voxel_engine.edit_ring_write(
            self.frame_index as u32,
            next_graphics_signal,
            voxel_gpu.edit_jobs.mapped_ptr as *mut EditChunkJob,
            voxel_gpu.voxel_edits.mapped_ptr as *mut u32,
        );
        let edit_job_count = edit_impact.job_count;
        if edit_job_count > 0 {
            if self.config.render_features.gi_surface_cache_active() {
                let max_gi_distance = (self
                    .config
                    .render_features
                    .effective_path_tracing_radius(&self.config)
                    * (CHUNK_SIZE as u32)) as f32;
                for (center, radius) in &edit_impact.dirty_spheres {
                    let dx = center[0] - camera_position[0];
                    let dy = center[1] - camera_position[1];
                    let dz = center[2] - camera_position[2];
                    let limit = max_gi_distance + *radius;
                    if dx * dx + dy * dy + dz * dz <= limit * limit {
                        engine_state
                            .voxel_surface_cache
                            .push_dirty_sphere(*center, *radius, 2, 128);
                    }
                }
            }
            let near_major_edit = edit_impact.major_edit_centers.iter().any(|center| {
                let dx = center[0] - camera_position[0];
                let dy = center[1] - camera_position[1];
                let dz = center[2] - camera_position[2];
                dx * dx + dy * dy + dz * dz <= 48.0 * 48.0
            });
            if near_major_edit {
                voxel_rt.invalidate_history();
                entity_light.invalidate();
            }
        }

        let snapshot = voxel_engine.consume_snapshot(
            self.total_frames,
            self.frame_index as u32,
            camera_chunk,
            voxel_gpu.visible_chunks.mapped_ptr as *mut VisibleChunk,
            self.config.visible_capacity,
            voxel_gpu.coarse_visible_chunks.mapped_ptr as *mut VisibleCoarseChunk,
            self.config.coarse_visible_capacity,
        );
        self.last_snapshot = snapshot;
        self.peak_loaded_chunks = self.peak_loaded_chunks.max(snapshot.loaded_count);
        self.peak_visible_chunks = self.peak_visible_chunks.max(snapshot.visible_count);
        self.peak_coarse_visible_chunks = self
            .peak_coarse_visible_chunks
            .max(snapshot.coarse_visible_count);

        let selected_block = self.ecs.selected_block();
        let selected_block_name = voxel_assets
            .block_names
            .get(selected_block as usize)
            .map(String::as_str);
        let selected_mob_species = self.ecs.selected_mob_species();
        let selected_mob_name = self
            .ecs
            .mob_species_catalog()
            .get(selected_mob_species)
            .map(|spec| display_item_name(&spec.name));
        let mut selector_blocks: Vec<SelectorBlockEntry<'_>> = Vec::new();
        let mut selector_mobs: Vec<SelectorMobEntry<'_>> = Vec::new();
        if self.ui_hud.selector_open() {
            for (block_index, block_name) in voxel_assets.block_names.iter().enumerate().skip(1) {
                if block_name.is_empty() {
                    continue;
                }
                let icon_layer = voxel_assets
                    .registry
                    .get(block_index)
                    .map(|definition| definition.albedo_faces[4])
                    .unwrap_or(0);
                selector_blocks.push(SelectorBlockEntry {
                    block_id: block_index as u32,
                    full_name: block_name,
                    display_name: display_item_name(block_name),
                    icon_texture_id: icon_array_texture_id(icon_layer),
                });
            }
            for spec in self.ecs.mob_species_catalog().species() {
                selector_mobs.push(SelectorMobEntry {
                    species_id: spec.id,
                    full_name: &spec.name,
                    display_name: display_item_name(&spec.name),
                });
            }
        }
        self.ui_hud
            .set_world_save_status(self.world_save.as_ref().map(WorldSaveController::status));
        let day_fraction = self.ecs.current_sky_state().day_fraction;
        let ui_blocking_input =
            self.ui_hud.ui_blocking_input() || ui_system.runtime_blocks_input();
        let target_block_id = self
            .ecs
            .targeted_voxel()
            .map(|(_, block_id)| block_id)
            .unwrap_or(0);
        let target_entity_bits = self.ecs.targeted_voxel_entity_bits();
        let ui_snapshot = UiFrameSnapshot {
            loaded_chunks: snapshot.loaded_count,
            visible_chunks: snapshot.visible_count + snapshot.coarse_visible_count,
            gpu_milliseconds: telemetry.last_frame_total_ms(),
            average_frame_delta_seconds: self.ui_hud.average_frame_delta_seconds(),
            ui_overflowed: ui_system.overflowed(),
            heavy_queue_overflowed: false,
            blocking_input: ui_blocking_input,
            metrics_visible: self.ui_hud.metrics_visible(),
            selector_open: self.ui_hud.selector_open(),
            menu_open: self.ui_hud.mode_active(),
            target_block_id,
            target_entity_bits,
            selected_block,
            selected_block_name,
            selected_mob_species,
            selected_mob_name,
            hotbar_slots: self.ecs.hotbar_slots(),
            active_hotbar_slot: self.ecs.active_hotbar_slot(),
            hotbar_drop_slot: self.last_hotbar_drop_slot,
        };
        let active_paths = ui_system.active_data_paths().clone();
        let context_entities = ui_system.context_entities();
        sync_ui_data_store(
            ui_system.data_store_mut(),
            &active_paths,
            &self.ecs,
            voxel_assets,
            &ui_snapshot,
            &context_entities,
        );
        ui_system.update_runtime(
            [swapchain.extent.width, swapchain.extent.height],
            window.scale_factor() as f32,
            delta_seconds as f32,
        );
        let mut menu_actions = UiMenuActions::default();
        let mut selector_actions = UiSelectorActions::default();
        let allocator_guard = gpu.allocator.lock();
        if let Some(allocator) = allocator_guard.as_ref() {
            let ui_hud = &mut self.ui_hud;
            let config = &mut self.config;
            if let Err(err) =
                ui_system.begin_and_build(window, allocator, self.cursor_captured, |ctx| {
                    menu_actions = ui_hud.build_menu_window(ctx, config, day_fraction);
                    selector_actions = ui_hud.build_selector_modal(
                        ctx,
                        &selector_blocks,
                        &selector_mobs,
                        selected_block,
                        selected_mob_species,
                    );
                })
            {
                warn!("Falha ao construir UI do quadro: {}", err);
            }
        }
        drop(allocator_guard);

        if let Some(pointer) = selector_actions.dragging_pointer {
            self.last_hotbar_drop_slot = hotbar_slot_index_at_point(ui_system, pointer)
                .map(|slot_index| slot_index as i32)
                .unwrap_or(-1);
        } else {
            self.last_hotbar_drop_slot = -1;
        }
        if let Some((block_id, pointer)) = selector_actions.dropped_block
            && let Some(slot_index) = hotbar_slot_index_at_point(ui_system, pointer)
        {
            self.ecs.set_hotbar_slot(slot_index, block_id);
        }
        if let Some(pointer) = selector_actions.clicked_outside_point
            && let Some(slot_index) = hotbar_slot_index_at_point(ui_system, pointer)
        {
            self.ecs.select_hotbar_slot(slot_index);
        }
        if let Some(pointer) = selector_actions.right_clicked_outside_point
            && let Some(slot_index) = hotbar_slot_index_at_point(ui_system, pointer)
        {
            self.ecs.set_hotbar_slot(slot_index, 0);
        }

        let ui_actions = ui_system.take_actions();
        let bridge_outcome = dispatch_ui_actions(&ui_actions, &mut self.ecs);
        if let Some(block_id) = bridge_outcome.select_block {
            self.ecs.set_selected_block(block_id);
        }
        if let Some(species_id) = bridge_outcome.select_mob_species {
            self.ecs.set_selected_mob_species(species_id);
        }
        if let Some(slot_index) = bridge_outcome.select_hotbar_slot {
            self.ecs.select_hotbar_slot(slot_index);
        }
        if let Some(fraction) = bridge_outcome.set_time_of_day {
            self.ecs.set_time_of_day(fraction);
        }
        if bridge_outcome.world_save_requested
            && let Some(world_save) = self.world_save.as_mut()
        {
            world_save.request_save();
        }
        if bridge_outcome.resume_requested {
            self.ui_hud.set_mode_active(false);
        }
        if bridge_outcome.exit_requested {
            self.exit_requested = true;
        }

        if let Some(block_id) = selector_actions.selected_block {
            self.ecs.set_selected_block(block_id);
        }
        if let Some(species_id) = selector_actions.selected_mob_species {
            self.ecs.set_selected_mob_species(species_id);
        }

        if menu_actions.save_requested {
            match self.config.save_render_features(&self.config_path) {
                Ok(()) => {
                    self.ui_hud.set_save_status("Salvo em vox.ini".to_owned());
                    info!(
                        "Configuracoes graficas salvas em {}",
                        self.config_path.display()
                    );
                }
                Err(err) => {
                    self.ui_hud.set_save_status(format!("Erro: {err}"));
                    error!("Falha ao salvar {}: {}", self.config_path.display(), err);
                }
            }
        }
        if let Some(day_fraction) = menu_actions.day_fraction {
            self.ecs.set_time_of_day(day_fraction);
        }
        if menu_actions.world_save_requested
            && let Some(world_save) = self.world_save.as_mut()
        {
            world_save.request_save();
        }
        if menu_actions.resume_requested {
            self.ui_hud.set_mode_active(false);
            if self.cli.replay_path.is_none() {
                self.cursor_capture_desired = true;
                self.pending_mouse_delta = (0.0, 0.0);
                (self.cursor_captured, self.cursor_grab_locked) =
                    events::apply_cursor_capture_pub(window, self.window_focused);
            }
        }
        if menu_actions.exit_requested {
            self.exit_requested = true;
        }

        if self.config.has_pending_streaming_reconfig() {
            self.pending_streaming_reconfig = true;
        }

        if swapchain.render_extent(self.config.render_scale_percent) != render_targets.extent {
            if let Err(err) = gpu.wait_idle() {
                warn!("Falha em gpu.wait_idle() ao redimensionar: {}", err);
            }
            {
                let allocator_guard = gpu.allocator.lock();
                if let Some(allocator) = allocator_guard.as_ref() {
                    transient_pool.destroy_vulkan(&gpu.device, allocator);
                }
            }
            recreate_render_resources(
                gpu,
                resolve_render_extent(swapchain, self.config.render_scale_percent),
                render_targets,
                voxel_hiz,
                entity_light,
                voxel_rt,
            );
        }
        let render_extent = render_targets.extent;

        let new_signature = self.config.render_features.topology_signature();
        if new_signature != self.active_feature_signature {
            if let Err(err) = gpu.wait_idle() {
                warn!("Falha em gpu.wait_idle() ao trocar features: {}", err);
            }
            {
                let allocator_guard = gpu.allocator.lock();
                if let Some(allocator) = allocator_guard.as_ref() {
                    transient_pool.destroy_vulkan(&gpu.device, allocator);
                }
            }
            if let Err(err) = entity_light.ensure_buffers(
                gpu,
                &self.config,
                gpu.frames[0].command_buffer,
                render_extent,
            ) {
                error!("Falha ao ajustar buffers de luz: {}", err);
            }
            if let Err(err) = voxel_rt.ensure_gi_buffers(
                gpu,
                gpu.frames[0].command_buffer,
                render_extent,
                self.config.render_features.gi_wavefront_restir_active(),
            ) {
                error!("Falha ao ajustar buffers de GI: {}", err);
            }
            if let Err(err) = engine_state.voxel_surface_cache.ensure_buffers(
                gpu,
                gpu.frames[0].command_buffer,
                self.config.frames_in_flight,
                self.config.render_features.gi_surface_cache_active(),
            ) {
                error!("Falha ao ajustar surface cache: {}", err);
            }
            if let Err(err) = engine_state.voxel_sky_exposure.ensure_volume(
                gpu,
                gpu.frames[0].command_buffer,
                self.config.render_features.sky_exposure_active(),
            ) {
                error!("Falha ao ajustar sky exposure: {}", err);
            }
            if let Err(err) = engine_state.atmosphere.ensure_features(gpu, &self.config) {
                error!("Falha ao ajustar nuvens e particulas: {}", err);
            }
            voxel_rt.invalidate_history();
            entity_light.invalidate();
            self.config.lighting_direct_restir = self.config.render_features.direct_restir_active();
            self.active_feature_signature = new_signature;
        }

        unsafe {
            if let Err(err) = gpu.device.reset_fences(&[frame.in_flight_fence]) {
                error!("Erro em reset_fences: {}", err);
                return;
            }
            if let Err(err) = gpu
                .device
                .reset_command_buffer(frame.command_buffer, vk::CommandBufferResetFlags::empty())
            {
                error!("Erro em reset_command_buffer: {}", err);
                return;
            }
            let begin_info = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            if let Err(err) = gpu
                .device
                .begin_command_buffer(frame.command_buffer, &begin_info)
            {
                error!("Erro em begin_command_buffer: {}", err);
                return;
            }
        }

        telemetry.reset_pool(&gpu.device, frame.command_buffer, self.frame_index);
        telemetry.timestamp_begin(
            &gpu.device,
            frame.command_buffer,
            self.frame_index,
            0,
            1,
            "FrameTotal",
        );

        let extent = swapchain.extent;
        let ui_render_info = UiRenderInfo {
            frame_index: self.frame_index,
            extent,
            target_srgb: swapchain.format == vk::Format::B8G8R8A8_SRGB
                || swapchain.format == vk::Format::R8G8B8A8_SRGB,
        };
        let ui_ptr = ui_system as *const UiSystem as usize;
        let gpu_ptr = gpu.as_ref() as *const GpuContext as usize;
        let telemetry_ptr = telemetry as *mut Telemetry as usize;

        let current_frame_index = self.frame_index;

        let mut on_pass_begin =
            move |cmd: vk::CommandBuffer, pass: &vox_framegraph::RenderPassNode| -> u64 {
                let gpu_ref = unsafe { &*(gpu_ptr as *const GpuContext) };
                let tel = unsafe { &mut *(telemetry_ptr as *mut Telemetry) };
                let marker = match pass.telemetry_tag {
                    TELEMETRY_TAG_APPLY_EDITS => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            2,
                            3,
                            "ApplyEdits",
                        );
                        BREADCRUMB_APPLY_EDITS
                    }
                    TELEMETRY_TAG_BUILD_WORK_QUEUE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            4,
                            5,
                            "BuildWorkQueue",
                        );
                        BREADCRUMB_BUILD_WORK_QUEUE
                    }
                    TELEMETRY_TAG_FINALIZE_WORK_QUEUE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            6,
                            7,
                            "FinalizeWorkQueue",
                        );
                        BREADCRUMB_FINALIZE_WORK_QUEUE
                    }
                    TELEMETRY_TAG_DRAW_MESH_P1 => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            8,
                            9,
                            "DrawMeshP1",
                        );
                        BREADCRUMB_MESH_DRAW
                    }
                    TELEMETRY_TAG_LOD_WQ_BEGIN => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            10,
                            11,
                            "LodWorkQueue",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_HEAVY_WQ_BEGIN => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            12,
                            13,
                            "HeavyWorkQueue",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_HIZ_BUILD_P1 => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            14,
                            15,
                            "HiZBuildP1",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_DRAW_MESH_P2 => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            16,
                            17,
                            "DrawMeshP2",
                        );
                        BREADCRUMB_MESH_DRAW
                    }
                    TELEMETRY_TAG_HIZ_BUILD_P2 => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            20,
                            21,
                            "HiZBuildP2",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_ENTITY_LIGHT_CLEAR => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            22,
                            23,
                            "EntityLightClear",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_LIGHT_COLLECT_EMITTERS => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            24,
                            25,
                            "LightCollectEmitters",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_LIGHT_GRID_COUNT => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            26,
                            27,
                            "LightGridCount",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_LIGHT_GRID_ALLOCATE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            28,
                            29,
                            "LightGridAllocate",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_LIGHT_GRID_SCATTER => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            30,
                            31,
                            "LightGridScatter",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_DIRECT_INITIAL_TEMPORAL => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            32,
                            33,
                            "DirectInitialTemporal",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_DIRECT_SPATIAL => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            34,
                            35,
                            "DirectSpatial",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_DIRECT_ATROUS_BEGIN => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            36,
                            37,
                            "DirectAtrous",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_WF_RAYGEN => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            38,
                            39,
                            "WfRayGen",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_WF_INTERSECT => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            40,
                            41,
                            "WfIntersect",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_WF_HIT_SHADE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            48,
                            49,
                            "WfHitShade",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_WF_SHADOW_TRAVERSE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            50,
                            51,
                            "WfShadowTraverse",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_GI_RESTIR_TEMPORAL => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            52,
                            53,
                            "GiRestirTemporal",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_GI_RESTIR_SPATIAL => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            54,
                            55,
                            "GiRestirSpatial",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_RT_DENOISE_BEGIN => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            42,
                            43,
                            "RtDenoise",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SC_MARK => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            56,
                            57,
                            "ScMarkVisible",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SC_SCHEDULE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            58,
                            59,
                            "ScBuildSchedule",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SC_RAYGEN => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            60,
                            61,
                            "ScWfRayGen",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SC_INTERSECT => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            62,
                            63,
                            "ScWfIntersect",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SC_HIT_SHADE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            64,
                            65,
                            "ScWfHitShade",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SC_SHADOW => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            66,
                            67,
                            "ScWfShadow",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SC_INTEGRATE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            68,
                            69,
                            "ScLuxelIntegrate",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SC_DENOISE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            70,
                            71,
                            "ScDenoiseCoplanar",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_FLUID_BUILD_WQ => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            72,
                            73,
                            "FluidBuildWq",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_DRAW_TRANSLUCENT => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            74,
                            75,
                            "DrawTranslucent",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_DRAW_FLUID => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            76,
                            77,
                            "DrawFluid",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_COMPOSITE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            44,
                            45,
                            "Composite",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SKY_EXPOSURE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            80,
                            81,
                            "SkyExposure",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_UPSCALE_SCENE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            78,
                            79,
                            "UpscaleScene",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SUBVOXEL_CULL => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            82,
                            83,
                            "SubvoxelCull",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SUBVOXEL_DRAW_OPAQUE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            84,
                            85,
                            "SubvoxelDrawOpaque",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SUBVOXEL_DRAW_TRANSLUCENT => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            86,
                            87,
                            "SubvoxelDrawTranslucent",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_SUBVOXEL_HASH_BUILD => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            88,
                            89,
                            "SubvoxelHashBuild",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_GI_SPATIAL_VISIBILITY => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            90,
                            91,
                            "GiSpatialVisibility",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_CLOUD_LAYER => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            92,
                            93,
                            "CloudLayer",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_PARTICLES_UPDATE => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            94,
                            95,
                            "ParticlesUpdate",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_DRAW_PARTICLES => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            96,
                            97,
                            "DrawParticles",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    TELEMETRY_TAG_UI_PASS => {
                        tel.timestamp_begin(
                            &gpu_ref.device,
                            cmd,
                            current_frame_index,
                            46,
                            47,
                            "UiPass",
                        );
                        BREADCRUMB_FRAME_GRAPH_PASS
                    }
                    _ => BREADCRUMB_FRAME_GRAPH_PASS,
                };

                gpu_crash_dump.set_checkpoint(gpu_ref, cmd, marker);

                0
            };
        let mut on_pass_end =
            move |cmd: vk::CommandBuffer, pass: &vox_framegraph::RenderPassNode, _token: u64| {
                let gpu_ref = unsafe { &*(gpu_ptr as *const GpuContext) };
                let tel = unsafe { &mut *(telemetry_ptr as *mut Telemetry) };
                match pass.telemetry_tag {
                    TELEMETRY_TAG_APPLY_EDITS => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 3)
                    }
                    TELEMETRY_TAG_BUILD_WORK_QUEUE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 5)
                    }
                    TELEMETRY_TAG_FINALIZE_WORK_QUEUE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 7)
                    }
                    TELEMETRY_TAG_DRAW_MESH_P1 => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 9)
                    }
                    TELEMETRY_TAG_LOD_WQ_END => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 11)
                    }
                    TELEMETRY_TAG_HEAVY_WQ_END => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 13)
                    }
                    TELEMETRY_TAG_HIZ_BUILD_P1 => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 15)
                    }
                    TELEMETRY_TAG_DRAW_MESH_P2 => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 17)
                    }
                    TELEMETRY_TAG_HIZ_BUILD_P2 => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 21)
                    }
                    TELEMETRY_TAG_ENTITY_LIGHT_CLEAR => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 23)
                    }
                    TELEMETRY_TAG_LIGHT_COLLECT_EMITTERS => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 25)
                    }
                    TELEMETRY_TAG_LIGHT_GRID_COUNT => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 27)
                    }
                    TELEMETRY_TAG_LIGHT_GRID_ALLOCATE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 29)
                    }
                    TELEMETRY_TAG_LIGHT_GRID_SCATTER => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 31)
                    }
                    TELEMETRY_TAG_DIRECT_INITIAL_TEMPORAL => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 33)
                    }
                    TELEMETRY_TAG_DIRECT_SPATIAL => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 35)
                    }
                    TELEMETRY_TAG_DIRECT_ATROUS_END => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 37)
                    }
                    TELEMETRY_TAG_WF_RAYGEN => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 39)
                    }
                    TELEMETRY_TAG_WF_INTERSECT => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 41)
                    }
                    TELEMETRY_TAG_WF_HIT_SHADE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 49)
                    }
                    TELEMETRY_TAG_WF_SHADOW_TRAVERSE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 51)
                    }
                    TELEMETRY_TAG_GI_RESTIR_TEMPORAL => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 53)
                    }
                    TELEMETRY_TAG_GI_RESTIR_SPATIAL => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 55)
                    }
                    TELEMETRY_TAG_RT_DENOISE_END => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 43)
                    }
                    TELEMETRY_TAG_SC_MARK => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 57)
                    }
                    TELEMETRY_TAG_SC_SCHEDULE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 59)
                    }
                    TELEMETRY_TAG_SC_RAYGEN => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 61)
                    }
                    TELEMETRY_TAG_SC_INTERSECT => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 63)
                    }
                    TELEMETRY_TAG_SC_HIT_SHADE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 65)
                    }
                    TELEMETRY_TAG_SC_SHADOW => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 67)
                    }
                    TELEMETRY_TAG_SC_INTEGRATE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 69)
                    }
                    TELEMETRY_TAG_SC_DENOISE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 71)
                    }
                    TELEMETRY_TAG_FLUID_BUILD_WQ => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 73)
                    }
                    TELEMETRY_TAG_DRAW_TRANSLUCENT => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 75)
                    }
                    TELEMETRY_TAG_DRAW_FLUID => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 77)
                    }
                    TELEMETRY_TAG_COMPOSITE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 45)
                    }
                    TELEMETRY_TAG_SKY_EXPOSURE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 81)
                    }
                    TELEMETRY_TAG_UPSCALE_SCENE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 79)
                    }
                    TELEMETRY_TAG_SUBVOXEL_CULL => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 83)
                    }
                    TELEMETRY_TAG_SUBVOXEL_DRAW_OPAQUE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 85)
                    }
                    TELEMETRY_TAG_SUBVOXEL_DRAW_TRANSLUCENT => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 87)
                    }
                    TELEMETRY_TAG_SUBVOXEL_HASH_BUILD => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 89)
                    }
                    TELEMETRY_TAG_GI_SPATIAL_VISIBILITY => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 91)
                    }
                    TELEMETRY_TAG_CLOUD_LAYER => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 93)
                    }
                    TELEMETRY_TAG_PARTICLES_UPDATE => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 95)
                    }
                    TELEMETRY_TAG_DRAW_PARTICLES => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 97)
                    }
                    TELEMETRY_TAG_UI_PASS => {
                        tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 47)
                    }
                    _ => {}
                }
            };
        let mut hooks = ExecutorHooks {
            on_pass_begin: Some(&mut on_pass_begin),
            on_pass_end: Some(&mut on_pass_end),
        };

        let current_time_seconds = self.start_instant.elapsed().as_secs_f32();
        let mut dynamic_voxel_lights = Vec::new();
        let max_dynamic_voxel_lights = vox_engine::voxel_types::MAX_DYNAMIC_ENTITY_LIGHTS
            .saturating_sub(usize::from(self.torch_enabled));
        self.ecs.collect_dynamic_voxel_lights(
            camera_position,
            voxel_assets,
            current_time_seconds,
            max_dynamic_voxel_lights,
            &mut dynamic_voxel_lights,
        );

        if let Some(fluid_gpu) = voxel_gpu.fluid_gpu.as_mut() {
            let completed_graphics_value = unsafe {
                gpu.device
                    .get_semaphore_counter_value(gpu.graphics_timeline)
                    .unwrap_or(0)
            };
            let next_graphics_value = self.total_frames.saturating_add(1);
            let fluid_bridge = voxel_engine.fluid_bridge();
            fluid_gpu.sync_dirty_pages_and_descriptors(
                gpu,
                frame.command_buffer,
                self.frame_index as u32,
                completed_graphics_value,
                next_graphics_value,
                chunk_coordinate_from_world(camera_position.into()),
                &fluid_bridge,
            );
        }
        {
            let completed_graphics_value = unsafe {
                gpu.device
                    .get_semaphore_counter_value(gpu.graphics_timeline)
                    .unwrap_or(0)
            };
            let next_graphics_value = self.total_frames.saturating_add(1);
            self.ecs.sync_subvoxel_gpu(
                gpu,
                frame.command_buffer,
                self.frame_index as u32,
                completed_graphics_value,
                next_graphics_value,
                &voxel_gpu.subvoxel_gpu,
                self.config.subvoxel_render_radius,
            );
        }

        let atmosphere = engine_state.atmosphere.prepare_frame(AtmosphereInput {
            gpu,
            config: &self.config,
            assets: voxel_assets,
            voxel_engine,
            ecs: &mut self.ecs,
            command_buffer: frame.command_buffer,
            frame_slot: self.frame_index as u32,
            camera_position,
            delta_seconds,
            current_time_seconds,
        });

        let mut world_input = WorldFrameInput {
            gpu,
            voxel_gpu,
            voxel_hiz,
            entity_light,
            voxel_rt,
            surface_cache: &mut engine_state.voxel_surface_cache,
            sky_exposure: &mut engine_state.voxel_sky_exposure,
            render_targets,
            transient_pool,
            frame_graph: &mut engine_state.frame_graph,
            config: &self.config,
            command_buffer: frame.command_buffer,
            frame_index: self.frame_index as u32,
            swapchain_image: swapchain.images[image_index as usize],
            swapchain_view: swapchain.image_views[image_index as usize],
            swapchain_format: swapchain.format,
            swapchain_extent: extent,
            render_extent,
            camera_position,
            view_projection: pose.view_projection,
            snapshot,
            edit_job_count,
            debug_light_mode: self.debug_light_mode,
            torch_enabled: self.torch_enabled,
            tick: self.total_frames,
            current_time_seconds,
            dynamic_voxel_lights: &dynamic_voxel_lights,
            mob_proxies: self.ecs.mob_render_proxies(),
            mob_poses: self.ecs.mob_render_poses(),
            mob_render_instances: self.ecs.mob_render_instances(),
            mob_shadow_discs: self.ecs.mob_shadow_discs(),
            subvoxel_instances: self.ecs.subvoxel_render_instances(),
            camera_fluid_state: self.ecs.sample_camera_fluid_state(
                current_time_seconds,
                engine_state.voxel_assets.biomes.globals.sea_level,
            ),
            atmosphere,
            sky_state: self.ecs.current_sky_state(),
        };

        ui_system.record_uploads(frame.command_buffer, self.frame_index);
        let recorded =
            record_world_and_ui_frame(&mut world_input, &mut hooks, move |_device, cmd| {
                let ui_ref = unsafe { &*(ui_ptr as *const UiSystem) };
                ui_ref.record_draw(cmd, ui_render_info);
            });
        if !recorded {
            return;
        }
        telemetry.timestamp_end(&gpu.device, frame.command_buffer, self.frame_index, 1);
        #[cfg(debug_assertions)]
        if let Some(vram_capture) = engine_state.vram_capture.as_mut() {
            vram_capture.record(gpu, frame.command_buffer, self.frame_index);
        }

        unsafe {
            if let Err(err) = gpu.device.end_command_buffer(frame.command_buffer) {
                error!("Erro em end_command_buffer: {}", err);
                return;
            }
        }

        let render_finished_semaphore = swapchain.render_finished_semaphores[image_index as usize];
        let mut wait_semaphores = Vec::with_capacity(3);
        wait_semaphores.push(
            vk::SemaphoreSubmitInfo::default()
                .semaphore(frame.image_available_semaphore)
                .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT),
        );
        if snapshot.compute_value > 0 {
            wait_semaphores.push(
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(gpu.compute_timeline)
                    .value(snapshot.compute_value)
                    .stage_mask(
                        vk::PipelineStageFlags2::COMPUTE_SHADER
                            | vk::PipelineStageFlags2::MESH_SHADER_EXT
                            | vk::PipelineStageFlags2::FRAGMENT_SHADER,
                    ),
            );
        }
        if snapshot.coarse_compute_value > 0 {
            wait_semaphores.push(
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(gpu.coarse_timeline)
                    .value(snapshot.coarse_compute_value)
                    .stage_mask(
                        vk::PipelineStageFlags2::COMPUTE_SHADER
                            | vk::PipelineStageFlags2::MESH_SHADER_EXT
                            | vk::PipelineStageFlags2::FRAGMENT_SHADER,
                    ),
            );
        }

        let signal_semaphores = [
            vk::SemaphoreSubmitInfo::default()
                .semaphore(render_finished_semaphore)
                .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT),
            vk::SemaphoreSubmitInfo::default()
                .semaphore(gpu.graphics_timeline)
                .value(next_graphics_signal)
                .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
        ];
        let command_infos =
            [vk::CommandBufferSubmitInfo::default().command_buffer(frame.command_buffer)];
        let submit_info = [vk::SubmitInfo2::default()
            .wait_semaphore_infos(&wait_semaphores)
            .command_buffer_infos(&command_infos)
            .signal_semaphore_infos(&signal_semaphores)];

        if let Err(err) =
            gpu.queues
                .submit_graphics(&gpu.device, &submit_info, frame.in_flight_fence)
        {
            if err == vk::Result::ERROR_DEVICE_LOST {
                gpu_crash_dump.write_device_lost_report(
                    gpu,
                    &self.telemetry_dir,
                    self.total_frames,
                    camera_position,
                    "submit_graphics",
                );
            }
            error!("Erro em queue_submit2: {}", err);
            return;
        }
        telemetry.mark_graphics_submitted(self.frame_index);

        let present_semaphores = [render_finished_semaphore];
        let swapchains = [swapchain.handle];
        let image_indices = [image_index];
        let present_info = vk::PresentInfoKHR::default()
            .wait_semaphores(&present_semaphores)
            .swapchains(&swapchains)
            .image_indices(&image_indices);
        let present_start = Instant::now();
        let queue_guard = gpu.queues.graphics.queue.lock();
        let present_result = unsafe {
            gpu.swapchain_loader
                .queue_present(*queue_guard, &present_info)
        };
        drop(queue_guard);
        waiting += present_start.elapsed();
        let mut swapchain_needs_recreate = false;
        if let Err(err) = present_result {
            if err == vk::Result::ERROR_OUT_OF_DATE_KHR {
                swapchain_needs_recreate = true;
            } else if err != vk::Result::SUBOPTIMAL_KHR {
                error!("Erro em queue_present: {}", err);
            }
        }

        if let Some(performance) = self.performance.as_mut() {
            let playing = self.window_focused
                && !self.ui_hud.ui_blocking_input()
                && self.debug_light_mode == 0
                && voxel_rt.gi_debug_view == 0;
            let graphics_milliseconds = telemetry
                .last_frame_total_ms()
                .filter(|milliseconds| playing && *milliseconds > 0.0);
            match graphics_milliseconds {
                Some(graphics_milliseconds) => performance.observe(
                    &self.config,
                    FrameSample {
                        interval: Duration::from_secs_f32(delta_seconds.max(0.0)),
                        width: extent.width,
                        height: extent.height,
                        graphics_milliseconds: graphics_milliseconds as f32,
                        processor_milliseconds: self
                            .last_frame_instant
                            .elapsed()
                            .saturating_sub(waiting)
                            .as_secs_f32()
                            * 1000.0,
                    },
                ),
                None => performance.interrupt(),
            }
        }

        let current_window_size = window.inner_size();
        self.frame_index = (self.frame_index + 1) % gpu.frames.len();
        self.total_frames += 1;

        if swapchain_needs_recreate {
            self.recreate_swapchain_for_size(current_window_size);
        }

        drop(frame_zone);
        vox_tracy::frame_mark();
    }
}

fn hotbar_slot_index_at_point(ui_system: &UiSystem, logical_point: [f32; 2]) -> Option<usize> {
    let prefix = "core:hud/hotbar_slot_";
    let node_id = ui_system.node_id_at_point(logical_point, prefix)?;
    let suffix = node_id.strip_prefix(prefix)?;
    let slot_index = suffix.parse::<usize>().ok()?;
    if slot_index < vox_engine::gameplay::HOTBAR_SLOT_COUNT {
        Some(slot_index)
    } else {
        None
    }
}
