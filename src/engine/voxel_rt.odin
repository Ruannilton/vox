package engine

import "core:c"
import "core:log"
import tracy "../../vendor/tracy"
import vma "shared:vma"
import vk "vendor:vulkan"

RT_GBUFFER0_FORMAT :: vk.Format.R32G32B32A32_SFLOAT
RT_GBUFFER1_FORMAT :: vk.Format.R16G16B16A16_SFLOAT
RT_GBUFFER2_FORMAT :: vk.Format.R8G8B8A8_UNORM
RT_HDR_FORMAT :: vk.Format.R16G16B16A16_SFLOAT

RT_IMAGE_USAGE_GBUFFER :: vk.ImageUsageFlags{.COLOR_ATTACHMENT, .STORAGE, .TRANSFER_DST}
RT_IMAGE_USAGE_RT :: vk.ImageUsageFlags{.STORAGE, .TRANSFER_DST}

RT_FLAG_GI_ENABLED :: 0x1
RT_FLAG_DEBUG_VIEW_SHIFT :: 1
RT_FLAG_HISTORY_VALID :: 0x10

RT_ACCUMULATION_ALPHA :: f32(0.05)
RT_SECONDARY_T_MAX :: f32(64.0)

RT_CAMERA_CUT_DISTANCE_SQUARED :: f32(16.0 * 16.0)

RtScreenImage :: struct {
	image:      vk.Image,
	allocation: vma.Allocation,
	view:       vk.ImageView,
	format:     vk.Format,
}

VoxelRt :: struct {
	gbuffer0:                 RtScreenImage,
	gbuffer1:                 RtScreenImage,
	gbuffer2:                 RtScreenImage,
	radiance:                 RtScreenImage,
	history_a:                RtScreenImage,
	history_b:                RtScreenImage,
	filtered_output:          RtScreenImage,
	rt_globals_ubo:           GpuBuffer,
	rt_globals_ubo_mapped:    [^]u8,
	rt_globals_alignment:     vk.DeviceSize,
	composite_pipeline:       vk.Pipeline,
	rt_trace_pipeline:        vk.Pipeline,
	accumulate_pipelines:     [2]vk.Pipeline,
	denoise_pipelines:        [6]vk.Pipeline,
	previous_view_projection: matrix[4, 4]f32,
	previous_camera_position: [3]f32,
	history_index:            u32,
	gi_enabled:               bool,
	gi_debug_view:            u32,
	history_valid:            bool,
	initialized:              bool,
}

voxel_rt: VoxelRt

voxel_rt_init :: proc() {
	log.info("Inicializando recursos RT/GI (VS-24/T0.3)")
	voxel_rt.gi_enabled = true
	voxel_rt.gi_debug_view = 0
	voxel_rt.history_valid = false
	rt_screen_images_create(app.presentation.width, app.presentation.height)

	alignment: vk.DeviceSize = 256
	properties: vk.PhysicalDeviceProperties
	vk.GetPhysicalDeviceProperties(app.vkPhysicalDevice, &properties)
	alignment = max(alignment, vk.DeviceSize(properties.limits.minUniformBufferOffsetAlignment))
	voxel_rt.rt_globals_alignment = alignment

	mapped_globals: rawptr
	voxel_rt.rt_globals_ubo, mapped_globals = gpu_buffer_create_host_flags(
		vk.DeviceSize(config.frames_in_flight) * alignment,
		{.UNIFORM_BUFFER},
		{.HOST_ACCESS_SEQUENTIAL_WRITE, .MAPPED},
		"ram/rt_globals_ubo",
	)
	voxel_rt.rt_globals_ubo_mapped = cast([^]u8)mapped_globals

	rt_composite_pipeline_create()
	rt_trace_pipeline_create()
	rt_descriptor_set_write()
	voxel_rt.initialized = true
	log.info("Recursos RT/GI inicializados")
}

voxel_rt_destroy :: proc() {
	if !voxel_rt.initialized do return
	for &pipeline in voxel_rt.denoise_pipelines {
		vk.DestroyPipeline(app.vkDevice, pipeline, nil)
	}
	for &pipeline in voxel_rt.accumulate_pipelines {
		vk.DestroyPipeline(app.vkDevice, pipeline, nil)
	}
	vk.DestroyPipeline(app.vkDevice, voxel_rt.rt_trace_pipeline, nil)
	vk.DestroyPipeline(app.vkDevice, voxel_rt.composite_pipeline, nil)
	gpu_buffer_destroy(&voxel_rt.rt_globals_ubo)
	rt_screen_images_destroy()
	voxel_rt = {}
}

voxel_rt_resize :: proc() {
	if !voxel_rt.initialized do return
	rt_screen_images_destroy()
	rt_screen_images_create(app.presentation.width, app.presentation.height)
	rt_descriptor_set_write()
	voxel_rt.history_valid = false
}

voxel_rt_record_composite :: proc(
	cmd: vk.CommandBuffer,
	swapchain_frame: SwapChainFrameData,
	frame_index: u32,
	view_projection: matrix[4, 4]f32,
	camera_position: [3]f32,
) {
	if voxel_rt.history_valid {
		camera_delta := camera_position - voxel_rt.previous_camera_position
		camera_delta_squared := camera_delta.x * camera_delta.x + camera_delta.y * camera_delta.y + camera_delta.z * camera_delta.z
		if camera_delta_squared > RT_CAMERA_CUT_DISTANCE_SQUARED {
			voxel_rt.history_valid = false
		}
	}
	if TracingIsConnected() {
		PlotInt("gi_history_valid", i64(1 if voxel_rt.history_valid else 0))
	}
	rt_update_globals(frame_index)

	gbuffer_read_barriers := [3]vk.ImageMemoryBarrier2 {
		{
			sType = .IMAGE_MEMORY_BARRIER_2,
			image = voxel_rt.gbuffer0.image,
			subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
			oldLayout = .COLOR_ATTACHMENT_OPTIMAL,
			newLayout = .GENERAL,
			srcStageMask = {.COLOR_ATTACHMENT_OUTPUT},
			srcAccessMask = {.COLOR_ATTACHMENT_WRITE},
			dstStageMask = {.FRAGMENT_SHADER, .COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
		},
		{
			sType = .IMAGE_MEMORY_BARRIER_2,
			image = voxel_rt.gbuffer1.image,
			subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
			oldLayout = .COLOR_ATTACHMENT_OPTIMAL,
			newLayout = .GENERAL,
			srcStageMask = {.COLOR_ATTACHMENT_OUTPUT},
			srcAccessMask = {.COLOR_ATTACHMENT_WRITE},
			dstStageMask = {.FRAGMENT_SHADER, .COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
		},
		{
			sType = .IMAGE_MEMORY_BARRIER_2,
			image = voxel_rt.gbuffer2.image,
			subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
			oldLayout = .COLOR_ATTACHMENT_OPTIMAL,
			newLayout = .GENERAL,
			srcStageMask = {.COLOR_ATTACHMENT_OUTPUT},
			srcAccessMask = {.COLOR_ATTACHMENT_WRITE},
			dstStageMask = {.FRAGMENT_SHADER, .COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
		},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = len(gbuffer_read_barriers),
			pImageMemoryBarriers = &gbuffer_read_barriers[0],
		},
	)

	voxel_entity_light_record(cmd, frame_index, view_projection, camera_position)

	tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_GRAPHICS)
	highlight_offset := u32(voxel_gpu.target_highlight_alignment) * frame_index
	light_offset := u32(voxel_gpu.light_globals_alignment) * frame_index
	rt_offset := u32(voxel_rt.rt_globals_alignment) * (frame_index % config.frames_in_flight)
	hiz_offset := u32(voxel_hiz.globals_alignment) * (frame_index % config.frames_in_flight)
	dynamic_offsets := [4]u32{highlight_offset, light_offset, rt_offset, hiz_offset}
	bound_sets := [4]vk.DescriptorSet{
		voxel_gpu.descriptor_set,
		voxel_gpu.descriptor_set_rt,
		voxel_hiz.descriptor_set,
		voxel_entity_light.descriptor_set,
	}

	telemetry_begin_label(cmd, "rt_trace")
	ZoneN("rt_trace_record")
	trace_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "rt_trace")
	rt_push_constants := VoxelPushConstants {
		view_projection_matrix = view_projection,
		camera_position        = camera_position,
		visible_chunk_offset   = frame_index * config.visible_capacity,
		batch_job_offset       = frame_index * config.coarse_visible_capacity,
		edit_job_offset        = frame_index * config.coarse_work_queue_slot_words,
		visible_chunk_capacity = config.visible_capacity,
	}
	vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &rt_push_constants)
	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_rt.rt_trace_pipeline)
	vk.CmdBindDescriptorSets(cmd, .COMPUTE, app.computePipelineLayout, 0, 4, &bound_sets[0], 4, &dynamic_offsets[0])
	group_count_x := (app.presentation.width + 7) / 8
	group_count_y := (app.presentation.height + 7) / 8
	vk.CmdDispatch(cmd, group_count_x, group_count_y, 1)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, trace_query)
	telemetry_end_label(cmd)

	history_in_image := voxel_rt.history_b.image
	history_out_image := voxel_rt.history_a.image
	if voxel_rt.history_index == 0 {
		history_in_image = voxel_rt.history_a.image
		history_out_image = voxel_rt.history_b.image
	}

	accumulate_input_barriers := [2]vk.ImageMemoryBarrier2 {
		{
			sType = .IMAGE_MEMORY_BARRIER_2,
			image = voxel_rt.radiance.image,
			subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
			oldLayout = .GENERAL,
			newLayout = .GENERAL,
			srcStageMask = {.COMPUTE_SHADER},
			srcAccessMask = {.SHADER_WRITE},
			dstStageMask = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ},
		},
		{
			sType = .IMAGE_MEMORY_BARRIER_2,
			image = history_in_image,
			subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
			oldLayout = .GENERAL,
			newLayout = .GENERAL,
			srcStageMask = {.COMPUTE_SHADER},
			srcAccessMask = {.SHADER_WRITE},
			dstStageMask = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ},
		},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = len(accumulate_input_barriers),
			pImageMemoryBarriers = &accumulate_input_barriers[0],
		},
	)

	telemetry_begin_label(cmd, "rt_accumulate")
	ZoneN("rt_accumulate_record")
	accumulate_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "rt_accumulate")
	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_rt.accumulate_pipelines[voxel_rt.history_index])
	vk.CmdDispatch(cmd, group_count_x, group_count_y, 1)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, accumulate_query)
	telemetry_end_label(cmd)

	accumulate_output_barrier := vk.ImageMemoryBarrier2 {
		sType = .IMAGE_MEMORY_BARRIER_2,
		image = history_out_image,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
		oldLayout = .GENERAL,
		newLayout = .GENERAL,
		srcStageMask = {.COMPUTE_SHADER},
		srcAccessMask = {.SHADER_WRITE},
		dstStageMask = {.COMPUTE_SHADER},
		dstAccessMask = {.SHADER_READ},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &accumulate_output_barrier,
		},
	)

	telemetry_begin_label(cmd, "rt_denoise")
	ZoneN("rt_denoise_record")
	denoise_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "rt_denoise")
	denoise_base: u32 = 0
	if voxel_rt.history_index == 0 do denoise_base = 3

	denoise_pass0_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "rt_denoise_pass0")
	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_rt.denoise_pipelines[denoise_base])
	vk.CmdDispatch(cmd, group_count_x, group_count_y, 1)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, denoise_pass0_query)
	radiance_scratch_barrier := vk.ImageMemoryBarrier2 {
		sType = .IMAGE_MEMORY_BARRIER_2,
		image = voxel_rt.radiance.image,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
		oldLayout = .GENERAL,
		newLayout = .GENERAL,
		srcStageMask = {.COMPUTE_SHADER},
		srcAccessMask = {.SHADER_WRITE},
		dstStageMask = {.COMPUTE_SHADER},
		dstAccessMask = {.SHADER_READ},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &radiance_scratch_barrier,
		},
	)

	denoise_pass1_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "rt_denoise_pass1")
	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_rt.denoise_pipelines[denoise_base + 1])
	vk.CmdDispatch(cmd, group_count_x, group_count_y, 1)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, denoise_pass1_query)
	denoise_scratch_barrier := vk.ImageMemoryBarrier2 {
		sType = .IMAGE_MEMORY_BARRIER_2,
		image = history_in_image,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
		oldLayout = .GENERAL,
		newLayout = .GENERAL,
		srcStageMask = {.COMPUTE_SHADER},
		srcAccessMask = {.SHADER_WRITE},
		dstStageMask = {.COMPUTE_SHADER},
		dstAccessMask = {.SHADER_READ},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &denoise_scratch_barrier,
		},
	)

	denoise_pass2_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "rt_denoise_pass2")
	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_rt.denoise_pipelines[denoise_base + 2])
	vk.CmdDispatch(cmd, group_count_x, group_count_y, 1)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, denoise_pass2_query)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, denoise_query)
	telemetry_end_label(cmd)

	filtered_read_barrier := vk.ImageMemoryBarrier2 {
		sType = .IMAGE_MEMORY_BARRIER_2,
		image = voxel_rt.filtered_output.image,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
		oldLayout = .GENERAL,
		newLayout = .GENERAL,
		srcStageMask = {.COMPUTE_SHADER},
		srcAccessMask = {.SHADER_WRITE},
		dstStageMask = {.FRAGMENT_SHADER},
		dstAccessMask = {.SHADER_READ},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &filtered_read_barrier,
		},
	)

	color_attachment := vk.RenderingAttachmentInfo {
		sType              = .RENDERING_ATTACHMENT_INFO,
		imageView          = swapchain_frame.image_view,
		imageLayout        = .COLOR_ATTACHMENT_OPTIMAL,
		loadOp             = .CLEAR,
		storeOp            = .STORE,
		clearValue         = {color = {float32 = {0, 0.2, 0.8, 1}}},
	}
	rendering_info := vk.RenderingInfo {
		sType                = .RENDERING_INFO,
		renderArea           = {offset = {0, 0}, extent = {app.presentation.width, app.presentation.height}},
		layerCount           = 1,
		colorAttachmentCount = 1,
		pColorAttachments    = &color_attachment,
	}
	vk.CmdBeginRendering(cmd, &rendering_info)
	telemetry_begin_label(cmd, "composite")
	ZoneN("composite_record")
	composite_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "composite")
	vk.CmdBindDescriptorSets(cmd, .GRAPHICS, app.graphicsPipelineLayout, 0, 4, &bound_sets[0], 4, &dynamic_offsets[0])
	vk.CmdPushConstants(cmd, app.graphicsPipelineLayout, PUSH_CONSTANT_STAGES_GRAPHICS, 0, PUSH_CONSTANTS_SIZE, &rt_push_constants)
	vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_rt.composite_pipeline)
	vk.CmdDraw(cmd, 3, 1, 0, 0)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, composite_query)
	telemetry_end_label(cmd)
	vk.CmdEndRendering(cmd)

	voxel_rt.previous_view_projection = view_projection
	voxel_rt.previous_camera_position = camera_position
	voxel_rt.history_valid = true
	voxel_rt.history_index = (voxel_rt.history_index + 1) % 2
}

@(private)
rt_screen_images_create :: proc(width, height: u32) {
	voxel_rt.gbuffer0 = rt_image_create(width, height, RT_GBUFFER0_FORMAT, RT_IMAGE_USAGE_GBUFFER, "vram/rt_gbuffer0")
	voxel_rt.gbuffer1 = rt_image_create(width, height, RT_GBUFFER1_FORMAT, RT_IMAGE_USAGE_GBUFFER, "vram/rt_gbuffer1")
	voxel_rt.gbuffer2 = rt_image_create(width, height, RT_GBUFFER2_FORMAT, RT_IMAGE_USAGE_GBUFFER, "vram/rt_gbuffer2")
	voxel_rt.radiance = rt_image_create(width, height, RT_HDR_FORMAT, RT_IMAGE_USAGE_RT, "vram/rt_radiance")
	voxel_rt.history_a = rt_image_create(width, height, RT_HDR_FORMAT, RT_IMAGE_USAGE_RT, "vram/rt_history_a")
	voxel_rt.history_b = rt_image_create(width, height, RT_HDR_FORMAT, RT_IMAGE_USAGE_RT, "vram/rt_history_b")
	voxel_rt.filtered_output = rt_image_create(width, height, RT_HDR_FORMAT, RT_IMAGE_USAGE_RT, "vram/rt_filtered_output")
	rt_clear_hdr_images()
}

@(private)
rt_screen_images_destroy :: proc() {
	rt_image_destroy(&voxel_rt.gbuffer0)
	rt_image_destroy(&voxel_rt.gbuffer1)
	rt_image_destroy(&voxel_rt.gbuffer2)
	rt_image_destroy(&voxel_rt.radiance)
	rt_image_destroy(&voxel_rt.history_a)
	rt_image_destroy(&voxel_rt.history_b)
	rt_image_destroy(&voxel_rt.filtered_output)
}

@(private)
rt_image_create :: proc(
	width, height: u32,
	format: vk.Format,
	usage: vk.ImageUsageFlags,
	name: cstring,
) -> RtScreenImage {
	image: RtScreenImage
	image.format = format
	families := [2]u32{app.queues[.Graphics].familyIndex, app.queues[.Compute].familyIndex}
	image_info := vk.ImageCreateInfo {
		sType       = .IMAGE_CREATE_INFO,
		imageType   = .D2,
		format      = format,
		extent      = {width = width, height = height, depth = 1},
		mipLevels   = 1,
		arrayLayers = 1,
		samples     = {._1},
		tiling      = .OPTIMAL,
		usage       = usage,
	}
	if families[0] != families[1] {
		image_info.sharingMode = .CONCURRENT
		image_info.queueFamilyIndexCount = 2
		image_info.pQueueFamilyIndices = &families[0]
	}
	allocation_create_info := vma.AllocationCreateInfo {
		usage = .AUTO,
	}
	allocation_info: vma.AllocationInfo
	vk_check(
		vma.CreateImage(app.vmaAllocator, image_info, allocation_create_info, &image.image, &image.allocation, &allocation_info),
	)
	tracing_vram_alloc(rawptr(image.allocation), c.size_t(allocation_info.size))
	vk_check(
		vk.CreateImageView(
			app.vkDevice,
			&vk.ImageViewCreateInfo {
				sType = .IMAGE_VIEW_CREATE_INFO,
				image = image.image,
				viewType = .D2,
				format = format,
				subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
			},
			nil,
			&image.view,
		),
	)
	return image
}

@(private)
rt_image_destroy :: proc(image: ^RtScreenImage) {
	if image.image == 0 do return
	tracing_vram_free(rawptr(image.allocation))
	vk.DestroyImageView(app.vkDevice, image.view, nil)
	vma.DestroyImage(app.vmaAllocator, image.image, image.allocation)
	image^ = {}
}

@(private)
rt_clear_hdr_images :: proc() {
	hdr_images := [4]vk.Image {
		voxel_rt.radiance.image,
		voxel_rt.history_a.image,
		voxel_rt.history_b.image,
		voxel_rt.filtered_output.image,
	}
	cmd := voxel_gpu.compute_command_buffers[0]
	vk_check(vk.ResetCommandBuffer(cmd, {}))
	vk_check(
		vk.BeginCommandBuffer(
			cmd,
			&vk.CommandBufferBeginInfo {
				sType = .COMMAND_BUFFER_BEGIN_INFO,
				flags = {.ONE_TIME_SUBMIT},
			},
		),
	)
	clear_value := vk.ClearColorValue{float32 = {0, 0, 0, 0}}
	clear_range := vk.ImageSubresourceRange{aspectMask = {.COLOR}, levelCount = 1, layerCount = 1}
	for image in hdr_images {
		to_transfer := vk.ImageMemoryBarrier2 {
			sType            = .IMAGE_MEMORY_BARRIER_2,
			image            = image,
			subresourceRange = clear_range,
			oldLayout        = .UNDEFINED,
			newLayout        = .TRANSFER_DST_OPTIMAL,
			srcStageMask     = {},
			dstStageMask     = {.CLEAR},
			dstAccessMask    = {.TRANSFER_WRITE},
		}
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType = .DEPENDENCY_INFO,
				imageMemoryBarrierCount = 1,
				pImageMemoryBarriers = &to_transfer,
			},
		)
		vk.CmdClearColorImage(cmd, image, .TRANSFER_DST_OPTIMAL, &clear_value, 1, &clear_range)
		to_general := vk.ImageMemoryBarrier2 {
			sType            = .IMAGE_MEMORY_BARRIER_2,
			image            = image,
			subresourceRange = clear_range,
			oldLayout        = .TRANSFER_DST_OPTIMAL,
			newLayout        = .GENERAL,
			srcStageMask     = {.CLEAR},
			srcAccessMask    = {.TRANSFER_WRITE},
			dstStageMask     = {.ALL_COMMANDS},
			dstAccessMask    = {.SHADER_READ, .SHADER_WRITE},
		}
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType = .DEPENDENCY_INFO,
				imageMemoryBarrierCount = 1,
				pImageMemoryBarriers = &to_general,
			},
		)
	}
	vk_check(vk.EndCommandBuffer(cmd))
	vk_check(
		vk.QueueSubmit2(
			app.queues[.Compute].queue,
			1,
			&vk.SubmitInfo2 {
				sType = .SUBMIT_INFO_2,
				commandBufferInfoCount = 1,
				pCommandBufferInfos = &vk.CommandBufferSubmitInfo {
					sType = .COMMAND_BUFFER_SUBMIT_INFO,
					commandBuffer = cmd,
				},
			},
			{},
		),
	)
	vk_check(vk.QueueWaitIdle(app.queues[.Compute].queue))
}

@(private)
rt_composite_pipeline_create :: proc() {
	stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.VERTEX}, module = voxel_gpu.render_shader_module, pName = "composite_vertex"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = voxel_gpu.render_shader_module, pName = "composite_image"},
	}
	rendering_info := vk.PipelineRenderingCreateInfo {
		sType                   = .PIPELINE_RENDERING_CREATE_INFO,
		colorAttachmentCount    = 1,
		pColorAttachmentFormats = &app.presentation.format,
	}
	dynamic_states := [2]vk.DynamicState{.VIEWPORT, .SCISSOR}
	dynamic_state := vk.PipelineDynamicStateCreateInfo {
		sType             = .PIPELINE_DYNAMIC_STATE_CREATE_INFO,
		dynamicStateCount = len(dynamic_states),
		pDynamicStates    = &dynamic_states[0],
	}
	viewport_state := vk.PipelineViewportStateCreateInfo {
		sType         = .PIPELINE_VIEWPORT_STATE_CREATE_INFO,
		viewportCount = 1,
		scissorCount  = 1,
	}
	vertex_input := vk.PipelineVertexInputStateCreateInfo {
		sType = .PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO,
	}
	input_assembly := vk.PipelineInputAssemblyStateCreateInfo {
		sType                  = .PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO,
		topology               = .TRIANGLE_LIST,
		primitiveRestartEnable = false,
	}
	rasterization := vk.PipelineRasterizationStateCreateInfo {
		sType       = .PIPELINE_RASTERIZATION_STATE_CREATE_INFO,
		polygonMode = .FILL,
		cullMode    = {},
		lineWidth   = 1.0,
	}
	multisample := vk.PipelineMultisampleStateCreateInfo {
		sType                = .PIPELINE_MULTISAMPLE_STATE_CREATE_INFO,
		rasterizationSamples = {._1},
	}
	blend_attachment := vk.PipelineColorBlendAttachmentState {
		colorWriteMask = {.R, .G, .B, .A},
	}
	color_blend := vk.PipelineColorBlendStateCreateInfo {
		sType           = .PIPELINE_COLOR_BLEND_STATE_CREATE_INFO,
		attachmentCount = 1,
		pAttachments    = &blend_attachment,
	}
	vk_check(
		vk.CreateGraphicsPipelines(
			app.vkDevice,
			{},
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType               = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext               = &rendering_info,
				stageCount          = len(stages),
				pStages             = &stages[0],
				pVertexInputState   = &vertex_input,
				pInputAssemblyState = &input_assembly,
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pColorBlendState    = &color_blend,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_rt.composite_pipeline,
		),
	)
}

@(private)
rt_trace_pipeline_create :: proc() {
	trace_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.rt_shader_module,
		pName  = "rt_trace",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType = .COMPUTE_PIPELINE_CREATE_INFO,
				stage = trace_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_rt.rt_trace_pipeline,
		),
	)

	accumulate_entry_points := [2]cstring{"rt_accumulate_a", "rt_accumulate_b"}
	for entry_point, index in accumulate_entry_points {
		accumulate_stage := vk.PipelineShaderStageCreateInfo {
			sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
			stage  = {.COMPUTE},
			module = voxel_gpu.rt_shader_module,
			pName  = entry_point,
		}
		vk_check(
			vk.CreateComputePipelines(
				app.vkDevice,
				{},
				1,
				&vk.ComputePipelineCreateInfo {
					sType = .COMPUTE_PIPELINE_CREATE_INFO,
					stage = accumulate_stage,
					layout = app.computePipelineLayout,
				},
				nil,
				&voxel_rt.accumulate_pipelines[index],
			),
		)
	}

	denoise_entry_points := [6]cstring{"rt_denoise_b1", "rt_denoise_b2", "rt_denoise_b3", "rt_denoise_a1", "rt_denoise_a2", "rt_denoise_a3"}
	for entry_point, index in denoise_entry_points {
		denoise_stage := vk.PipelineShaderStageCreateInfo {
			sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
			stage  = {.COMPUTE},
			module = voxel_gpu.rt_shader_module,
			pName  = entry_point,
		}
		vk_check(
			vk.CreateComputePipelines(
				app.vkDevice,
				{},
				1,
				&vk.ComputePipelineCreateInfo {
					sType = .COMPUTE_PIPELINE_CREATE_INFO,
					stage = denoise_stage,
					layout = app.computePipelineLayout,
				},
				nil,
				&voxel_rt.denoise_pipelines[index],
			),
		)
	}
}

@(private)
rt_descriptor_set_write :: proc() {
	image_infos := [RT_DESCRIPTOR_BINDING_RT_GLOBALS]vk.DescriptorImageInfo {
		{
			imageView = voxel_rt.gbuffer0.view,
			imageLayout = .GENERAL,
		},
		{
			imageView = voxel_rt.gbuffer1.view,
			imageLayout = .GENERAL,
		},
		{
			imageView = voxel_rt.gbuffer2.view,
			imageLayout = .GENERAL,
		},
		{
			imageView = voxel_rt.radiance.view,
			imageLayout = .GENERAL,
		},
		{
			imageView = voxel_rt.history_a.view,
			imageLayout = .GENERAL,
		},
		{
			imageView = voxel_rt.history_b.view,
			imageLayout = .GENERAL,
		},
		{
			imageView = voxel_rt.filtered_output.view,
			imageLayout = .GENERAL,
		},
	}
	writes: [RT_DESCRIPTOR_SET_BINDING_COUNT]vk.WriteDescriptorSet
	for binding in 0 ..< RT_DESCRIPTOR_BINDING_RT_GLOBALS {
		writes[binding] = {
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_gpu.descriptor_set_rt,
			dstBinding      = u32(binding),
			dstArrayElement = 0,
			descriptorType  = .STORAGE_IMAGE,
			descriptorCount = 1,
			pImageInfo      = &image_infos[binding],
		}
	}
	buffer_info := vk.DescriptorBufferInfo {
		buffer = voxel_rt.rt_globals_ubo.handle,
		offset = 0,
		range  = voxel_rt.rt_globals_alignment,
	}
	writes[RT_DESCRIPTOR_BINDING_RT_GLOBALS] = {
		sType           = .WRITE_DESCRIPTOR_SET,
		dstSet          = voxel_gpu.descriptor_set_rt,
		dstBinding      = RT_DESCRIPTOR_BINDING_RT_GLOBALS,
		dstArrayElement = 0,
		descriptorType  = .UNIFORM_BUFFER_DYNAMIC,
		descriptorCount = 1,
		pBufferInfo     = &buffer_info,
	}

	sparse_buffers := [4]vk.Buffer {
		voxel_gpu.sparse_template_descriptors.handle,
		voxel_gpu.sparse_bitmasks.handle,
		voxel_gpu.sparse_palettes.handle,
		voxel_gpu.sparse_color_indices.handle,
	}
	sparse_buffer_infos: [4]vk.DescriptorBufferInfo
	for buffer, index in sparse_buffers {
		sparse_buffer_infos[index] = {
			buffer = buffer,
			offset = 0,
			range  = vk.DeviceSize(vk.WHOLE_SIZE),
		}
		writes[RT_DESCRIPTOR_BINDING_SPARSE_DESCRIPTORS + index] = {
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_gpu.descriptor_set_rt,
			dstBinding      = u32(RT_DESCRIPTOR_BINDING_SPARSE_DESCRIPTORS + index),
			dstArrayElement = 0,
			descriptorType  = .STORAGE_BUFFER,
			descriptorCount = 1,
			pBufferInfo     = &sparse_buffer_infos[index],
		}
	}
	vk.UpdateDescriptorSets(
		app.vkDevice,
		RT_DESCRIPTOR_SET_BINDING_COUNT,
		raw_data(&writes),
		0,
		nil,
	)
}

@(private)
rt_update_globals :: proc(frame_index: u32) {
	flags: u32 = 0
	if voxel_rt.gi_enabled do flags |= RT_FLAG_GI_ENABLED
	flags |= (voxel_rt.gi_debug_view & 3) << RT_FLAG_DEBUG_VIEW_SHIFT
	if voxel_rt.history_valid do flags |= RT_FLAG_HISTORY_VALID
	history_invalid: f32 = 1.0
	if voxel_rt.history_valid do history_invalid = 0.0
	path_tracing_max_distance := f32(config.path_tracing_radius * CHUNK_SIZE)
	albedo_mip_level: u32 = voxel_gpu.albedo_mip_levels - 1 if voxel_gpu.albedo_mip_levels > 0 else 0
	globals := RtGlobals {
		previous_view_projection_matrix = voxel_rt.previous_view_projection,
		viewport_and_flags = {
			f32(app.presentation.width),
			f32(app.presentation.height),
			f32(u32(app.tick) % (1 << 24)),
			f32(flags),
		},
		gi_parameters = {RT_ACCUMULATION_ALPHA, RT_SECONDARY_T_MAX, history_invalid, path_tracing_max_distance},
		previous_camera_position = {
			voxel_rt.previous_camera_position.x,
			voxel_rt.previous_camera_position.y,
			voxel_rt.previous_camera_position.z,
			0,
		},
		albedo_mip_level = albedo_mip_level,
	}
	slot := voxel_rt.rt_globals_ubo_mapped[int(frame_index % config.frames_in_flight) *
	int(voxel_rt.rt_globals_alignment):]
	(cast(^RtGlobals)&slot[0])^ = globals
}
