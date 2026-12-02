package framegraph

import vk "vendor:vulkan"

usage_to_sync_state :: proc(usage: Resource_Usage) -> Sync_State {
	switch usage {
	case .Compute_Read:
		return Sync_State{
			stage    = {.COMPUTE_SHADER},
			access   = {.SHADER_STORAGE_READ},
			layout   = .GENERAL,
			is_write = false,
		}
	case .Compute_Write:
		return Sync_State{
			stage    = {.COMPUTE_SHADER},
			access   = {.SHADER_STORAGE_WRITE},
			layout   = .GENERAL,
			is_write = true,
		}
	case .Compute_Read_Write:
		return Sync_State{
			stage    = {.COMPUTE_SHADER},
			access   = {.SHADER_STORAGE_READ, .SHADER_STORAGE_WRITE},
			layout   = .GENERAL,
			is_write = true,
		}
	case .Indirect_Read:
		return Sync_State{
			stage    = {.DRAW_INDIRECT},
			access   = {.INDIRECT_COMMAND_READ},
			layout   = .UNDEFINED,
			is_write = false,
		}
	case .Mesh_Shader_Read:
		return Sync_State{
			stage    = {.TASK_SHADER_EXT, .MESH_SHADER_EXT},
			access   = {.SHADER_STORAGE_READ},
			layout   = .UNDEFINED,
			is_write = false,
		}
	case .Fragment_Read:
		return Sync_State{
			stage    = {.FRAGMENT_SHADER},
			access   = {.SHADER_STORAGE_READ},
			layout   = .GENERAL,
			is_write = false,
		}
	case .Sampled_Read:
		return Sync_State{
			stage    = {.FRAGMENT_SHADER, .COMPUTE_SHADER},
			access   = {.SHADER_SAMPLED_READ},
			layout   = .SHADER_READ_ONLY_OPTIMAL,
			is_write = false,
		}
	case .Depth_Sampled_Read:
		return Sync_State{
			stage    = {.FRAGMENT_SHADER, .COMPUTE_SHADER},
			access   = {.SHADER_SAMPLED_READ},
			layout   = .SHADER_READ_ONLY_OPTIMAL,
			is_write = false,
		}
	case .Color_Attachment_Write:
		return Sync_State{
			stage    = {.COLOR_ATTACHMENT_OUTPUT},
			access   = {.COLOR_ATTACHMENT_WRITE},
			layout   = .COLOR_ATTACHMENT_OPTIMAL,
			is_write = true,
		}
	case .Color_Attachment_Read_Write:
		return Sync_State{
			stage    = {.COLOR_ATTACHMENT_OUTPUT},
			access   = {.COLOR_ATTACHMENT_READ, .COLOR_ATTACHMENT_WRITE},
			layout   = .COLOR_ATTACHMENT_OPTIMAL,
			is_write = true,
		}
	case .Depth_Attachment_Write:
		return Sync_State{
			stage    = {.EARLY_FRAGMENT_TESTS, .LATE_FRAGMENT_TESTS},
			access   = {.DEPTH_STENCIL_ATTACHMENT_READ, .DEPTH_STENCIL_ATTACHMENT_WRITE},
			layout   = .DEPTH_ATTACHMENT_OPTIMAL,
			is_write = true,
		}
	case .Depth_Attachment_Read_Only:
		return Sync_State{
			stage    = {.EARLY_FRAGMENT_TESTS, .LATE_FRAGMENT_TESTS},
			access   = {.DEPTH_STENCIL_ATTACHMENT_READ},
			layout   = .DEPTH_READ_ONLY_OPTIMAL,
			is_write = false,
		}
	case .Transfer_Src:
		return Sync_State{
			stage    = {.TRANSFER},
			access   = {.TRANSFER_READ},
			layout   = .TRANSFER_SRC_OPTIMAL,
			is_write = false,
		}
	case .Transfer_Dst:
		return Sync_State{
			stage    = {.TRANSFER},
			access   = {.TRANSFER_WRITE},
			layout   = .TRANSFER_DST_OPTIMAL,
			is_write = true,
		}
	case .Present:
		return Sync_State{
			stage    = {},
			access   = {},
			layout   = .PRESENT_SRC_KHR,
			is_write = false,
		}
	}
	return Sync_State{}
}

@(private)
frame_graph_infer_barriers :: proc(frame_graph: ^Frame_Graph) {
	physical_count := len(frame_graph.physical_resources)
	if physical_count == 0 {
		return
	}

	last_sync := make([]Sync_State, physical_count, context.temp_allocator)
	last_queue := make([]Queue_Type, physical_count, context.temp_allocator)
	last_pass := make([]Pass_Handle, physical_count, context.temp_allocator)
	has_last_pass := make([]bool, physical_count, context.temp_allocator)
	written_this_frame := make([]bool, physical_count, context.temp_allocator)
	has_pending_write := make([]bool, physical_count, context.temp_allocator)
	pending_write_sync := make([]Sync_State, physical_count, context.temp_allocator)
	synced_readers_stage := make([]vk.PipelineStageFlags2, physical_count, context.temp_allocator)
	synced_readers_access := make([]vk.AccessFlags2, physical_count, context.temp_allocator)

	max_block_index := -1
	for physical_index in 0 ..< physical_count {
		physical_resource := &frame_graph.physical_resources[physical_index]
		initial_stage := physical_resource.initial_stage
		if initial_stage == {} {
			initial_stage = {.TOP_OF_PIPE}
		}
		last_sync[physical_index] = Sync_State {
			stage    = initial_stage,
			access   = {},
			layout   = physical_resource.initial_layout,
			is_write = false,
		}
		if physical_resource.backing_block_index > max_block_index {
			max_block_index = physical_resource.backing_block_index
		}
	}

	block_count := max_block_index + 1 if max_block_index >= 0 else 0
	block_has_owner := make([]bool, block_count, context.temp_allocator)
	block_last_owner := make([]u32, block_count, context.temp_allocator)
	block_last_sync := make([]Sync_State, block_count, context.temp_allocator)
	block_last_queue := make([]Queue_Type, block_count, context.temp_allocator)

	touched := make([]bool, physical_count, context.temp_allocator)
	merged_sync := make([]Sync_State, physical_count, context.temp_allocator)
	touched_order := make([dynamic]u32, 0, physical_count, context.temp_allocator)

	for pass_handle in frame_graph.execution_order {
		if pass_handle == INVALID_PASS || int(pass_handle) >= len(frame_graph.passes) {
			continue
		}
		render_pass := &frame_graph.passes[u32(pass_handle)]
		effective_queue := render_pass.queue if frame_graph.has_async_compute else .Graphics

		for attachment_index in 0 ..< render_pass.color_attachment_count {
			color_attachment := &render_pass.color_attachments[attachment_index]
			if !color_attachment.infer_load_op {
				continue
			}
			if color_attachment.handle == INVALID_RESOURCE || int(color_attachment.handle) >= len(frame_graph.virtual_resources) {
				continue
			}
			physical_id := frame_graph.virtual_resources[u32(color_attachment.handle)].physical_id
			if int(physical_id) >= physical_count {
				continue
			}
			color_attachment.load_op = .LOAD if written_this_frame[physical_id] else .CLEAR
		}

		for resource_access in render_pass.reads {
			if resource_access.handle == INVALID_RESOURCE || int(resource_access.handle) >= len(frame_graph.virtual_resources) {
				continue
			}
			physical_id := frame_graph.virtual_resources[u32(resource_access.handle)].physical_id
			if int(physical_id) >= physical_count {
				continue
			}
			access_sync := usage_to_sync_state(resource_access.usage)
			if !touched[physical_id] {
				touched[physical_id] = true
				merged_sync[physical_id] = access_sync
				append(&touched_order, physical_id)
			} else {
				merged_sync[physical_id].stage |= access_sync.stage
				merged_sync[physical_id].access |= access_sync.access
				if merged_sync[physical_id].layout == .UNDEFINED && access_sync.layout != .UNDEFINED {
					merged_sync[physical_id].layout = access_sync.layout
				}
			}
		}

		for resource_access in render_pass.writes {
			if resource_access.handle == INVALID_RESOURCE || int(resource_access.handle) >= len(frame_graph.virtual_resources) {
				continue
			}
			physical_id := frame_graph.virtual_resources[u32(resource_access.handle)].physical_id
			if int(physical_id) >= physical_count {
				continue
			}
			access_sync := usage_to_sync_state(resource_access.usage)
			if !touched[physical_id] {
				touched[physical_id] = true
				merged_sync[physical_id] = access_sync
				append(&touched_order, physical_id)
			} else {
				merged_sync[physical_id].stage |= access_sync.stage
				merged_sync[physical_id].access |= access_sync.access
				merged_sync[physical_id].is_write = merged_sync[physical_id].is_write || access_sync.is_write
				if access_sync.layout != .UNDEFINED {
					merged_sync[physical_id].layout = access_sync.layout
				}
			}
		}

		for physical_id in touched_order {
			touched[physical_id] = false
			physical_resource := &frame_graph.physical_resources[physical_id]
			destination_sync := merged_sync[physical_id]
			previous_sync := last_sync[physical_id]

			cross_queue_handoff := false
			if frame_graph.has_async_compute && has_last_pass[physical_id] && last_queue[physical_id] != effective_queue {
				cross_queue_handoff = true
				append(
					&frame_graph.cross_queue_dependencies,
					Cross_Queue_Dependency {
						source_queue      = last_queue[physical_id],
						destination_queue = effective_queue,
						source_pass       = last_pass[physical_id],
						destination_pass  = pass_handle,
						physical_id       = physical_id,
					},
				)
			}

			aliased_owner_changed := false
			inter_frame_block_sync := false
			preserved_single_owner_layout := vk.ImageLayout.UNDEFINED
			block_index := physical_resource.backing_block_index
			if block_index >= 0 {
				if block_has_owner[block_index] {
					if block_last_owner[block_index] != physical_id {
						aliased_owner_changed = true
						old_owner := block_last_owner[block_index]
						previous_sync = block_last_sync[block_index]
						previous_sync.stage = pending_write_sync[old_owner].stage | synced_readers_stage[old_owner] | block_last_sync[block_index].stage
						previous_sync.access = pending_write_sync[old_owner].access if has_pending_write[old_owner] else {}
						if frame_graph.has_async_compute && block_last_queue[block_index] == .Graphics && effective_queue == .Async_Compute {
							frame_graph.inter_frame_async_wait_required = true
						}
					}
				} else {
					if frame_graph.transient_pool != nil && block_index < len(frame_graph.transient_pool.memory_blocks) {
						pool_block := &frame_graph.transient_pool.memory_blocks[block_index]
						prev_frame_stage := pool_block.last_frame_stage
						prev_frame_access := pool_block.last_frame_access
						if prev_frame_stage != {} {
							inter_frame_block_sync = true
							previous_sync.stage = prev_frame_stage
							previous_sync.access = prev_frame_access
							if pool_block.last_frame_owner_name == physical_resource.name && pool_block.last_frame_layout != .UNDEFINED {
								preserved_single_owner_layout = pool_block.last_frame_layout
							}
						}
					}
					if frame_graph.has_async_compute && effective_queue == .Async_Compute {
						frame_graph.inter_frame_async_wait_required = true
					}
				}
			}

			old_layout := preserved_single_owner_layout if inter_frame_block_sync else (vk.ImageLayout.UNDEFINED if aliased_owner_changed else previous_sync.layout)
			layout_changed := physical_resource.kind == .Image && old_layout != destination_sync.layout
			emit_barrier := false

			if cross_queue_handoff {
				if physical_resource.kind == .Image && layout_changed {
					previous_sync.stage = {.TOP_OF_PIPE}
					previous_sync.access = {}
					emit_barrier = true
				}
			} else if aliased_owner_changed || inter_frame_block_sync {
				emit_barrier = true
			} else if destination_sync.is_write {
				if has_pending_write[physical_id] {
					previous_sync = pending_write_sync[physical_id]
					previous_sync.stage |= synced_readers_stage[physical_id]
					previous_sync.access |= synced_readers_access[physical_id]
					emit_barrier = true
				} else if layout_changed || has_last_pass[physical_id] {
					if synced_readers_stage[physical_id] != {} {
						previous_sync.stage = synced_readers_stage[physical_id]
					}
					previous_sync.access = {}
					emit_barrier = true
				}
			} else {
				needs_write_sync := has_pending_write[physical_id] && (
					((destination_sync.stage & synced_readers_stage[physical_id]) != destination_sync.stage) ||
					((destination_sync.access & synced_readers_access[physical_id]) != destination_sync.access)
				)
				if layout_changed || needs_write_sync {
					if has_pending_write[physical_id] {
						previous_sync.stage = pending_write_sync[physical_id].stage
						previous_sync.access = pending_write_sync[physical_id].access
					}
					emit_barrier = true
				}
			}

			if emit_barrier {
				if physical_resource.kind == .Buffer {
					append(
						&render_pass.buffer_barriers,
						vk.BufferMemoryBarrier2 {
							sType               = .BUFFER_MEMORY_BARRIER_2,
							srcStageMask        = previous_sync.stage,
							srcAccessMask       = previous_sync.access,
							dstStageMask        = destination_sync.stage,
							dstAccessMask       = destination_sync.access,
							srcQueueFamilyIndex = vk.QUEUE_FAMILY_IGNORED,
							dstQueueFamilyIndex = vk.QUEUE_FAMILY_IGNORED,
							buffer              = physical_resource.vk_buffer,
							offset              = 0,
							size                = vk.DeviceSize(vk.WHOLE_SIZE),
						},
					)
				} else if physical_resource.kind == .Image {
					append(
						&render_pass.image_barriers,
						vk.ImageMemoryBarrier2 {
							sType               = .IMAGE_MEMORY_BARRIER_2,
							srcStageMask        = previous_sync.stage,
							srcAccessMask       = previous_sync.access,
							dstStageMask        = destination_sync.stage,
							dstAccessMask       = destination_sync.access,
							oldLayout           = old_layout,
							newLayout           = destination_sync.layout,
							srcQueueFamilyIndex = vk.QUEUE_FAMILY_IGNORED,
							dstQueueFamilyIndex = vk.QUEUE_FAMILY_IGNORED,
							image               = physical_resource.vk_image,
							subresourceRange = vk.ImageSubresourceRange {
								aspectMask     = physical_resource.image_desc.aspect,
								baseMipLevel   = 0,
								levelCount     = max(physical_resource.image_desc.mip_levels, 1),
								baseArrayLayer = 0,
								layerCount     = max(physical_resource.image_desc.array_layers, 1),
							},
						},
					)
					if aliased_owner_changed {
						render_pass.aliased_image_transitions += 1
					}
				}
				frame_graph.total_barriers += 1
			}

			last_sync[physical_id] = destination_sync
			last_queue[physical_id] = effective_queue
			last_pass[physical_id] = pass_handle
			has_last_pass[physical_id] = true
			if destination_sync.is_write {
				written_this_frame[physical_id] = true
				has_pending_write[physical_id] = true
				pending_write_sync[physical_id] = destination_sync
				synced_readers_stage[physical_id] = {}
				synced_readers_access[physical_id] = {}
			} else {
				synced_readers_stage[physical_id] |= destination_sync.stage
				synced_readers_access[physical_id] |= destination_sync.access
			}
			if block_index >= 0 {
				block_has_owner[block_index] = true
				block_last_owner[block_index] = physical_id
				block_last_sync[block_index] = destination_sync
				block_last_queue[block_index] = effective_queue
			}
		}

		clear(&touched_order)
	}

	if frame_graph.transient_pool != nil {
		pool_block_count := len(frame_graph.transient_pool.memory_blocks)
		for block_index in 0 ..< min(block_count, pool_block_count) {
			if !block_has_owner[block_index] {
				continue
			}
			owner := block_last_owner[block_index]
			frame_graph.transient_pool.memory_blocks[block_index].last_frame_stage =
				pending_write_sync[owner].stage | synced_readers_stage[owner] | block_last_sync[block_index].stage
			frame_graph.transient_pool.memory_blocks[block_index].last_frame_access =
				pending_write_sync[owner].access if has_pending_write[owner] else {}
			frame_graph.transient_pool.memory_blocks[block_index].last_frame_owner_name =
				frame_graph.physical_resources[owner].name
			frame_graph.transient_pool.memory_blocks[block_index].last_frame_layout =
				block_last_sync[block_index].layout
		}
	}
}
