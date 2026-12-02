package engine

import "core:c"
import vma "shared:vma"
import vk "vendor:vulkan"

GpuBuffer :: struct {
	handle:     vk.Buffer,
	allocation: vma.Allocation,
	size:       vk.DeviceSize,
}

gpu_buffer_create :: proc(
	size: vk.DeviceSize,
	usage: vk.BufferUsageFlags,
	name: cstring = "vram/buffer",
) -> (buffer: GpuBuffer) {
	buffer.size = size

	resolved_usage := usage
	if app.device_buffer_device_address_supported && (.STORAGE_BUFFER in resolved_usage) {
		resolved_usage += {.SHADER_DEVICE_ADDRESS}
	}
	families := [2]u32{app.queues[.Graphics].familyIndex, app.queues[.Compute].familyIndex}
	buffer_info := vk.BufferCreateInfo {
		sType       = .BUFFER_CREATE_INFO,
		size        = size,
		usage       = resolved_usage,
		sharingMode = .EXCLUSIVE,
	}
	if families[0] != families[1] {
		buffer_info.sharingMode = .CONCURRENT
		buffer_info.queueFamilyIndexCount = 2
		buffer_info.pQueueFamilyIndices = &families[0]
	}

	allocation_create_info := vma.AllocationCreateInfo {
		usage = .AUTO,
		flags = {},
	}
	allocation_info: vma.AllocationInfo
	vk_check(
		vma.CreateBuffer(
			app.vmaAllocator,
			buffer_info,
			allocation_create_info,
			&buffer.handle,
			&buffer.allocation,
			&allocation_info,
		),
	)
	tracing_vram_alloc(rawptr(buffer.allocation), c.size_t(allocation_info.size))
	return
}

gpu_buffer_destroy :: proc(buffer: ^GpuBuffer) {
	if buffer.handle == {} do return
	tracing_vram_free(rawptr(buffer.allocation))
	vma.DestroyBuffer(app.vmaAllocator, buffer.handle, buffer.allocation)
	buffer^ = {}
}

@(private)
gpu_buffer_device_address :: proc(buffer: vk.Buffer) -> vk.DeviceAddress {
	if buffer == 0 || app.vkDevice == nil || !app.device_buffer_device_address_supported {
		return 0
	}
	address_info := vk.BufferDeviceAddressInfo {
		sType  = .BUFFER_DEVICE_ADDRESS_INFO,
		buffer = buffer,
	}
	return vk.GetBufferDeviceAddress(app.vkDevice, &address_info)
}
