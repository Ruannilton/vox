package engine

import vk "vendor:vulkan"
import fg "../framegraph"

@(private)
render_graph_add_culling_phase1_passes :: proc(frame_graph: ^fg.Frame_Graph, frame_context: ^VoxelFrameGraphContext) {
	clear_rejected_pass := fg.frame_graph_add_pass(
		frame_graph,
		"clear_rejected_buffers",
		.Graphics,
		execute_clear_rejected_buffers_pass,
		frame_context,
	)
	frame_context.rejected_full_chunks = fg.frame_graph_write(frame_graph, clear_rejected_pass, frame_context.rejected_full_chunks, .Transfer_Dst)
	frame_context.rejected_full_bricks = fg.frame_graph_write(frame_graph, clear_rejected_pass, frame_context.rejected_full_bricks, .Transfer_Dst)
	frame_context.rejected_coarse_chunks = fg.frame_graph_write(frame_graph, clear_rejected_pass, frame_context.rejected_coarse_chunks, .Transfer_Dst)
	frame_context.rejected_coarse_regions = fg.frame_graph_write(frame_graph, clear_rejected_pass, frame_context.rejected_coarse_regions, .Transfer_Dst)
	frame_context.rejected_heavy_chunks = fg.frame_graph_write(frame_graph, clear_rejected_pass, frame_context.rejected_heavy_chunks, .Transfer_Dst)
	frame_context.rejected_heavy_items = fg.frame_graph_write(frame_graph, clear_rejected_pass, frame_context.rejected_heavy_items, .Transfer_Dst)

	if frame_context.coarse_visible_count > 0 {
		lod_clear_pass := fg.frame_graph_add_pass(
			frame_graph,
			"lod_clear_work_queue",
			.Graphics,
			execute_lod_clear_work_queue_pass,
			frame_context,
		)
		frame_context.coarse_work_queue = fg.frame_graph_write(frame_graph, lod_clear_pass, frame_context.coarse_work_queue, .Transfer_Dst)

		lod_build_pass := fg.frame_graph_add_pass(
			frame_graph,
			"lod_build_work_queue",
			.Graphics,
			execute_lod_build_work_queue_pass,
			frame_context,
		)
		fg.frame_graph_read(frame_graph, lod_build_pass, frame_context.occupancy_pool, .Compute_Read)
		fg.frame_graph_read(frame_graph, lod_build_pass, frame_context.chunk_headers, .Compute_Read)
		fg.frame_graph_read(frame_graph, lod_build_pass, frame_context.hiz_pyramid, .Sampled_Read)
		frame_context.coarse_work_queue = fg.frame_graph_read_write(frame_graph, lod_build_pass, frame_context.coarse_work_queue, .Compute_Read_Write)
		frame_context.rejected_coarse_chunks = fg.frame_graph_read_write(frame_graph, lod_build_pass, frame_context.rejected_coarse_chunks, .Compute_Read_Write)
		frame_context.rejected_coarse_regions = fg.frame_graph_read_write(frame_graph, lod_build_pass, frame_context.rejected_coarse_regions, .Compute_Read_Write)

		lod_finalize_pass := fg.frame_graph_add_pass(
			frame_graph,
			"lod_finalize_work_queue",
			.Graphics,
			execute_lod_finalize_work_queue_pass,
			frame_context,
		)
		frame_context.coarse_work_queue = fg.frame_graph_read_write(frame_graph, lod_finalize_pass, frame_context.coarse_work_queue, .Compute_Read_Write)
		frame_context.rejected_coarse_chunks = fg.frame_graph_read_write(frame_graph, lod_finalize_pass, frame_context.rejected_coarse_chunks, .Compute_Read_Write)
		frame_context.rejected_coarse_regions = fg.frame_graph_read_write(frame_graph, lod_finalize_pass, frame_context.rejected_coarse_regions, .Compute_Read_Write)
	}

	if frame_context.visible_count > 0 {
		clear_work_queue_pass := fg.frame_graph_add_pass(
			frame_graph,
			"clear_work_queue",
			.Graphics,
			execute_clear_work_queue_pass,
			frame_context,
		)
		frame_context.work_queue = fg.frame_graph_write(frame_graph, clear_work_queue_pass, frame_context.work_queue, .Transfer_Dst)

		build_work_queue_pass := fg.frame_graph_add_pass(
			frame_graph,
			"build_work_queue",
			.Graphics,
			execute_build_work_queue_pass,
			frame_context,
			false,
			TELEMETRY_TAG_BUILD_WORK_QUEUE,
		)
		fg.frame_graph_read(frame_graph, build_work_queue_pass, frame_context.occupancy_pool, .Compute_Read)
		fg.frame_graph_read(frame_graph, build_work_queue_pass, frame_context.material_plane_pool, .Compute_Read)
		fg.frame_graph_read(frame_graph, build_work_queue_pass, frame_context.chunk_headers, .Compute_Read)
		fg.frame_graph_read(frame_graph, build_work_queue_pass, frame_context.hiz_pyramid, .Sampled_Read)
		frame_context.work_queue = fg.frame_graph_read_write(frame_graph, build_work_queue_pass, frame_context.work_queue, .Compute_Read_Write)
		frame_context.rejected_full_chunks = fg.frame_graph_read_write(frame_graph, build_work_queue_pass, frame_context.rejected_full_chunks, .Compute_Read_Write)
		frame_context.rejected_full_bricks = fg.frame_graph_read_write(frame_graph, build_work_queue_pass, frame_context.rejected_full_bricks, .Compute_Read_Write)

		finalize_work_queue_pass := fg.frame_graph_add_pass(
			frame_graph,
			"finalize_work_queue",
			.Graphics,
			execute_finalize_work_queue_pass,
			frame_context,
			false,
			TELEMETRY_TAG_FINALIZE_WORK_QUEUE,
		)
		frame_context.work_queue = fg.frame_graph_read_write(frame_graph, finalize_work_queue_pass, frame_context.work_queue, .Compute_Read_Write)
		frame_context.rejected_full_chunks = fg.frame_graph_read_write(frame_graph, finalize_work_queue_pass, frame_context.rejected_full_chunks, .Compute_Read_Write)
		frame_context.rejected_full_bricks = fg.frame_graph_read_write(frame_graph, finalize_work_queue_pass, frame_context.rejected_full_bricks, .Compute_Read_Write)

		clear_heavy_queue_pass := fg.frame_graph_add_pass(
			frame_graph,
			"clear_heavy_queue",
			.Graphics,
			execute_clear_heavy_queue_pass,
			frame_context,
		)
		frame_context.heavy_queue_state = fg.frame_graph_write(frame_graph, clear_heavy_queue_pass, frame_context.heavy_queue_state, .Transfer_Dst)

		build_heavy_queue_pass := fg.frame_graph_add_pass(
			frame_graph,
			"build_heavy_queue",
			.Graphics,
			execute_build_heavy_queue_pass,
			frame_context,
		)
		fg.frame_graph_read(frame_graph, build_heavy_queue_pass, frame_context.occupancy_pool, .Compute_Read)
		fg.frame_graph_read(frame_graph, build_heavy_queue_pass, frame_context.chunk_headers, .Compute_Read)
		fg.frame_graph_read(frame_graph, build_heavy_queue_pass, frame_context.hiz_pyramid, .Sampled_Read)
		frame_context.heavy_queue_state = fg.frame_graph_read_write(frame_graph, build_heavy_queue_pass, frame_context.heavy_queue_state, .Compute_Read_Write)
		frame_context.heavy_queue_items = fg.frame_graph_read_write(frame_graph, build_heavy_queue_pass, frame_context.heavy_queue_items, .Compute_Read_Write)
		frame_context.rejected_heavy_chunks = fg.frame_graph_read_write(frame_graph, build_heavy_queue_pass, frame_context.rejected_heavy_chunks, .Compute_Read_Write)
		frame_context.rejected_heavy_items = fg.frame_graph_read_write(frame_graph, build_heavy_queue_pass, frame_context.rejected_heavy_items, .Compute_Read_Write)

		finalize_heavy_queue_pass := fg.frame_graph_add_pass(
			frame_graph,
			"finalize_heavy_queue",
			.Graphics,
			execute_finalize_heavy_queue_pass,
			frame_context,
		)
		frame_context.heavy_queue_state = fg.frame_graph_read_write(frame_graph, finalize_heavy_queue_pass, frame_context.heavy_queue_state, .Compute_Read_Write)
		frame_context.rejected_heavy_chunks = fg.frame_graph_read_write(frame_graph, finalize_heavy_queue_pass, frame_context.rejected_heavy_chunks, .Compute_Read_Write)
		frame_context.rejected_heavy_items = fg.frame_graph_read_write(frame_graph, finalize_heavy_queue_pass, frame_context.rejected_heavy_items, .Compute_Read_Write)
	}
}

@(private)
render_graph_add_hiz_and_culling_phase2_passes :: proc(frame_graph: ^fg.Frame_Graph, frame_context: ^VoxelFrameGraphContext) {
	if config.occlusion_hiz {
		hiz_build_p1_pass := fg.frame_graph_add_pass(
			frame_graph,
			"hiz_build_p1",
			.Graphics,
			execute_hiz_build_pass,
			frame_context,
			!frame_context.hiz_active,
		)
		fg.frame_graph_read(frame_graph, hiz_build_p1_pass, frame_context.depth_buffer, .Depth_Sampled_Read)
		frame_context.hiz_pyramid = fg.frame_graph_write(frame_graph, hiz_build_p1_pass, frame_context.hiz_pyramid, .Compute_Write)
	}

	if frame_context.hiz_active {
		if frame_context.visible_count > 0 {
			build_p2_chunks_pass := fg.frame_graph_add_pass(
				frame_graph,
				"build_work_queue_p2_chunks",
				.Graphics,
				execute_build_work_queue_p2_chunks_pass,
				frame_context,
			)
			fg.frame_graph_read(frame_graph, build_p2_chunks_pass, frame_context.occupancy_pool, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_p2_chunks_pass, frame_context.material_plane_pool, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_p2_chunks_pass, frame_context.chunk_headers, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_p2_chunks_pass, frame_context.hiz_pyramid, .Sampled_Read)
			fg.frame_graph_read(frame_graph, build_p2_chunks_pass, frame_context.rejected_full_chunks, .Indirect_Read)
			fg.frame_graph_read(frame_graph, build_p2_chunks_pass, frame_context.rejected_full_chunks, .Compute_Read)
			frame_context.work_queue = fg.frame_graph_read_write(frame_graph, build_p2_chunks_pass, frame_context.work_queue, .Compute_Read_Write)

			build_p2_bricks_pass := fg.frame_graph_add_pass(
				frame_graph,
				"build_work_queue_p2_bricks",
				.Graphics,
				execute_build_work_queue_p2_bricks_pass,
				frame_context,
			)
			fg.frame_graph_read(frame_graph, build_p2_bricks_pass, frame_context.occupancy_pool, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_p2_bricks_pass, frame_context.material_plane_pool, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_p2_bricks_pass, frame_context.chunk_headers, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_p2_bricks_pass, frame_context.hiz_pyramid, .Sampled_Read)
			fg.frame_graph_read(frame_graph, build_p2_bricks_pass, frame_context.rejected_full_bricks, .Indirect_Read)
			fg.frame_graph_read(frame_graph, build_p2_bricks_pass, frame_context.rejected_full_bricks, .Compute_Read)
			frame_context.work_queue = fg.frame_graph_read_write(frame_graph, build_p2_bricks_pass, frame_context.work_queue, .Compute_Read_Write)

			finalize_p2_pass := fg.frame_graph_add_pass(
				frame_graph,
				"finalize_work_queue_p2",
				.Graphics,
				execute_finalize_work_queue_p2_pass,
				frame_context,
			)
			fg.frame_graph_read(frame_graph, finalize_p2_pass, frame_context.rejected_full_bricks, .Compute_Read)
			frame_context.work_queue = fg.frame_graph_read_write(frame_graph, finalize_p2_pass, frame_context.work_queue, .Compute_Read_Write)
		}

		if frame_context.coarse_visible_count > 0 {
			lod_build_p2_chunks_pass := fg.frame_graph_add_pass(
				frame_graph,
				"lod_build_p2_chunks",
				.Graphics,
				execute_lod_build_p2_chunks_pass,
				frame_context,
			)
			fg.frame_graph_read(frame_graph, lod_build_p2_chunks_pass, frame_context.occupancy_pool, .Compute_Read)
			fg.frame_graph_read(frame_graph, lod_build_p2_chunks_pass, frame_context.chunk_headers, .Compute_Read)
			fg.frame_graph_read(frame_graph, lod_build_p2_chunks_pass, frame_context.hiz_pyramid, .Sampled_Read)
			fg.frame_graph_read(frame_graph, lod_build_p2_chunks_pass, frame_context.rejected_coarse_chunks, .Indirect_Read)
			fg.frame_graph_read(frame_graph, lod_build_p2_chunks_pass, frame_context.rejected_coarse_chunks, .Compute_Read)
			frame_context.coarse_work_queue = fg.frame_graph_read_write(frame_graph, lod_build_p2_chunks_pass, frame_context.coarse_work_queue, .Compute_Read_Write)

			lod_build_p2_regions_pass := fg.frame_graph_add_pass(
				frame_graph,
				"lod_build_p2_regions",
				.Graphics,
				execute_lod_build_p2_regions_pass,
				frame_context,
			)
			fg.frame_graph_read(frame_graph, lod_build_p2_regions_pass, frame_context.occupancy_pool, .Compute_Read)
			fg.frame_graph_read(frame_graph, lod_build_p2_regions_pass, frame_context.chunk_headers, .Compute_Read)
			fg.frame_graph_read(frame_graph, lod_build_p2_regions_pass, frame_context.hiz_pyramid, .Sampled_Read)
			fg.frame_graph_read(frame_graph, lod_build_p2_regions_pass, frame_context.rejected_coarse_regions, .Indirect_Read)
			fg.frame_graph_read(frame_graph, lod_build_p2_regions_pass, frame_context.rejected_coarse_regions, .Compute_Read)
			frame_context.coarse_work_queue = fg.frame_graph_read_write(frame_graph, lod_build_p2_regions_pass, frame_context.coarse_work_queue, .Compute_Read_Write)

			lod_finalize_p2_pass := fg.frame_graph_add_pass(
				frame_graph,
				"lod_finalize_p2",
				.Graphics,
				execute_lod_finalize_p2_pass,
				frame_context,
			)
			fg.frame_graph_read(frame_graph, lod_finalize_p2_pass, frame_context.rejected_coarse_regions, .Compute_Read)
			frame_context.coarse_work_queue = fg.frame_graph_read_write(frame_graph, lod_finalize_p2_pass, frame_context.coarse_work_queue, .Compute_Read_Write)
		}

		if frame_context.visible_count > 0 {
			build_heavy_p2_chunks_pass := fg.frame_graph_add_pass(
				frame_graph,
				"build_heavy_p2_chunks",
				.Graphics,
				execute_build_heavy_p2_chunks_pass,
				frame_context,
			)
			fg.frame_graph_read(frame_graph, build_heavy_p2_chunks_pass, frame_context.occupancy_pool, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_heavy_p2_chunks_pass, frame_context.chunk_headers, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_heavy_p2_chunks_pass, frame_context.hiz_pyramid, .Sampled_Read)
			fg.frame_graph_read(frame_graph, build_heavy_p2_chunks_pass, frame_context.rejected_heavy_chunks, .Indirect_Read)
			fg.frame_graph_read(frame_graph, build_heavy_p2_chunks_pass, frame_context.rejected_heavy_chunks, .Compute_Read)
			frame_context.heavy_queue_state = fg.frame_graph_read_write(frame_graph, build_heavy_p2_chunks_pass, frame_context.heavy_queue_state, .Compute_Read_Write)
			frame_context.heavy_queue_items = fg.frame_graph_read_write(frame_graph, build_heavy_p2_chunks_pass, frame_context.heavy_queue_items, .Compute_Read_Write)

			build_heavy_p2_items_pass := fg.frame_graph_add_pass(
				frame_graph,
				"build_heavy_p2_items",
				.Graphics,
				execute_build_heavy_p2_items_pass,
				frame_context,
			)
			fg.frame_graph_read(frame_graph, build_heavy_p2_items_pass, frame_context.occupancy_pool, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_heavy_p2_items_pass, frame_context.chunk_headers, .Compute_Read)
			fg.frame_graph_read(frame_graph, build_heavy_p2_items_pass, frame_context.hiz_pyramid, .Sampled_Read)
			fg.frame_graph_read(frame_graph, build_heavy_p2_items_pass, frame_context.rejected_heavy_items, .Indirect_Read)
			fg.frame_graph_read(frame_graph, build_heavy_p2_items_pass, frame_context.rejected_heavy_items, .Compute_Read)
			frame_context.heavy_queue_state = fg.frame_graph_read_write(frame_graph, build_heavy_p2_items_pass, frame_context.heavy_queue_state, .Compute_Read_Write)
			frame_context.heavy_queue_items = fg.frame_graph_read_write(frame_graph, build_heavy_p2_items_pass, frame_context.heavy_queue_items, .Compute_Read_Write)

			finalize_heavy_p2_pass := fg.frame_graph_add_pass(
				frame_graph,
				"finalize_heavy_p2",
				.Graphics,
				execute_finalize_heavy_p2_pass,
				frame_context,
			)
			fg.frame_graph_read(frame_graph, finalize_heavy_p2_pass, frame_context.rejected_heavy_items, .Compute_Read)
			frame_context.heavy_queue_state = fg.frame_graph_read_write(frame_graph, finalize_heavy_p2_pass, frame_context.heavy_queue_state, .Compute_Read_Write)
		}
	}
}

@(private)
render_graph_add_hiz_build_p2_pass :: proc(frame_graph: ^fg.Frame_Graph, frame_context: ^VoxelFrameGraphContext) {
	hiz_build_p2_pass := fg.frame_graph_add_pass(
		frame_graph,
		"hiz_build_p2",
		.Graphics,
		execute_hiz_build_pass,
		frame_context,
		true,
	)
	fg.frame_graph_read(frame_graph, hiz_build_p2_pass, frame_context.depth_buffer, .Depth_Sampled_Read)
	frame_context.hiz_pyramid = fg.frame_graph_write(frame_graph, hiz_build_p2_pass, frame_context.hiz_pyramid, .Compute_Write)
}

@(private="file")
execute_clear_rejected_buffers_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	rejected_buffers := [6]vk.Buffer {
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_full_chunks),
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_full_bricks),
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_coarse_chunks),
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_coarse_regions),
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_heavy_chunks),
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_heavy_items),
	}
	rejected_fill_bytes := vk.DeviceSize(HIZ_REJECTED_STATE_WORDS * 4)
	for buffer_handle in rejected_buffers {
		vk.CmdFillBuffer(
			command_buffer,
			buffer_handle,
			0,
			rejected_fill_bytes,
			0,
		)
	}
}

@(private="file")
execute_lod_clear_work_queue_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	vk.CmdFillBuffer(
		command_buffer,
		voxel_gpu.coarse_work_queue.handle,
		frame_context.coarse_state_offset,
		COARSE_WORK_QUEUE_STATE_WORDS * 4,
		0,
	)
}

@(private="file")
execute_lod_build_work_queue_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.coarse_push_constants,
		voxel_gpu.coarse_build_queue_pipeline,
		frame_context.coarse_visible_count,
	)
}

@(private="file")
execute_lod_finalize_work_queue_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.coarse_push_constants,
		voxel_gpu.coarse_finalize_queue_pipeline,
		1,
	)
}

@(private="file")
execute_clear_work_queue_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	vk.CmdFillBuffer(
		command_buffer,
		voxel_gpu.work_queue.handle,
		frame_context.state_offset,
		WORK_QUEUE_STATE_WORDS * 4,
		0,
	)
}

@(private="file")
execute_build_work_queue_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.build_work_queue_pipeline,
		frame_context.visible_count,
	)
}

@(private="file")
execute_finalize_work_queue_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.finalize_work_queue_pipeline,
		1,
	)
}

@(private="file")
execute_clear_heavy_queue_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	vk.CmdFillBuffer(
		command_buffer,
		voxel_gpu.heavy_queue_state.handle,
		frame_context.heavy_state_offset,
		vk.DeviceSize(WORK_QUEUE_STATE_WORDS * size_of(u32)),
		0,
	)
}

@(private="file")
execute_build_heavy_queue_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.build_heavy_queue_pipeline,
		frame_context.visible_count,
	)
}

@(private="file")
execute_finalize_heavy_queue_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.finalize_heavy_queue_pipeline,
		1,
	)
}

@(private="file")
execute_hiz_build_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	depth_view := fg.frame_graph_get_vk_image_view(frame_graph, frame_context.depth_buffer)
	voxel_hiz_record_mip_chain(command_buffer, depth_view)
}

@(private="file")
execute_build_work_queue_p2_chunks_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute_indirect(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.build_work_queue_p2_chunks_pipeline,
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_full_chunks),
		vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
	)
}

@(private="file")
execute_build_work_queue_p2_bricks_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute_indirect(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.build_work_queue_p2_bricks_pipeline,
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_full_bricks),
		vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
	)
}

@(private="file")
execute_finalize_work_queue_p2_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.finalize_work_queue_p2_pipeline,
		1,
	)
}

@(private="file")
execute_lod_build_p2_chunks_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute_indirect(
		command_buffer,
		frame_context,
		&frame_context.coarse_push_constants,
		voxel_gpu.coarse_build_queue_p2_chunks_pipeline,
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_coarse_chunks),
		vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
	)
}

@(private="file")
execute_lod_build_p2_regions_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute_indirect(
		command_buffer,
		frame_context,
		&frame_context.coarse_push_constants,
		voxel_gpu.coarse_build_queue_p2_regions_pipeline,
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_coarse_regions),
		vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
	)
}

@(private="file")
execute_lod_finalize_p2_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.coarse_push_constants,
		voxel_gpu.coarse_finalize_queue_p2_pipeline,
		1,
	)
}

@(private="file")
execute_build_heavy_p2_chunks_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute_indirect(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.build_heavy_queue_p2_chunks_pipeline,
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_heavy_chunks),
		vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
	)
}

@(private="file")
execute_build_heavy_p2_items_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute_indirect(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.build_heavy_queue_p2_items_pipeline,
		fg.frame_graph_get_vk_buffer(frame_graph, frame_context.rejected_heavy_items),
		vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
	)
}

@(private="file")
execute_finalize_heavy_p2_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.finalize_heavy_queue_p2_pipeline,
		1,
	)
}
