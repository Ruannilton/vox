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

	buffer_info := vk.BufferCreateInfo {
		sType       = .BUFFER_CREATE_INFO,
		size        = size,
		usage       = usage,
		sharingMode = .EXCLUSIVE,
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
