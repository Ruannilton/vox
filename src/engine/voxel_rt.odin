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

@(private)
rt_screen_images_create :: proc(width, height: u32) {
	voxel_rt.history_a = rt_image_create(width, height, RT_HDR_FORMAT, RT_IMAGE_USAGE_RT, "vram/rt_history_a")
	voxel_rt.history_b = rt_image_create(width, height, RT_HDR_FORMAT, RT_IMAGE_USAGE_RT, "vram/rt_history_b")
	rt_clear_hdr_images()
}

@(private)
rt_screen_images_destroy :: proc() {
	rt_image_destroy(&voxel_rt.history_a)
	rt_image_destroy(&voxel_rt.history_b)
	voxel_rt.gbuffer0 = {}
	voxel_rt.gbuffer1 = {}
	voxel_rt.gbuffer2 = {}
	voxel_rt.radiance = {}
	voxel_rt.filtered_output = {}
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
	gpu_submit_one_time_commands(.Compute, proc(command_buffer: vk.CommandBuffer, user_data: rawptr) {
		hdr_images := [2]vk.Image {
			voxel_rt.history_a.image,
			voxel_rt.history_b.image,
		}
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
				command_buffer,
				&vk.DependencyInfo {
					sType                   = .DEPENDENCY_INFO,
					imageMemoryBarrierCount = 1,
					pImageMemoryBarriers    = &to_transfer,
				},
			)
			vk.CmdClearColorImage(command_buffer, image, .TRANSFER_DST_OPTIMAL, &clear_value, 1, &clear_range)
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
				command_buffer,
				&vk.DependencyInfo {
					sType                   = .DEPENDENCY_INFO,
					imageMemoryBarrierCount = 1,
					pImageMemoryBarriers    = &to_general,
				},
			)
		}
	})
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
	fallback_view := voxel_rt.history_a.view
	image_infos := [RT_DESCRIPTOR_BINDING_RT_GLOBALS]vk.DescriptorImageInfo {
		{
			imageView   = voxel_rt.gbuffer0.view if voxel_rt.gbuffer0.view != 0 else fallback_view,
			imageLayout = .GENERAL,
		},
		{
			imageView   = voxel_rt.gbuffer1.view if voxel_rt.gbuffer1.view != 0 else fallback_view,
			imageLayout = .GENERAL,
		},
		{
			imageView   = voxel_rt.gbuffer2.view if voxel_rt.gbuffer2.view != 0 else fallback_view,
			imageLayout = .GENERAL,
		},
		{
			imageView   = voxel_rt.radiance.view if voxel_rt.radiance.view != 0 else fallback_view,
			imageLayout = .GENERAL,
		},
		{
			imageView   = voxel_rt.history_a.view,
			imageLayout = .GENERAL,
		},
		{
			imageView   = voxel_rt.history_b.view,
			imageLayout = .GENERAL,
		},
		{
			imageView   = voxel_rt.filtered_output.view if voxel_rt.filtered_output.view != 0 else fallback_view,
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
