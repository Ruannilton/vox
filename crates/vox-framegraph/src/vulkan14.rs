use ash::vk;

use crate::types::{FrameGraph, ResourceHandle};

pub fn get_buffer_address(
    device: &ash::Device,
    frame_graph: &FrameGraph,
    handle: ResourceHandle,
) -> vk::DeviceAddress {
    let buffer_handle = frame_graph.get_vk_buffer(handle);
    if buffer_handle == vk::Buffer::null() {
        return 0;
    }
    let address_info = vk::BufferDeviceAddressInfo::default().buffer(buffer_handle);
    unsafe { device.get_buffer_device_address(&address_info) }
}

pub fn push_descriptors(
    push_descriptor_loader: &ash::khr::push_descriptor::Device,
    command_buffer: vk::CommandBuffer,
    bind_point: vk::PipelineBindPoint,
    layout: vk::PipelineLayout,
    set_index: u32,
    writes: &[vk::WriteDescriptorSet<'_>],
) {
    if command_buffer == vk::CommandBuffer::null() || writes.is_empty() {
        return;
    }
    unsafe {
        push_descriptor_loader.cmd_push_descriptor_set(
            command_buffer,
            bind_point,
            layout,
            set_index,
            writes,
        );
    }
}
