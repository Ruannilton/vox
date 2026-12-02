package engine

import vk "vendor:vulkan"
import fg "../framegraph"

@(private)
render_graph_add_depth_prepass :: proc(frame_graph: ^fg.Frame_Graph, frame_context: ^VoxelFrameGraphContext) {
	depth_prepass := fg.frame_graph_add_graphics_pass(
		frame_graph,
		"depth_prepass",
		frame_context.render_extent,
		execute_depth_prepass_pass,
		frame_context,
		false,
		TELEMETRY_TAG_MESH_DRAW_BEGIN,
	)
	frame_context.depth_buffer = fg.frame_graph_attach_depth(
		frame_graph,
		depth_prepass,
		frame_context.depth_buffer,
		.CLEAR,
		.STORE,
		{depthStencil = {depth = 1.0, stencil = 0}},
		false,
	)
	declare_mesh_draw_reads(frame_graph, depth_prepass, frame_context)
}

@(private)
render_graph_add_depth_prepass_p2_and_draw_passes :: proc(frame_graph: ^fg.Frame_Graph, frame_context: ^VoxelFrameGraphContext) {
	if frame_context.hiz_active {
		depth_prepass_p2 := fg.frame_graph_add_graphics_pass(
			frame_graph,
			"depth_prepass_p2",
			frame_context.render_extent,
			execute_depth_prepass_p2_pass,
			frame_context,
		)
		frame_context.depth_buffer = fg.frame_graph_attach_depth(
			frame_graph,
			depth_prepass_p2,
			frame_context.depth_buffer,
			.LOAD,
			.STORE,
			{},
			false,
		)
		declare_mesh_draw_reads(frame_graph, depth_prepass_p2, frame_context)
		if frame_context.visible_count > 0 {
			fg.frame_graph_read(frame_graph, depth_prepass_p2, frame_context.rejected_full_bricks, .Mesh_Shader_Read)
			fg.frame_graph_read(frame_graph, depth_prepass_p2, frame_context.rejected_heavy_items, .Mesh_Shader_Read)
		}
		if frame_context.coarse_visible_count > 0 {
			fg.frame_graph_read(frame_graph, depth_prepass_p2, frame_context.rejected_coarse_regions, .Mesh_Shader_Read)
		}

		render_graph_add_hiz_build_p2_pass(frame_graph, frame_context)
	}

	draw_mesh_pass := fg.frame_graph_add_graphics_pass(
		frame_graph,
		"draw_mesh",
		frame_context.render_extent,
		execute_draw_mesh_pass,
		frame_context,
		false,
		TELEMETRY_TAG_MESH_DRAW_END,
	)
	clear_zero := vk.ClearValue{color = {float32 = {0, 0, 0, 0}}}
	frame_context.gbuffer0 = fg.frame_graph_attach_color(frame_graph, draw_mesh_pass, frame_context.gbuffer0, .CLEAR, .STORE, clear_zero, false)
	frame_context.gbuffer1 = fg.frame_graph_attach_color(frame_graph, draw_mesh_pass, frame_context.gbuffer1, .CLEAR, .STORE, clear_zero, false)
	frame_context.gbuffer2 = fg.frame_graph_attach_color(frame_graph, draw_mesh_pass, frame_context.gbuffer2, .CLEAR, .STORE, clear_zero, false)
	frame_context.depth_buffer = fg.frame_graph_attach_depth(frame_graph, draw_mesh_pass, frame_context.depth_buffer, .LOAD, .DONT_CARE, {}, true)
	declare_mesh_draw_reads(frame_graph, draw_mesh_pass, frame_context)

	if frame_context.visible_count > 0 && voxel_gpu.heavy_queue_readback.handle != 0 {
		heavy_readback_pass := fg.frame_graph_add_pass(
			frame_graph,
			"heavy_queue_readback",
			.Graphics,
			execute_heavy_queue_readback_pass,
			frame_context,
			true,
		)
		fg.frame_graph_read(frame_graph, heavy_readback_pass, frame_context.heavy_queue_state, .Transfer_Src)
		frame_context.heavy_queue_readback = fg.frame_graph_write(frame_graph, heavy_readback_pass, frame_context.heavy_queue_readback, .Transfer_Dst)
	}
}

@(private="file")
declare_mesh_draw_reads :: proc(
	frame_graph: ^fg.Frame_Graph,
	pass_handle: fg.Pass_Handle,
	frame_context: ^VoxelFrameGraphContext,
) {
	fg.frame_graph_read(frame_graph, pass_handle, frame_context.occupancy_pool, .Mesh_Shader_Read)
	fg.frame_graph_read(frame_graph, pass_handle, frame_context.material_plane_pool, .Mesh_Shader_Read)
	fg.frame_graph_read(frame_graph, pass_handle, frame_context.chunk_headers, .Mesh_Shader_Read)

	if frame_context.visible_count > 0 {
		fg.frame_graph_read(frame_graph, pass_handle, frame_context.work_queue, .Indirect_Read)
		fg.frame_graph_read(frame_graph, pass_handle, frame_context.work_queue, .Mesh_Shader_Read)
		fg.frame_graph_read(frame_graph, pass_handle, frame_context.heavy_queue_state, .Indirect_Read)
		fg.frame_graph_read(frame_graph, pass_handle, frame_context.heavy_queue_state, .Mesh_Shader_Read)
		fg.frame_graph_read(frame_graph, pass_handle, frame_context.heavy_queue_items, .Mesh_Shader_Read)
	}

	if frame_context.coarse_visible_count > 0 {
		fg.frame_graph_read(frame_graph, pass_handle, frame_context.coarse_work_queue, .Indirect_Read)
		fg.frame_graph_read(frame_graph, pass_handle, frame_context.coarse_work_queue, .Mesh_Shader_Read)
	}
}

@(private="file")
record_mesh_draw_commands :: proc(
	command_buffer: vk.CommandBuffer,
	frame_context: ^VoxelFrameGraphContext,
	indirect_word_offset: vk.DeviceSize,
	full_pipeline: vk.Pipeline,
	heavy_pipeline: vk.Pipeline,
	coarse_pipeline: vk.Pipeline,
	full_zone_name: string,
	heavy_zone_name: string,
	coarse_zone_name: string,
) {
	render_graph_bind_graphics_descriptors(command_buffer, frame_context)
	render_graph_push_hiz_descriptors(command_buffer, .GRAPHICS, app.graphicsPipelineLayout, frame_context)
	vk.CmdPushConstants(
		command_buffer,
		app.graphicsPipelineLayout,
		PUSH_CONSTANT_STAGES_GRAPHICS,
		0,
		PUSH_CONSTANTS_SIZE,
		&frame_context.push_constants,
	)

	if frame_context.visible_count > 0 {
		full_zone_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, full_zone_name)
		vk.CmdBindPipeline(command_buffer, .GRAPHICS, full_pipeline)
		vk.CmdDrawMeshTasksIndirectEXT(
			command_buffer,
			voxel_gpu.work_queue.handle,
			frame_context.state_offset + indirect_word_offset,
			1,
			12,
		)
		tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, full_zone_query)

		heavy_zone_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, heavy_zone_name)
		vk.CmdBindPipeline(command_buffer, .GRAPHICS, heavy_pipeline)
		vk.CmdDrawMeshTasksIndirectEXT(
			command_buffer,
			voxel_gpu.heavy_queue_state.handle,
			frame_context.heavy_state_offset + indirect_word_offset,
			1,
			12,
		)
		tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, heavy_zone_query)
	}

	if frame_context.coarse_visible_count > 0 {
		vk.CmdPushConstants(
			command_buffer,
			app.graphicsPipelineLayout,
			PUSH_CONSTANT_STAGES_GRAPHICS,
			0,
			PUSH_CONSTANTS_SIZE,
			&frame_context.coarse_push_constants,
		)
		coarse_zone_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, coarse_zone_name)
		vk.CmdBindPipeline(command_buffer, .GRAPHICS, coarse_pipeline)
		vk.CmdDrawMeshTasksIndirectEXT(
			command_buffer,
			voxel_gpu.coarse_work_queue.handle,
			frame_context.coarse_state_offset + indirect_word_offset,
			1,
			12,
		)
		tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, coarse_zone_query)
	}
}

@(private="file")
execute_depth_prepass_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	record_mesh_draw_commands(
		command_buffer,
		frame_context,
		vk.DeviceSize(WORK_QUEUE_INDIRECT_X_WORD * 4),
		voxel_gpu.mesh_prepass_pipeline,
		voxel_gpu.heavy_mesh_prepass_pipeline,
		voxel_gpu.coarse_mesh_prepass_pipeline,
		"mesh_prepass",
		"heavy_mesh_prepass",
		"coarse_mesh_prepass",
	)
}

@(private="file")
execute_depth_prepass_p2_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	record_mesh_draw_commands(
		command_buffer,
		frame_context,
		vk.DeviceSize(HIZ_P2_INDIRECT_X_WORD * 4),
		voxel_gpu.mesh_prepass_p2_pipeline,
		voxel_gpu.heavy_mesh_prepass_p2_pipeline,
		voxel_gpu.coarse_mesh_prepass_p2_pipeline,
		"mesh_prepass_p2",
		"heavy_mesh_prepass_p2",
		"coarse_mesh_prepass_p2",
	)
}

@(private="file")
execute_draw_mesh_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	record_mesh_draw_commands(
		command_buffer,
		frame_context,
		vk.DeviceSize(WORK_QUEUE_INDIRECT_X_WORD * 4),
		voxel_gpu.mesh_pipeline,
		voxel_gpu.heavy_mesh_pipeline,
		voxel_gpu.coarse_mesh_pipeline,
		"mesh_draw",
		"heavy_mesh_draw",
		"lod_draw_mesh",
	)
}

@(private="file")
execute_heavy_queue_readback_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	readback_copy := vk.BufferCopy {
		srcOffset = frame_context.heavy_state_offset,
		dstOffset = frame_context.heavy_state_offset,
		size      = vk.DeviceSize(WORK_QUEUE_STATE_WORDS * size_of(u32)),
	}
	vk.CmdCopyBuffer(
		command_buffer,
		voxel_gpu.heavy_queue_state.handle,
		voxel_gpu.heavy_queue_readback.handle,
		1,
		&readback_copy,
	)
}
