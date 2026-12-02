package framegraph

import vk "vendor:vulkan"

frame_graph_execute :: proc(frame_graph: ^Frame_Graph, command_buffer: vk.CommandBuffer, hooks: Executor_Hooks = {}) {
	frame_graph_execute_queue(frame_graph, command_buffer, .Graphics, hooks)
}

frame_graph_execute_queue :: proc(
	frame_graph: ^Frame_Graph,
	command_buffer: vk.CommandBuffer,
	queue: Queue_Type,
	hooks: Executor_Hooks = {},
) {
	if frame_graph == nil {
		return
	}

	execution_order := frame_graph.graphics_order[:] if queue == .Graphics else frame_graph.async_compute_order[:]
	execute_pass_slice(frame_graph, command_buffer, execution_order, hooks)
}

frame_graph_find_first_cross_queue_consumer_index :: proc(frame_graph: ^Frame_Graph) -> int {
	if frame_graph == nil {
		return 0
	}
	earliest_index := len(frame_graph.graphics_order)
	for pass_handle, index in frame_graph.graphics_order {
		for dependency in frame_graph.cross_queue_dependencies {
			if dependency.destination_queue == .Graphics && dependency.destination_pass == pass_handle {
				if index < earliest_index {
					earliest_index = index
				}
				break
			}
		}
	}
	return earliest_index
}

frame_graph_execute_graphics_range :: proc(
	frame_graph: ^Frame_Graph,
	command_buffer: vk.CommandBuffer,
	start_index: int,
	end_index: int,
	hooks: Executor_Hooks = {},
) {
	if frame_graph == nil {
		return
	}
	total_count := len(frame_graph.graphics_order)
	clamped_start := clamp(start_index, 0, total_count)
	clamped_end := clamp(end_index, clamped_start, total_count)
	execute_pass_slice(frame_graph, command_buffer, frame_graph.graphics_order[clamped_start:clamped_end], hooks)
}

@(private="file")
execute_pass_slice :: proc(
	frame_graph: ^Frame_Graph,
	command_buffer: vk.CommandBuffer,
	execution_order: []Pass_Handle,
	hooks: Executor_Hooks,
) {
	for pass_handle in execution_order {
		render_pass := &frame_graph.passes[pass_handle]

		if command_buffer != nil && (len(render_pass.buffer_barriers) > 0 || len(render_pass.image_barriers) > 0) {
			dependency_info := vk.DependencyInfo {
				sType                    = .DEPENDENCY_INFO,
				bufferMemoryBarrierCount = u32(len(render_pass.buffer_barriers)),
				pBufferMemoryBarriers    = raw_data(render_pass.buffer_barriers) if len(render_pass.buffer_barriers) > 0 else nil,
				imageMemoryBarrierCount  = u32(len(render_pass.image_barriers)),
				pImageMemoryBarriers     = raw_data(render_pass.image_barriers) if len(render_pass.image_barriers) > 0 else nil,
			}
			vk.CmdPipelineBarrier2(command_buffer, &dependency_info)
		}

		pass_token: u64 = 0
		if hooks.on_pass_begin != nil {
			pass_token = hooks.on_pass_begin(command_buffer, render_pass, hooks.user_data)
		}

		if render_pass.is_graphics && command_buffer != nil {
			begin_dynamic_rendering(command_buffer, frame_graph, render_pass)
		}

		if render_pass.execute != nil {
			render_pass.execute(command_buffer, frame_graph, render_pass.user_data)
		}

		if render_pass.is_graphics && command_buffer != nil {
			vk.CmdEndRendering(command_buffer)
		}

		if hooks.on_pass_end != nil {
			hooks.on_pass_end(command_buffer, render_pass, pass_token, hooks.user_data)
		}
	}
}

@(private = "file")
begin_dynamic_rendering :: proc(
	command_buffer: vk.CommandBuffer,
	frame_graph: ^Frame_Graph,
	render_pass: ^Render_Pass_Node,
) {
	color_attachment_count := min(render_pass.color_attachment_count, u32(MAX_COLOR_ATTACHMENTS))
	color_attachments: [MAX_COLOR_ATTACHMENTS]vk.RenderingAttachmentInfo
	for attachment_index in 0 ..< color_attachment_count {
		attachment_description := render_pass.color_attachments[attachment_index]
		color_attachments[attachment_index] = vk.RenderingAttachmentInfo {
			sType       = .RENDERING_ATTACHMENT_INFO,
			imageView   = frame_graph_get_vk_image_view(frame_graph, attachment_description.handle),
			imageLayout = .COLOR_ATTACHMENT_OPTIMAL,
			loadOp      = attachment_description.load_op,
			storeOp     = attachment_description.store_op,
			clearValue  = attachment_description.clear_value,
		}
	}

	depth_attachment: vk.RenderingAttachmentInfo
	if render_pass.has_depth_attachment {
		depth_layout: vk.ImageLayout = .DEPTH_READ_ONLY_OPTIMAL if render_pass.depth_attachment.read_only else .DEPTH_ATTACHMENT_OPTIMAL
		depth_attachment = vk.RenderingAttachmentInfo {
			sType       = .RENDERING_ATTACHMENT_INFO,
			imageView   = frame_graph_get_vk_image_view(frame_graph, render_pass.depth_attachment.handle),
			imageLayout = depth_layout,
			loadOp      = render_pass.depth_attachment.load_op,
			storeOp     = render_pass.depth_attachment.store_op,
			clearValue  = render_pass.depth_attachment.clear_value,
		}
	}

	rendering_info := vk.RenderingInfo {
		sType                = .RENDERING_INFO,
		renderArea           = vk.Rect2D{offset = {0, 0}, extent = render_pass.render_extent},
		layerCount           = 1,
		colorAttachmentCount = color_attachment_count,
		pColorAttachments    = &color_attachments[0] if color_attachment_count > 0 else nil,
		pDepthAttachment     = &depth_attachment if render_pass.has_depth_attachment else nil,
	}
	vk.CmdBeginRendering(command_buffer, &rendering_info)

	viewport := vk.Viewport {
		width    = f32(render_pass.render_extent.width),
		height   = f32(render_pass.render_extent.height),
		maxDepth = 1.0,
	}
	vk.CmdSetViewport(command_buffer, 0, 1, &viewport)

	scissor := vk.Rect2D {
		extent = render_pass.render_extent,
	}
	vk.CmdSetScissor(command_buffer, 0, 1, &scissor)
}
