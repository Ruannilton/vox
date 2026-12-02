package framegraph

@(private="file")
Visit_State :: enum u8 {
	Unvisited,
	Visiting,
	Visited,
}

frame_graph_compile :: proc(frame_graph: ^Frame_Graph) -> Compile_Error {
	compile_error := compile_topology_and_lifetimes(frame_graph)
	if compile_error != .None {
		return compile_error
	}

	if frame_graph.transient_pool != nil && frame_graph.transient_pool.initialized {
		transient_pool_allocate_frame_resources(frame_graph.transient_pool, frame_graph)
	}

	frame_graph_infer_barriers(frame_graph)
	return .None
}

frame_graph_compile_with_cpu_aliasing :: proc(
	frame_graph: ^Frame_Graph,
	allocator := context.temp_allocator,
) -> (
	Compile_Error,
	[dynamic]Aliased_Memory_Block,
	u64,
	u64,
) {
	compile_error := compile_topology_and_lifetimes(frame_graph)
	if compile_error != .None {
		return compile_error, nil, 0, 0
	}

	blocks, unaliased_bytes, aliased_bytes := transient_pool_plan_aliasing_cpu(frame_graph, allocator)
	frame_graph_infer_barriers(frame_graph)
	return .None, blocks, unaliased_bytes, aliased_bytes
}

@(private)
compile_topology_and_lifetimes :: proc(frame_graph: ^Frame_Graph) -> Compile_Error {
	clear(&frame_graph.execution_order)
	clear(&frame_graph.graphics_order)
	clear(&frame_graph.async_compute_order)
	clear(&frame_graph.cross_queue_dependencies)
	frame_graph.total_barriers = 0
	frame_graph.culled_pass_count = 0
	frame_graph.inter_frame_async_wait_required = false

	for &pass_node in frame_graph.passes {
		pass_node.culled = true
		clear(&pass_node.buffer_barriers)
		clear(&pass_node.image_barriers)
		pass_node.aliased_image_transitions = 0
	}

	for &physical_resource in frame_graph.physical_resources {
		physical_resource.first_pass = max(int)
		physical_resource.last_pass = -1
		physical_resource.backing_block_index = INVALID_BLOCK
	}

	for &virtual_resource in frame_graph.virtual_resources {
		virtual_resource.ref_count = 0
	}

	virtual_resource_count := u64(len(frame_graph.virtual_resources))
	for &pass_node in frame_graph.passes {
		for resource_access in pass_node.reads {
			if u64(resource_access.handle) >= virtual_resource_count {
				return .Invalid_Handle
			}
		}
		for resource_access in pass_node.writes {
			if u64(resource_access.handle) >= virtual_resource_count {
				return .Invalid_Handle
			}
		}
	}

	if frame_graph.backbuffer_target != INVALID_RESOURCE && u64(frame_graph.backbuffer_target) >= virtual_resource_count {
		return .Invalid_Handle
	}

	visit_states := make([]Visit_State, len(frame_graph.passes), context.temp_allocator)
	defer delete(visit_states, context.temp_allocator)

	for &pass_node, pass_index in frame_graph.passes {
		if pass_node.has_side_effects && visit_states[pass_index] == .Unvisited {
			compile_error := visit_pass_dfs(frame_graph, Pass_Handle(pass_index), visit_states)
			if compile_error != .None {
				return compile_error
			}
		}
	}

	if frame_graph.backbuffer_target != INVALID_RESOURCE {
		backbuffer_resource := &frame_graph.virtual_resources[int(frame_graph.backbuffer_target)]
		backbuffer_resource.ref_count += 1
		if backbuffer_resource.producer != INVALID_PASS {
			compile_error := visit_pass_dfs(frame_graph, backbuffer_resource.producer, visit_states)
			if compile_error != .None {
				return compile_error
			}
		}
	}

	for &pass_node in frame_graph.passes {
		if pass_node.culled {
			frame_graph.culled_pass_count += 1
		}
	}

	for pass_handle in frame_graph.execution_order {
		pass_node := &frame_graph.passes[int(pass_handle)]
		if !frame_graph.has_async_compute || pass_node.queue == .Graphics {
			append(&frame_graph.graphics_order, pass_handle)
		} else {
			append(&frame_graph.async_compute_order, pass_handle)
		}
	}

	physical_resource_count := u64(len(frame_graph.physical_resources))
	for pass_handle, execution_index in frame_graph.execution_order {
		pass_node := &frame_graph.passes[int(pass_handle)]
		effective_index := 0 if (frame_graph.has_async_compute && pass_node.queue == .Async_Compute) else execution_index
		for resource_access in pass_node.reads {
			update_physical_resource_lifetime(frame_graph, resource_access.handle, effective_index, physical_resource_count)
		}
		for resource_access in pass_node.writes {
			update_physical_resource_lifetime(frame_graph, resource_access.handle, effective_index, physical_resource_count)
		}
	}

	return .None
}

@(private="file")
visit_pass_dfs :: proc(
	frame_graph: ^Frame_Graph,
	pass_handle: Pass_Handle,
	visit_states: []Visit_State,
) -> Compile_Error {
	if pass_handle == INVALID_PASS || u64(pass_handle) >= u64(len(frame_graph.passes)) {
		return .Invalid_Handle
	}

	pass_index := int(pass_handle)
	if visit_states[pass_index] == .Visited {
		return .None
	}
	if visit_states[pass_index] == .Visiting {
		return .Cycle_Detected
	}

	visit_states[pass_index] = .Visiting

	pass_node := &frame_graph.passes[pass_index]
	for resource_access in pass_node.reads {
		virtual_resource := &frame_graph.virtual_resources[int(resource_access.handle)]
		virtual_resource.ref_count += 1
		if virtual_resource.producer != INVALID_PASS {
			compile_error := visit_pass_dfs(frame_graph, virtual_resource.producer, visit_states)
			if compile_error != .None {
				return compile_error
			}
		}
	}

	visit_states[pass_index] = .Visited
	pass_node.culled = false
	append(&frame_graph.execution_order, pass_handle)

	return .None
}

@(private="file")
update_physical_resource_lifetime :: proc(
	frame_graph: ^Frame_Graph,
	resource_handle: Resource_Handle,
	execution_index: int,
	physical_resource_count: u64,
) {
	virtual_resource := &frame_graph.virtual_resources[int(resource_handle)]
	if u64(virtual_resource.physical_id) >= physical_resource_count {
		return
	}

	physical_resource := &frame_graph.physical_resources[int(virtual_resource.physical_id)]
	if execution_index < physical_resource.first_pass {
		physical_resource.first_pass = execution_index
	}
	if execution_index > physical_resource.last_pass {
		physical_resource.last_pass = execution_index
	}
}
