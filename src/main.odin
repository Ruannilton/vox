package main

import "base:runtime"
import "core:fmt"
import "core:log"
import glm "core:math/linalg/glsl"
import "core:os"
import "engine"
import "vendor:glfw"
import vk "vendor:vulkan"



voxel_engine: ^engine.VoxelEngine

player: engine.Player

debug_light_mode:  u32 = 0
torch_enabled:     bool = true

main :: proc() {
	backing_allocator := context.allocator
	context.allocator = engine.tracing_memory_init(backing_allocator)
	defer {
		context.allocator = backing_allocator
		engine.tracing_memory_destroy()
	}

	engine.debug_paths_init(VERSION_STRING)
	
	file_logger, err := os.create(engine.debug_log_path)
	defer os.close(file_logger)
	if err != nil {
		log.error("Failed to create log file: {}", err)
		return
	}
	file_log := log.create_file_logger(file_logger)
	context.logger = log.create_multi_logger(log.create_console_logger(), file_log)
	log.infof("Vox Engine {}", VERSION_STRING)

	
	engine.events_init()
	defer engine.events_destroy()

	engine.config_load()
	engine.assets_load()
	free_all(context.temp_allocator)
	
	engine.CreateEngine()
	defer engine.DestroyEngine()

	engine.TracingStartup()
	defer engine.TracingShutdown()

	voxel_engine = engine.voxel_engine_init()
	player = engine.player_create(voxel_engine, glm.vec3{32, 75, 60})

	engine.ui_hud_init()
	defer engine.ui_hud_destroy()

	
	

	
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
			case struct {}:
				if e.type == .ToggleTelemetry {
					engine.telemetry_toggle()
				} else {
					engine.telemetry_snapshot()
				}
			}
		},
	)

	engine.events_reset_clock()
	engine.voxel_engine_set_view_camera(voxel_engine, &player.camera)
	engine.SetThreadName("main")
	engine.AppInfo(fmt.tprintf("version={} | {}", VERSION_STRING, engine.config_summary()))
	log.infof("Tracy IsConnected()={}", engine.TracingIsConnected())

	log.info("Starting main loop")
	for !glfw.WindowShouldClose(engine.app.glfwWindow) {
		{
			engine.ZoneN("frame")
			free_all(context.temp_allocator)
			glfw.PollEvents()

			{
				engine.ZoneN("events_drain")
				engine.events_replay_feed(engine.events_time_now())
				engine.events_drain()
				if engine.events_should_exit_after_replay() {
					glfw.SetWindowShouldClose(engine.app.glfwWindow, true)
				}
			}

			{
				engine.ZoneN("engine_update")
				engine.Update()
				engine.telemetry_service()
				frame_dt := min(f32(engine.app.deltaTime), 0.1)
				engine.player_update(&player, frame_dt)

				engine.player_track_jump_apex(&player, voxel_engine)
				engine.player_sync_camera(&player)

				engine.gameplay_update()
				engine.gameplay_update_target(voxel_engine, engine.app.frameIndex, player.camera.position, player.camera.direction)

				engine.voxel_engine_request_frame(voxel_engine, engine.app.currentTimelineValue, engine.app.frameIndex, engine.chunk_coordinate_from_world(player.camera.position))
			}

			signal_value: u64
			visible_count: u32
			coarse_visible_count: u32
			edit_job_count: u32
			light_job_count: u32
			compute_wait_value: u64
			coarse_compute_wait_value: u64
			frame_resource: ^engine.FrameResource
			swapchain_frame: engine.SwapChainFrameData
			submit_plan: engine.RenderGraphSubmitPlan
			{
				engine.ZoneN("frame_wait")
				{
					engine.ZoneN("wait_timeline")
					wait_start := glfw.GetTime()
					signal_value = engine.WaitTimelineSemaphore()
					engine.telemetry_collect_graphics(engine.app.frameIndex)
					engine.tracing_gpu_collect_graphics()
					engine.tracing_gpu_collect_async_compute()
					if engine.TracingIsConnected() {
						wait_end := glfw.GetTime()
						engine.PlotInt("wait_timeline_us", i64((wait_end - wait_start) * 1_000_000))
						completed_graphics: u64
						vk.GetSemaphoreCounterValue(engine.app.vkDevice, engine.app.timelineSemaphore, &completed_graphics)
						engine.PlotInt("in_flight_frames", i64(engine.app.currentTimelineValue) - i64(completed_graphics))
						engine.tracing_memory_plot_frame()
					}
				}

				{
					engine.ZoneN("acquire_image")
					frame_resource = engine.AcquireFrameResource()
					acquired: bool
					swapchain_frame, acquired = engine.AcquireNextImage()
					if !acquired {
						engine.CancelFrameReservation()
						continue
					}
				}

				camera_chunk := engine.chunk_coordinate_from_world(player.camera.position)
				snapshot: engine.WorldSnapshotMeta
				{
					engine.ZoneN("publish_visible")
					snapshot = engine.voxel_engine_consume_snapshot(voxel_engine, signal_value, engine.app.frameIndex, camera_chunk)
					visible_count = snapshot.visible_count
					coarse_visible_count = snapshot.coarse_visible_count
					compute_wait_value = snapshot.compute_value
					coarse_compute_wait_value = snapshot.coarse_compute_value
					engine.light_update_globals(
						voxel_engine,
						engine.app.frameIndex,
						player.camera.position,
						debug_light_mode,
						torch_enabled,
						snapshot.light_grid_min,
						snapshot.publish_id > 0,
					)
				}
				{
					engine.ZoneN("ui_hud")
					engine.ui_hud_frame_build(visible_count + coarse_visible_count, snapshot.loaded_count)
				}
				{
					engine.ZoneN("edit_flush")
					edit_job_count = engine.edit_ring_write(voxel_engine, engine.app.frameIndex, signal_value)
					light_job_count = engine.light_ring_write(voxel_engine, engine.app.frameIndex)
				}

				
				if engine.TracingIsConnected() {
					engine.PlotInt("visible_chunks", i64(visible_count))
					engine.PlotInt("coarse_visible_chunks", i64(coarse_visible_count))
					engine.PlotInt("work_items", i64(voxel_engine.update_appended_tasks))
					engine.PlotInt("empty_chunks", i64(voxel_engine.empty_chunks_active))
				}
			}

		{
			engine.ZoneN("render_record")
			submit_plan = engine.render_graph_build_and_execute(
				frame_resource,
				player.camera.position,
				visible_count,
				coarse_visible_count,
				engine.app.frameIndex,
				edit_job_count,
				light_job_count,
				swapchain_frame,
			)
		}

			if engine.TracingIsConnected() {
				pending_compute: i64 = 0
				if compute_wait_value > 0 {
					completed_compute: u64
					vk_check(vk.GetSemaphoreCounterValue(engine.app.vkDevice, engine.app.computeTimelineSemaphore, &completed_compute))
					if compute_wait_value > completed_compute {
						pending_compute = i64(compute_wait_value - completed_compute)
					}
				}
				engine.PlotInt("gfx_wait_compute_pending", pending_compute)
			}

			if submit_plan.has_async_compute {
				async_signal_value := engine.app.nextAsyncTimelineValue
				engine.app.nextAsyncTimelineValue += 1

				async_waits: [3]vk.SemaphoreSubmitInfo
				async_wait_count: u32 = 0
				if compute_wait_value > 0 {
					async_waits[async_wait_count] = vk.SemaphoreSubmitInfo {
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = engine.app.computeTimelineSemaphore,
						value     = compute_wait_value,
						stageMask = {.COMPUTE_SHADER},
					}
					async_wait_count += 1
				}
				if async_signal_value > 1 {
					async_waits[async_wait_count] = vk.SemaphoreSubmitInfo {
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = engine.app.asyncFrameTimelineSemaphore,
						value     = async_signal_value - 1,
						stageMask = {.COMPUTE_SHADER, .TRANSFER},
					}
					async_wait_count += 1
				}
				if submit_plan.inter_frame_async_wait_required && signal_value > 1 {
					async_waits[async_wait_count] = vk.SemaphoreSubmitInfo {
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = engine.app.timelineSemaphore,
						value     = signal_value - 1,
						stageMask = {.COMPUTE_SHADER, .TRANSFER},
					}
					async_wait_count += 1
				}
				async_signal := vk.SemaphoreSubmitInfo {
					sType     = .SEMAPHORE_SUBMIT_INFO,
					semaphore = engine.app.asyncFrameTimelineSemaphore,
					value     = async_signal_value,
					stageMask = {.COMPUTE_SHADER, .TRANSFER},
				}
				async_cmd_submit := vk.CommandBufferSubmitInfo {
					sType         = .COMMAND_BUFFER_SUBMIT_INFO,
					commandBuffer = frame_resource.vkAsyncCommandBuffer,
				}
				async_submit_info := vk.SubmitInfo2 {
					sType                    = .SUBMIT_INFO_2,
					commandBufferInfoCount   = 1,
					pCommandBufferInfos      = &async_cmd_submit,
					waitSemaphoreInfoCount   = async_wait_count,
					pWaitSemaphoreInfos      = &async_waits[0] if async_wait_count > 0 else nil,
					signalSemaphoreInfoCount = 1,
					pSignalSemaphoreInfos    = &async_signal,
				}
				{
					engine.ZoneN("async_compute_submit")
					vk_check(engine.gpu_queue_submit2(.Compute, &async_submit_info))
				}

				if submit_plan.split_graphics {
					pre_waits: [2]vk.SemaphoreSubmitInfo
					pre_wait_count: u32 = 0
					if compute_wait_value > 0 {
						pre_waits[pre_wait_count] = vk.SemaphoreSubmitInfo {
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = engine.app.computeTimelineSemaphore,
							value     = compute_wait_value,
							stageMask = {.COMPUTE_SHADER, .MESH_SHADER_EXT},
						}
						pre_wait_count += 1
					}
					if coarse_compute_wait_value > 0 {
						pre_waits[pre_wait_count] = vk.SemaphoreSubmitInfo {
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = engine.voxel_gpu.coarse_timeline_semaphore,
							value     = coarse_compute_wait_value,
							stageMask = {.COMPUTE_SHADER, .MESH_SHADER_EXT},
						}
						pre_wait_count += 1
					}
					pre_cmd_submit := vk.CommandBufferSubmitInfo {
						sType         = .COMMAND_BUFFER_SUBMIT_INFO,
						commandBuffer = frame_resource.vkCommandBuffer,
					}
					pre_submit_info := vk.SubmitInfo2 {
						sType                  = .SUBMIT_INFO_2,
						commandBufferInfoCount = 1,
						pCommandBufferInfos    = &pre_cmd_submit,
						waitSemaphoreInfoCount = pre_wait_count,
						pWaitSemaphoreInfos    = &pre_waits[0] if pre_wait_count > 0 else nil,
					}
					{
						engine.ZoneN("gfx_prejoin_submit")
						vk_check(engine.gpu_queue_submit2(.Graphics, &pre_submit_info))
					}

					post_waits := [2]vk.SemaphoreSubmitInfo {
						{
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = frame_resource.vkAcquireSemaphore,
							stageMask = {.COLOR_ATTACHMENT_OUTPUT},
						},
						{
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = engine.app.asyncFrameTimelineSemaphore,
							value     = async_signal_value,
							stageMask = {.COMPUTE_SHADER, .TRANSFER},
						},
					}
					post_signals := [2]vk.SemaphoreSubmitInfo {
						{
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = swapchain_frame.vkPresentSemaphore,
							stageMask = {.ALL_COMMANDS},
						},
						{
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = engine.app.timelineSemaphore,
							value     = signal_value,
							stageMask = {.ALL_COMMANDS},
						},
					}
					post_cmd_submit := vk.CommandBufferSubmitInfo {
						sType         = .COMMAND_BUFFER_SUBMIT_INFO,
						commandBuffer = frame_resource.vkPostJoinCommandBuffer,
					}
					post_submit_info := vk.SubmitInfo2 {
						sType                    = .SUBMIT_INFO_2,
						commandBufferInfoCount   = 1,
						pCommandBufferInfos      = &post_cmd_submit,
						waitSemaphoreInfoCount   = len(post_waits),
						pWaitSemaphoreInfos      = &post_waits[0],
						signalSemaphoreInfoCount = len(post_signals),
						pSignalSemaphoreInfos    = &post_signals[0],
					}
					{
						engine.ZoneN("gfx_queue_submit")
						vk_check(engine.gpu_queue_submit2(.Graphics, &post_submit_info))
					}
				} else {
					wait_infos: [4]vk.SemaphoreSubmitInfo
					wait_infos[0] = vk.SemaphoreSubmitInfo {
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = frame_resource.vkAcquireSemaphore,
						stageMask = {.COLOR_ATTACHMENT_OUTPUT},
					}
					wait_infos[1] = vk.SemaphoreSubmitInfo {
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = engine.app.asyncFrameTimelineSemaphore,
						value     = async_signal_value,
						stageMask = {.COMPUTE_SHADER, .TRANSFER},
					}
					wait_count: u32 = 2
					if compute_wait_value > 0 {
						wait_infos[wait_count] = vk.SemaphoreSubmitInfo {
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = engine.app.computeTimelineSemaphore,
							value     = compute_wait_value,
							stageMask = {.COMPUTE_SHADER, .MESH_SHADER_EXT},
						}
						wait_count += 1
					}
					if coarse_compute_wait_value > 0 {
						wait_infos[wait_count] = vk.SemaphoreSubmitInfo {
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = engine.voxel_gpu.coarse_timeline_semaphore,
							value     = coarse_compute_wait_value,
							stageMask = {.COMPUTE_SHADER, .MESH_SHADER_EXT},
						}
						wait_count += 1
					}
					semaphore_signals := [2]vk.SemaphoreSubmitInfo {
						{
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = swapchain_frame.vkPresentSemaphore,
							stageMask = {.ALL_COMMANDS},
						},
						{
							sType     = .SEMAPHORE_SUBMIT_INFO,
							semaphore = engine.app.timelineSemaphore,
							value     = signal_value,
							stageMask = {.ALL_COMMANDS},
						},
					}
					command_submit_info := vk.CommandBufferSubmitInfo {
						sType         = .COMMAND_BUFFER_SUBMIT_INFO,
						commandBuffer = frame_resource.vkCommandBuffer,
					}
					submit_info := vk.SubmitInfo2 {
						sType                    = .SUBMIT_INFO_2,
						commandBufferInfoCount   = 1,
						pCommandBufferInfos      = &command_submit_info,
						waitSemaphoreInfoCount   = wait_count,
						pWaitSemaphoreInfos      = &wait_infos[0],
						signalSemaphoreInfoCount = len(semaphore_signals),
						pSignalSemaphoreInfos    = &semaphore_signals[0],
					}
					{
						engine.ZoneN("gfx_queue_submit")
						vk_check(engine.gpu_queue_submit2(.Graphics, &submit_info))
					}
				}
			} else {
				wait_infos: [3]vk.SemaphoreSubmitInfo
				wait_infos[0] = vk.SemaphoreSubmitInfo {
					sType     = .SEMAPHORE_SUBMIT_INFO,
					semaphore = frame_resource.vkAcquireSemaphore,
					stageMask = {.COLOR_ATTACHMENT_OUTPUT},
				}
				wait_count: u32 = 1
				if compute_wait_value > 0 {
					wait_infos[wait_count] = vk.SemaphoreSubmitInfo {
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = engine.app.computeTimelineSemaphore,
						value     = compute_wait_value,
						stageMask = {.COMPUTE_SHADER, .MESH_SHADER_EXT},
					}
					wait_count += 1
				}
				if coarse_compute_wait_value > 0 {
					wait_infos[wait_count] = vk.SemaphoreSubmitInfo {
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = engine.voxel_gpu.coarse_timeline_semaphore,
						value     = coarse_compute_wait_value,
						stageMask = {.COMPUTE_SHADER, .MESH_SHADER_EXT},
					}
					wait_count += 1
				}
				semaphore_signals := [2]vk.SemaphoreSubmitInfo {
					{
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = swapchain_frame.vkPresentSemaphore,
						stageMask = {.ALL_COMMANDS},
					},
					{
						sType     = .SEMAPHORE_SUBMIT_INFO,
						semaphore = engine.app.timelineSemaphore,
						value     = signal_value,
						stageMask = {.ALL_COMMANDS},
					},
				}
				command_submit_info := vk.CommandBufferSubmitInfo {
					sType         = .COMMAND_BUFFER_SUBMIT_INFO,
					commandBuffer = frame_resource.vkCommandBuffer,
				}
				submit_info := vk.SubmitInfo2 {
					sType                    = .SUBMIT_INFO_2,
					commandBufferInfoCount   = 1,
					pCommandBufferInfos      = &command_submit_info,
					waitSemaphoreInfoCount   = wait_count,
					pWaitSemaphoreInfos      = &wait_infos[0],
					signalSemaphoreInfoCount = len(semaphore_signals),
					pSignalSemaphoreInfos    = &semaphore_signals[0],
				}
				{
					engine.ZoneN("gfx_queue_submit")
					vk_check(engine.gpu_queue_submit2(.Graphics, &submit_info))
				}
			}
			engine.telemetry.gfx_slot_submitted[engine.app.frameIndex] = true
		{
			engine.ZoneN("present")
			engine.Present()
		}
		engine.FrameMark()
	}
	}

	log.infof(
		"FINAL pose: position=[{}, {}, {}] target=[{}, {}, {}]",
		player.camera.position.x, player.camera.position.y, player.camera.position.z,
		player.camera.target.x, player.camera.target.y, player.camera.target.z,
	)
	engine.edit_log_stats(voxel_engine, "FINAL edits:")
	log.info("Exiting application")
	if !engine.full_teardown {
		engine.events_flush()
		engine.voxel_engine_stop_workers(voxel_engine)
		engine.TracingShutdown(false)
		log.info("fast-exit: teardown Vulkan pulado (SO reclaim; use --full-teardown para teardown completo)")
		os.exit(0)
	}

	engine.player_destroy(voxel_engine, &player)
	engine.voxel_engine_destroy(voxel_engine)
	engine.assets_destroy()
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
			engine.events_emit(.CloseRequested, struct {}{})
		case glfw.KEY_F3:
			engine.config.lighting_direct_restir = !engine.config.lighting_direct_restir
			engine.voxel_entity_light_invalidate()
			log.infof("VS-31 ReSTIR DI {}", "ON" if engine.config.lighting_direct_restir else "OFF")
		case glfw.KEY_F4:
			engine.config.occlusion_hiz = !engine.config.occlusion_hiz
			log.infof("VS-30 Hi-Z {}", "ON" if engine.config.occlusion_hiz else "OFF")
		case glfw.KEY_F8:
			engine.telemetry_toggle()
		case glfw.KEY_F9:
			engine.telemetry_snapshot()
		case glfw.KEY_F10:
			engine.voxel_rt.gi_enabled = !engine.voxel_rt.gi_enabled
			log.infof("VS-24 GI {}", "ON" if engine.voxel_rt.gi_enabled else "OFF")
		case glfw.KEY_F11:
			engine.voxel_rt.gi_debug_view = (engine.voxel_rt.gi_debug_view + 1) % 3
			log.infof("VS-24 debug composite {}", engine.voxel_rt.gi_debug_view)
		case glfw.KEY_F7:
			
			engine.debug_validate_run(voxel_engine)
			engine.debug_heights_parity(voxel_engine)
		case glfw.KEY_F5:
			
			debug_light_mode = (debug_light_mode + 1) % 5
			log.infof("VS-23/31 DEBUG modo {}", debug_light_mode)
		case glfw.KEY_F6:
			torch_enabled = !torch_enabled
			log.infof("VS-23 tocha dinâmica {}", "ON" if torch_enabled else "OFF")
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
