package engine

import vk "vendor:vulkan"
import fg "../framegraph"

@(private)
render_graph_add_light_passes :: proc(frame_graph: ^fg.Frame_Graph, ctx: ^VoxelFrameGraphContext) {
	if !ctx.has_world || !voxel_entity_light.initialized {
		return
	}

	light_build_queue: fg.Queue_Type = .Async_Compute if (frame_graph.has_async_compute && ctx.edit_job_count == 0) else .Graphics

	clear_pass := fg.frame_graph_add_pass(
		frame_graph,
		"entity_light_clear",
		light_build_queue,
		execute_entity_light_clear,
		ctx,
	)
	ctx.entity_light_state = fg.frame_graph_write(frame_graph, clear_pass, ctx.entity_light_state, .Transfer_Dst)
	ctx.entity_light_id_table = fg.frame_graph_write(frame_graph, clear_pass, ctx.entity_light_id_table, .Transfer_Dst)
	ctx.entity_light_grid_headers = fg.frame_graph_write(frame_graph, clear_pass, ctx.entity_light_grid_headers, .Transfer_Dst)

	collect_pass := fg.frame_graph_add_pass(
		frame_graph,
		"light_collect_emitters",
		light_build_queue,
		execute_light_collect_emitters,
		ctx,
	)
	fg.frame_graph_read(frame_graph, collect_pass, ctx.occupancy_pool, .Compute_Read)
	fg.frame_graph_read(frame_graph, collect_pass, ctx.chunk_headers, .Compute_Read)
	fg.frame_graph_read(frame_graph, collect_pass, ctx.chunk_emitter_masks, .Compute_Read)
	ctx.entity_light_state = fg.frame_graph_read_write(frame_graph, collect_pass, ctx.entity_light_state, .Compute_Read_Write)
	ctx.entity_light_id_table = fg.frame_graph_read_write(frame_graph, collect_pass, ctx.entity_light_id_table, .Compute_Read_Write)
	ctx.entity_light_instances = fg.frame_graph_write(frame_graph, collect_pass, ctx.entity_light_instances, .Compute_Write)

	grid_count_pass := fg.frame_graph_add_pass(
		frame_graph,
		"light_grid_count",
		light_build_queue,
		execute_light_grid_count,
		ctx,
	)
	fg.frame_graph_read(frame_graph, grid_count_pass, ctx.entity_light_instances, .Compute_Read)
	ctx.entity_light_state = fg.frame_graph_read_write(frame_graph, grid_count_pass, ctx.entity_light_state, .Compute_Read_Write)
	ctx.entity_light_grid_headers = fg.frame_graph_read_write(frame_graph, grid_count_pass, ctx.entity_light_grid_headers, .Compute_Read_Write)

	grid_allocate_pass := fg.frame_graph_add_pass(
		frame_graph,
		"light_grid_allocate",
		light_build_queue,
		execute_light_grid_allocate,
		ctx,
	)
	ctx.entity_light_state = fg.frame_graph_read_write(frame_graph, grid_allocate_pass, ctx.entity_light_state, .Compute_Read_Write)
	ctx.entity_light_grid_headers = fg.frame_graph_read_write(frame_graph, grid_allocate_pass, ctx.entity_light_grid_headers, .Compute_Read_Write)

	grid_scatter_pass := fg.frame_graph_add_pass(
		frame_graph,
		"light_grid_scatter",
		light_build_queue,
		execute_light_grid_scatter,
		ctx,
	)
	fg.frame_graph_read(frame_graph, grid_scatter_pass, ctx.entity_light_instances, .Compute_Read)
	ctx.entity_light_state = fg.frame_graph_read_write(frame_graph, grid_scatter_pass, ctx.entity_light_state, .Compute_Read_Write)
	ctx.entity_light_grid_headers = fg.frame_graph_read_write(frame_graph, grid_scatter_pass, ctx.entity_light_grid_headers, .Compute_Read_Write)
	ctx.entity_light_grid_indices = fg.frame_graph_write(frame_graph, grid_scatter_pass, ctx.entity_light_grid_indices, .Compute_Write)

	direct_initial_pass := fg.frame_graph_add_pass(
		frame_graph,
		"light_direct_initial_temporal",
		.Graphics,
		execute_light_direct_initial_temporal,
		ctx,
	)
	read_gbuffer_compute(frame_graph, direct_initial_pass, ctx)
	fg.frame_graph_read(frame_graph, direct_initial_pass, ctx.entity_light_state, .Compute_Read)
	fg.frame_graph_read(frame_graph, direct_initial_pass, ctx.entity_light_instances, .Compute_Read)
	fg.frame_graph_read(frame_graph, direct_initial_pass, ctx.entity_light_id_table, .Compute_Read)
	fg.frame_graph_read(frame_graph, direct_initial_pass, ctx.entity_light_grid_headers, .Compute_Read)
	fg.frame_graph_read(frame_graph, direct_initial_pass, ctx.entity_light_grid_indices, .Compute_Read)
	fg.frame_graph_read(frame_graph, direct_initial_pass, ctx.occupancy_pool, .Compute_Read)
	fg.frame_graph_read(frame_graph, direct_initial_pass, ctx.chunk_headers, .Compute_Read)
	ctx.di_reservoirs_a = fg.frame_graph_read_write(frame_graph, direct_initial_pass, ctx.di_reservoirs_a, .Compute_Read_Write)
	ctx.di_reservoirs_b = fg.frame_graph_read_write(frame_graph, direct_initial_pass, ctx.di_reservoirs_b, .Compute_Read_Write)
	ctx.direct_radiance = fg.frame_graph_write(frame_graph, direct_initial_pass, ctx.direct_radiance, .Compute_Write)
	ctx.direct_filtered = fg.frame_graph_write(frame_graph, direct_initial_pass, ctx.direct_filtered, .Compute_Write)

	if config.lighting_direct_restir {
		direct_spatial_pass := fg.frame_graph_add_pass(
			frame_graph,
			"light_direct_spatial",
			.Graphics,
			execute_light_direct_spatial,
			ctx,
		)
		read_gbuffer_compute(frame_graph, direct_spatial_pass, ctx)
		fg.frame_graph_read(frame_graph, direct_spatial_pass, ctx.entity_light_instances, .Compute_Read)
		fg.frame_graph_read(frame_graph, direct_spatial_pass, ctx.occupancy_pool, .Compute_Read)
		fg.frame_graph_read(frame_graph, direct_spatial_pass, ctx.chunk_headers, .Compute_Read)
		ctx.di_reservoirs_a = fg.frame_graph_read_write(frame_graph, direct_spatial_pass, ctx.di_reservoirs_a, .Compute_Read_Write)
		ctx.di_reservoirs_b = fg.frame_graph_read_write(frame_graph, direct_spatial_pass, ctx.di_reservoirs_b, .Compute_Read_Write)
		ctx.direct_radiance = fg.frame_graph_write(frame_graph, direct_spatial_pass, ctx.direct_radiance, .Compute_Write)

		atrous_pass_0 := fg.frame_graph_add_pass(
			frame_graph,
			"light_direct_atrous_0",
			.Graphics,
			execute_light_direct_atrous_0,
			ctx,
		)
		read_gbuffer_compute(frame_graph, atrous_pass_0, ctx)
		fg.frame_graph_read(frame_graph, atrous_pass_0, ctx.direct_radiance, .Compute_Read)
		ctx.direct_filtered = fg.frame_graph_write(frame_graph, atrous_pass_0, ctx.direct_filtered, .Compute_Write)

		atrous_pass_1 := fg.frame_graph_add_pass(
			frame_graph,
			"light_direct_atrous_1",
			.Graphics,
			execute_light_direct_atrous_1,
			ctx,
		)
		read_gbuffer_compute(frame_graph, atrous_pass_1, ctx)
		fg.frame_graph_read(frame_graph, atrous_pass_1, ctx.direct_filtered, .Compute_Read)
		ctx.direct_radiance = fg.frame_graph_write(frame_graph, atrous_pass_1, ctx.direct_radiance, .Compute_Write)

		atrous_pass_2 := fg.frame_graph_add_pass(
			frame_graph,
			"light_direct_atrous_2",
			.Graphics,
			execute_light_direct_atrous_2,
			ctx,
		)
		read_gbuffer_compute(frame_graph, atrous_pass_2, ctx)
		fg.frame_graph_read(frame_graph, atrous_pass_2, ctx.direct_radiance, .Compute_Read)
		ctx.direct_filtered = fg.frame_graph_write(frame_graph, atrous_pass_2, ctx.direct_filtered, .Compute_Write)
	}

	readback_pass := fg.frame_graph_add_pass(
		frame_graph,
		"entity_light_readback",
		.Graphics,
		execute_entity_light_readback,
		ctx,
		has_side_effects = true,
	)
	fg.frame_graph_read(frame_graph, readback_pass, ctx.entity_light_state, .Transfer_Src)
	ctx.entity_light_readback = fg.frame_graph_write(frame_graph, readback_pass, ctx.entity_light_readback, .Transfer_Dst)
}

@(private="file")
read_gbuffer_compute :: proc(
	frame_graph: ^fg.Frame_Graph,
	pass_handle: fg.Pass_Handle,
	frame_context: ^VoxelFrameGraphContext,
) {
	fg.frame_graph_read(frame_graph, pass_handle, frame_context.gbuffer0, .Compute_Read)
	fg.frame_graph_read(frame_graph, pass_handle, frame_context.gbuffer1, .Compute_Read)
	fg.frame_graph_read(frame_graph, pass_handle, frame_context.gbuffer2, .Compute_Read)
}

@(private="file")
bind_compute_descriptors_and_push_constants :: proc(
	command_buffer: vk.CommandBuffer,
	frame_context: ^VoxelFrameGraphContext,
) {
	render_graph_bind_compute_descriptors(command_buffer, frame_context)
	vk.CmdPushConstants(
		command_buffer,
		app.computePipelineLayout,
		{.COMPUTE},
		0,
		PUSH_CONSTANTS_SIZE,
		&frame_context.push_constants,
	)
}

@(private="file")
dispatch_build_compute_pipeline :: proc(
	command_buffer: vk.CommandBuffer,
	frame_context: ^VoxelFrameGraphContext,
	pipeline: vk.Pipeline,
	group_count_x: u32,
	group_count_y: u32,
	group_count_z: u32,
) {
	bind_compute_descriptors_and_push_constants(command_buffer, frame_context)
	render_graph_push_light_build_descriptors(command_buffer, frame_context)
	vk.CmdBindPipeline(command_buffer, .COMPUTE, pipeline)
	vk.CmdDispatch(command_buffer, group_count_x, group_count_y, group_count_z)
}

@(private="file")
dispatch_screen_compute_pipeline :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	frame_context: ^VoxelFrameGraphContext,
	pipeline: vk.Pipeline,
) {
	bind_compute_descriptors_and_push_constants(command_buffer, frame_context)
	render_graph_push_light_direct_descriptors(command_buffer, frame_graph, frame_context)
	vk.CmdBindPipeline(command_buffer, .COMPUTE, pipeline)
	group_count_x := (frame_context.render_extent.width + 7) / 8
	group_count_y := (frame_context.render_extent.height + 7) / 8
	vk.CmdDispatch(command_buffer, group_count_x, group_count_y, 1)
}

@(private="file")
execute_entity_light_clear :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	vk.CmdFillBuffer(
		command_buffer,
		voxel_entity_light.light_state.handle,
		frame_context.entity_light_state_offset,
		frame_context.entity_light_state_bytes,
		0,
	)
	vk.CmdFillBuffer(
		command_buffer,
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.entity_light_id_table),
		0,
		vk.DeviceSize(u64(LIGHT_ID_TABLE_CAPACITY) * 2 * size_of(u32)),
		0,
	)
	vk.CmdFillBuffer(
		command_buffer,
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.entity_light_grid_headers),
		0,
		vk.DeviceSize(u64(ENTITY_LIGHT_GRID_CELL_COUNT) * 2 * size_of(u32)),
		0,
	)
}

@(private="file")
execute_light_collect_emitters :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	bind_compute_descriptors_and_push_constants(command_buffer, frame_context)
	render_graph_push_light_build_descriptors(command_buffer, frame_context)

	frame_slot := frame_context.frame_index % config.frames_in_flight
	dynamic_count := voxel_entity_light.submitted_entity_count[frame_slot]
	if dynamic_count > 0 {
		vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.collect_dynamic_pipeline)
		vk.CmdDispatch(command_buffer, (dynamic_count + 63) / 64, 1, 1)
	}

	vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.collect_chunks_pipeline)
	vk.CmdDispatch(
		command_buffer,
		ENTITY_LIGHT_COLLECT_GRID_X,
		ENTITY_LIGHT_COLLECT_GRID_Y,
		ENTITY_LIGHT_COLLECT_GRID_Z,
	)
}

@(private="file")
execute_light_grid_count :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	instance_groups := (config.max_light_instances + 63) / 64
	dispatch_build_compute_pipeline(
		command_buffer,
		frame_context,
		voxel_entity_light.grid_count_pipeline,
		instance_groups,
		1,
		1,
	)
}

@(private="file")
execute_light_grid_allocate :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_build_compute_pipeline(
		command_buffer,
		frame_context,
		voxel_entity_light.grid_allocate_pipeline,
		ENTITY_LIGHT_ALLOCATE_GROUPS,
		1,
		1,
	)
}

@(private="file")
execute_light_grid_scatter :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	instance_groups := (config.max_light_instances + 63) / 64
	dispatch_build_compute_pipeline(
		command_buffer,
		frame_context,
		voxel_entity_light.grid_scatter_pipeline,
		instance_groups,
		1,
		1,
	)
}

@(private="file")
execute_light_direct_initial_temporal :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_screen_compute_pipeline(
		command_buffer,
		frame_graph,
		frame_context,
		voxel_entity_light.direct_initial_temporal_pipeline,
	)
}

@(private="file")
execute_light_direct_spatial :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_screen_compute_pipeline(
		command_buffer,
		frame_graph,
		frame_context,
		voxel_entity_light.direct_spatial_pipeline,
	)
}

@(private="file")
execute_light_direct_atrous_0 :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_screen_compute_pipeline(
		command_buffer,
		frame_graph,
		frame_context,
		voxel_entity_light.direct_atrous_pipelines[0],
	)
}

@(private="file")
execute_light_direct_atrous_1 :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_screen_compute_pipeline(
		command_buffer,
		frame_graph,
		frame_context,
		voxel_entity_light.direct_atrous_pipelines[1],
	)
}

@(private="file")
execute_light_direct_atrous_2 :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_screen_compute_pipeline(
		command_buffer,
		frame_graph,
		frame_context,
		voxel_entity_light.direct_atrous_pipelines[2],
	)
}

@(private="file")
execute_entity_light_readback :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^fg.Frame_Graph,
	user_data: rawptr,
) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	copy_region := vk.BufferCopy {
		srcOffset = frame_context.entity_light_state_offset,
		dstOffset = frame_context.entity_light_state_offset,
		size      = frame_context.entity_light_state_bytes,
	}
	vk.CmdCopyBuffer(
		command_buffer,
		voxel_entity_light.light_state.handle,
		voxel_entity_light.light_state_readback.handle,
		1,
		&copy_region,
	)
}
