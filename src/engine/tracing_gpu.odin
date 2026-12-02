package engine

import "core:log"
import vk "vendor:vulkan"
import tracy "../../vendor/tracy"

TRACING_GPU_CONTEXT_GRAPHICS      :: 0
TRACING_GPU_CONTEXT_COMPUTE       :: 1
TRACING_GPU_CONTEXT_ASYNC_COMPUTE :: 2
TRACING_GPU_CONTEXT_COUNT         :: 3

TRACING_GPU_RING_SIZE       :: 4096
TRACING_GPU_ZONE_SLOT_FIRST :: 2
TRACING_GPU_ZONE_SLOT_LIMIT :: TRACING_GPU_RING_SIZE - 1
TRACING_GPU_RING_MARGIN     :: 64
TRACING_GPU_SYNC_INTERVAL   :: 60

TRACING_GPU_CALIBRATION_SLOT :: 0
TRACING_GPU_SYNC_SLOT        :: TRACING_GPU_RING_SIZE - 1

GpuTracingContext :: struct {
	query_pool:                  vk.QueryPool,
	period_nanoseconds:          f32,
	record_position:             u64,
	collect_position:            u64,
	reset_position:              u64,
	frames_since_synchronization: u32,
	sync_pending:                bool,
	omitted_logged:              bool,
}

@(private)
gpu_tracing_state: struct {
	is_active: bool,
	contexts:  [TRACING_GPU_CONTEXT_COUNT]GpuTracingContext,
}

tracing_gpu_init :: proc() {
	when TRACY_ENABLE {
		create_context :: proc(context_index: int, queue: vk.Queue, queue_family: u32) {
			context_pointer := &gpu_tracing_state.contexts[context_index]
			vk_check(
				vk.CreateQueryPool(
					app.vkDevice,
					&vk.QueryPoolCreateInfo {
						sType      = .QUERY_POOL_CREATE_INFO,
						queryType  = .TIMESTAMP,
						queryCount = TRACING_GPU_RING_SIZE,
					},
					nil,
					&context_pointer.query_pool,
				),
			)

			device_properties: vk.PhysicalDeviceProperties
			vk.GetPhysicalDeviceProperties(app.vkPhysicalDevice, &device_properties)
			context_pointer.period_nanoseconds = device_properties.limits.timestampPeriod

			command_pool: vk.CommandPool
			vk_check(
				vk.CreateCommandPool(
					app.vkDevice,
					&vk.CommandPoolCreateInfo {
						sType            = .COMMAND_POOL_CREATE_INFO,
						queueFamilyIndex = queue_family,
						flags            = {.TRANSIENT},
					},
					nil,
					&command_pool,
				),
			)
			defer vk.DestroyCommandPool(app.vkDevice, command_pool, nil)

			command_buffer := allocate_setup_command_buffer(command_pool)
			begin_setup_command_buffer(command_buffer)
			vk.CmdResetQueryPool(command_buffer, context_pointer.query_pool, 0, TRACING_GPU_RING_SIZE)
			vk.CmdWriteTimestamp2(command_buffer, {.TOP_OF_PIPE}, context_pointer.query_pool, TRACING_GPU_CALIBRATION_SLOT)
			vk_check(vk.EndCommandBuffer(command_buffer))

			fence := create_setup_fence()
			defer vk.DestroyFence(app.vkDevice, fence, nil)
			queue_type: QueueType = .Graphics if context_index == TRACING_GPU_CONTEXT_GRAPHICS else .Compute
			submit_and_wait(queue_type, command_buffer, fence)

			calibration_value := read_calibration_value(context_pointer.query_pool)
			context_identifier := u8(context_index)
			tracy.GpuNewContext(calibration_value, context_pointer.period_nanoseconds, context_identifier)
			context_name: cstring = "compute"
			if context_identifier == TRACING_GPU_CONTEXT_GRAPHICS {
				context_name = "graphics"
			} else if context_identifier == TRACING_GPU_CONTEXT_ASYNC_COMPUTE {
				context_name = "async_compute"
			}
			tracy.GpuContextName(context_name, context_identifier)

			context_pointer.record_position = TRACING_GPU_ZONE_SLOT_FIRST
			context_pointer.collect_position = TRACING_GPU_ZONE_SLOT_FIRST
			context_pointer.reset_position = TRACING_GPU_ZONE_SLOT_FIRST
		}

		create_context(TRACING_GPU_CONTEXT_GRAPHICS, app.queues[.Graphics].queue, app.queues[.Graphics].familyIndex)
		create_context(TRACING_GPU_CONTEXT_COMPUTE, app.queues[.Compute].queue, app.queues[.Compute].familyIndex)
		create_context(TRACING_GPU_CONTEXT_ASYNC_COMPUTE, app.queues[.Compute].queue, app.queues[.Compute].familyIndex)
		gpu_tracing_state.is_active = true
	}
}

tracing_gpu_shutdown :: proc() {
	when TRACY_ENABLE {
		if !gpu_tracing_state.is_active do return

		gpu_device_wait_idle()
		for context_index in 0 ..< TRACING_GPU_CONTEXT_COUNT {
			collect_range(u8(context_index), true)
		}
		gpu_tracing_state.is_active = false
		for &context_pointer in gpu_tracing_state.contexts {
			vk.DestroyQueryPool(app.vkDevice, context_pointer.query_pool, nil)
			context_pointer.query_pool = {}
		}
	}
}

tracing_gpu_record_context :: proc(command_buffer: vk.CommandBuffer, context_index: u8) {
	when TRACY_ENABLE {
		if !gpu_tracing_state.is_active do return
		context_pointer := &gpu_tracing_state.contexts[context_index]

		reset_start_position := context_pointer.reset_position
		for reset_start_position < context_pointer.collect_position {
			slot := u32(reset_start_position % TRACING_GPU_RING_SIZE)
			count := u32(min(context_pointer.collect_position - reset_start_position, u64(TRACING_GPU_RING_SIZE) - u64(slot)))
			vk.CmdResetQueryPool(command_buffer, context_pointer.query_pool, slot, count)
			reset_start_position += u64(count)
		}
		context_pointer.reset_position = reset_start_position

		if context_pointer.frames_since_synchronization >= TRACING_GPU_SYNC_INTERVAL && !context_pointer.sync_pending {
			vk.CmdResetQueryPool(command_buffer, context_pointer.query_pool, TRACING_GPU_SYNC_SLOT, 1)
			vk.CmdWriteTimestamp2(command_buffer, {.TOP_OF_PIPE}, context_pointer.query_pool, TRACING_GPU_SYNC_SLOT)
			context_pointer.sync_pending = true
			context_pointer.frames_since_synchronization = 0
		}
	}
}

tracing_gpu_zone_begin :: proc(
	command_buffer: vk.CommandBuffer,
	context_index: u8,
	name: string,
	location := #caller_location,
) -> u16 {
	when TRACY_ENABLE {
		if !gpu_tracing_state.is_active do return max(u16)
		context_pointer := &gpu_tracing_state.contexts[context_index]

		if context_pointer.record_position - context_pointer.collect_position >= u64(TRACING_GPU_ZONE_SLOT_LIMIT - TRACING_GPU_RING_MARGIN) {
			if !context_pointer.omitted_logged {
				log.warnf(
					"VS-16: zonas GPU omitidas no contexto {} (ring sob pressão)",
					context_index,
				)
				context_pointer.omitted_logged = true
			}
			return max(u16)
		}

		slot := context_pointer.record_position
		if slot % TRACING_GPU_RING_SIZE >= TRACING_GPU_ZONE_SLOT_LIMIT - 1 {
			slot = (slot / TRACING_GPU_RING_SIZE + 1) * TRACING_GPU_RING_SIZE + TRACING_GPU_ZONE_SLOT_FIRST
		}
		context_pointer.record_position = slot + 2

		query_id := u16(slot % TRACING_GPU_RING_SIZE)
		vk.CmdWriteTimestamp2(command_buffer, {.TOP_OF_PIPE}, context_pointer.query_pool, u32(query_id))
		source_location := tracy.AllocSrclocName(u32(location.line), location.file_path, location.procedure, name)
		tracy.GpuZoneBegin(source_location, query_id, context_index)
		return query_id
	} else {
		return max(u16)
	}
}

tracing_gpu_zone_end :: proc(command_buffer: vk.CommandBuffer, context_index: u8, query_id: u16) {
	when TRACY_ENABLE {
		if !gpu_tracing_state.is_active || query_id == max(u16) do return
		context_pointer := &gpu_tracing_state.contexts[context_index]
		vk.CmdWriteTimestamp2(command_buffer, {.BOTTOM_OF_PIPE}, context_pointer.query_pool, u32(query_id) + 1)
		tracy.GpuZoneEnd(query_id + 1, context_index)
	}
}

tracing_gpu_collect_graphics :: proc() {
	when TRACY_ENABLE {
		if !gpu_tracing_state.is_active do return
		gpu_tracing_state.contexts[TRACING_GPU_CONTEXT_GRAPHICS].frames_since_synchronization += 1
		collect_range(TRACING_GPU_CONTEXT_GRAPHICS, false)
	}
}

tracing_gpu_collect_compute :: proc() {
	when TRACY_ENABLE {
		if !gpu_tracing_state.is_active do return
		gpu_tracing_state.contexts[TRACING_GPU_CONTEXT_COMPUTE].frames_since_synchronization += 1
		collect_range(TRACING_GPU_CONTEXT_COMPUTE, false)
	}
}

tracing_gpu_collect_async_compute :: proc() {
	when TRACY_ENABLE {
		if !gpu_tracing_state.is_active do return
		gpu_tracing_state.contexts[TRACING_GPU_CONTEXT_ASYNC_COMPUTE].frames_since_synchronization += 1
		collect_range(TRACING_GPU_CONTEXT_ASYNC_COMPUTE, false)
	}
}

@(private)
collect_range :: proc(context_index: u8, drain_all: bool) {
	when TRACY_ENABLE {
		context_pointer := &gpu_tracing_state.contexts[context_index]

		for context_pointer.collect_position + 1 < context_pointer.record_position {
			slot := u32(context_pointer.collect_position % TRACING_GPU_RING_SIZE)
			if slot >= TRACING_GPU_ZONE_SLOT_LIMIT - 1 {
				context_pointer.collect_position = (context_pointer.collect_position / TRACING_GPU_RING_SIZE + 1) * TRACING_GPU_RING_SIZE + TRACING_GPU_ZONE_SLOT_FIRST
				continue
			}
			pairs_here := min(
				(context_pointer.record_position - context_pointer.collect_position) / 2,
				u64(TRACING_GPU_ZONE_SLOT_LIMIT - 1 - slot) / 2,
			)
			if pairs_here == 0 do break
			query_count := u32(min(pairs_here * 2, 256))

			result_values: [512]u64
			query_result := vk.GetQueryPoolResults(
				app.vkDevice,
				context_pointer.query_pool,
				slot,
				query_count,
				size_of(result_values),
				raw_data(&result_values),
				16,
				{._64, .WITH_AVAILABILITY},
			)
			if query_result != .SUCCESS && query_result != .NOT_READY do return

			completed_count: u32 = 0
			for query_offset := u32(0); query_offset + 1 < query_count; query_offset += 2 {
				if result_values[query_offset * 2 + 1] == 0 || result_values[(query_offset + 1) * 2 + 1] == 0 {
					break
				}
				query_id := u16((slot + query_offset) % TRACING_GPU_RING_SIZE)
				tracy.GpuTime(i64(result_values[query_offset * 2]), query_id, context_index)
				tracy.GpuTime(i64(result_values[(query_offset + 1) * 2]), query_id + 1, context_index)
				completed_count += 2
			}
			context_pointer.collect_position += u64(completed_count)
			if completed_count < query_count do break
		}

		if context_pointer.sync_pending {
			sync_values: [2]u64
			query_result := vk.GetQueryPoolResults(
				app.vkDevice,
				context_pointer.query_pool,
				TRACING_GPU_SYNC_SLOT,
				1,
				size_of(sync_values),
				raw_data(&sync_values),
				16,
				{._64, .WITH_AVAILABILITY},
			)
			if query_result == .SUCCESS && sync_values[1] != 0 {
				tracy.GpuTimeSync(i64(sync_values[0]), context_index)
				context_pointer.sync_pending = false
			}
		}
	}
}

@(private)
allocate_setup_command_buffer :: proc(command_pool: vk.CommandPool) -> vk.CommandBuffer {
	command_buffer: vk.CommandBuffer
	vk_check(
		vk.AllocateCommandBuffers(
			app.vkDevice,
			&vk.CommandBufferAllocateInfo {
				sType              = .COMMAND_BUFFER_ALLOCATE_INFO,
				commandPool        = command_pool,
				level              = .PRIMARY,
				commandBufferCount = 1,
			},
			&command_buffer,
		),
	)
	return command_buffer
}

@(private)
begin_setup_command_buffer :: proc(command_buffer: vk.CommandBuffer) {
	vk_check(
		vk.BeginCommandBuffer(
			command_buffer,
			&vk.CommandBufferBeginInfo {
				sType = .COMMAND_BUFFER_BEGIN_INFO,
				flags = {.ONE_TIME_SUBMIT},
			},
		),
	)
}

@(private)
create_setup_fence :: proc() -> vk.Fence {
	fence: vk.Fence
	vk_check(
		vk.CreateFence(
			app.vkDevice,
			&vk.FenceCreateInfo{sType = .FENCE_CREATE_INFO},
			nil,
			&fence,
		),
	)
	return fence
}

@(private)
submit_and_wait :: proc(queue_type: QueueType, command_buffer: vk.CommandBuffer, fence: vk.Fence) {
	fence_handle := fence
	submit_info := vk.SubmitInfo2 {
		sType                  = .SUBMIT_INFO_2,
		commandBufferInfoCount = 1,
		pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
			sType         = .COMMAND_BUFFER_SUBMIT_INFO,
			commandBuffer = command_buffer,
		},
	}
	vk_check(gpu_queue_submit2(queue_type, &submit_info, fence_handle))
	vk_check(vk.WaitForFences(app.vkDevice, 1, &fence_handle, true, max(u64)))
}

@(private)
read_calibration_value :: proc(pool: vk.QueryPool) -> i64 {
	values: [2]u64
	vk_check(
		vk.GetQueryPoolResults(
			app.vkDevice,
			pool,
			TRACING_GPU_CALIBRATION_SLOT,
			1,
			size_of(values),
			raw_data(&values),
			16,
			{._64},
		),
	)
	return i64(values[0])
}
