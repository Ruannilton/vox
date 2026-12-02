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
dispatch_compute :: proc(
	command_buffer: vk.CommandBuffer,
	frame_context: ^VoxelFrameGraphContext,
	push_constants: ^VoxelPushConstants,
	pipeline: vk.Pipeline,
	group_count_x: u32,
) {
	render_graph_bind_compute_descriptors(command_buffer, frame_context)
	vk.CmdPushConstants(command_buffer, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, push_constants)
	vk.CmdBindPipeline(command_buffer, .COMPUTE, pipeline)
	vk.CmdDispatch(command_buffer, group_count_x, 1, 1)
}

@(private="file")
dispatch_compute_indirect :: proc(
	command_buffer: vk.CommandBuffer,
	frame_context: ^VoxelFrameGraphContext,
	push_constants: ^VoxelPushConstants,
	pipeline: vk.Pipeline,
	indirect_buffer: vk.Buffer,
	indirect_offset: vk.DeviceSize,
) {
	render_graph_bind_compute_descriptors(command_buffer, frame_context)
	vk.CmdPushConstants(command_buffer, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, push_constants)
	vk.CmdBindPipeline(command_buffer, .COMPUTE, pipeline)
	vk.CmdDispatchIndirect(command_buffer, indirect_buffer, indirect_offset)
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

@(private="file")
execute_clear_rejected_buffers_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	rejected_buffers := [6]vk.Buffer {
		voxel_hiz.rejected_full_chunks.handle,
		voxel_hiz.rejected_full_bricks.handle,
		voxel_hiz.rejected_coarse_chunks.handle,
		voxel_hiz.rejected_coarse_regions.handle,
		voxel_hiz.rejected_heavy_chunks.handle,
		voxel_hiz.rejected_heavy_items.handle,
	}
	rejected_fill_bytes := vk.DeviceSize(HIZ_REJECTED_STATE_WORDS * 4)
	for buffer_index in 0 ..< 6 {
		vk.CmdFillBuffer(
			command_buffer,
			rejected_buffers[buffer_index],
			frame_context.rejected_offsets[buffer_index],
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
execute_hiz_build_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	voxel_hiz_record_mip_chain(command_buffer, frame_context.frame_index)
}

@(private="file")
execute_build_work_queue_p2_chunks_pass :: proc(command_buffer: vk.CommandBuffer, frame_graph: ^fg.Frame_Graph, user_data: rawptr) {
	frame_context := cast(^VoxelFrameGraphContext)user_data
	dispatch_compute_indirect(
		command_buffer,
		frame_context,
		&frame_context.push_constants,
		voxel_gpu.build_work_queue_p2_chunks_pipeline,
		voxel_hiz.rejected_full_chunks.handle,
		frame_context.rejected_offsets[0] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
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
		voxel_hiz.rejected_full_bricks.handle,
		frame_context.rejected_offsets[1] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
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
		voxel_hiz.rejected_coarse_chunks.handle,
		frame_context.rejected_offsets[2] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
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
		voxel_hiz.rejected_coarse_regions.handle,
		frame_context.rejected_offsets[3] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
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
		voxel_hiz.rejected_heavy_chunks.handle,
		frame_context.rejected_offsets[4] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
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
		voxel_hiz.rejected_heavy_items.handle,
		frame_context.rejected_offsets[5] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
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
