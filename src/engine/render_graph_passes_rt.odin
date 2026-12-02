package engine

import vk "vendor:vulkan"
import fg "../framegraph"

@(private)
render_graph_add_rt_passes :: proc(frame_graph: ^fg.Frame_Graph, ctx: ^VoxelFrameGraphContext) {
	if !ctx.has_world do return

	trace_pass := fg.frame_graph_add_pass(frame_graph, "rt_trace", .Graphics, execute_rt_trace_pass, ctx)
	fg.frame_graph_read(frame_graph, trace_pass, ctx.gbuffer0, .Compute_Read)
	fg.frame_graph_read(frame_graph, trace_pass, ctx.gbuffer1, .Compute_Read)
	fg.frame_graph_read(frame_graph, trace_pass, ctx.gbuffer2, .Compute_Read)
	fg.frame_graph_read(frame_graph, trace_pass, ctx.entity_light_instances, .Compute_Read)
	fg.frame_graph_read(frame_graph, trace_pass, ctx.entity_light_grid_headers, .Compute_Read)
	fg.frame_graph_read(frame_graph, trace_pass, ctx.entity_light_grid_indices, .Compute_Read)
	fg.frame_graph_read(frame_graph, trace_pass, ctx.occupancy_pool, .Compute_Read)
	fg.frame_graph_read(frame_graph, trace_pass, ctx.chunk_headers, .Compute_Read)
	ctx.rt_radiance = fg.frame_graph_write(frame_graph, trace_pass, ctx.rt_radiance, .Compute_Write)

	accumulate_pass := fg.frame_graph_add_pass(
		frame_graph,
		"rt_accumulate",
		.Graphics,
		execute_rt_accumulate_pass,
		ctx,
		has_side_effects = ctx.gi_active,
	)
	fg.frame_graph_read(frame_graph, accumulate_pass, ctx.rt_radiance, .Compute_Read)
	fg.frame_graph_read(frame_graph, accumulate_pass, ctx.rt_history_in, .Compute_Read)
	fg.frame_graph_read(frame_graph, accumulate_pass, ctx.gbuffer0, .Compute_Read)
	fg.frame_graph_read(frame_graph, accumulate_pass, ctx.gbuffer1, .Compute_Read)
	ctx.rt_history_out = fg.frame_graph_write(frame_graph, accumulate_pass, ctx.rt_history_out, .Compute_Write)

	denoise_pass0 := fg.frame_graph_add_pass(frame_graph, "rt_denoise_pass0", .Graphics, execute_rt_denoise_pass0, ctx)
	fg.frame_graph_read(frame_graph, denoise_pass0, ctx.rt_history_out, .Compute_Read)
	fg.frame_graph_read(frame_graph, denoise_pass0, ctx.gbuffer0, .Compute_Read)
	fg.frame_graph_read(frame_graph, denoise_pass0, ctx.gbuffer1, .Compute_Read)
	ctx.rt_radiance = fg.frame_graph_write(frame_graph, denoise_pass0, ctx.rt_radiance, .Compute_Write)

	denoise_pass1 := fg.frame_graph_add_pass(frame_graph, "rt_denoise_pass1", .Graphics, execute_rt_denoise_pass1, ctx)
	fg.frame_graph_read(frame_graph, denoise_pass1, ctx.rt_radiance, .Compute_Read)
	fg.frame_graph_read(frame_graph, denoise_pass1, ctx.gbuffer0, .Compute_Read)
	fg.frame_graph_read(frame_graph, denoise_pass1, ctx.gbuffer1, .Compute_Read)
	ctx.rt_history_in = fg.frame_graph_write(frame_graph, denoise_pass1, ctx.rt_history_in, .Compute_Write)

	denoise_pass2 := fg.frame_graph_add_pass(frame_graph, "rt_denoise_pass2", .Graphics, execute_rt_denoise_pass2, ctx)
	fg.frame_graph_read(frame_graph, denoise_pass2, ctx.rt_history_in, .Compute_Read)
	fg.frame_graph_read(frame_graph, denoise_pass2, ctx.gbuffer0, .Compute_Read)
	fg.frame_graph_read(frame_graph, denoise_pass2, ctx.gbuffer1, .Compute_Read)
	ctx.rt_filtered_output = fg.frame_graph_write(frame_graph, denoise_pass2, ctx.rt_filtered_output, .Compute_Write)

	composite_pass := fg.frame_graph_add_graphics_pass(
		frame_graph,
		"composite",
		ctx.render_extent,
		execute_composite_pass,
		ctx,
	)
	ctx.swapchain = fg.frame_graph_attach_color(
		frame_graph,
		composite_pass,
		ctx.swapchain,
		.CLEAR,
		.STORE,
		{color = {float32 = {0, 0.2, 0.8, 1}}},
	)
	fg.frame_graph_read(frame_graph, composite_pass, ctx.gbuffer0, .Fragment_Read)
	fg.frame_graph_read(frame_graph, composite_pass, ctx.gbuffer1, .Fragment_Read)
	fg.frame_graph_read(frame_graph, composite_pass, ctx.gbuffer2, .Fragment_Read)
	fg.frame_graph_read(frame_graph, composite_pass, ctx.direct_filtered, .Fragment_Read)
	if ctx.gi_active {
		fg.frame_graph_read(frame_graph, composite_pass, ctx.rt_filtered_output, .Fragment_Read)
	}
}

@(private="file")
execute_rt_trace_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_rt_compute_pass(command_buffer, frame_graph, frame_context, voxel_rt.rt_trace_pipeline)
}

@(private="file")
execute_rt_accumulate_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_rt_compute_pass(
		command_buffer,
		frame_graph,
		frame_context,
		voxel_rt.accumulate_pipelines[frame_context.rt_history_index],
	)
}

@(private="file")
execute_rt_denoise_pass0 :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_rt_denoise_pass(command_buffer, frame_graph, frame_context, 0)
}

@(private="file")
execute_rt_denoise_pass1 :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_rt_denoise_pass(command_buffer, frame_graph, frame_context, 1)
}

@(private="file")
execute_rt_denoise_pass2 :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_rt_denoise_pass(command_buffer, frame_graph, frame_context, 2)
}

@(private="file")
execute_composite_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	render_graph_bind_graphics_descriptors(command_buffer, frame_context)
	render_graph_push_composite_descriptors(command_buffer, frame_graph, frame_context)
	vk.CmdPushConstants(
		command_buffer,
		app.graphicsPipelineLayout,
		PUSH_CONSTANT_STAGES_GRAPHICS,
		0,
		PUSH_CONSTANTS_SIZE,
		&frame_context.push_constants,
	)
	vk.CmdBindPipeline(command_buffer, .GRAPHICS, voxel_rt.composite_pipeline)
	vk.CmdDraw(command_buffer, 3, 1, 0, 0)
}

@(private="file")
dispatch_rt_denoise_pass :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	frame_context: ^VoxelFrameGraphContext,
	pass_offset: u32,
) {
	denoise_base := u32(3) if frame_context.rt_history_index == 0 else u32(0)
	dispatch_rt_compute_pass(command_buffer, frame_graph, frame_context, voxel_rt.denoise_pipelines[denoise_base + pass_offset])
}

@(private="file")
dispatch_rt_compute_pass :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	frame_context: ^VoxelFrameGraphContext,
	pipeline: vk.Pipeline,
) {
	render_graph_bind_compute_descriptors(command_buffer, frame_context)
	render_graph_push_rt_descriptors(command_buffer, frame_graph, frame_context)
	vk.CmdPushConstants(
		command_buffer,
		app.computePipelineLayout,
		{.COMPUTE},
		0,
		PUSH_CONSTANTS_SIZE,
		&frame_context.push_constants,
	)
	vk.CmdBindPipeline(command_buffer, .COMPUTE, pipeline)
	group_count_x := (frame_context.render_extent.width + 7) / 8
	group_count_y := (frame_context.render_extent.height + 7) / 8
	vk.CmdDispatch(command_buffer, group_count_x, group_count_y, 1)
}
