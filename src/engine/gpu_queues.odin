package engine

import "core:sync"
import vk "vendor:vulkan"

GpuQueueManager :: struct {
	graphics_mutex:           sync.Mutex,
	compute_mutex:            sync.Mutex,
	same_queue_handle:        bool,
	one_time_command_pools:   [QueueType]vk.CommandPool,
	one_time_command_buffers: [QueueType]vk.CommandBuffer,
	initialized:              bool,
}

@(private)
gpu_queue_manager: GpuQueueManager

gpu_queue_submit2 :: proc(
	queue_type: QueueType,
	submit_info: ^vk.SubmitInfo2,
	fence: vk.Fence = {},
) -> vk.Result {
	resolved_type := resolve_queue_type(queue_type)
	lock_queue(resolved_type)
	defer unlock_queue(resolved_type)
	return vk.QueueSubmit2(app.queues[resolved_type].queue, 1, submit_info, fence)
}

gpu_queue_present :: proc(present_info: ^vk.PresentInfoKHR) -> vk.Result {
	lock_queue(.Graphics)
	defer unlock_queue(.Graphics)
	return vk.QueuePresentKHR(app.queues[.Graphics].queue, present_info)
}

gpu_queue_wait_idle :: proc(queue_type: QueueType) {
	resolved_type := resolve_queue_type(queue_type)
	lock_queue(resolved_type)
	defer unlock_queue(resolved_type)
	vk_check(vk.QueueWaitIdle(app.queues[resolved_type].queue))
}

gpu_device_wait_idle :: proc() {
	sync.mutex_lock(&gpu_queue_manager.graphics_mutex)
	if !gpu_queue_manager.same_queue_handle {
		sync.mutex_lock(&gpu_queue_manager.compute_mutex)
	}
	defer {
		if !gpu_queue_manager.same_queue_handle {
			sync.mutex_unlock(&gpu_queue_manager.compute_mutex)
		}
		sync.mutex_unlock(&gpu_queue_manager.graphics_mutex)
	}
	vk_check(vk.DeviceWaitIdle(app.vkDevice))
}

gpu_submit_one_time_commands :: proc(
	queue_type: QueueType,
	record_procedure: proc(command_buffer: vk.CommandBuffer, user_data: rawptr),
	user_data: rawptr = nil,
) {
	resolved_type := resolve_queue_type(queue_type)
	lock_queue(resolved_type)
	defer unlock_queue(resolved_type)

	command_pool := gpu_queue_manager.one_time_command_pools[resolved_type]
	command_buffer := gpu_queue_manager.one_time_command_buffers[resolved_type]
	vk_check(vk.ResetCommandPool(app.vkDevice, command_pool, {}))
	vk_check(
		vk.BeginCommandBuffer(
			command_buffer,
			&vk.CommandBufferBeginInfo {
				sType = .COMMAND_BUFFER_BEGIN_INFO,
				flags = {.ONE_TIME_SUBMIT},
			},
		),
	)
	record_procedure(command_buffer, user_data)
	vk_check(vk.EndCommandBuffer(command_buffer))

	command_submit_info := vk.CommandBufferSubmitInfo {
		sType         = .COMMAND_BUFFER_SUBMIT_INFO,
		commandBuffer = command_buffer,
	}
	submit_info := vk.SubmitInfo2 {
		sType                  = .SUBMIT_INFO_2,
		commandBufferInfoCount = 1,
		pCommandBufferInfos    = &command_submit_info,
	}
	vk_check(vk.QueueSubmit2(app.queues[resolved_type].queue, 1, &submit_info, {}))
	vk_check(vk.QueueWaitIdle(app.queues[resolved_type].queue))
}

@(private)
gpu_queues_init :: proc() {
	gpu_queue_manager = {
		same_queue_handle = app.queues[.Graphics].queue == app.queues[.Compute].queue,
		initialized       = true,
	}
	create_one_time_pool(.Graphics)
	if !gpu_queue_manager.same_queue_handle {
		create_one_time_pool(.Compute)
	} else {
		gpu_queue_manager.one_time_command_pools[.Compute] = gpu_queue_manager.one_time_command_pools[.Graphics]
		gpu_queue_manager.one_time_command_buffers[.Compute] = gpu_queue_manager.one_time_command_buffers[.Graphics]
	}
}

@(private)
gpu_queues_destroy :: proc() {
	if !gpu_queue_manager.initialized do return
	if gpu_queue_manager.one_time_command_pools[.Graphics] != 0 {
		vk.DestroyCommandPool(app.vkDevice, gpu_queue_manager.one_time_command_pools[.Graphics], nil)
	}
	if !gpu_queue_manager.same_queue_handle && gpu_queue_manager.one_time_command_pools[.Compute] != 0 {
		vk.DestroyCommandPool(app.vkDevice, gpu_queue_manager.one_time_command_pools[.Compute], nil)
	}
	gpu_queue_manager = {}
}

@(private="file")
create_one_time_pool :: proc(queue_type: QueueType) {
	pool_info := vk.CommandPoolCreateInfo {
		sType            = .COMMAND_POOL_CREATE_INFO,
		queueFamilyIndex = app.queues[queue_type].familyIndex,
		flags            = {.TRANSIENT},
	}
	vk_check(vk.CreateCommandPool(app.vkDevice, &pool_info, nil, &gpu_queue_manager.one_time_command_pools[queue_type]))

	alloc_info := vk.CommandBufferAllocateInfo {
		sType              = .COMMAND_BUFFER_ALLOCATE_INFO,
		commandPool        = gpu_queue_manager.one_time_command_pools[queue_type],
		level              = .PRIMARY,
		commandBufferCount = 1,
	}
	vk_check(vk.AllocateCommandBuffers(app.vkDevice, &alloc_info, &gpu_queue_manager.one_time_command_buffers[queue_type]))
}

@(private="file")
resolve_queue_type :: proc(queue_type: QueueType) -> QueueType {
	if queue_type == .Compute && !gpu_queue_manager.same_queue_handle {
		return .Compute
	}
	return .Graphics
}

@(private="file")
lock_queue :: proc(queue_type: QueueType) {
	if queue_type == .Compute && !gpu_queue_manager.same_queue_handle {
		sync.mutex_lock(&gpu_queue_manager.compute_mutex)
	} else {
		sync.mutex_lock(&gpu_queue_manager.graphics_mutex)
	}
}

@(private="file")
unlock_queue :: proc(queue_type: QueueType) {
	if queue_type == .Compute && !gpu_queue_manager.same_queue_handle {
		sync.mutex_unlock(&gpu_queue_manager.compute_mutex)
	} else {
		sync.mutex_unlock(&gpu_queue_manager.graphics_mutex)
	}
}
