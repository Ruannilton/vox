package main

import "base:runtime"
import "core:fmt"
import "core:log"
import glm "core:math/linalg/glsl"
import "core:os"
import "engine"
import "vendor:glfw"


voxel_engine: ^engine.VoxelEngine
player: engine.Player
debug_light_mode: u32 = 0
torch_enabled: bool = true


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


	engine.ui_hud_init()
	defer engine.ui_hud_destroy()

	setup_events()
	setup_player()

	engine.SetThreadName("main")

	for !glfw.WindowShouldClose(engine.app.glfwWindow) {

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


		update_engine()


		frame_plan := prepare_frame()
		if frame_plan.skip_frame do continue

		render_graph_submit(&frame_plan)

		{
			engine.ZoneN("present")
			engine.Present()
		}

		emit_telemetry(&frame_plan)

		engine.FrameMark()
	}

	exit_application()
}

update_engine :: proc() {
	engine.ZoneN("engine_update")
	engine.Update()
	engine.telemetry_service()
	frame_dt := min(f32(engine.app.deltaTime), 0.1)
	engine.player_update(&player, frame_dt)

	engine.player_track_jump_apex(&player, voxel_engine)
	engine.player_sync_camera(&player)

	engine.gameplay_update(voxel_engine)
	engine.gameplay_update_target(
		voxel_engine,
		engine.app.frameIndex,
		player.camera.position,
		player.camera.direction,
	)

	engine.voxel_engine_request_frame(
		voxel_engine,
		engine.app.currentTimelineValue,
		engine.app.frameIndex,
		engine.chunk_coordinate_from_world(player.camera.position),
	)
}

prepare_frame :: proc() -> (frame_plan: engine.FramePlan) {

	snapshot: engine.WorldSnapshotMeta
	engine.ZoneN("prepare_frame")
	{
		engine.ZoneN("wait_timeline")
		wait_start := glfw.GetTime()
		frame_plan.signal_value = engine.WaitTimelineSemaphore()
		engine.telemetry_collect_graphics(engine.app.frameIndex)
		engine.tracing_gpu_collect_graphics()
		engine.tracing_gpu_collect_async_compute()
		if engine.TracingIsConnected() {
			wait_end := glfw.GetTime()
			engine.tracing_plot_wait_timeline(wait_end - wait_start)
		}
	}
	{
		engine.ZoneN("acquire_image")
		frame_plan.frame_resource = engine.AcquireFrameResource()
		acquired: bool
		frame_plan.swapchain_frame, acquired = engine.AcquireNextImage()
		if !acquired {
			engine.CancelFrameReservation()
			frame_plan.skip_frame = true
			return
		}
	}


	{
		engine.ZoneN("publish_visible")
		camera_chunk := engine.chunk_coordinate_from_world(player.camera.position)
		snapshot = engine.voxel_engine_consume_snapshot(
			voxel_engine,
			frame_plan.signal_value,
			engine.app.frameIndex,
			camera_chunk,
		)
		frame_plan.visible_count = snapshot.visible_count
		frame_plan.coarse_visible_count = snapshot.coarse_visible_count
		frame_plan.compute_wait_value = snapshot.compute_value
		frame_plan.coarse_compute_wait_value = snapshot.coarse_compute_value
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
		engine.ui_hud_frame_build(
			frame_plan.visible_count + frame_plan.coarse_visible_count,
			snapshot.loaded_count,
		)
	}

	{
		engine.ZoneN("edit_flush")
		frame_plan.edit_job_count = engine.edit_ring_write(
			voxel_engine,
			engine.app.frameIndex,
			frame_plan.signal_value,
		)
		frame_plan.light_job_count = engine.light_ring_write(voxel_engine, engine.app.frameIndex)
	}
	return
}

render_graph_submit :: proc(frame_plan: ^engine.FramePlan) {
	submit_plan: engine.RenderGraphSubmitPlan
	engine.ZoneN("render_graph")
	{
		engine.ZoneN("render_graph_build_execute")
		submit_plan = engine.render_graph_build_and_execute(
			frame_plan.frame_resource,
			player.camera.position,
			frame_plan.visible_count,
			frame_plan.coarse_visible_count,
			engine.app.frameIndex,
			frame_plan.edit_job_count,
			frame_plan.light_job_count,
			frame_plan.swapchain_frame,
		)
	}
	{
		engine.ZoneN("render_graph_submit")
		engine.render_graph_submit_frame(
			frame_plan.frame_resource,
			frame_plan.swapchain_frame,
			submit_plan,
			frame_plan.signal_value,
			frame_plan.compute_wait_value,
			frame_plan.coarse_compute_wait_value,
		)
	}
}


setup_player :: proc() {
	voxel_engine = engine.voxel_engine_init()
	player = engine.player_create(voxel_engine, glm.vec3{32, 75, 60})
	engine.voxel_engine_set_view_camera(voxel_engine, &player.camera)
}

exit_application :: proc() {
	log.info("Exiting application")

	engine.player_destroy(voxel_engine, &player)
	engine.voxel_engine_destroy(voxel_engine)
	engine.assets_destroy()
	if !engine.full_teardown {
		engine.events_flush()
		engine.voxel_engine_stop_workers(voxel_engine)
		engine.TracingShutdown(false)
		log.info(
			"fast-exit: teardown Vulkan pulado (SO reclaim; use --full-teardown para teardown completo)",
		)
		os.exit(0)
	}
}

emit_telemetry :: proc(frame_plan: ^engine.FramePlan) {
	if engine.TracingIsConnected() {
		engine.PlotInt("visible_chunks", i64(frame_plan.visible_count))
		engine.PlotInt("coarse_visible_chunks", i64(frame_plan.coarse_visible_count))
		engine.PlotInt("work_items", i64(voxel_engine.update_appended_tasks))
		engine.PlotInt("empty_chunks", i64(voxel_engine.empty_chunks_active))
	}
}
