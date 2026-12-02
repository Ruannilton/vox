package framegraph

import vk "vendor:vulkan"

frame_graph_get_buffer_address :: proc(
	device: vk.Device,
	frame_graph: ^Frame_Graph,
	handle: Resource_Handle,
) -> vk.DeviceAddress {
	buffer_handle := frame_graph_get_vk_buffer(frame_graph, handle)
	if buffer_handle == 0 || device == nil {
		return 0
	}
	address_info := vk.BufferDeviceAddressInfo {
		sType  = .BUFFER_DEVICE_ADDRESS_INFO,
		buffer = buffer_handle,
	}
	return vk.GetBufferDeviceAddress(device, &address_info)
}

frame_graph_push_descriptors :: proc(
	command_buffer: vk.CommandBuffer,
	bind_point: vk.PipelineBindPoint,
	layout: vk.PipelineLayout,
	set_index: u32,
	writes: []vk.WriteDescriptorSet,
) {
	if command_buffer == nil || len(writes) == 0 {
		return
	}
	vk.CmdPushDescriptorSet(
		command_buffer,
		bind_point,
		layout,
		set_index,
		u32(len(writes)),
		raw_data(writes),
	)
}
