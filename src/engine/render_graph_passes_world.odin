package engine

import vk "vendor:vulkan"
import fg "../framegraph"

@(private)
render_graph_add_world_passes :: proc(frame_graph: ^fg.Frame_Graph, frame_context: ^VoxelFrameGraphContext) {
	if !frame_context.has_world && frame_context.edit_job_count == 0 && frame_context.light_job_count == 0 {
		return
	}

	if frame_context.edit_job_count > 0 {
		apply_edits_pass := fg.frame_graph_add_pass(
			frame_graph,
			"apply_edits",
			.Graphics,
			execute_apply_edits_pass,
			frame_context,
			true,
			TELEMETRY_TAG_APPLY_EDITS,
		)
		frame_context.occupancy_pool = fg.frame_graph_read_write(frame_graph, apply_edits_pass, frame_context.occupancy_pool, .Compute_Read_Write)
		frame_context.material_plane_pool = fg.frame_graph_read_write(frame_graph, apply_edits_pass, frame_context.material_plane_pool, .Compute_Read_Write)
		frame_context.chunk_headers = fg.frame_graph_read_write(frame_graph, apply_edits_pass, frame_context.chunk_headers, .Compute_Read_Write)
		frame_context.special_voxel_records = fg.frame_graph_read_write(frame_graph, apply_edits_pass, frame_context.special_voxel_records, .Compute_Read_Write)
		frame_context.chunk_emitter_masks = fg.frame_graph_read_write(frame_graph, apply_edits_pass, frame_context.chunk_emitter_masks, .Compute_Read_Write)
		frame_context.edit_results = fg.frame_graph_read_write(frame_graph, apply_edits_pass, frame_context.edit_results, .Compute_Read_Write)
	}

	if frame_context.light_job_count > 0 {
		light_relight_pass := fg.frame_graph_add_pass(
			frame_graph,
			"light_relight",
			.Graphics,
			execute_light_relight_pass,
			frame_context,
			true,
		)
		fg.frame_graph_read(frame_graph, light_relight_pass, frame_context.occupancy_pool, .Compute_Read)
		fg.frame_graph_read(frame_graph, light_relight_pass, frame_context.chunk_headers, .Compute_Read)
		frame_context.light_pool = fg.frame_graph_read_write(frame_graph, light_relight_pass, frame_context.light_pool, .Compute_Read_Write)
	}

	if !frame_context.has_world {
		return
	}

	render_graph_add_culling_phase1_passes(frame_graph, frame_context)
	render_graph_add_depth_prepass(frame_graph, frame_context)
	render_graph_add_hiz_and_culling_phase2_passes(frame_graph, frame_context)
	render_graph_add_depth_prepass_p2_and_draw_passes(frame_graph, frame_context)
}

@(private)
dispatch_compute :: proc(
	command_buffer: vk.CommandBuffer,
	frame_context: ^VoxelFrameGraphContext,
	push_constants: ^VoxelPushConstants,
	pipeline: vk.Pipeline,
	group_count_x: u32,
) {
	render_graph_bind_compute_descriptors(command_buffer, frame_context)
	render_graph_push_hiz_descriptors(command_buffer, .COMPUTE, app.computePipelineLayout, frame_context)
	vk.CmdPushConstants(command_buffer, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, push_constants)
	vk.CmdBindPipeline(command_buffer, .COMPUTE, pipeline)
	vk.CmdDispatch(command_buffer, group_count_x, 1, 1)
}

@(private)
dispatch_compute_indirect :: proc(
	command_buffer: vk.CommandBuffer,
	frame_context: ^VoxelFrameGraphContext,
	push_constants: ^VoxelPushConstants,
	pipeline: vk.Pipeline,
	indirect_buffer: vk.Buffer,
	indirect_offset: vk.DeviceSize,
) {
	render_graph_bind_compute_descriptors(command_buffer, frame_context)
	render_graph_push_hiz_descriptors(command_buffer, .COMPUTE, app.computePipelineLayout, frame_context)
	vk.CmdPushConstants(command_buffer, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, push_constants)
	vk.CmdBindPipeline(command_buffer, .COMPUTE, pipeline)
	vk.CmdDispatchIndirect(command_buffer, indirect_buffer, indirect_offset)
}

@(private="file")
execute_apply_edits_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.edit_pipeline,
		frame_context.edit_job_count,
	)
}

@(private="file")
execute_light_relight_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	render_graph_bind_compute_descriptors(command_buffer, frame_context)

	light_push_constants := VoxelPushConstants {
		batch_job_offset       = u32(int(frame_context.frame_index % config.frames_in_flight) * MAX_LIGHT_JOBS_PER_FLUSH),
		visible_chunk_capacity = config.visible_capacity,
	}
	vk.CmdPushConstants(command_buffer, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &light_push_constants)

	light_seed_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, "light_seed")
	vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_gpu.light_seed_pipeline)
	vk.CmdDispatch(command_buffer, 4, 4, 4 * frame_context.light_job_count)
	tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, light_seed_query)

	light_barrier := vk.MemoryBarrier2 {
		sType         = .MEMORY_BARRIER_2,
		srcStageMask  = {.COMPUTE_SHADER},
		srcAccessMask = {.SHADER_WRITE},
		dstStageMask  = {.COMPUTE_SHADER},
		dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
	}
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo{sType = .DEPENDENCY_INFO, memoryBarrierCount = 1, pMemoryBarriers = &light_barrier},
	)

	light_propagate_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, "light_propagate")
	for propagation_pass in 0 ..< LIGHT_PROPAGATION_PASSES {
		vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_gpu.light_propagate_pipeline)
		vk.CmdDispatch(command_buffer, 4, 4, 4 * frame_context.light_job_count)
		if propagation_pass < LIGHT_PROPAGATION_PASSES - 1 {
			vk.CmdPipelineBarrier2(
				command_buffer,
				&vk.DependencyInfo{sType = .DEPENDENCY_INFO, memoryBarrierCount = 1, pMemoryBarriers = &light_barrier},
			)
		}
	}
	tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, light_propagate_query)
}
