package engine

import vk "vendor:vulkan"

tracing_plot_wait_timeline :: proc(wait_seconds: f64) {
	if !TracingIsConnected() do return
	PlotInt("wait_timeline_us", i64(wait_seconds * 1_000_000))
	completed_graphics: u64
	vk.GetSemaphoreCounterValue(app.vkDevice, app.timelineSemaphore, &completed_graphics)
	PlotInt("in_flight_frames", i64(app.currentTimelineValue) - i64(completed_graphics))
	tracing_memory_plot_frame()
}

render_graph_submit_frame :: proc(
	frame_resource: ^FrameResource,
	swapchain_frame: SwapChainFrameData,
	submit_plan: RenderGraphSubmitPlan,
	signal_value: u64,
	compute_wait_value: u64,
	coarse_compute_wait_value: u64,
) {
	if TracingIsConnected() {
		pending_compute: i64 = 0
		if compute_wait_value > 0 {
			completed_compute: u64
			vk_check(vk.GetSemaphoreCounterValue(app.vkDevice, app.computeTimelineSemaphore, &completed_compute))
			if compute_wait_value > completed_compute {
				pending_compute = i64(compute_wait_value - completed_compute)
			}
		}
		PlotInt("gfx_wait_compute_pending", pending_compute)
	}

	async_signal_value: u64 = 0
	if submit_plan.has_async_compute {
		async_signal_value = app.nextAsyncTimelineValue
		app.nextAsyncTimelineValue += 1

		async_waits: [3]vk.SemaphoreSubmitInfo
		async_wait_count: u32 = 0
		if compute_wait_value > 0 {
			async_waits[async_wait_count] = vk.SemaphoreSubmitInfo {
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = app.computeTimelineSemaphore,
				value     = compute_wait_value,
				stageMask = {.COMPUTE_SHADER},
			}
			async_wait_count += 1
		}
		if async_signal_value > 1 {
			async_waits[async_wait_count] = vk.SemaphoreSubmitInfo {
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = app.asyncFrameTimelineSemaphore,
				value     = async_signal_value - 1,
				stageMask = {.COMPUTE_SHADER, .TRANSFER},
			}
			async_wait_count += 1
		}
		if submit_plan.inter_frame_async_wait_required && signal_value > 1 {
			async_waits[async_wait_count] = vk.SemaphoreSubmitInfo {
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = app.timelineSemaphore,
				value     = signal_value - 1,
				stageMask = {.COMPUTE_SHADER, .TRANSFER},
			}
			async_wait_count += 1
		}
		async_signal := vk.SemaphoreSubmitInfo {
			sType     = .SEMAPHORE_SUBMIT_INFO,
			semaphore = app.asyncFrameTimelineSemaphore,
			value     = async_signal_value,
			stageMask = {.COMPUTE_SHADER, .TRANSFER},
		}
		async_command_submit_info := vk.CommandBufferSubmitInfo {
			sType         = .COMMAND_BUFFER_SUBMIT_INFO,
			commandBuffer = frame_resource.vkAsyncCommandBuffer,
		}
		async_submit_info := vk.SubmitInfo2 {
			sType                    = .SUBMIT_INFO_2,
			commandBufferInfoCount   = 1,
			pCommandBufferInfos      = &async_command_submit_info,
			waitSemaphoreInfoCount   = async_wait_count,
			pWaitSemaphoreInfos      = &async_waits[0] if async_wait_count > 0 else nil,
			signalSemaphoreInfoCount = 1,
			pSignalSemaphoreInfos    = &async_signal,
		}
		{
			ZoneN("async_compute_submit")
			vk_check(gpu_queue_submit2(.Compute, &async_submit_info))
		}
	}

	if submit_plan.has_async_compute && submit_plan.split_graphics {
		pre_waits: [2]vk.SemaphoreSubmitInfo
		pre_wait_count: u32 = 0
		append_compute_waits(pre_waits[:], &pre_wait_count, compute_wait_value, coarse_compute_wait_value)
		pre_command_submit_info := vk.CommandBufferSubmitInfo {
			sType         = .COMMAND_BUFFER_SUBMIT_INFO,
			commandBuffer = frame_resource.vkCommandBuffer,
		}
		pre_submit_info := vk.SubmitInfo2 {
			sType                  = .SUBMIT_INFO_2,
			commandBufferInfoCount = 1,
			pCommandBufferInfos    = &pre_command_submit_info,
			waitSemaphoreInfoCount = pre_wait_count,
			pWaitSemaphoreInfos    = &pre_waits[0] if pre_wait_count > 0 else nil,
		}
		{
			ZoneN("gfx_prejoin_submit")
			vk_check(gpu_queue_submit2(.Graphics, &pre_submit_info))
		}

		post_waits := [2]vk.SemaphoreSubmitInfo {
			{
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = frame_resource.vkAcquireSemaphore,
				stageMask = {.COLOR_ATTACHMENT_OUTPUT},
			},
			{
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = app.asyncFrameTimelineSemaphore,
				value     = async_signal_value,
				stageMask = {.COMPUTE_SHADER, .TRANSFER},
			},
		}
		post_signals := [2]vk.SemaphoreSubmitInfo {
			{
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = swapchain_frame.vkPresentSemaphore,
				stageMask = {.ALL_COMMANDS},
			},
			{
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = app.timelineSemaphore,
				value     = signal_value,
				stageMask = {.ALL_COMMANDS},
			},
		}
		post_command_submit_info := vk.CommandBufferSubmitInfo {
			sType         = .COMMAND_BUFFER_SUBMIT_INFO,
			commandBuffer = frame_resource.vkPostJoinCommandBuffer,
		}
		post_submit_info := vk.SubmitInfo2 {
			sType                    = .SUBMIT_INFO_2,
			commandBufferInfoCount   = 1,
			pCommandBufferInfos      = &post_command_submit_info,
			waitSemaphoreInfoCount   = len(post_waits),
			pWaitSemaphoreInfos      = &post_waits[0],
			signalSemaphoreInfoCount = len(post_signals),
			pSignalSemaphoreInfos    = &post_signals[0],
		}
		{
			ZoneN("gfx_queue_submit")
			vk_check(gpu_queue_submit2(.Graphics, &post_submit_info))
		}
	} else {
		wait_infos: [4]vk.SemaphoreSubmitInfo
		wait_infos[0] = vk.SemaphoreSubmitInfo {
			sType     = .SEMAPHORE_SUBMIT_INFO,
			semaphore = frame_resource.vkAcquireSemaphore,
			stageMask = {.COLOR_ATTACHMENT_OUTPUT},
		}
		wait_count: u32 = 1
		if submit_plan.has_async_compute {
			wait_infos[wait_count] = vk.SemaphoreSubmitInfo {
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = app.asyncFrameTimelineSemaphore,
				value     = async_signal_value,
				stageMask = {.COMPUTE_SHADER, .TRANSFER},
			}
			wait_count += 1
		}
		append_compute_waits(wait_infos[:], &wait_count, compute_wait_value, coarse_compute_wait_value)
		semaphore_signals := [2]vk.SemaphoreSubmitInfo {
			{
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = swapchain_frame.vkPresentSemaphore,
				stageMask = {.ALL_COMMANDS},
			},
			{
				sType     = .SEMAPHORE_SUBMIT_INFO,
				semaphore = app.timelineSemaphore,
				value     = signal_value,
				stageMask = {.ALL_COMMANDS},
			},
		}
		command_submit_info := vk.CommandBufferSubmitInfo {
			sType         = .COMMAND_BUFFER_SUBMIT_INFO,
			commandBuffer = frame_resource.vkCommandBuffer,
		}
		submit_info := vk.SubmitInfo2 {
			sType                    = .SUBMIT_INFO_2,
			commandBufferInfoCount   = 1,
			pCommandBufferInfos      = &command_submit_info,
			waitSemaphoreInfoCount   = wait_count,
			pWaitSemaphoreInfos      = &wait_infos[0],
			signalSemaphoreInfoCount = len(semaphore_signals),
			pSignalSemaphoreInfos    = &semaphore_signals[0],
		}
		{
			ZoneN("gfx_queue_submit")
			vk_check(gpu_queue_submit2(.Graphics, &submit_info))
		}
	}
	telemetry.gfx_slot_submitted[app.frameIndex] = true
}

@(private="file")
append_compute_waits :: proc(
	wait_infos: []vk.SemaphoreSubmitInfo,
	wait_count: ^u32,
	compute_wait_value: u64,
	coarse_compute_wait_value: u64,
) {
	if compute_wait_value > 0 {
		wait_infos[wait_count^] = vk.SemaphoreSubmitInfo {
			sType     = .SEMAPHORE_SUBMIT_INFO,
			semaphore = app.computeTimelineSemaphore,
			value     = compute_wait_value,
			stageMask = {.COMPUTE_SHADER, .MESH_SHADER_EXT},
		}
		wait_count^ += 1
	}
	if coarse_compute_wait_value > 0 {
		wait_infos[wait_count^] = vk.SemaphoreSubmitInfo {
			sType     = .SEMAPHORE_SUBMIT_INFO,
			semaphore = voxel_gpu.coarse_timeline_semaphore,
			value     = coarse_compute_wait_value,
			stageMask = {.COMPUTE_SHADER, .MESH_SHADER_EXT},
		}
		wait_count^ += 1
	}
}
