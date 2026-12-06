use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use ash::vk;
use glam::Vec3;
use tracing::{error, info, warn};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{CursorGrabMode, Window, WindowId};

use vox_engine::cli::CliOptions;
use vox_engine::config::Config;
use vox_engine::debug_paths::DebugPaths;
use vox_engine::ecs::EcsWorld;
use vox_engine::events::{
    EventBus, EventPayload, EventType, KeyPayload, MouseButtonPayload, MouseMovePayload,
    winit_key_to_glfw, winit_mouse_button_to_glfw,
};
use vox_engine::gpu_crash_dump::{
    BREADCRUMB_APPLY_EDITS, BREADCRUMB_BUILD_WORK_QUEUE, BREADCRUMB_FINALIZE_WORK_QUEUE,
    BREADCRUMB_FRAME_GRAPH_PASS, BREADCRUMB_MESH_DRAW, GpuCrashDump,
};
use vox_engine::logging::{LogGuard, init_logging};
use vox_engine::player::PLAYER_EYE_HEIGHT;
use vox_engine::render_graph_bridge::{
    RenderTargets, TELEMETRY_TAG_APPLY_EDITS, TELEMETRY_TAG_BUILD_WORK_QUEUE,
    TELEMETRY_TAG_COMPOSITE, TELEMETRY_TAG_DIRECT_LIGHT_BEGIN, TELEMETRY_TAG_DIRECT_LIGHT_END,
    TELEMETRY_TAG_FINALIZE_WORK_QUEUE, TELEMETRY_TAG_HEAVY_WQ_BEGIN, TELEMETRY_TAG_HEAVY_WQ_END,
    TELEMETRY_TAG_HIZ_BUILD, TELEMETRY_TAG_LIGHT_GRID_BEGIN, TELEMETRY_TAG_LIGHT_GRID_END,
    TELEMETRY_TAG_LOD_WQ_BEGIN, TELEMETRY_TAG_LOD_WQ_END, TELEMETRY_TAG_MESH_DRAW_BEGIN,
    TELEMETRY_TAG_MESH_DRAW_END, TELEMETRY_TAG_RT_GI_BEGIN, TELEMETRY_TAG_RT_GI_END,
    TELEMETRY_TAG_UI_PASS, WorldFrameInput, record_world_and_ui_frame,
};
use vox_engine::telemetry::Telemetry;
use vox_engine::ui_hud::{UiHudMetrics, UiHudState};
use vox_engine::voxel_assets::VoxelAssets;
use vox_engine::voxel_engine::{
    VoxelEngine, WorldSnapshotMeta, chunk_coordinate_from_world,
};
use vox_engine::voxel_entity_light::VoxelEntityLight;
use vox_engine::voxel_gpu::VoxelGpu;
use vox_engine::voxel_hiz::VoxelHiZ;
use vox_engine::voxel_rt::VoxelRt;
use vox_engine::voxel_types::{EditChunkJob, VisibleChunk, VisibleCoarseChunk};
use vox_engine::vulkan::{GpuContext, SwapchainState};
use vox_framegraph::ExecutorHooks;
use vox_ui::{DEFAULT_MAX_ELEMENTS, UiRenderInfo, UiSetup, UiSystem};
use vox_vpack::worldgen_column_cpu;

#[global_allocator]
static GLOBAL_ALLOCATOR: vox_tracy::TracingGlobalAllocator =
    vox_tracy::TracingGlobalAllocator::new();

const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

struct VoxApp {
    cli: CliOptions,
    config: Config,
    assets: VoxelAssets,
    shader_dir: PathBuf,
    telemetry_dir: PathBuf,
    ui_spirv: Vec<u8>,
    events: EventBus,
    _log_guard: LogGuard,
    window: Option<Window>,
    gpu: Option<Arc<GpuContext>>,
    swapchain: Option<SwapchainState>,
    voxel_gpu: Option<VoxelGpu>,
    voxel_hiz: Option<VoxelHiZ>,
    entity_light: Option<VoxelEntityLight>,
    voxel_rt: Option<VoxelRt>,
    telemetry: Option<Telemetry>,
    gpu_crash_dump: Option<GpuCrashDump>,
    voxel_engine: Option<VoxelEngine>,
    render_targets: Vec<RenderTargets>,
    ui_system: Option<UiSystem>,
    ui_hud: UiHudState,
    ecs: EcsWorld,
    last_snapshot: WorldSnapshotMeta,
    peak_loaded_chunks: u32,
    peak_visible_chunks: u32,
    peak_coarse_visible_chunks: u32,
    last_applied_edits: u64,
    debug_light_mode: u32,
    torch_enabled: bool,
    start_instant: Instant,
    last_frame_instant: Instant,
    frame_index: usize,
    total_frames: u64,
    shutting_down: bool,
    window_focused: bool,
    cursor_captured: bool,
    surface_readback_validated: bool,
}

impl VoxApp {
    fn shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.events.flush();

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
        if let Some(engine) = self.voxel_engine.as_ref() {
            let (applied, noop, rejected, deferred) = engine.edit_stats();
            info!(
                "FINAL edits: applied={} noop={} rejected={} deferred={} (fila=0, pendencias=0)",
                applied, noop, rejected, deferred
            );
        }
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

        if let Some(engine) = self.voxel_engine.as_ref() {
            self.ecs.destroy_player(engine);
        }
        if let Some(mut engine) = self.voxel_engine.take() {
            engine.stop_workers();
            drop(engine);
        }

        if self.cli.full_teardown {
            if let Some(mut gpu_arc) = self.gpu.take() {
                unsafe {
                    let _ = gpu_arc.device.device_wait_idle();
                }
                if let Some(mut telemetry) = self.telemetry.take() {
                    telemetry.destroy(&gpu_arc);
                }
                if let Some(mut voxel_rt) = self.voxel_rt.take() {
                    voxel_rt.destroy(&gpu_arc);
                }
                if let Some(mut entity_light) = self.entity_light.take() {
                    entity_light.destroy(&gpu_arc);
                }
                if let Some(mut voxel_hiz) = self.voxel_hiz.take() {
                    voxel_hiz.destroy(&gpu_arc);
                }
                for mut targets in self.render_targets.drain(..) {
                    targets.destroy(&gpu_arc);
                }
                if let Some(mut ui_system) = self.ui_system.take() {
                    let allocator_guard = gpu_arc.allocator.lock();
                    if let Some(allocator) = allocator_guard.as_ref() {
                        ui_system.destroy(allocator);
                    }
                }
                if let Some(mut voxel_gpu) = self.voxel_gpu.take() {
                    voxel_gpu.destroy(&gpu_arc);
                }
                if let Some(mut swapchain) = self.swapchain.take() {
                    swapchain.destroy(&gpu_arc);
                }
                let gpu_mut =
                    Arc::get_mut(&mut gpu_arc).expect("GpuContext ainda possui referencias ativas");
                gpu_mut.destroy_full();
            }
        }

        let (ram_untracked, vram_untracked, block_untracked) = vox_tracy::tracing_shutdown();
        info!(
            "tracing_memory_on_shutdown: untracked_frees ram={} vram={} vram_blocks={}",
            ram_untracked, vram_untracked, block_untracked
        );
        if !self.cli.full_teardown {
            info!("fast-exit: teardown Vulkan pulado (SO reclaim; use --full-teardown para teardown completo)");
            std::process::exit(0);
        }
    }

    fn render_frame(&mut self, delta_seconds: f32) {
        let frame_zone = vox_tracy::zone_span("frame");
        let (
            Some(window),
            Some(gpu),
            Some(swapchain),
            Some(voxel_gpu),
            Some(voxel_hiz),
            Some(entity_light),
            Some(voxel_rt),
            Some(telemetry),
            Some(voxel_engine),
            Some(ui_system),
        ) = (
            self.window.as_ref(),
            self.gpu.as_ref(),
            self.swapchain.as_ref(),
            self.voxel_gpu.as_ref(),
            self.voxel_hiz.as_mut(),
            self.entity_light.as_mut(),
            self.voxel_rt.as_mut(),
            self.telemetry.as_mut(),
            self.voxel_engine.as_mut(),
            self.ui_system.as_mut(),
        )
        else {
            return;
        };
        let Some(render_targets) = self.render_targets.get(self.frame_index) else {
            return;
        };

        voxel_engine.pump_physics_chunk_requests();
        voxel_engine.multiblock_gameplay_update();
        if self.cli.validate_surface_readback
            && !self.surface_readback_validated
            && self.total_frames >= 30
        {
            if let Ok(report) = voxel_engine.validate_surface_readback() {
                info!(
                    "BLK-04 surface_readback_validate OK: coord={:?} solid={} air={}",
                    report.coord, report.solid_voxels, report.air_voxels
                );
                self.surface_readback_validated = true;
            }
        }
        self.ecs
            .step_and_update(delta_seconds, voxel_engine, &self.assets);

        let pose = self.ecs.render_pose();
        let camera_position = pose.position.to_array();
        let camera_chunk = chunk_coordinate_from_world(camera_position);
        voxel_engine.request_frame(self.total_frames, camera_chunk);

        let frame = &gpu.frames[self.frame_index];
        unsafe {
            if let Err(err) = gpu
                .device
                .wait_for_fences(&[frame.in_flight_fence], true, u64::MAX)
            {
                if err == vk::Result::ERROR_DEVICE_LOST {
                    if let Some(crash_dump) = self.gpu_crash_dump.as_ref() {
                        crash_dump.write_device_lost_report(
                            gpu,
                            &self.telemetry_dir,
                            self.total_frames,
                            camera_position,
                            "wait_for_fences",
                        );
                    }
                }
                error!("Erro em wait_for_fences: {}", err);
                return;
            }
        }
        telemetry.collect_graphics(gpu, self.frame_index);
        let (generate_us, pack_us) = voxel_engine.last_compute_times_us();
        telemetry.set_compute_times_us(generate_us, pack_us);
        telemetry.service(
            gpu,
            self.total_frames,
            self.last_snapshot.empty_chunks_active,
            self.last_snapshot.slots_saved_total,
        );

        let (applied_edits, _, _, _) = voxel_engine.edit_stats();
        if applied_edits != self.last_applied_edits {
            self.last_applied_edits = applied_edits;
            voxel_rt.invalidate_history();
            entity_light.invalidate();
        }

        let acquire = unsafe {
            gpu.swapchain_loader.acquire_next_image(
                swapchain.handle,
                100_000_000,
                frame.image_available_semaphore,
                vk::Fence::null(),
            )
        };
        let image_index = match acquire {
            Ok((index, _)) => index,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => return,
            Err(err) => {
                error!("Erro em acquire_next_image: {}", err);
                return;
            }
        };

        self.ecs
            .update_gameplay_target(voxel_engine, voxel_gpu, self.frame_index as u32);

        let next_graphics_signal = self.total_frames + 1;
        let edit_job_count = voxel_engine.edit_ring_write(
            self.frame_index as u32,
            next_graphics_signal,
            voxel_gpu.edit_jobs.mapped_ptr as *mut EditChunkJob,
            voxel_gpu.voxel_edits.mapped_ptr as *mut u32,
        );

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
        let selected_block_name = self
            .assets
            .block_names
            .get(selected_block as usize)
            .map(String::as_str);
        let hud_metrics = UiHudMetrics {
            loaded_count: snapshot.loaded_count,
            visible_count: snapshot.visible_count + snapshot.coarse_visible_count,
            selected_block,
            selected_block_name,
            gpu_milliseconds: telemetry.last_frame_total_ms(),
            ui_overflowed: false,
            heavy_queue_overflowed: false,
        };
        let allocator_guard = gpu.allocator.lock();
        if let Some(allocator) = allocator_guard.as_ref() {
            let ui_hud = &self.ui_hud;
            let _ = ui_system.begin_and_build(window, allocator, |ctx| {
                ui_hud.build_window(ctx, &hud_metrics);
            });
        }
        drop(allocator_guard);

        unsafe {
            let _ = gpu.device.reset_fences(&[frame.in_flight_fence]);
            let _ = gpu
                .device
                .reset_command_buffer(frame.command_buffer, vk::CommandBufferResetFlags::empty());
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
        let crash_dump_ptr = self
            .gpu_crash_dump
            .as_ref()
            .map(|dump| dump as *const GpuCrashDump as usize)
            .unwrap_or(0);
        let current_frame_index = self.frame_index;
        let mut on_pass_begin = move |cmd: vk::CommandBuffer, pass: &vox_framegraph::RenderPassNode| -> u64 {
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
                TELEMETRY_TAG_MESH_DRAW_BEGIN => {
                    tel.timestamp_begin(
                        &gpu_ref.device,
                        cmd,
                        current_frame_index,
                        8,
                        9,
                        "MeshDraw",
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
                TELEMETRY_TAG_HIZ_BUILD => {
                    tel.timestamp_begin(
                        &gpu_ref.device,
                        cmd,
                        current_frame_index,
                        14,
                        15,
                        "HiZBuild",
                    );
                    BREADCRUMB_FRAME_GRAPH_PASS
                }
                TELEMETRY_TAG_LIGHT_GRID_BEGIN => {
                    tel.timestamp_begin(
                        &gpu_ref.device,
                        cmd,
                        current_frame_index,
                        16,
                        17,
                        "LightGridBuild",
                    );
                    BREADCRUMB_FRAME_GRAPH_PASS
                }
                TELEMETRY_TAG_DIRECT_LIGHT_BEGIN => {
                    tel.timestamp_begin(
                        &gpu_ref.device,
                        cmd,
                        current_frame_index,
                        18,
                        19,
                        "DirectLightingReSTIR",
                    );
                    BREADCRUMB_FRAME_GRAPH_PASS
                }
                TELEMETRY_TAG_RT_GI_BEGIN => {
                    tel.timestamp_begin(
                        &gpu_ref.device,
                        cmd,
                        current_frame_index,
                        20,
                        21,
                        "VoxelRtGi",
                    );
                    BREADCRUMB_FRAME_GRAPH_PASS
                }
                TELEMETRY_TAG_COMPOSITE => {
                    tel.timestamp_begin(
                        &gpu_ref.device,
                        cmd,
                        current_frame_index,
                        22,
                        23,
                        "Composite",
                    );
                    BREADCRUMB_FRAME_GRAPH_PASS
                }
                TELEMETRY_TAG_UI_PASS => {
                    tel.timestamp_begin(
                        &gpu_ref.device,
                        cmd,
                        current_frame_index,
                        24,
                        25,
                        "UiPass",
                    );
                    BREADCRUMB_FRAME_GRAPH_PASS
                }
                _ => BREADCRUMB_FRAME_GRAPH_PASS,
            };
            if crash_dump_ptr != 0 {
                let dump_ref = unsafe { &*(crash_dump_ptr as *const GpuCrashDump) };
                dump_ref.set_checkpoint(gpu_ref, cmd, marker);
            }
            0
        };
        let mut on_pass_end = move |cmd: vk::CommandBuffer, pass: &vox_framegraph::RenderPassNode, _token: u64| {
            let gpu_ref = unsafe { &*(gpu_ptr as *const GpuContext) };
            let tel = unsafe { &mut *(telemetry_ptr as *mut Telemetry) };
            match pass.telemetry_tag {
                TELEMETRY_TAG_APPLY_EDITS => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 3),
                TELEMETRY_TAG_BUILD_WORK_QUEUE => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 5),
                TELEMETRY_TAG_FINALIZE_WORK_QUEUE => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 7),
                TELEMETRY_TAG_MESH_DRAW_END => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 9),
                TELEMETRY_TAG_LOD_WQ_END => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 11),
                TELEMETRY_TAG_HEAVY_WQ_END => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 13),
                TELEMETRY_TAG_HIZ_BUILD => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 15),
                TELEMETRY_TAG_LIGHT_GRID_END => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 17),
                TELEMETRY_TAG_DIRECT_LIGHT_END => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 19),
                TELEMETRY_TAG_RT_GI_END => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 21),
                TELEMETRY_TAG_COMPOSITE => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 23),
                TELEMETRY_TAG_UI_PASS => tel.timestamp_end(&gpu_ref.device, cmd, current_frame_index, 25),
                _ => {}
            }
        };
        let mut hooks = ExecutorHooks {
            on_pass_begin: Some(&mut on_pass_begin),
            on_pass_end: Some(&mut on_pass_end),
        };

        let mut world_input = WorldFrameInput {
            gpu,
            voxel_gpu,
            voxel_hiz,
            entity_light,
            voxel_rt,
            render_targets,
            config: &self.config,
            command_buffer: frame.command_buffer,
            frame_index: self.frame_index as u32,
            swapchain_image: swapchain.images[image_index as usize],
            swapchain_view: swapchain.image_views[image_index as usize],
            swapchain_format: swapchain.format,
            extent,
            camera_position,
            view_projection: pose.view_projection,
            snapshot,
            edit_job_count,
            debug_light_mode: self.debug_light_mode,
            torch_enabled: self.torch_enabled,
            tick: self.total_frames,
            current_time_seconds: self.start_instant.elapsed().as_secs_f32(),
        };

        let recorded = record_world_and_ui_frame(&mut world_input, &mut hooks, move |_device, cmd| {
            let ui_ref = unsafe { &*(ui_ptr as *const UiSystem) };
            ui_ref.record_draw(cmd, ui_render_info);
        });
        if !recorded {
            return;
        }
        telemetry.timestamp_end(&gpu.device, frame.command_buffer, self.frame_index, 1);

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
                if let Some(crash_dump) = self.gpu_crash_dump.as_ref() {
                    crash_dump.write_device_lost_report(
                        gpu,
                        &self.telemetry_dir,
                        self.total_frames,
                        camera_position,
                        "submit_graphics",
                    );
                }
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
        let queue_guard = gpu.queues.graphics.queue.lock();
        let present_result = unsafe {
            gpu.swapchain_loader
                .queue_present(*queue_guard, &present_info)
        };
        drop(queue_guard);
        if let Err(err) = present_result {
            if err != vk::Result::ERROR_OUT_OF_DATE_KHR && err != vk::Result::SUBOPTIMAL_KHR {
                error!("Erro em queue_present: {}", err);
            }
        }

        self.frame_index = (self.frame_index + 1) % gpu.frames.len();
        self.total_frames += 1;
        drop(frame_zone);
        vox_tracy::frame_mark();
    }
}

impl ApplicationHandler for VoxApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title(format!("Vox Engine {}", ENGINE_VERSION))
            .with_inner_size(LogicalSize::new(1280u32, 720u32));
        let window = match event_loop.create_window(attributes) {
            Ok(window) => window,
            Err(err) => {
                error!("Falha ao criar janela winit: {}", err);
                event_loop.exit();
                return;
            }
        };

        let gpu = match GpuContext::create(
            &window,
            self.config.frames_in_flight,
            self.cli.disable_async_compute,
        ) {
            Ok(context) => Arc::new(context),
            Err(err) => {
                error!("Falha ao inicializar Vulkan 1.4: {}", err);
                event_loop.exit();
                return;
            }
        };

        vox_tracy::tracing_startup();

        let vram_budget = gpu.device_local_budget_bytes();
        let estimated_vram = self.config.provisioned_device_bytes;
        if let Err(err) = self
            .config
            .validate_machine_budget(vram_budget, estimated_vram)
        {
            error!("Configuracao excede orcamento da maquina: {}", err);
            event_loop.exit();
            return;
        }

        let size = window.inner_size();
        let swapchain = match SwapchainState::create(&gpu, size.width.max(1), size.height.max(1)) {
            Ok(swapchain) => swapchain,
            Err(err) => {
                error!("Falha ao criar swapchain: {}", err);
                event_loop.exit();
                return;
            }
        };

        let voxel_gpu = match VoxelGpu::create(
            &gpu,
            &self.config,
            &self.assets,
            swapchain.format,
            &self.shader_dir,
        ) {
            Ok(voxel_gpu) => voxel_gpu,
            Err(err) => {
                error!("Falha ao inicializar VoxelGpu: {}", err);
                event_loop.exit();
                return;
            }
        };
        self.assets.release_upload_staging();

        let voxel_hiz = match VoxelHiZ::create(
            &gpu,
            &self.config,
            &self.shader_dir,
            gpu.frames[0].command_buffer,
            swapchain.extent,
        ) {
            Ok(hiz) => hiz,
            Err(err) => {
                error!("Falha ao inicializar VoxelHiZ: {}", err);
                event_loop.exit();
                return;
            }
        };
        let entity_light = match VoxelEntityLight::create(
            &gpu,
            &self.config,
            &self.shader_dir,
            gpu.frames[0].command_buffer,
            swapchain.extent,
        ) {
            Ok(light) => light,
            Err(err) => {
                error!("Falha ao inicializar VoxelEntityLight: {}", err);
                event_loop.exit();
                return;
            }
        };
        let voxel_rt = match VoxelRt::create(
            &gpu,
            &self.shader_dir,
            gpu.frames[0].command_buffer,
            swapchain.extent,
        ) {
            Ok(rt) => rt,
            Err(err) => {
                error!("Falha ao inicializar VoxelRt: {}", err);
                event_loop.exit();
                return;
            }
        };
        let telemetry = match Telemetry::create(
            &gpu,
            self.config.frames_in_flight,
            self.telemetry_dir.clone(),
            self.config.telemetry_hardware_counters,
        ) {
            Ok(telemetry) => telemetry,
            Err(err) => {
                error!("Falha ao inicializar Telemetry: {}", err);
                event_loop.exit();
                return;
            }
        };
        let gpu_crash_dump = GpuCrashDump::new(&gpu);

        let mut render_targets = Vec::with_capacity(self.config.frames_in_flight as usize);
        for _ in 0..self.config.frames_in_flight {
            match RenderTargets::create(&gpu, gpu.frames[0].command_buffer, swapchain.extent) {
                Ok(targets) => render_targets.push(targets),
                Err(err) => {
                    error!("Falha ao criar RenderTargets: {}", err);
                    event_loop.exit();
                    return;
                }
            }
        }

        let ui_system = {
            let allocator_guard = gpu.allocator.lock();
            let allocator = allocator_guard.as_ref().expect("allocator ativo");
            let setup = UiSetup {
                instance: gpu.instance.clone(),
                device: gpu.device.clone(),
                physical_device: gpu.physical_device,
                mesh_shader_loader: gpu.mesh_shader_loader.clone(),
                queue: *gpu.queues.graphics.queue.lock(),
                queue_family: gpu.queues.graphics.family_index,
                color_format: swapchain.format,
                frames_in_flight: self.config.frames_in_flight,
                max_elements: DEFAULT_MAX_ELEMENTS,
                spirv: self.ui_spirv.clone(),
                on_vram_alloc: Some(vox_tracy::vram_alloc),
                on_vram_free: Some(vox_tracy::vram_free),
            };
            match UiSystem::new(&window, setup, allocator) {
                Ok(system) => system,
                Err(err) => {
                    error!("Falha ao inicializar vox-ui: {}", err);
                    event_loop.exit();
                    return;
                }
            }
        };

        let voxel_engine =
            VoxelEngine::start(Arc::clone(&gpu), &voxel_gpu, &self.config, &self.assets);

        let (surface_height, _) = worldgen_column_cpu(
            self.assets.biomes.globals,
            &self.assets.biomes.biomes,
            &self.assets.biomes.layers,
            0,
            0,
        );
        let spawn_position = Vec3::new(0.5, surface_height as f32 + PLAYER_EYE_HEIGHT + 2.0, 0.5);
        self.ecs.spawn_player(
            &voxel_engine,
            spawn_position,
            swapchain.extent.width,
            swapchain.extent.height,
            &self.config,
        );

        if self.cli.replay_path.is_none() {
            self.cursor_captured = apply_cursor_capture(&window, !self.ui_hud.mode_active());
        }
        self.window = Some(window);
        self.gpu = Some(gpu);
        self.swapchain = Some(swapchain);
        self.voxel_gpu = Some(voxel_gpu);
        self.voxel_hiz = Some(voxel_hiz);
        self.entity_light = Some(entity_light);
        self.voxel_rt = Some(voxel_rt);
        self.telemetry = Some(telemetry);
        self.gpu_crash_dump = Some(gpu_crash_dump);
        self.voxel_engine = Some(voxel_engine);
        self.render_targets = render_targets;
        self.ui_system = Some(ui_system);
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
        if let (Some(window), Some(ui_system)) = (self.window.as_ref(), self.ui_system.as_mut()) {
            let _ = ui_system.on_window_event(window, &event);
        }

        match event {
            WindowEvent::CloseRequested => {
                self.shutdown();
                event_loop.exit();
            }
            WindowEvent::Focused(focused) => {
                self.window_focused = focused;
                if self.events.is_replay_active() {
                    return;
                }
                if !focused {
                    self.events.clear_pressed_keys();
                }
                if self.cli.replay_path.is_none() {
                    if let Some(window) = self.window.as_ref() {
                        self.cursor_captured =
                            apply_cursor_capture(window, focused && !self.ui_hud.mode_active());
                    }
                }
            }
            WindowEvent::Resized(new_size) => {
                if new_size.width > 0 && new_size.height > 0 {
                    if let (Some(gpu), Some(swapchain), Some(voxel_gpu)) = (
                        self.gpu.as_ref(),
                        self.swapchain.as_mut(),
                        self.voxel_gpu.as_mut(),
                    ) {
                        unsafe {
                            let _ = gpu.device.device_wait_idle();
                        }
                        let old_format = swapchain.format;
                        swapchain.destroy(gpu);
                        match SwapchainState::create(gpu, new_size.width, new_size.height) {
                            Ok(new_swapchain) => {
                                *swapchain = new_swapchain;
                                for targets in &mut self.render_targets {
                                    let _ = targets.recreate(
                                        gpu,
                                        gpu.frames[0].command_buffer,
                                        swapchain.extent,
                                    );
                                }
                                if let Some(hiz) = self.voxel_hiz.as_mut() {
                                    let _ = hiz.recreate_pyramid(
                                        gpu,
                                        gpu.frames[0].command_buffer,
                                        swapchain.extent,
                                    );
                                }
                                if let Some(light) = self.entity_light.as_mut() {
                                    let _ = light.recreate_screen_buffers(
                                        gpu,
                                        gpu.frames[0].command_buffer,
                                        swapchain.extent,
                                    );
                                }
                                if let Some(rt) = self.voxel_rt.as_mut() {
                                    let _ = rt.recreate_history(
                                        gpu,
                                        gpu.frames[0].command_buffer,
                                        swapchain.extent,
                                    );
                                }
                                self.ecs.resize_camera(
                                    swapchain.extent.width,
                                    swapchain.extent.height,
                                    &self.config,
                                );
                                if swapchain.format != old_format {
                                    let _ = voxel_gpu
                                        .recreate_composite_pipeline(gpu, swapchain.format);
                                }
                            }
                            Err(err) => {
                                warn!("Falha ao recriar swapchain: {}", err);
                            }
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput {
                event: key_event, ..
            } => {
                if self.events.is_replay_active() || key_event.repeat {
                    return;
                }
                if let PhysicalKey::Code(code) = key_event.physical_key {
                    if let Some(glfw_key) = winit_key_to_glfw(code) {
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
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if self.events.is_replay_active() {
                    return;
                }
                let press = matches!(state, ElementState::Pressed);
                if press
                    && self.window_focused
                    && !self.ui_hud.mode_active()
                    && self.cli.replay_path.is_none()
                    && !self.cursor_captured
                {
                    if let Some(window) = self.window.as_ref() {
                        self.cursor_captured = apply_cursor_capture(window, true);
                    }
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
            WindowEvent::MouseWheel { delta, .. } => {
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
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let delta_seconds = now.duration_since(self.last_frame_instant).as_secs_f64();
                self.last_frame_instant = now;
                self.ui_hud.record_frame_delta(delta_seconds);

                let event_time = self.events.time_now();
                self.events.replay_feed(event_time);
                let ui_capture = self.ui_hud.mode_active();
                if self.voxel_engine.is_some() {
                    let actions =
                        self.ecs
                            .ingest_event_bus(&mut self.events, ui_capture, ui_capture);
                    if actions.should_exit {
                        self.shutdown();
                        event_loop.exit();
                        return;
                    }
                    if actions.toggle_ui_mode {
                        self.ui_hud.toggle_mode();
                        if self.cli.replay_path.is_none() {
                            if let Some(window) = self.window.as_ref() {
                                self.cursor_captured = apply_cursor_capture(
                                    window,
                                    self.window_focused && !self.ui_hud.mode_active(),
                                );
                            }
                        }
                    }
                    if actions.toggle_restir_di {
                        self.config.lighting_direct_restir = !self.config.lighting_direct_restir;
                        if let Some(light) = self.entity_light.as_mut() {
                            light.invalidate();
                        }
                        info!(
                            "CONFIG: ReSTIR DI {}",
                            if self.config.lighting_direct_restir { "ON" } else { "OFF" }
                        );
                    }
                    if actions.toggle_hiz {
                        self.config.occlusion_hiz = !self.config.occlusion_hiz;
                        info!(
                            "CONFIG: Hi-Z {}",
                            if self.config.occlusion_hiz { "ON" } else { "OFF" }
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
                        if let Some(telemetry) = self.telemetry.as_mut() {
                            telemetry.toggle();
                        }
                    }
                    if actions.take_telemetry_snapshot {
                        if let (Some(telemetry), Some(gpu)) =
                            (self.telemetry.as_mut(), self.gpu.as_ref())
                        {
                            telemetry.snapshot(
                                gpu,
                                self.total_frames,
                                self.last_snapshot.empty_chunks_active,
                                self.last_snapshot.slots_saved_total,
                            );
                        }
                    }
                    if actions.toggle_gi {
                        if let Some(rt) = self.voxel_rt.as_mut() {
                            rt.gi_enabled = !rt.gi_enabled;
                            info!("CONFIG: GI {}", if rt.gi_enabled { "ON" } else { "OFF" });
                        }
                    }
                    if actions.cycle_gi_debug_view {
                        if let Some(rt) = self.voxel_rt.as_mut() {
                            rt.gi_debug_view = (rt.gi_debug_view + 1) % 3;
                            info!("CONFIG: debug composite {}", rt.gi_debug_view);
                        }
                    }
                }
                self.render_frame(delta_seconds as f32);
                if self.events.should_exit_after_replay() {
                    self.shutdown();
                    event_loop.exit();
                    return;
                }
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta } = event {
            if self.window_focused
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
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }
}

fn main() {
    let cli = match CliOptions::parse_env() {
        Ok(options) => options,
        Err(err) => {
            eprintln!("[ERROR] Erro de CLI: {}", err);
            std::process::exit(1);
        }
    };

    let paths = match DebugPaths::init(ENGINE_VERSION) {
        Ok(paths) => paths,
        Err(err) => {
            eprintln!("Falha ao criar debug/<version>/: {}", err);
            std::process::exit(1);
        }
    };

    let log_guard = match init_logging(&paths.log_path) {
        Ok(guard) => guard,
        Err(err) => {
            eprintln!("Falha ao inicializar logging: {}", err);
            std::process::exit(1);
        }
    };

    let config = match Config::load(cli.config_path.as_deref()) {
        Ok(config) => config,
        Err(err) => {
            error!("Falha ao carregar configuracao: {}", err);
            eprintln!("[ERROR] Falha ao carregar configuracao: {}", err);
            std::process::exit(1);
        }
    };

    let pack_path = cli
        .pack_path_override
        .clone()
        .unwrap_or_else(|| resolve_pack_path(&config.pack_path));
    
    let assets = match VoxelAssets::load(&pack_path) {
        Ok(assets) => assets,
        Err(err) => {
            error!("Falha ao carregar .vpack: {}", err);
            eprintln!("[ERROR] arquivo .vpack não encontrado ou inválido: {}", err);
            std::process::exit(1);
        }
    };

    let ui_spv_path = resolve_shader_path("ui.spv");
    let shader_dir = ui_spv_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let ui_spirv = match fs::read(&ui_spv_path) {
        Ok(bytes) => bytes,
        Err(err) => {
            error!("Falha ao ler '{}': {}", ui_spv_path.display(), err);
            std::process::exit(1);
        }
    };

    let mut events = EventBus::new(
        cli.record_enabled,
        cli.record_path.clone(),
        cli.exit_after_replay,
        paths.events_directory.clone(),
    );
    if let Some(replay_path) = cli.replay_path.as_ref() {
        if let Err(err) = events.load_replay(replay_path) {
            error!("Falha ao carregar replay: {}", err);
            eprintln!("[ERROR] Falha ao carregar replay (json inválido na primeira linha): {}", err);
            std::process::exit(1);
        }
    }

    let event_loop = EventLoop::new().expect("falha ao criar EventLoop winit");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = VoxApp {
        cli,
        config,
        assets,
        shader_dir,
        telemetry_dir: paths.telemetry_directory.clone(),
        ui_spirv,
        events,
        _log_guard: log_guard,
        window: None,
        gpu: None,
        swapchain: None,
        voxel_gpu: None,
        voxel_hiz: None,
        entity_light: None,
        voxel_rt: None,
        telemetry: None,
        gpu_crash_dump: None,
        voxel_engine: None,
        render_targets: Vec::new(),
        ui_system: None,
        ui_hud: UiHudState::new(),
        ecs: EcsWorld::new(),
        last_snapshot: WorldSnapshotMeta::default(),
        peak_loaded_chunks: 0,
        peak_visible_chunks: 0,
        peak_coarse_visible_chunks: 0,
        last_applied_edits: 0,
        debug_light_mode: 0,
        torch_enabled: true,
        start_instant: Instant::now(),
        last_frame_instant: Instant::now(),
        frame_index: 0,
        total_frames: 0,
        shutting_down: false,
        window_focused: true,
        cursor_captured: false,
        surface_readback_validated: false,
    };

    if let Err(err) = event_loop.run_app(&mut app) {
        error!("Erro no loop de eventos winit: {}", err);
    }
    app.shutdown();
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

fn resolve_pack_path(pack_path: &str) -> PathBuf {
    let candidate = PathBuf::from(pack_path);
    if candidate.exists() {
        return candidate;
    }
    let bin_candidate = PathBuf::from("bin").join(pack_path);
    if bin_candidate.exists() {
        return bin_candidate;
    }
    candidate
}

fn resolve_shader_path(shader_name: &str) -> PathBuf {
    let candidate = PathBuf::from(shader_name);
    if candidate.exists() {
        return candidate;
    }
    let bin_candidate = PathBuf::from("bin").join(shader_name);
    if bin_candidate.exists() {
        return bin_candidate;
    }
    candidate
}
