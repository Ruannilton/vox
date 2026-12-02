package framegraph

import "core:fmt"
import "core:testing"
import vk "vendor:vulkan"

Hook_Trace_Entry :: struct {
	pass_name: string,
	phase:     string,
	token:     u64,
}

Hook_Trace_Context :: struct {
	entries:    [dynamic]Hook_Trace_Entry,
	next_token: u64,
}

@(test)
test_topological_order_and_versioning :: proc(test_context: ^testing.T) {
	defer free_all(context.temp_allocator)

	frame_graph: Frame_Graph
	frame_graph_begin_frame(&frame_graph)

	work_buffer_v0 := frame_graph_create_buffer(
		&frame_graph,
		"work_buffer",
		Buffer_Desc{size = 1024, usage = {.STORAGE_BUFFER}},
	)
	swapchain_v0 := frame_graph_import_image(
		&frame_graph,
		"swapchain",
		vk.Image(1),
		vk.ImageView(1),
		.B8G8R8A8_SRGB,
		vk.Extent3D{width = 1920, height = 1080, depth = 1},
	)

	pass_c := frame_graph_add_graphics_pass(&frame_graph, "pass_c", vk.Extent2D{width = 1920, height = 1080})
	pass_b := frame_graph_add_pass(&frame_graph, "pass_b")
	pass_a := frame_graph_add_pass(&frame_graph, "pass_a")

	work_buffer_v1 := frame_graph_write(&frame_graph, pass_a, work_buffer_v0, .Compute_Write)
	work_buffer_v2 := frame_graph_read_write(&frame_graph, pass_b, work_buffer_v1, .Compute_Read_Write)
	frame_graph_read(&frame_graph, pass_c, work_buffer_v2, .Fragment_Read)
	swapchain_v1 := frame_graph_attach_color(&frame_graph, pass_c, swapchain_v0)
	frame_graph_set_backbuffer_target(&frame_graph, swapchain_v1)

	compile_error := frame_graph_compile(&frame_graph)
	testing.expect(
		test_context,
		compile_error == .None,
		fmt.tprintf("expected .None compile result, got %v", compile_error),
	)
	testing.expect_value(test_context, len(frame_graph.execution_order), 3)
	testing.expect_value(test_context, frame_graph.execution_order[0], pass_a)
	testing.expect_value(test_context, frame_graph.execution_order[1], pass_b)
	testing.expect_value(test_context, frame_graph.execution_order[2], pass_c)

	virtual_v0 := frame_graph.virtual_resources[work_buffer_v0]
	virtual_v1 := frame_graph.virtual_resources[work_buffer_v1]
	virtual_v2 := frame_graph.virtual_resources[work_buffer_v2]
	testing.expect_value(test_context, virtual_v0.version, u32(0))
	testing.expect_value(test_context, virtual_v1.version, u32(1))
	testing.expect_value(test_context, virtual_v2.version, u32(2))
	testing.expect_value(test_context, virtual_v1.physical_id, virtual_v0.physical_id)
	testing.expect_value(test_context, virtual_v2.physical_id, virtual_v0.physical_id)
}

@(test)
test_cycle_detection :: proc(test_context: ^testing.T) {
	defer free_all(context.temp_allocator)

	frame_graph: Frame_Graph
	frame_graph_begin_frame(&frame_graph)

	resource_a_v0 := frame_graph_create_buffer(
		&frame_graph,
		"resource_a",
		Buffer_Desc{size = 256, usage = {.STORAGE_BUFFER}},
	)
	resource_b_v0 := frame_graph_create_buffer(
		&frame_graph,
		"resource_b",
		Buffer_Desc{size = 256, usage = {.STORAGE_BUFFER}},
	)

	pass_1 := frame_graph_add_pass(&frame_graph, "pass_1")
	pass_2 := frame_graph_add_pass(&frame_graph, "pass_2")

	resource_b_v1 := frame_graph_write(&frame_graph, pass_1, resource_b_v0, .Compute_Write)
	frame_graph_read(&frame_graph, pass_2, resource_b_v1, .Compute_Read)
	resource_a_v1 := frame_graph_write(&frame_graph, pass_2, resource_a_v0, .Compute_Write)
	frame_graph_read(&frame_graph, pass_1, resource_a_v1, .Compute_Read)

	frame_graph_set_backbuffer_target(&frame_graph, resource_a_v1)

	compile_error := frame_graph_compile(&frame_graph)
	testing.expect(
		test_context,
		compile_error == .Cycle_Detected,
		fmt.tprintf("expected .Cycle_Detected, got %v", compile_error),
	)
}

@(test)
test_pass_culling_and_side_effects :: proc(test_context: ^testing.T) {
	defer free_all(context.temp_allocator)

	frame_graph: Frame_Graph
	frame_graph_begin_frame(&frame_graph)

	rt_radiance := frame_graph_create_image(
		&frame_graph,
		"rt_radiance",
		Image_Desc{
			extent = vk.Extent3D{width = 1920, height = 1080, depth = 1},
			format = .R16G16B16A16_SFLOAT,
			usage  = {.STORAGE, .SAMPLED},
			aspect = {.COLOR},
		},
	)
	swapchain_v0 := frame_graph_import_image(
		&frame_graph,
		"swapchain",
		vk.Image(1),
		vk.ImageView(1),
		.B8G8R8A8_SRGB,
		vk.Extent3D{width = 1920, height = 1080, depth = 1},
	)

	rt_pass := frame_graph_add_pass(&frame_graph, "rt_pass")
	frame_graph_write(&frame_graph, rt_pass, rt_radiance, .Compute_Write)

	side_effect_pass := frame_graph_add_pass(
		&frame_graph,
		"side_effect_pass",
		has_side_effects = true,
	)

	composite_pass := frame_graph_add_graphics_pass(
		&frame_graph,
		"composite",
		vk.Extent2D{width = 1920, height = 1080},
	)
	swapchain_v1 := frame_graph_attach_color(&frame_graph, composite_pass, swapchain_v0)

	present_pass := frame_graph_add_pass(&frame_graph, "present")
	swapchain_v2 := frame_graph_read_write(&frame_graph, present_pass, swapchain_v1, .Present)
	frame_graph_set_backbuffer_target(&frame_graph, swapchain_v2)

	compile_error := frame_graph_compile(&frame_graph)
	testing.expect_value(test_context, compile_error, Compile_Error.None)
	testing.expect_value(test_context, frame_graph.passes[rt_pass].culled, true)
	testing.expect_value(test_context, frame_graph.passes[side_effect_pass].culled, false)
	testing.expect_value(test_context, frame_graph.passes[composite_pass].culled, false)
	testing.expect_value(test_context, frame_graph.passes[present_pass].culled, false)
	testing.expect_value(test_context, frame_graph.culled_pass_count, u32(1))
	testing.expect_value(test_context, len(frame_graph.execution_order), 3)
	testing.expect_value(
		test_context,
		frame_graph.execution_order[len(frame_graph.execution_order) - 1],
		present_pass,
	)
}

@(test)
test_ui_load_op_inference_clear_vs_load :: proc(test_context: ^testing.T) {
	defer free_all(context.temp_allocator)

	clear_graph: Frame_Graph
	frame_graph_begin_frame(&clear_graph)

	clear_swapchain_v0 := frame_graph_import_image(
		&clear_graph,
		"swapchain",
		vk.Image(1),
		vk.ImageView(1),
		.B8G8R8A8_SRGB,
		vk.Extent3D{width = 1920, height = 1080, depth = 1},
	)
	ui_only_pass := frame_graph_add_graphics_pass(
		&clear_graph,
		"ui_overlay",
		vk.Extent2D{width = 1920, height = 1080},
	)
	clear_swapchain_v1 := frame_graph_attach_color(
		&clear_graph,
		ui_only_pass,
		clear_swapchain_v0,
		load_op = .LOAD,
		store_op = .STORE,
		infer_load_op = true,
	)
	frame_graph_set_backbuffer_target(&clear_graph, clear_swapchain_v1)

	clear_compile_error := frame_graph_compile(&clear_graph)
	testing.expect_value(test_context, clear_compile_error, Compile_Error.None)
	testing.expect_value(
		test_context,
		clear_graph.passes[ui_only_pass].color_attachments[0].load_op,
		vk.AttachmentLoadOp.CLEAR,
	)

	load_graph: Frame_Graph
	frame_graph_begin_frame(&load_graph)

	load_swapchain_v0 := frame_graph_import_image(
		&load_graph,
		"swapchain",
		vk.Image(2),
		vk.ImageView(2),
		.B8G8R8A8_SRGB,
		vk.Extent3D{width = 1920, height = 1080, depth = 1},
	)
	composite_pass := frame_graph_add_graphics_pass(
		&load_graph,
		"composite",
		vk.Extent2D{width = 1920, height = 1080},
	)
	load_swapchain_v1 := frame_graph_attach_color(
		&load_graph,
		composite_pass,
		load_swapchain_v0,
		load_op = .CLEAR,
		store_op = .STORE,
	)

	ui_overlay_pass := frame_graph_add_graphics_pass(
		&load_graph,
		"ui_overlay",
		vk.Extent2D{width = 1920, height = 1080},
	)
	load_swapchain_v2 := frame_graph_attach_color(
		&load_graph,
		ui_overlay_pass,
		load_swapchain_v1,
		load_op = .CLEAR,
		store_op = .STORE,
		infer_load_op = true,
	)
	frame_graph_set_backbuffer_target(&load_graph, load_swapchain_v2)

	load_compile_error := frame_graph_compile(&load_graph)
	testing.expect_value(test_context, load_compile_error, Compile_Error.None)
	testing.expect_value(
		test_context,
		load_graph.passes[ui_overlay_pass].color_attachments[0].load_op,
		vk.AttachmentLoadOp.LOAD,
	)
}

@(test)
test_barrier_inference_rar_elision_and_layout_transitions :: proc(test_context: ^testing.T) {
	defer free_all(context.temp_allocator)

	frame_graph: Frame_Graph
	frame_graph_begin_frame(&frame_graph)

	shared_buffer_v0 := frame_graph_import_buffer(
		&frame_graph,
		"shared_buffer",
		vk.Buffer(100),
		4096,
	)
	swapchain_v0 := frame_graph_import_image(
		&frame_graph,
		"swapchain",
		vk.Image(200),
		vk.ImageView(201),
		.B8G8R8A8_SRGB,
		vk.Extent3D{width = 1920, height = 1080, depth = 1},
	)

	writer_pass := frame_graph_add_pass(&frame_graph, "writer")
	shared_buffer_v1 := frame_graph_write(&frame_graph, writer_pass, shared_buffer_v0, .Compute_Write)

	color_pass := frame_graph_add_graphics_pass(
		&frame_graph,
		"color_pass",
		vk.Extent2D{width = 1920, height = 1080},
	)
	swapchain_v1 := frame_graph_attach_color(&frame_graph, color_pass, swapchain_v0)

	reader_1 := frame_graph_add_pass(&frame_graph, "reader_1")
	frame_graph_read(&frame_graph, reader_1, shared_buffer_v1, .Compute_Read)
	swapchain_v2 := frame_graph_read_write(&frame_graph, reader_1, swapchain_v1, .Compute_Read_Write)

	reader_2 := frame_graph_add_pass(&frame_graph, "reader_2")
	frame_graph_read(&frame_graph, reader_2, shared_buffer_v1, .Compute_Read)
	frame_graph_read(&frame_graph, reader_2, swapchain_v2, .Compute_Read)

	present_pass := frame_graph_add_pass(&frame_graph, "present")
	swapchain_v3 := frame_graph_read_write(&frame_graph, present_pass, swapchain_v2, .Present)
	frame_graph_set_backbuffer_target(&frame_graph, swapchain_v3)

	compile_error := frame_graph_compile(&frame_graph)
	testing.expect_value(test_context, compile_error, Compile_Error.None)

	testing.expect_value(test_context, len(frame_graph.passes[reader_1].buffer_barriers), 1)
	testing.expect_value(test_context, len(frame_graph.passes[reader_2].buffer_barriers), 0)

	testing.expect_value(test_context, len(frame_graph.passes[reader_1].image_barriers), 1)
	testing.expect_value(
		test_context,
		frame_graph.passes[reader_1].image_barriers[0].oldLayout,
		vk.ImageLayout.COLOR_ATTACHMENT_OPTIMAL,
	)
	testing.expect_value(
		test_context,
		frame_graph.passes[reader_1].image_barriers[0].newLayout,
		vk.ImageLayout.GENERAL,
	)

	testing.expect_value(test_context, len(frame_graph.passes[present_pass].image_barriers), 1)
	testing.expect_value(
		test_context,
		frame_graph.passes[present_pass].image_barriers[0].oldLayout,
		vk.ImageLayout.GENERAL,
	)
	testing.expect_value(
		test_context,
		frame_graph.passes[present_pass].image_barriers[0].newLayout,
		vk.ImageLayout.PRESENT_SRC_KHR,
	)
}

@(test)
test_aliasing_cpu_packing_savings_and_undefined_layout :: proc(test_context: ^testing.T) {
	defer free_all(context.temp_allocator)

	frame_graph: Frame_Graph
	frame_graph_begin_frame(&frame_graph)

	extent_1080p := vk.Extent3D{width = 1920, height = 1080, depth = 1}

	hiz_rejected_chunks_v0 := frame_graph_create_buffer(
		&frame_graph,
		"hiz_rejected_chunks",
		Buffer_Desc{size = 4 * 1024 * 1024, usage = {.STORAGE_BUFFER}},
	)
	hiz_rejected_indirect_v0 := frame_graph_create_buffer(
		&frame_graph,
		"hiz_rejected_indirect",
		Buffer_Desc{size = 2 * 1024 * 1024, usage = {.STORAGE_BUFFER, .INDIRECT_BUFFER}},
	)
	light_grid_offsets_v0 := frame_graph_create_buffer(
		&frame_graph,
		"light_grid_offsets",
		Buffer_Desc{size = 4 * 1024 * 1024, usage = {.STORAGE_BUFFER}},
	)
	light_grid_indices_v0 := frame_graph_create_buffer(
		&frame_graph,
		"light_grid_indices",
		Buffer_Desc{size = 2 * 1024 * 1024, usage = {.STORAGE_BUFFER}},
	)

	depth_buffer_v0 := frame_graph_create_image(
		&frame_graph,
		"depth_buffer",
		Image_Desc{
			extent = extent_1080p,
			format = .D32_SFLOAT,
			usage  = {.DEPTH_STENCIL_ATTACHMENT, .SAMPLED},
			aspect = {.DEPTH},
		},
	)
	gbuffer0_v0 := frame_graph_create_image(
		&frame_graph,
		"gbuffer0",
		Image_Desc{
			extent = extent_1080p,
			format = .R32G32B32A32_SFLOAT,
			usage  = {.COLOR_ATTACHMENT, .SAMPLED},
			aspect = {.COLOR},
		},
	)
	gbuffer1_v0 := frame_graph_create_image(
		&frame_graph,
		"gbuffer1",
		Image_Desc{
			extent = extent_1080p,
			format = .R16G16B16A16_SFLOAT,
			usage  = {.COLOR_ATTACHMENT, .SAMPLED},
			aspect = {.COLOR},
		},
	)
	gbuffer2_v0 := frame_graph_create_image(
		&frame_graph,
		"gbuffer2",
		Image_Desc{
			extent = extent_1080p,
			format = .R8G8B8A8_UNORM,
			usage  = {.COLOR_ATTACHMENT, .SAMPLED},
			aspect = {.COLOR},
		},
	)
	radiance_v0 := frame_graph_create_image(
		&frame_graph,
		"radiance",
		Image_Desc{
			extent = extent_1080p,
			format = .R16G16B16A16_SFLOAT,
			usage  = {.STORAGE, .SAMPLED},
			aspect = {.COLOR},
		},
	)
	filtered_output_v0 := frame_graph_create_image(
		&frame_graph,
		"filtered_output",
		Image_Desc{
			extent = extent_1080p,
			format = .R16G16B16A16_SFLOAT,
			usage  = {.STORAGE, .SAMPLED},
			aspect = {.COLOR},
		},
	)
	direct_radiance_v0 := frame_graph_create_image(
		&frame_graph,
		"direct_radiance",
		Image_Desc{
			extent = extent_1080p,
			format = .R16G16B16A16_SFLOAT,
			usage  = {.STORAGE, .SAMPLED},
			aspect = {.COLOR},
		},
	)
	direct_filtered_v0 := frame_graph_create_image(
		&frame_graph,
		"direct_filtered",
		Image_Desc{
			extent = extent_1080p,
			format = .R16G16B16A16_SFLOAT,
			usage  = {.STORAGE, .SAMPLED},
			aspect = {.COLOR},
		},
	)
	swapchain_v0 := frame_graph_import_image(
		&frame_graph,
		"swapchain",
		vk.Image(300),
		vk.ImageView(301),
		.B8G8R8A8_SRGB,
		extent_1080p,
	)

	hiz_phase1_pass := frame_graph_add_pass(&frame_graph, "hiz_phase1")
	hiz_rejected_chunks_v1 := frame_graph_write(&frame_graph, hiz_phase1_pass, hiz_rejected_chunks_v0, .Compute_Write)
	hiz_rejected_indirect_v1 := frame_graph_write(&frame_graph, hiz_phase1_pass, hiz_rejected_indirect_v0, .Compute_Write)

	gbuffer_pass := frame_graph_add_graphics_pass(&frame_graph, "gbuffer_pass", vk.Extent2D{width = 1920, height = 1080})
	frame_graph_read(&frame_graph, gbuffer_pass, hiz_rejected_chunks_v1, .Mesh_Shader_Read)
	frame_graph_read(&frame_graph, gbuffer_pass, hiz_rejected_indirect_v1, .Indirect_Read)
	depth_buffer_v1 := frame_graph_attach_depth(&frame_graph, gbuffer_pass, depth_buffer_v0)
	gbuffer0_v1 := frame_graph_attach_color(&frame_graph, gbuffer_pass, gbuffer0_v0)
	gbuffer1_v1 := frame_graph_attach_color(&frame_graph, gbuffer_pass, gbuffer1_v0)
	gbuffer2_v1 := frame_graph_attach_color(&frame_graph, gbuffer_pass, gbuffer2_v0)

	light_grid_pass := frame_graph_add_pass(&frame_graph, "light_grid")
	light_grid_offsets_v1 := frame_graph_write(&frame_graph, light_grid_pass, light_grid_offsets_v0, .Compute_Write)
	light_grid_indices_v1 := frame_graph_write(&frame_graph, light_grid_pass, light_grid_indices_v0, .Compute_Write)

	rt_gi_pass := frame_graph_add_pass(&frame_graph, "rt_gi")
	frame_graph_read(&frame_graph, rt_gi_pass, depth_buffer_v1, .Depth_Sampled_Read)
	frame_graph_read(&frame_graph, rt_gi_pass, gbuffer0_v1, .Sampled_Read)
	frame_graph_read(&frame_graph, rt_gi_pass, gbuffer1_v1, .Sampled_Read)
	frame_graph_read(&frame_graph, rt_gi_pass, light_grid_offsets_v1, .Compute_Read)
	frame_graph_read(&frame_graph, rt_gi_pass, light_grid_indices_v1, .Compute_Read)
	radiance_v1 := frame_graph_write(&frame_graph, rt_gi_pass, radiance_v0, .Compute_Write)

	gi_denoise_pass := frame_graph_add_pass(&frame_graph, "gi_denoise")
	frame_graph_read(&frame_graph, gi_denoise_pass, radiance_v1, .Sampled_Read)
	frame_graph_read(&frame_graph, gi_denoise_pass, depth_buffer_v1, .Depth_Sampled_Read)
	frame_graph_read(&frame_graph, gi_denoise_pass, gbuffer1_v1, .Sampled_Read)
	filtered_output_v1 := frame_graph_write(&frame_graph, gi_denoise_pass, filtered_output_v0, .Compute_Write)

	direct_light_pass := frame_graph_add_pass(&frame_graph, "direct_light")
	frame_graph_read(&frame_graph, direct_light_pass, depth_buffer_v1, .Depth_Sampled_Read)
	frame_graph_read(&frame_graph, direct_light_pass, gbuffer1_v1, .Sampled_Read)
	frame_graph_read(&frame_graph, direct_light_pass, gbuffer2_v1, .Sampled_Read)
	frame_graph_read(&frame_graph, direct_light_pass, light_grid_offsets_v1, .Compute_Read)
	frame_graph_read(&frame_graph, direct_light_pass, light_grid_indices_v1, .Compute_Read)
	direct_radiance_v1 := frame_graph_write(&frame_graph, direct_light_pass, direct_radiance_v0, .Compute_Write)

	direct_denoise_pass := frame_graph_add_pass(&frame_graph, "direct_denoise")
	frame_graph_read(&frame_graph, direct_denoise_pass, direct_radiance_v1, .Sampled_Read)
	frame_graph_read(&frame_graph, direct_denoise_pass, depth_buffer_v1, .Depth_Sampled_Read)
	frame_graph_read(&frame_graph, direct_denoise_pass, gbuffer1_v1, .Sampled_Read)
	direct_filtered_v1 := frame_graph_write(&frame_graph, direct_denoise_pass, direct_filtered_v0, .Compute_Write)

	composite_pass := frame_graph_add_graphics_pass(&frame_graph, "composite", vk.Extent2D{width = 1920, height = 1080})
	frame_graph_read(&frame_graph, composite_pass, filtered_output_v1, .Sampled_Read)
	frame_graph_read(&frame_graph, composite_pass, direct_filtered_v1, .Sampled_Read)
	frame_graph_read(&frame_graph, composite_pass, gbuffer2_v1, .Sampled_Read)
	swapchain_v1 := frame_graph_attach_color(&frame_graph, composite_pass, swapchain_v0)
	frame_graph_set_backbuffer_target(&frame_graph, swapchain_v1)

	compile_error, blocks, unaliased_bytes, aliased_bytes := frame_graph_compile_with_cpu_aliasing(&frame_graph)
	testing.expect_value(test_context, compile_error, Compile_Error.None)
	testing.expect(test_context, len(blocks) > 0, "expected at least one aliased memory block")

	for block, block_index in blocks {
		for first_index in 0 ..< len(block.occupied_ranges) {
			first_range := block.occupied_ranges[first_index]
			for second_index in first_index + 1 ..< len(block.occupied_ranges) {
				second_range := block.occupied_ranges[second_index]
				overlaps := max(first_range[0], second_range[0]) <= min(first_range[1], second_range[1])
				testing.expect(
					test_context,
					!overlaps,
					fmt.tprintf(
						"block %d has overlapping ranges %v and %v",
						block_index,
						first_range,
						second_range,
					),
				)
			}
		}
	}

	testing.expect(
		test_context,
		aliased_bytes < unaliased_bytes * 80 / 100,
		fmt.tprintf(
			"expected >= 20%% savings, got aliased=%d unaliased=%d",
			aliased_bytes,
			unaliased_bytes,
		),
	)

	total_aliased_transitions: u32 = 0
	found_undefined_aliased_barrier := false
	for &pass_node in frame_graph.passes {
		if pass_node.aliased_image_transitions > 0 {
			total_aliased_transitions += pass_node.aliased_image_transitions
			for barrier in pass_node.image_barriers {
				if barrier.oldLayout == .UNDEFINED {
					found_undefined_aliased_barrier = true
				}
			}
		}
	}
	testing.expect(test_context, total_aliased_transitions > 0, "expected aliased_image_transitions > 0")
	testing.expect(
		test_context,
		found_undefined_aliased_barrier,
		"expected oldLayout == .UNDEFINED barrier on aliased owner change",
	)
}

@(test)
test_multi_queue_async_compute_and_fallback :: proc(test_context: ^testing.T) {
	defer free_all(context.temp_allocator)

	async_graph: Frame_Graph
	build_multi_queue_graph(&async_graph, has_async_compute = true)
	async_compile_error := frame_graph_compile(&async_graph)
	testing.expect_value(test_context, async_compile_error, Compile_Error.None)
	testing.expect_value(test_context, len(async_graph.async_compute_order), 2)
	testing.expect_value(test_context, len(async_graph.graphics_order), 1)
	testing.expect(
		test_context,
		len(async_graph.cross_queue_dependencies) > 0,
		"expected cross_queue_dependencies > 0 when async compute is enabled",
	)

	fallback_graph: Frame_Graph
	build_multi_queue_graph(&fallback_graph, has_async_compute = false)
	fallback_compile_error := frame_graph_compile(&fallback_graph)
	testing.expect_value(test_context, fallback_compile_error, Compile_Error.None)
	testing.expect_value(test_context, len(fallback_graph.async_compute_order), 0)
	testing.expect_value(test_context, len(fallback_graph.cross_queue_dependencies), 0)
	testing.expect_value(test_context, len(fallback_graph.graphics_order), 3)
}

@(test)
test_executor_dry_run_order_and_hooks :: proc(test_context: ^testing.T) {
	defer free_all(context.temp_allocator)

	trace_context := Hook_Trace_Context{
		entries    = make([dynamic]Hook_Trace_Entry, context.temp_allocator),
		next_token = 1,
	}

	frame_graph: Frame_Graph
	frame_graph_begin_frame(&frame_graph)

	stage_buffer_v0 := frame_graph_create_buffer(
		&frame_graph,
		"stage_buffer",
		Buffer_Desc{size = 512, usage = {.STORAGE_BUFFER}},
	)
	swapchain_v0 := frame_graph_import_image(
		&frame_graph,
		"swapchain",
		vk.Image(400),
		vk.ImageView(401),
		.B8G8R8A8_SRGB,
		vk.Extent3D{width = 1920, height = 1080, depth = 1},
	)

	pass_gamma := frame_graph_add_graphics_pass(
		&frame_graph,
		"pass_gamma",
		vk.Extent2D{width = 1920, height = 1080},
		execute = record_pass_execute,
		user_data = &trace_context,
	)
	pass_beta := frame_graph_add_pass(
		&frame_graph,
		"pass_beta",
		execute = record_pass_execute,
		user_data = &trace_context,
	)
	pass_alpha := frame_graph_add_pass(
		&frame_graph,
		"pass_alpha",
		execute = record_pass_execute,
		user_data = &trace_context,
	)

	stage_buffer_v1 := frame_graph_write(&frame_graph, pass_alpha, stage_buffer_v0, .Compute_Write)
	stage_buffer_v2 := frame_graph_read_write(&frame_graph, pass_beta, stage_buffer_v1, .Compute_Read_Write)
	frame_graph_read(&frame_graph, pass_gamma, stage_buffer_v2, .Fragment_Read)
	swapchain_v1 := frame_graph_attach_color(&frame_graph, pass_gamma, swapchain_v0)
	frame_graph_set_backbuffer_target(&frame_graph, swapchain_v1)

	compile_error := frame_graph_compile(&frame_graph)
	testing.expect_value(test_context, compile_error, Compile_Error.None)
	testing.expect_value(test_context, len(frame_graph.graphics_order), 3)

	hooks := Executor_Hooks{
		on_pass_begin = record_pass_begin,
		on_pass_end   = record_pass_end,
		user_data     = &trace_context,
	}
	frame_graph_execute(&frame_graph, nil, hooks)

	testing.expect_value(test_context, len(trace_context.entries), 9)
	for order_index in 0 ..< len(frame_graph.graphics_order) {
		pass_handle := frame_graph.graphics_order[order_index]
		expected_name := frame_graph.passes[pass_handle].name
		begin_entry := trace_context.entries[order_index * 3 + 0]
		execute_entry := trace_context.entries[order_index * 3 + 1]
		end_entry := trace_context.entries[order_index * 3 + 2]

		testing.expect_value(test_context, begin_entry.pass_name, expected_name)
		testing.expect_value(test_context, begin_entry.phase, "begin")
		testing.expect_value(test_context, execute_entry.pass_name, expected_name)
		testing.expect_value(test_context, execute_entry.phase, "execute")
		testing.expect_value(test_context, end_entry.pass_name, expected_name)
		testing.expect_value(test_context, end_entry.phase, "end")
		testing.expect_value(test_context, end_entry.token, begin_entry.token)
	}
}

@(private="file")
build_multi_queue_graph :: proc(frame_graph: ^Frame_Graph, has_async_compute: bool) {
	frame_graph_begin_frame(frame_graph, has_async_compute = has_async_compute)

	collected_lights_v0 := frame_graph_create_buffer(
		frame_graph,
		"collected_lights",
		Buffer_Desc{size = 65536, usage = {.STORAGE_BUFFER}},
	)
	light_grid_v0 := frame_graph_create_buffer(
		frame_graph,
		"light_grid",
		Buffer_Desc{size = 131072, usage = {.STORAGE_BUFFER}},
	)
	swapchain_v0 := frame_graph_import_image(
		frame_graph,
		"swapchain",
		vk.Image(1),
		vk.ImageView(1),
		.B8G8R8A8_SRGB,
		vk.Extent3D{width = 1920, height = 1080, depth = 1},
	)

	light_collect := frame_graph_add_pass(frame_graph, "light_collect", .Async_Compute)
	collected_lights_v1 := frame_graph_write(frame_graph, light_collect, collected_lights_v0, .Compute_Write)

	light_grid := frame_graph_add_pass(frame_graph, "light_grid", .Async_Compute)
	frame_graph_read(frame_graph, light_grid, collected_lights_v1, .Compute_Read)
	light_grid_v1 := frame_graph_write(frame_graph, light_grid, light_grid_v0, .Compute_Write)

	light_direct := frame_graph_add_graphics_pass(
		frame_graph,
		"light_direct",
		vk.Extent2D{width = 1920, height = 1080},
	)
	frame_graph_read(frame_graph, light_direct, light_grid_v1, .Fragment_Read)
	swapchain_v1 := frame_graph_attach_color(frame_graph, light_direct, swapchain_v0)
	frame_graph_set_backbuffer_target(frame_graph, swapchain_v1)
}

@(test)
test_inter_frame_aliased_block_sync :: proc(test_context: ^testing.T) {
	free_all(context.temp_allocator)

	pool: Transient_Resource_Pool
	transient_pool_init(&pool, Transient_Pool_Config{})
	defer transient_pool_destroy(&pool)

	append(
		&pool.memory_blocks,
		Aliased_Memory_Block {
			size              = 4096,
			memory_type_bits  = 0b0010,
			occupied_ranges   = make([dynamic][2]int),
			last_frame_stage  = {.FRAGMENT_SHADER},
			last_frame_access = {},
		},
	)

	frame_graph: Frame_Graph
	frame_graph_begin_frame(&frame_graph, false, &pool)

	transient_image_v0 := frame_graph_create_image(
		&frame_graph,
		"transient_color",
		Image_Desc{
			extent = vk.Extent3D{width = 64, height = 64, depth = 1},
			format = .R8G8B8A8_UNORM,
			usage  = {.COLOR_ATTACHMENT},
			aspect = {.COLOR},
		},
	)
	swapchain_v0 := frame_graph_import_image(
		&frame_graph,
		"swapchain",
		vk.Image(401),
		vk.ImageView(402),
		.B8G8R8A8_SRGB,
		vk.Extent3D{width = 64, height = 64, depth = 1},
	)

	draw_pass := frame_graph_add_graphics_pass(&frame_graph, "draw_pass", vk.Extent2D{width = 64, height = 64})
	transient_image_v1 := frame_graph_attach_color(&frame_graph, draw_pass, transient_image_v0)

	present_pass := frame_graph_add_graphics_pass(&frame_graph, "present_pass", vk.Extent2D{width = 64, height = 64})
	frame_graph_read(&frame_graph, present_pass, transient_image_v1, .Fragment_Read)
	swapchain_v1 := frame_graph_attach_color(&frame_graph, present_pass, swapchain_v0)
	frame_graph_set_backbuffer_target(&frame_graph, swapchain_v1)

	compile_error := compile_topology_and_lifetimes(&frame_graph)
	testing.expect_value(test_context, compile_error, Compile_Error.None)

	physical_index := frame_graph.virtual_resources[u32(transient_image_v0)].physical_id
	frame_graph.physical_resources[physical_index].backing_block_index = 0
	frame_graph.physical_resources[physical_index].vk_image = vk.Image(500)

	frame_graph_infer_barriers(&frame_graph)

	testing.expect_value(test_context, len(frame_graph.passes[draw_pass].image_barriers), 1)
	barrier := frame_graph.passes[draw_pass].image_barriers[0]
	testing.expect_value(test_context, barrier.oldLayout, vk.ImageLayout.UNDEFINED)
	testing.expect_value(test_context, barrier.srcStageMask, vk.PipelineStageFlags2{.FRAGMENT_SHADER})
	testing.expect_value(test_context, barrier.srcAccessMask, vk.AccessFlags2{})
	testing.expect_value(
		test_context,
		pool.memory_blocks[0].last_frame_stage,
		vk.PipelineStageFlags2{.FRAGMENT_SHADER, .COLOR_ATTACHMENT_OUTPUT},
	)
}

@(test)
test_find_compatible_block_alignment_and_memory_type :: proc(test_context: ^testing.T) {
	blocks := [3]Aliased_Memory_Block {
		{
			kind             = .Image,
			is_depth         = false,
			offset           = 128,
			size             = 4096,
			memory_type_bits = 0b0010,
		},
		{
			kind             = .Image,
			is_depth         = false,
			offset           = 256,
			size             = 4096,
			memory_type_bits = 0b0100,
		},
		{
			kind             = .Buffer,
			is_depth         = false,
			offset           = 0,
			size             = 4096,
			memory_type_bits = 0b0110,
		},
	}

	testing.expect_value(
		test_context,
		find_compatible_block(blocks[:], .Image, false, 1024, 256, 0b0110, {0, 2}),
		1,
	)
	testing.expect_value(
		test_context,
		find_compatible_block(blocks[:], .Image, false, 1024, 512, 0b0110, {0, 2}),
		INVALID_BLOCK,
	)
	testing.expect_value(
		test_context,
		find_compatible_block(blocks[:], .Image, false, 1024, 64, 0b0001, {0, 2}),
		INVALID_BLOCK,
	)
	testing.expect_value(
		test_context,
		find_compatible_block(blocks[:], .Buffer, false, 1024, 256, 0b0110, {0, 2}),
		2,
	)
	testing.expect_value(
		test_context,
		find_compatible_block(blocks[:], .Image, true, 1024, 256, 0b0110, {0, 2}),
		INVALID_BLOCK,
	)
}

@(test)
test_cross_queue_split_execution :: proc(test_context: ^testing.T) {
	free_all(context.temp_allocator)

	frame_graph: Frame_Graph
	frame_graph_begin_frame(&frame_graph, true, nil)

	gbuffer_v0 := frame_graph_create_image(
		&frame_graph,
		"gbuffer",
		Image_Desc{
			extent = vk.Extent3D{width = 64, height = 64, depth = 1},
			format = .R8G8B8A8_UNORM,
			usage  = {.COLOR_ATTACHMENT, .STORAGE},
			aspect = {.COLOR},
		},
	)
	light_grid_v0 := frame_graph_create_buffer(
		&frame_graph,
		"light_grid",
		Buffer_Desc{size = 1024, usage = {.STORAGE_BUFFER}},
	)
	swapchain_v0 := frame_graph_import_image(
		&frame_graph,
		"swapchain",
		vk.Image(101),
		vk.ImageView(102),
		.B8G8R8A8_SRGB,
		vk.Extent3D{width = 64, height = 64, depth = 1},
	)

	trace_context: Hook_Trace_Context
	defer delete(trace_context.entries)
	hooks := Executor_Hooks {
		on_pass_begin = record_pass_begin,
		on_pass_end   = record_pass_end,
		user_data     = &trace_context,
	}

	gbuffer_pass := frame_graph_add_graphics_pass(&frame_graph, "gbuffer_mrt", vk.Extent2D{width = 64, height = 64})
	gbuffer_v1 := frame_graph_attach_color(&frame_graph, gbuffer_pass, gbuffer_v0)

	light_pass := frame_graph_add_pass(&frame_graph, "light_grid_build", .Async_Compute)
	light_grid_v1 := frame_graph_write(&frame_graph, light_pass, light_grid_v0, .Compute_Write)

	composite_pass := frame_graph_add_graphics_pass(&frame_graph, "composite", vk.Extent2D{width = 64, height = 64})
	frame_graph_read(&frame_graph, composite_pass, gbuffer_v1, .Fragment_Read)
	frame_graph_read(&frame_graph, composite_pass, light_grid_v1, .Fragment_Read)
	swapchain_v1 := frame_graph_attach_color(&frame_graph, composite_pass, swapchain_v0)
	frame_graph_set_backbuffer_target(&frame_graph, swapchain_v1)

	compile_error := frame_graph_compile(&frame_graph)
	testing.expect_value(test_context, compile_error, Compile_Error.None)
	testing.expect_value(test_context, len(frame_graph.cross_queue_dependencies), 1)
	testing.expect_value(test_context, len(frame_graph.async_compute_order), 1)
	testing.expect_value(test_context, len(frame_graph.graphics_order), 2)

	join_index := frame_graph_find_first_cross_queue_consumer_index(&frame_graph)
	testing.expect_value(test_context, join_index, 1)

	frame_graph_execute_queue(&frame_graph, nil, .Async_Compute, hooks)
	frame_graph_execute_graphics_range(&frame_graph, nil, 0, join_index, hooks)
	frame_graph_execute_graphics_range(&frame_graph, nil, join_index, len(frame_graph.graphics_order), hooks)

	testing.expect_value(test_context, len(trace_context.entries), 6)
	testing.expect_value(test_context, trace_context.entries[0].pass_name, "light_grid_build")
	testing.expect_value(test_context, trace_context.entries[2].pass_name, "gbuffer_mrt")
	testing.expect_value(test_context, trace_context.entries[4].pass_name, "composite")
}

@(private="file")
record_pass_begin :: proc(
	command_buffer: vk.CommandBuffer,
	render_pass: ^Render_Pass_Node,
	user_data: rawptr,
) -> u64 {
	trace_context := cast(^Hook_Trace_Context)user_data
	token := trace_context.next_token
	trace_context.next_token += 1
	append(
		&trace_context.entries,
		Hook_Trace_Entry{
			pass_name = render_pass.name,
			phase     = "begin",
			token     = token,
		},
	)
	return token
}

@(private="file")
record_pass_execute :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^Frame_Graph,
	user_data: rawptr,
) {
	trace_context := cast(^Hook_Trace_Context)user_data
	last_begin := trace_context.entries[len(trace_context.entries) - 1]
	append(
		&trace_context.entries,
		Hook_Trace_Entry{
			pass_name = last_begin.pass_name,
			phase     = "execute",
			token     = last_begin.token,
		},
	)
}

@(private="file")
record_pass_end :: proc(
	command_buffer: vk.CommandBuffer,
	render_pass: ^Render_Pass_Node,
	token: u64,
	user_data: rawptr,
) {
	trace_context := cast(^Hook_Trace_Context)user_data
	append(
		&trace_context.entries,
		Hook_Trace_Entry{
			pass_name = render_pass.name,
			phase     = "end",
			token     = token,
		},
	)
}
