package framegraph

import vk "vendor:vulkan"

frame_graph_begin_frame :: proc(
	frame_graph: ^Frame_Graph,
	has_async_compute: bool = false,
	transient_pool: ^Transient_Resource_Pool = nil,
) {
	if frame_graph == nil {
		return
	}

	frame_graph^ = {
		has_async_compute               = has_async_compute,
		physical_resources              = make([dynamic]Physical_Resource, context.temp_allocator),
		virtual_resources               = make([dynamic]Virtual_Resource, context.temp_allocator),
		passes                          = make([dynamic]Render_Pass_Node, context.temp_allocator),
		execution_order                 = make([dynamic]Pass_Handle, context.temp_allocator),
		graphics_order                  = make([dynamic]Pass_Handle, context.temp_allocator),
		async_compute_order             = make([dynamic]Pass_Handle, context.temp_allocator),
		cross_queue_dependencies        = make([dynamic]Cross_Queue_Dependency, context.temp_allocator),
		inter_frame_async_wait_required = false,
		backbuffer_target               = INVALID_RESOURCE,
		total_barriers                  = 0,
		culled_pass_count               = 0,
		transient_pool                  = transient_pool,
	}
}

frame_graph_import_buffer :: proc(
	frame_graph: ^Frame_Graph,
	name: string,
	buffer: vk.Buffer,
	size: vk.DeviceSize = vk.DeviceSize(vk.WHOLE_SIZE),
	initial_stage: vk.PipelineStageFlags2 = {.TOP_OF_PIPE},
) -> Resource_Handle {
	if frame_graph == nil {
		return INVALID_RESOURCE
	}

	physical_resource := Physical_Resource{
		name                = name,
		kind                = .Buffer,
		is_external         = true,
		buffer_desc         = Buffer_Desc{size = size},
		initial_stage       = initial_stage,
		vk_buffer           = buffer,
		first_pass          = -1,
		last_pass           = -1,
		backing_block_index = INVALID_BLOCK,
		estimated_size      = size,
	}

	virtual_resource := Virtual_Resource{
		name        = name,
		kind        = .Buffer,
		version     = 0,
		is_external = true,
		producer    = INVALID_PASS,
	}

	return register_resource(frame_graph, physical_resource, virtual_resource)
}

frame_graph_import_image :: proc(
	frame_graph: ^Frame_Graph,
	name: string,
	image: vk.Image,
	image_view: vk.ImageView,
	format: vk.Format,
	extent: vk.Extent3D,
	aspect: vk.ImageAspectFlags = {.COLOR},
	initial_layout: vk.ImageLayout = .UNDEFINED,
	mip_levels: u32 = 1,
	array_layers: u32 = 1,
	initial_stage: vk.PipelineStageFlags2 = {.TOP_OF_PIPE},
) -> Resource_Handle {
	if frame_graph == nil {
		return INVALID_RESOURCE
	}

	normalized_mip_levels := mip_levels == 0 ? 1 : mip_levels
	normalized_array_layers := array_layers == 0 ? 1 : array_layers

	physical_resource := Physical_Resource{
		name                = name,
		kind                = .Image,
		is_external         = true,
		image_desc          = Image_Desc{
			extent       = extent,
			format       = format,
			aspect       = aspect,
			mip_levels   = normalized_mip_levels,
			array_layers = normalized_array_layers,
		},
		initial_layout      = initial_layout,
		initial_stage       = initial_stage,
		vk_image            = image,
		vk_image_view       = image_view,
		first_pass          = -1,
		last_pass           = -1,
		backing_block_index = INVALID_BLOCK,
	}

	virtual_resource := Virtual_Resource{
		name        = name,
		kind        = .Image,
		version     = 0,
		is_external = true,
		producer    = INVALID_PASS,
	}

	return register_resource(frame_graph, physical_resource, virtual_resource)
}

frame_graph_create_buffer :: proc(
	frame_graph: ^Frame_Graph,
	name: string,
	description: Buffer_Desc,
	memory_type_bits: u32 = 1,
) -> Resource_Handle {
	if frame_graph == nil {
		return INVALID_RESOURCE
	}

	physical_resource := Physical_Resource{
		name                = name,
		kind                = .Buffer,
		is_external         = false,
		buffer_desc         = description,
		first_pass          = -1,
		last_pass           = -1,
		backing_block_index = INVALID_BLOCK,
		estimated_size      = description.size,
		memory_type_bits    = memory_type_bits,
	}

	virtual_resource := Virtual_Resource{
		name        = name,
		kind        = .Buffer,
		version     = 0,
		is_external = false,
		producer    = INVALID_PASS,
	}

	return register_resource(frame_graph, physical_resource, virtual_resource)
}

frame_graph_create_image :: proc(
	frame_graph: ^Frame_Graph,
	name: string,
	description: Image_Desc,
	estimated_size: vk.DeviceSize = 0,
	memory_type_bits: u32 = 2,
) -> Resource_Handle {
	if frame_graph == nil {
		return INVALID_RESOURCE
	}

	normalized_description := description
	if normalized_description.mip_levels == 0 {
		normalized_description.mip_levels = 1
	}
	if normalized_description.array_layers == 0 {
		normalized_description.array_layers = 1
	}

	resolved_size := estimated_size
	if resolved_size == 0 {
		resolved_size = estimate_image_bytes(normalized_description)
	}

	physical_resource := Physical_Resource{
		name                = name,
		kind                = .Image,
		is_external         = false,
		image_desc          = normalized_description,
		initial_layout      = .UNDEFINED,
		first_pass          = -1,
		last_pass           = -1,
		backing_block_index = INVALID_BLOCK,
		estimated_size      = resolved_size,
		memory_type_bits    = memory_type_bits,
	}

	virtual_resource := Virtual_Resource{
		name        = name,
		kind        = .Image,
		version     = 0,
		is_external = false,
		producer    = INVALID_PASS,
	}

	return register_resource(frame_graph, physical_resource, virtual_resource)
}

frame_graph_add_pass :: proc(
	frame_graph: ^Frame_Graph,
	name: string,
	queue: Queue_Type = .Graphics,
	execute: Pass_Callback = nil,
	user_data: rawptr = nil,
	has_side_effects: bool = false,
	telemetry_tag: u32 = 0,
) -> Pass_Handle {
	if frame_graph == nil {
		return INVALID_PASS
	}

	render_pass := Render_Pass_Node{
		name             = name,
		queue            = queue,
		telemetry_tag    = telemetry_tag,
		is_graphics      = false,
		reads            = make([dynamic]Resource_Access, context.temp_allocator),
		writes           = make([dynamic]Resource_Access, context.temp_allocator),
		execute          = execute,
		user_data        = user_data,
		has_side_effects = has_side_effects,
		buffer_barriers  = make([dynamic]vk.BufferMemoryBarrier2, context.temp_allocator),
		image_barriers   = make([dynamic]vk.ImageMemoryBarrier2, context.temp_allocator),
	}

	append(&frame_graph.passes, render_pass)
	return Pass_Handle(len(frame_graph.passes) - 1)
}

frame_graph_add_graphics_pass :: proc(
	frame_graph: ^Frame_Graph,
	name: string,
	render_extent: vk.Extent2D,
	execute: Pass_Callback = nil,
	user_data: rawptr = nil,
	has_side_effects: bool = false,
	telemetry_tag: u32 = 0,
) -> Pass_Handle {
	pass_handle := frame_graph_add_pass(
		frame_graph,
		name,
		.Graphics,
		execute,
		user_data,
		has_side_effects,
		telemetry_tag,
	)
	if pass_handle == INVALID_PASS {
		return INVALID_PASS
	}

	frame_graph.passes[pass_handle].is_graphics = true
	frame_graph.passes[pass_handle].render_extent = render_extent
	return pass_handle
}

frame_graph_read :: proc(
	frame_graph: ^Frame_Graph,
	pass_handle: Pass_Handle,
	resource_handle: Resource_Handle,
	usage: Resource_Usage,
) -> Resource_Handle {
	if !is_valid_pass_handle(frame_graph, pass_handle) || !is_valid_resource_handle(frame_graph, resource_handle) {
		return INVALID_RESOURCE
	}

	append(&frame_graph.passes[pass_handle].reads, Resource_Access{
		handle = resource_handle,
		usage  = usage,
	})
	frame_graph.virtual_resources[resource_handle].ref_count += 1
	return resource_handle
}

frame_graph_write :: proc(
	frame_graph: ^Frame_Graph,
	pass_handle: Pass_Handle,
	resource_handle: Resource_Handle,
	usage: Resource_Usage,
) -> Resource_Handle {
	if !is_valid_pass_handle(frame_graph, pass_handle) || !is_valid_resource_handle(frame_graph, resource_handle) {
		return INVALID_RESOURCE
	}

	previous_resource := frame_graph.virtual_resources[resource_handle]
	next_resource := Virtual_Resource{
		name        = previous_resource.name,
		kind        = previous_resource.kind,
		physical_id = previous_resource.physical_id,
		version     = previous_resource.version + 1,
		is_external = previous_resource.is_external,
		producer    = pass_handle,
		ref_count   = 0,
	}

	append(&frame_graph.virtual_resources, next_resource)
	next_handle := Resource_Handle(len(frame_graph.virtual_resources) - 1)

	append(&frame_graph.passes[pass_handle].writes, Resource_Access{
		handle = next_handle,
		usage  = usage,
	})

	return next_handle
}

frame_graph_read_write :: proc(
	frame_graph: ^Frame_Graph,
	pass_handle: Pass_Handle,
	resource_handle: Resource_Handle,
	usage: Resource_Usage,
) -> Resource_Handle {
	if frame_graph_read(frame_graph, pass_handle, resource_handle, usage) == INVALID_RESOURCE {
		return INVALID_RESOURCE
	}

	return frame_graph_write(frame_graph, pass_handle, resource_handle, usage)
}

frame_graph_attach_color :: proc(
	frame_graph: ^Frame_Graph,
	pass_handle: Pass_Handle,
	resource_handle: Resource_Handle,
	load_op: vk.AttachmentLoadOp = .CLEAR,
	store_op: vk.AttachmentStoreOp = .STORE,
	clear_value: vk.ClearValue = {},
	infer_load_op: bool = false,
) -> Resource_Handle {
	if !is_valid_pass_handle(frame_graph, pass_handle) || !is_valid_resource_handle(frame_graph, resource_handle) {
		return INVALID_RESOURCE
	}

	render_pass := &frame_graph.passes[pass_handle]
	if render_pass.color_attachment_count >= MAX_COLOR_ATTACHMENTS {
		return INVALID_RESOURCE
	}

	has_producer := frame_graph.virtual_resources[resource_handle].producer != INVALID_PASS
	output_handle: Resource_Handle
	if (load_op == .LOAD || infer_load_op) && has_producer {
		output_handle = frame_graph_read_write(frame_graph, pass_handle, resource_handle, .Color_Attachment_Read_Write)
	} else {
		output_handle = frame_graph_write(frame_graph, pass_handle, resource_handle, .Color_Attachment_Write)
	}

	if output_handle == INVALID_RESOURCE {
		return INVALID_RESOURCE
	}

	render_pass.color_attachments[render_pass.color_attachment_count] = Color_Attachment_Desc{
		handle        = output_handle,
		load_op       = load_op,
		store_op      = store_op,
		clear_value   = clear_value,
		infer_load_op = infer_load_op,
	}
	render_pass.color_attachment_count += 1
	return output_handle
}

frame_graph_attach_depth :: proc(
	frame_graph: ^Frame_Graph,
	pass_handle: Pass_Handle,
	resource_handle: Resource_Handle,
	load_op: vk.AttachmentLoadOp = .CLEAR,
	store_op: vk.AttachmentStoreOp = .STORE,
	clear_value: vk.ClearValue = {},
	read_only: bool = false,
) -> Resource_Handle {
	if !is_valid_pass_handle(frame_graph, pass_handle) || !is_valid_resource_handle(frame_graph, resource_handle) {
		return INVALID_RESOURCE
	}

	output_handle: Resource_Handle
	if read_only {
		output_handle = frame_graph_read(frame_graph, pass_handle, resource_handle, .Depth_Attachment_Read_Only)
	} else if load_op == .LOAD {
		output_handle = frame_graph_read_write(frame_graph, pass_handle, resource_handle, .Depth_Attachment_Write)
	} else {
		output_handle = frame_graph_write(frame_graph, pass_handle, resource_handle, .Depth_Attachment_Write)
	}

	if output_handle == INVALID_RESOURCE {
		return INVALID_RESOURCE
	}

	resolved_clear_value := clear_value
	if transmute([4]u32)resolved_clear_value == {} {
		resolved_clear_value = vk.ClearValue{depthStencil = {depth = 1.0, stencil = 0}}
	}

	render_pass := &frame_graph.passes[pass_handle]
	render_pass.has_depth_attachment = true
	render_pass.depth_attachment = Depth_Attachment_Desc{
		handle      = output_handle,
		load_op     = load_op,
		store_op    = store_op,
		clear_value = resolved_clear_value,
		read_only   = read_only,
	}
	return output_handle
}

frame_graph_set_backbuffer_target :: proc(frame_graph: ^Frame_Graph, resource_handle: Resource_Handle) {
	if frame_graph == nil {
		return
	}

	frame_graph.backbuffer_target = resource_handle
}

frame_graph_get_vk_buffer :: proc(frame_graph: ^Frame_Graph, resource_handle: Resource_Handle) -> vk.Buffer {
	physical_resource := get_physical_resource(frame_graph, resource_handle)
	if physical_resource == nil {
		return 0
	}

	return physical_resource.vk_buffer
}

frame_graph_get_vk_image :: proc(frame_graph: ^Frame_Graph, resource_handle: Resource_Handle) -> vk.Image {
	physical_resource := get_physical_resource(frame_graph, resource_handle)
	if physical_resource == nil {
		return 0
	}

	return physical_resource.vk_image
}

frame_graph_get_vk_image_view :: proc(frame_graph: ^Frame_Graph, resource_handle: Resource_Handle) -> vk.ImageView {
	physical_resource := get_physical_resource(frame_graph, resource_handle)
	if physical_resource == nil {
		return 0
	}

	return physical_resource.vk_image_view
}

@(private="file")
register_resource :: proc(
	frame_graph: ^Frame_Graph,
	physical_resource: Physical_Resource,
	virtual_resource: Virtual_Resource,
) -> Resource_Handle {
	physical_id := u32(len(frame_graph.physical_resources))

	resolved_physical := physical_resource
	resolved_physical.physical_id = physical_id
	append(&frame_graph.physical_resources, resolved_physical)

	resolved_virtual := virtual_resource
	resolved_virtual.physical_id = physical_id
	append(&frame_graph.virtual_resources, resolved_virtual)

	return Resource_Handle(len(frame_graph.virtual_resources) - 1)
}

@(private="file")
is_valid_pass_handle :: proc(frame_graph: ^Frame_Graph, pass_handle: Pass_Handle) -> bool {
	return frame_graph != nil && pass_handle != INVALID_PASS && int(pass_handle) < len(frame_graph.passes)
}

@(private="file")
is_valid_resource_handle :: proc(frame_graph: ^Frame_Graph, resource_handle: Resource_Handle) -> bool {
	return frame_graph != nil && resource_handle != INVALID_RESOURCE && int(resource_handle) < len(frame_graph.virtual_resources)
}

@(private="file")
get_physical_resource :: proc(frame_graph: ^Frame_Graph, resource_handle: Resource_Handle) -> ^Physical_Resource {
	if !is_valid_resource_handle(frame_graph, resource_handle) {
		return nil
	}

	physical_id := frame_graph.virtual_resources[resource_handle].physical_id
	if int(physical_id) >= len(frame_graph.physical_resources) {
		return nil
	}

	return &frame_graph.physical_resources[physical_id]
}

@(private="file")
estimate_image_bytes :: proc(description: Image_Desc) -> vk.DeviceSize {
	mip_width := max(u64(description.extent.width), 1)
	mip_height := max(u64(description.extent.height), 1)
	mip_depth := max(u64(description.extent.depth), 1)
	layers := max(u64(description.array_layers), 1)
	pixel_bytes := u64(bytes_per_pixel(description.format))
	levels := max(description.mip_levels, 1)

	total_bytes: u64 = 0
	for _ in 0 ..< levels {
		total_bytes += mip_width * mip_height * mip_depth * layers * pixel_bytes
		mip_width = max(mip_width / 2, 1)
		mip_height = max(mip_height / 2, 1)
		mip_depth = max(mip_depth / 2, 1)
	}

	return vk.DeviceSize(total_bytes)
}

@(private="file")
bytes_per_pixel :: proc(format: vk.Format) -> u32 {
	#partial switch format {
	case .D32_SFLOAT, .R32_SFLOAT, .R8G8B8A8_UNORM, .B8G8R8A8_SRGB:
		return 4
	case .R16G16B16A16_SFLOAT:
		return 8
	case .R32G32B32A32_SFLOAT:
		return 16
	case:
		return 4
	}
}
