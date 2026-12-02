package engine

import vk "vendor:vulkan"
import fg "../framegraph"

@(private)
render_graph_add_ui_passes :: proc(frame_graph: ^fg.Frame_Graph, ctx: ^VoxelFrameGraphContext) {
	ui_pass := fg.frame_graph_add_graphics_pass(
		frame_graph,
		"ui_pass",
		ctx.render_extent,
		execute_ui_pass,
		ctx,
	)
	ctx.swapchain = fg.frame_graph_attach_color(
		frame_graph,
		ui_pass,
		ctx.swapchain,
		.LOAD,
		.STORE,
		{color = {float32 = {0.02, 0.02, 0.03, 1.0}}},
		infer_load_op = true,
	)

	present_pass := fg.frame_graph_add_pass(frame_graph, "present_transition")
	ctx.swapchain = fg.frame_graph_read_write(frame_graph, present_pass, ctx.swapchain, .Present)
	fg.frame_graph_set_backbuffer_target(frame_graph, ctx.swapchain)
}

@(private="file")
execute_ui_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	ui_hud_render_in_pass(command_buffer, frame_context.frame_index, frame_context.swapchain_frame)
}
