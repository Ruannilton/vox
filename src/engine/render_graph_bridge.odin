package engine

import "core:c"
import "core:log"
import "core:strings"
import "core:time"
import vk "vendor:vulkan"
import fg "../framegraph"

TELEMETRY_TAG_NONE :: u32(0)
TELEMETRY_TAG_APPLY_EDITS :: u32(1)
TELEMETRY_TAG_BUILD_WORK_QUEUE :: u32(2)
TELEMETRY_TAG_FINALIZE_WORK_QUEUE :: u32(3)
TELEMETRY_TAG_MESH_DRAW_BEGIN :: u32(4)
TELEMETRY_TAG_MESH_DRAW_END :: u32(5)

VoxelFrameGraphContext :: struct {
	frame_index:               u32,
	camera_position:           [3]f32,
	view_projection:           matrix[4, 4]f32,
	visible_count:             u32,
	coarse_visible_count:      u32,
	edit_job_count:            u32,
	light_job_count:           u32,
	hiz_active:                bool,
	gi_active:                 bool,
	has_world:                 bool,
	swapchain_frame:           SwapChainFrameData,
	render_extent:             vk.Extent2D,
	bound_sets:                [4]vk.DescriptorSet,
	dynamic_offsets:           [4]u32,
	push_constants:            VoxelPushConstants,
	coarse_push_constants:     VoxelPushConstants,
	state_offset:              vk.DeviceSize,
	heavy_state_offset:        vk.DeviceSize,
	coarse_state_offset:       vk.DeviceSize,
	rejected_offsets:          [6]vk.DeviceSize,
	rt_history_index:          u32,
	entity_light_state_offset: vk.DeviceSize,
	entity_light_state_bytes:  vk.DeviceSize,
	occupancy_pool:            fg.Resource_Handle,
	material_plane_pool:       fg.Resource_Handle,
	chunk_headers:             fg.Resource_Handle,
	special_voxel_records:     fg.Resource_Handle,
	chunk_emitter_masks:       fg.Resource_Handle,
	edit_results:              fg.Resource_Handle,
	light_pool:                fg.Resource_Handle,
	work_queue:                fg.Resource_Handle,
	coarse_work_queue:         fg.Resource_Handle,
	heavy_queue_state:         fg.Resource_Handle,
	heavy_queue_items:         fg.Resource_Handle,
	heavy_queue_readback:      fg.Resource_Handle,
	rejected_full_chunks:      fg.Resource_Handle,
	rejected_full_bricks:      fg.Resource_Handle,
	rejected_coarse_chunks:    fg.Resource_Handle,
	rejected_coarse_regions:   fg.Resource_Handle,
	rejected_heavy_chunks:     fg.Resource_Handle,
	rejected_heavy_items:      fg.Resource_Handle,
	hiz_pyramid:               fg.Resource_Handle,
	depth_buffer:              fg.Resource_Handle,
	gbuffer0:                  fg.Resource_Handle,
	gbuffer1:                  fg.Resource_Handle,
	gbuffer2:                  fg.Resource_Handle,
	rt_radiance:               fg.Resource_Handle,
	rt_history_in:             fg.Resource_Handle,
	rt_history_out:            fg.Resource_Handle,
	rt_filtered_output:        fg.Resource_Handle,
	direct_radiance:           fg.Resource_Handle,
	direct_filtered:           fg.Resource_Handle,
	swapchain:                 fg.Resource_Handle,
	entity_light_state:        fg.Resource_Handle,
	entity_light_readback:     fg.Resource_Handle,
	entity_light_instances:    fg.Resource_Handle,
	entity_light_id_table:     fg.Resource_Handle,
	entity_light_grid_headers: fg.Resource_Handle,
	entity_light_grid_indices: fg.Resource_Handle,
	di_reservoirs_a:           fg.Resource_Handle,
	di_reservoirs_b:           fg.Resource_Handle,
}

RenderGraphSubmitPlan :: struct {
	has_async_compute:               bool,
	split_graphics:                  bool,
	inter_frame_async_wait_required: bool,
}

@(private="file")
RenderGraphHookState :: struct {
	frame_index: u32,
	frame_graph: ^fg.Frame_Graph,
}

@(private)
render_graph_transient_pool: fg.Transient_Resource_Pool
@(private)
render_graph_descriptor_generation: u64

render_graph_init :: proc() {
	fg.transient_pool_init(
		&render_graph_transient_pool,
		fg.Transient_Pool_Config {
			device                       = app.vkDevice,
			allocator                    = app.vmaAllocator,
			graphics_family              = app.queues[.Graphics].familyIndex,
			compute_family               = app.queues[.Compute].familyIndex,
			has_async_compute            = app.async_frame_graph_enabled,
			enable_buffer_device_address = app.device_buffer_device_address_supported,
			on_vram_alloc                = on_transient_vram_alloc,
			on_vram_free                 = on_transient_vram_free,
			on_before_invalidate         = gpu_device_wait_idle,
		},
	)
	render_graph_transient_pool.cached_extent = vk.Extent2D{app.presentation.width, app.presentation.height}
	render_graph_descriptor_generation = 0
}

render_graph_invalidate :: proc(new_extent: vk.Extent2D) {
	fg.transient_pool_invalidate(&render_graph_transient_pool, new_extent)
	render_graph_descriptor_generation = 0
}

render_graph_destroy :: proc() {
	fg.transient_pool_destroy(&render_graph_transient_pool)
	render_graph_descriptor_generation = 0
}

render_graph_build_and_execute :: proc(
	frame_resource: ^FrameResource,
	camera_position: [3]f32,
	visible_count: u32,
	coarse_visible_count: u32,
	frame_index: u32,
	edit_job_count: u32,
	light_job_count: u32,
	swapchain_frame: SwapChainFrameData,
) -> (plan: RenderGraphSubmitPlan) {
	view_projection: matrix[4, 4]f32 = camera_get_view_projection(active_ve.view_camera)

	if !config.occlusion_hiz {
		voxel_hiz.hiz_valid = false
	} else if voxel_hiz.hiz_valid {
		camera_delta := camera_position - voxel_hiz.previous_camera_position
		camera_delta_squared := camera_delta.x * camera_delta.x + camera_delta.y * camera_delta.y + camera_delta.z * camera_delta.z
		if camera_delta_squared > RT_CAMERA_CUT_DISTANCE_SQUARED {
			voxel_hiz.hiz_valid = false
		}
	}
	hiz_active := config.occlusion_hiz && voxel_hiz.hiz_valid
	voxel_hiz_update_globals(frame_index, hiz_active)
	if TracingIsConnected() {
		PlotInt("hiz_valid", i64(1 if hiz_active else 0))
	}

	has_world := visible_count > 0 || coarse_visible_count > 0
	if has_world && voxel_gpu.heavy_queue_readback_mapped != nil {
		readback_base := int(frame_index) * WORK_QUEUE_STATE_WORDS
		heavy_append_count := voxel_gpu.heavy_queue_readback_mapped[readback_base + WORK_QUEUE_APPEND_COUNT_WORD]
		heavy_overflow := voxel_gpu.heavy_queue_readback_mapped[readback_base + WORK_QUEUE_OVERFLOW_WORD]
		voxel_gpu.heavy_queue_overflowed = heavy_overflow != 0
		if voxel_gpu.heavy_queue_overflowed && !voxel_gpu.heavy_queue_overflow_logged {
			log.warnf(
				"Overflow na fila heavy: {} itens solicitados (capacidade {})",
				heavy_append_count,
				HEAVY_QUEUE_CAPACITY,
			)
			voxel_gpu.heavy_queue_overflow_logged = true
		} else if !voxel_gpu.heavy_queue_overflowed {
			voxel_gpu.heavy_queue_overflow_logged = false
		}
		if TracingIsConnected() {
			PlotInt("heavy_queue_items", i64(heavy_append_count))
			PlotInt("heavy_queue_overflow", i64(heavy_overflow))
		}
	}

	if has_world {
		if voxel_rt.history_valid {
			camera_delta := camera_position - voxel_rt.previous_camera_position
			camera_delta_squared := camera_delta.x * camera_delta.x + camera_delta.y * camera_delta.y + camera_delta.z * camera_delta.z
			if camera_delta_squared > RT_CAMERA_CUT_DISTANCE_SQUARED {
				voxel_rt.history_valid = false
			}
		}
		if TracingIsConnected() {
			PlotInt("gi_history_valid", i64(1 if voxel_rt.history_valid else 0))
		}
		rt_update_globals(frame_index)
	}

	frame_slot := frame_index % config.frames_in_flight
	highlight_offset := u32(voxel_gpu.target_highlight_alignment) * frame_index
	light_offset := u32(voxel_gpu.light_globals_alignment) * frame_index
	rt_offset := u32(voxel_rt.rt_globals_alignment) * frame_slot
	hiz_offset := u32(voxel_hiz.globals_alignment) * frame_slot

	history_in_image := voxel_rt.history_b
	history_out_image := voxel_rt.history_a
	if voxel_rt.history_index == 0 {
		history_in_image = voxel_rt.history_a
		history_out_image = voxel_rt.history_b
	}

	render_extent := vk.Extent2D{app.presentation.width, app.presentation.height}
	screen_extent := vk.Extent3D{app.presentation.width, app.presentation.height, 1}

	ctx := VoxelFrameGraphContext {
		frame_index               = frame_index,
		camera_position           = camera_position,
		view_projection           = view_projection,
		visible_count             = visible_count,
		coarse_visible_count      = coarse_visible_count,
		edit_job_count            = edit_job_count,
		light_job_count           = light_job_count,
		hiz_active                = hiz_active,
		gi_active                 = voxel_rt.gi_enabled && config.path_tracing_radius > 0,
		has_world                 = has_world,
		swapchain_frame           = swapchain_frame,
		render_extent             = render_extent,
		bound_sets                = {voxel_gpu.descriptor_set, voxel_gpu.descriptor_set_rt, voxel_hiz.descriptor_set, voxel_entity_light.descriptor_set},
		dynamic_offsets           = {highlight_offset, light_offset, rt_offset, hiz_offset},
		push_constants            = {
			view_projection_matrix = view_projection,
			camera_position        = camera_position,
			visible_chunk_offset   = frame_index * config.visible_capacity,
			batch_job_offset       = frame_index * config.coarse_visible_capacity,
			edit_job_offset        = frame_index * MAX_EDIT_JOBS_PER_FLUSH,
			visible_chunk_capacity = config.visible_capacity,
		},
		coarse_push_constants     = {
			view_projection_matrix = view_projection,
			camera_position        = camera_position,
			batch_job_offset       = frame_index * config.coarse_visible_capacity,
			edit_job_offset        = frame_index * config.coarse_work_queue_slot_words,
			visible_chunk_capacity = config.coarse_visible_capacity,
		},
		state_offset              = vk.DeviceSize(frame_index * config.work_queue_slot_words * size_of(u32)),
		heavy_state_offset        = vk.DeviceSize(u64(frame_index) * u64(WORK_QUEUE_STATE_WORDS) * size_of(u32)),
		coarse_state_offset       = vk.DeviceSize(u64(frame_index) * u64(config.coarse_work_queue_slot_words) * size_of(u32)),
		rejected_offsets          = voxel_hiz_rejected_slot_offsets(frame_index),
		rt_history_index          = voxel_rt.history_index,
		entity_light_state_offset = vk.DeviceSize(u64(frame_slot) * u64(LIGHT_STATE_WORDS_PER_FRAME) * size_of(u32)),
		entity_light_state_bytes  = vk.DeviceSize(u64(LIGHT_STATE_WORDS_PER_FRAME) * size_of(u32)),
	}

	frame_graph: fg.Frame_Graph
	fg.frame_graph_begin_frame(&frame_graph, app.async_frame_graph_enabled, &render_graph_transient_pool)

	ctx.occupancy_pool = fg.frame_graph_import_buffer(&frame_graph, "occupancy_pool", voxel_gpu.occupancy_pool.handle)
	ctx.material_plane_pool = fg.frame_graph_import_buffer(&frame_graph, "material_plane_pool", voxel_gpu.material_plane_pool.handle)
	ctx.chunk_headers = fg.frame_graph_import_buffer(&frame_graph, "chunk_headers", voxel_gpu.chunk_headers.handle)
	ctx.special_voxel_records = fg.frame_graph_import_buffer(&frame_graph, "special_voxel_records", voxel_gpu.special_voxel_records.handle)
	ctx.chunk_emitter_masks = fg.frame_graph_import_buffer(&frame_graph, "chunk_emitter_masks", voxel_gpu.chunk_emitter_masks.handle)
	ctx.edit_results = fg.frame_graph_import_buffer(&frame_graph, "edit_results", voxel_gpu.edit_results.handle)
	light_pool_handle := voxel_gpu.light_pool.handle if config.legacy_block_light else voxel_gpu.dummy_buffer.handle
	ctx.light_pool = fg.frame_graph_import_buffer(&frame_graph, "light_pool", light_pool_handle)

	ctx.work_queue = fg.frame_graph_import_buffer(&frame_graph, "work_queue", voxel_gpu.work_queue.handle)
	ctx.coarse_work_queue = fg.frame_graph_import_buffer(&frame_graph, "coarse_work_queue", voxel_gpu.coarse_work_queue.handle)
	ctx.heavy_queue_state = fg.frame_graph_import_buffer(&frame_graph, "heavy_queue_state", voxel_gpu.heavy_queue_state.handle)
	ctx.heavy_queue_items = fg.frame_graph_import_buffer(&frame_graph, "heavy_queue_items", voxel_gpu.heavy_queue_items.handle)
	ctx.heavy_queue_readback = fg.frame_graph_import_buffer(&frame_graph, "heavy_queue_readback", voxel_gpu.heavy_queue_readback.handle)

	rejected_buffer_usage := vk.BufferUsageFlags{.STORAGE_BUFFER, .INDIRECT_BUFFER, .TRANSFER_DST, .TRANSFER_SRC}
	frames_count := u64(config.frames_in_flight)
	ctx.rejected_full_chunks = fg.frame_graph_create_buffer(
		&frame_graph,
		"rejected_full_chunks",
		fg.Buffer_Desc {
			size  = vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.visible_capacity)) * size_of(u32)),
			usage = rejected_buffer_usage,
		},
	)
	ctx.rejected_full_bricks = fg.frame_graph_create_buffer(
		&frame_graph,
		"rejected_full_bricks",
		fg.Buffer_Desc {
			size  = vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.visible_capacity) * u64(BRICKS_PER_CHUNK)) * size_of(u32)),
			usage = rejected_buffer_usage,
		},
	)
	ctx.rejected_coarse_chunks = fg.frame_graph_create_buffer(
		&frame_graph,
		"rejected_coarse_chunks",
		fg.Buffer_Desc {
			size  = vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.coarse_visible_capacity)) * size_of(u32)),
			usage = rejected_buffer_usage,
		},
	)
	ctx.rejected_coarse_regions = fg.frame_graph_create_buffer(
		&frame_graph,
		"rejected_coarse_regions",
		fg.Buffer_Desc {
			size  = vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.coarse_visible_capacity) * u64(COARSE_REGIONS_PER_CHUNK)) * size_of(u32)),
			usage = rejected_buffer_usage,
		},
	)
	ctx.rejected_heavy_chunks = fg.frame_graph_create_buffer(
		&frame_graph,
		"rejected_heavy_chunks",
		fg.Buffer_Desc {
			size  = vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.visible_capacity)) * size_of(u32)),
			usage = rejected_buffer_usage,
		},
	)
	ctx.rejected_heavy_items = fg.frame_graph_create_buffer(
		&frame_graph,
		"rejected_heavy_items",
		fg.Buffer_Desc {
			size  = vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) * size_of(u32) + u64(HEAVY_QUEUE_CAPACITY) * size_of(HeavyWorkItem))),
			usage = rejected_buffer_usage,
		},
	)

	hiz_extent := vk.Extent3D{max(voxel_hiz.pyramid_width, 1), max(voxel_hiz.pyramid_height, 1), 1}
	ctx.hiz_pyramid = fg.frame_graph_import_image(
		&frame_graph,
		"hiz_pyramid",
		voxel_hiz.pyramid_image,
		voxel_hiz.pyramid_view,
		.R32_SFLOAT,
		hiz_extent,
		{.COLOR},
		voxel_hiz.pyramid_current_layout,
		max(voxel_hiz.pyramid_mip_levels, 1),
		1,
		{.COMPUTE_SHADER},
	)

	ctx.depth_buffer = fg.frame_graph_create_image(
		&frame_graph,
		"depth_buffer",
		fg.Image_Desc {
			extent       = screen_extent,
			format       = app.depthBuffer.format,
			usage        = {.DEPTH_STENCIL_ATTACHMENT, .SAMPLED},
			aspect       = {.DEPTH},
			mip_levels   = 1,
			array_layers = 1,
		},
	)
	ctx.gbuffer0 = fg.frame_graph_create_image(
		&frame_graph,
		"gbuffer0",
		fg.Image_Desc{extent = screen_extent, format = RT_GBUFFER0_FORMAT, usage = RT_IMAGE_USAGE_GBUFFER, aspect = {.COLOR}, mip_levels = 1, array_layers = 1},
	)
	ctx.gbuffer1 = fg.frame_graph_create_image(
		&frame_graph,
		"gbuffer1",
		fg.Image_Desc{extent = screen_extent, format = RT_GBUFFER1_FORMAT, usage = RT_IMAGE_USAGE_GBUFFER, aspect = {.COLOR}, mip_levels = 1, array_layers = 1},
	)
	ctx.gbuffer2 = fg.frame_graph_create_image(
		&frame_graph,
		"gbuffer2",
		fg.Image_Desc{extent = screen_extent, format = RT_GBUFFER2_FORMAT, usage = RT_IMAGE_USAGE_GBUFFER, aspect = {.COLOR}, mip_levels = 1, array_layers = 1},
	)

	ctx.rt_radiance = fg.frame_graph_create_image(
		&frame_graph,
		"rt_radiance",
		fg.Image_Desc{extent = screen_extent, format = RT_HDR_FORMAT, usage = RT_IMAGE_USAGE_RT, aspect = {.COLOR}, mip_levels = 1, array_layers = 1},
	)
	ctx.rt_history_in = fg.frame_graph_import_image(&frame_graph, "rt_history_in", history_in_image.image, history_in_image.view, RT_HDR_FORMAT, screen_extent, {.COLOR}, .GENERAL, 1, 1, {.COMPUTE_SHADER})
	ctx.rt_history_out = fg.frame_graph_import_image(&frame_graph, "rt_history_out", history_out_image.image, history_out_image.view, RT_HDR_FORMAT, screen_extent, {.COLOR}, .GENERAL, 1, 1, {.COMPUTE_SHADER})
	ctx.rt_filtered_output = fg.frame_graph_create_image(
		&frame_graph,
		"rt_filtered_output",
		fg.Image_Desc{extent = screen_extent, format = RT_HDR_FORMAT, usage = RT_IMAGE_USAGE_RT, aspect = {.COLOR}, mip_levels = 1, array_layers = 1},
	)
	ctx.direct_radiance = fg.frame_graph_create_image(
		&frame_graph,
		"direct_radiance",
		fg.Image_Desc{extent = screen_extent, format = ENTITY_LIGHT_RADIANCE_FORMAT, usage = ENTITY_LIGHT_IMAGE_USAGE, aspect = {.COLOR}, mip_levels = 1, array_layers = 1},
	)
	ctx.direct_filtered = fg.frame_graph_create_image(
		&frame_graph,
		"direct_filtered",
		fg.Image_Desc{extent = screen_extent, format = ENTITY_LIGHT_RADIANCE_FORMAT, usage = ENTITY_LIGHT_IMAGE_USAGE, aspect = {.COLOR}, mip_levels = 1, array_layers = 1},
	)
	ctx.swapchain = fg.frame_graph_import_image(&frame_graph, "swapchain", swapchain_frame.image, swapchain_frame.image_view, app.presentation.format, screen_extent, {.COLOR}, .UNDEFINED, 1, 1, {.COLOR_ATTACHMENT_OUTPUT})

	ctx.entity_light_state = fg.frame_graph_import_buffer(&frame_graph, "entity_light_state", voxel_entity_light.light_state.handle)
	ctx.entity_light_readback = fg.frame_graph_import_buffer(&frame_graph, "entity_light_readback", voxel_entity_light.light_state_readback.handle)
	ctx.entity_light_instances = fg.frame_graph_create_buffer(
		&frame_graph,
		"entity_light_instances",
		fg.Buffer_Desc{size = vk.DeviceSize(u64(config.max_light_instances) * size_of(LightInstance)), usage = {.STORAGE_BUFFER}},
	)
	ctx.entity_light_id_table = fg.frame_graph_create_buffer(
		&frame_graph,
		"entity_light_id_table",
		fg.Buffer_Desc{size = vk.DeviceSize(u64(LIGHT_ID_TABLE_CAPACITY) * 2 * size_of(u32)), usage = {.STORAGE_BUFFER, .TRANSFER_DST}},
	)
	ctx.entity_light_grid_headers = fg.frame_graph_create_buffer(
		&frame_graph,
		"entity_light_grid_headers",
		fg.Buffer_Desc{size = vk.DeviceSize(u64(ENTITY_LIGHT_GRID_CELL_COUNT) * 2 * size_of(u32)), usage = {.STORAGE_BUFFER, .TRANSFER_DST}},
	)
	ctx.entity_light_grid_indices = fg.frame_graph_create_buffer(
		&frame_graph,
		"entity_light_grid_indices",
		fg.Buffer_Desc{size = vk.DeviceSize(u64(MAX_ENTITY_LIGHT_GRID_INDICES) * size_of(u32)), usage = {.STORAGE_BUFFER}},
	)
	ctx.di_reservoirs_a = fg.frame_graph_import_buffer(&frame_graph, "di_reservoirs_a", voxel_entity_light.di_reservoirs_a.handle)
	ctx.di_reservoirs_b = fg.frame_graph_import_buffer(&frame_graph, "di_reservoirs_b", voxel_entity_light.di_reservoirs_b.handle)

	render_graph_add_world_passes(&frame_graph, &ctx)
	render_graph_add_light_passes(&frame_graph, &ctx)
	render_graph_add_rt_passes(&frame_graph, &ctx)
	render_graph_add_ui_passes(&frame_graph, &ctx)

	compile_start := time.tick_now()
	compile_error := fg.frame_graph_compile(&frame_graph)
	if compile_error != .None {
		log.panicf("Frame Graph compile falhou: {}", compile_error)
	}
	compile_us := i64(time.duration_microseconds(time.tick_since(compile_start)))

	sync_transient_handles(&frame_graph, &ctx)
	if render_graph_transient_pool.generation != render_graph_descriptor_generation && has_world {
		gpu_device_wait_idle()
		rt_descriptor_set_write()
		hiz_descriptor_set_write_all()
		entity_light_descriptor_set_write()
		render_graph_descriptor_generation = render_graph_transient_pool.generation
	}

	if TracingIsConnected() {
		PlotInt("fg_compile_us", compile_us)
		PlotInt("fg_passes_total", i64(len(frame_graph.passes)))
		PlotInt("fg_passes_culled", i64(frame_graph.culled_pass_count))
		PlotInt("fg_barriers_count", i64(frame_graph.total_barriers))
		saved_bytes := i64(render_graph_transient_pool.unaliased_bytes) - i64(render_graph_transient_pool.aliased_bytes)
		if saved_bytes < 0 {
			saved_bytes = 0
		}
		PlotInt("fg_aliased_vram_saved_bytes", saved_bytes)
		PlotInt("fg_transient_blocks", i64(len(render_graph_transient_pool.memory_blocks)))
		PlotInt("fg_transient_aliased_bytes", i64(render_graph_transient_pool.aliased_bytes))
		PlotInt("fg_transient_unaliased_bytes", i64(render_graph_transient_pool.unaliased_bytes))
	}

	hook_state := RenderGraphHookState {
		frame_index = frame_index,
		frame_graph = &frame_graph,
	}
	hooks := fg.Executor_Hooks {
		on_pass_begin = on_render_graph_pass_begin,
		on_pass_end   = on_render_graph_pass_end,
		user_data     = &hook_state,
	}

	begin_command_info := vk.CommandBufferBeginInfo {
		sType = .COMMAND_BUFFER_BEGIN_INFO,
		flags = {.ONE_TIME_SUBMIT},
	}
	pre_join_cmd := frame_resource.vkCommandBuffer
	vk_check(vk.ResetCommandPool(app.vkDevice, frame_resource.vkCommandPool, {}))
	vk_check(vk.BeginCommandBuffer(pre_join_cmd, &begin_command_info))
	tracing_gpu_record_context(pre_join_cmd, TRACING_GPU_CONTEXT_GRAPHICS)

	gfx_pool := telemetry.gfx_pools[frame_index]
	telemetry_reset_pool(pre_join_cmd, gfx_pool, TELEMETRY_GFX_QUERY_COUNT)
	telemetry_timestamp_begin(pre_join_cmd, gfx_pool, 0)

	use_async_split := frame_graph.has_async_compute && len(frame_graph.async_compute_order) > 0
	if use_async_split {
		join_index := fg.frame_graph_find_first_cross_queue_consumer_index(&frame_graph)
		split_graphics := join_index < len(frame_graph.graphics_order)

		fg.frame_graph_execute_graphics_range(&frame_graph, pre_join_cmd, 0, join_index, hooks)
		if split_graphics {
			vk_check(vk.EndCommandBuffer(pre_join_cmd))
			post_join_cmd := frame_resource.vkPostJoinCommandBuffer
			vk_check(vk.BeginCommandBuffer(post_join_cmd, &begin_command_info))
			fg.frame_graph_execute_graphics_range(
				&frame_graph,
				post_join_cmd,
				join_index,
				len(frame_graph.graphics_order),
				hooks,
			)
			telemetry_timestamp_end(post_join_cmd, gfx_pool, 1)
			vk_check(vk.EndCommandBuffer(post_join_cmd))
		} else {
			telemetry_timestamp_end(pre_join_cmd, gfx_pool, 1)
			vk_check(vk.EndCommandBuffer(pre_join_cmd))
		}

		async_cmd := frame_resource.vkAsyncCommandBuffer
		vk_check(vk.ResetCommandPool(app.vkDevice, frame_resource.vkAsyncCommandPool, {}))
		vk_check(vk.BeginCommandBuffer(async_cmd, &begin_command_info))
		tracing_gpu_record_context(async_cmd, TRACING_GPU_CONTEXT_ASYNC_COMPUTE)
		fg.frame_graph_execute_queue(&frame_graph, async_cmd, .Async_Compute, hooks)
		vk_check(vk.EndCommandBuffer(async_cmd))

		plan = RenderGraphSubmitPlan {
			has_async_compute               = true,
			split_graphics                  = split_graphics,
			inter_frame_async_wait_required = frame_graph.inter_frame_async_wait_required,
		}
	} else {
		fg.frame_graph_execute(&frame_graph, pre_join_cmd, hooks)
		telemetry_timestamp_end(pre_join_cmd, gfx_pool, 1)
		vk_check(vk.EndCommandBuffer(pre_join_cmd))
	}

	if voxel_hiz.initialized {
		for pass_handle in frame_graph.execution_order {
			render_pass := &frame_graph.passes[pass_handle]
			for &image_barrier in render_pass.image_barriers {
				if image_barrier.image == voxel_hiz.pyramid_image {
					voxel_hiz.pyramid_current_layout = image_barrier.newLayout
				}
			}
		}
	}

	if has_world {
		voxel_hiz.previous_view_projection = view_projection
		voxel_hiz.previous_camera_position = camera_position
		voxel_hiz.hiz_valid = config.occlusion_hiz

		voxel_rt.previous_view_projection = view_projection
		voxel_rt.previous_camera_position = camera_position
		voxel_rt.history_valid = true
		voxel_rt.history_index = (voxel_rt.history_index + 1) % 2

		voxel_entity_light.previous_camera_position = camera_position
		voxel_entity_light.history_valid = config.lighting_direct_restir
		voxel_entity_light.history_index = (voxel_entity_light.history_index + 1) % 2
		voxel_entity_light.frames_recorded += 1
	} else {
		voxel_hiz.hiz_valid = false
	}
	return
}

@(private)
render_graph_bind_compute_descriptors :: proc(command_buffer: vk.CommandBuffer, ctx: ^VoxelFrameGraphContext) {
	vk.CmdBindDescriptorSets(
		command_buffer,
		.COMPUTE,
		app.computePipelineLayout,
		0,
		4,
		&ctx.bound_sets[0],
		4,
		&ctx.dynamic_offsets[0],
	)
}

@(private)
render_graph_bind_graphics_descriptors :: proc(command_buffer: vk.CommandBuffer, ctx: ^VoxelFrameGraphContext) {
	vk.CmdBindDescriptorSets(
		command_buffer,
		.GRAPHICS,
		app.graphicsPipelineLayout,
		0,
		4,
		&ctx.bound_sets[0],
		4,
		&ctx.dynamic_offsets[0],
	)
}

@(private="file")
on_render_graph_pass_begin :: proc(
	command_buffer: vk.CommandBuffer,
	pass: ^fg.Render_Pass_Node,
	user_data: rawptr,
) -> u64 {
	hook_state := cast(^RenderGraphHookState)user_data
	label := strings.clone_to_cstring(pass.name, context.temp_allocator)
	telemetry_begin_label(command_buffer, label)

	graphics_pool := telemetry.gfx_pools[hook_state.frame_index]
	switch pass.telemetry_tag {
	case TELEMETRY_TAG_APPLY_EDITS:
		telemetry_timestamp_begin(command_buffer, graphics_pool, 2)
	case TELEMETRY_TAG_BUILD_WORK_QUEUE:
		telemetry_timestamp_begin(command_buffer, graphics_pool, 4)
	case TELEMETRY_TAG_FINALIZE_WORK_QUEUE:
		telemetry_timestamp_begin(command_buffer, graphics_pool, 6)
	case TELEMETRY_TAG_MESH_DRAW_BEGIN:
		telemetry_timestamp_begin(command_buffer, graphics_pool, 8)
	}

	gpu_context := u8(TRACING_GPU_CONTEXT_ASYNC_COMPUTE) if (pass.queue == .Async_Compute && hook_state.frame_graph.has_async_compute) else u8(TRACING_GPU_CONTEXT_GRAPHICS)
	gpu_zone_query := tracing_gpu_zone_begin(command_buffer, gpu_context, pass.name)
	return u64(gpu_zone_query)
}

@(private="file")
on_render_graph_pass_end :: proc(
	command_buffer: vk.CommandBuffer,
	pass: ^fg.Render_Pass_Node,
	token: u64,
	user_data: rawptr,
) {
	hook_state := cast(^RenderGraphHookState)user_data
	gpu_context := u8(TRACING_GPU_CONTEXT_ASYNC_COMPUTE) if (pass.queue == .Async_Compute && hook_state.frame_graph.has_async_compute) else u8(TRACING_GPU_CONTEXT_GRAPHICS)
	tracing_gpu_zone_end(command_buffer, gpu_context, u16(token))

	graphics_pool := telemetry.gfx_pools[hook_state.frame_index]
	switch pass.telemetry_tag {
	case TELEMETRY_TAG_APPLY_EDITS:
		telemetry_timestamp_end(command_buffer, graphics_pool, 3)
	case TELEMETRY_TAG_BUILD_WORK_QUEUE:
		telemetry_timestamp_end(command_buffer, graphics_pool, 5)
	case TELEMETRY_TAG_FINALIZE_WORK_QUEUE:
		telemetry_timestamp_end(command_buffer, graphics_pool, 7)
	case TELEMETRY_TAG_MESH_DRAW_END:
		telemetry_timestamp_end(command_buffer, graphics_pool, 9)
	}

	telemetry_end_label(command_buffer)
}

@(private="file")
on_transient_vram_alloc :: proc(allocation_pointer: rawptr, memory_size: u64) {
	tracing_vram_alloc(allocation_pointer, c.size_t(memory_size))
}

@(private="file")
on_transient_vram_free :: proc(allocation_pointer: rawptr) {
	tracing_vram_free(allocation_pointer)
}

@(private="file")
sync_transient_handles :: proc(frame_graph: ^fg.Frame_Graph, ctx: ^VoxelFrameGraphContext) {
	app.depthBuffer.vkImage = fg.frame_graph_get_vk_image(frame_graph, ctx.depth_buffer)
	app.depthBuffer.vkImageView = fg.frame_graph_get_vk_image_view(frame_graph, ctx.depth_buffer)

	voxel_rt.gbuffer0.image = fg.frame_graph_get_vk_image(frame_graph, ctx.gbuffer0)
	voxel_rt.gbuffer0.view = fg.frame_graph_get_vk_image_view(frame_graph, ctx.gbuffer0)
	voxel_rt.gbuffer1.image = fg.frame_graph_get_vk_image(frame_graph, ctx.gbuffer1)
	voxel_rt.gbuffer1.view = fg.frame_graph_get_vk_image_view(frame_graph, ctx.gbuffer1)
	voxel_rt.gbuffer2.image = fg.frame_graph_get_vk_image(frame_graph, ctx.gbuffer2)
	voxel_rt.gbuffer2.view = fg.frame_graph_get_vk_image_view(frame_graph, ctx.gbuffer2)
	voxel_rt.radiance.image = fg.frame_graph_get_vk_image(frame_graph, ctx.rt_radiance)
	voxel_rt.radiance.view = fg.frame_graph_get_vk_image_view(frame_graph, ctx.rt_radiance)
	voxel_rt.filtered_output.image = fg.frame_graph_get_vk_image(frame_graph, ctx.rt_filtered_output)
	voxel_rt.filtered_output.view = fg.frame_graph_get_vk_image_view(frame_graph, ctx.rt_filtered_output)

	voxel_hiz.rejected_full_chunks.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.rejected_full_chunks)
	voxel_hiz.rejected_full_bricks.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.rejected_full_bricks)
	voxel_hiz.rejected_coarse_chunks.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.rejected_coarse_chunks)
	voxel_hiz.rejected_coarse_regions.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.rejected_coarse_regions)
	voxel_hiz.rejected_heavy_chunks.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.rejected_heavy_chunks)
	voxel_hiz.rejected_heavy_items.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.rejected_heavy_items)

	voxel_entity_light.light_instances.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.entity_light_instances)
	voxel_entity_light.light_id_table.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.entity_light_id_table)
	voxel_entity_light.light_grid_headers.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.entity_light_grid_headers)
	voxel_entity_light.light_grid_indices.handle = fg.frame_graph_get_vk_buffer(frame_graph, ctx.entity_light_grid_indices)
	voxel_entity_light.direct_radiance.image = fg.frame_graph_get_vk_image(frame_graph, ctx.direct_radiance)
	voxel_entity_light.direct_radiance.view = fg.frame_graph_get_vk_image_view(frame_graph, ctx.direct_radiance)
	voxel_entity_light.direct_filtered.image = fg.frame_graph_get_vk_image(frame_graph, ctx.direct_filtered)
	voxel_entity_light.direct_filtered.view = fg.frame_graph_get_vk_image_view(frame_graph, ctx.direct_filtered)
}
