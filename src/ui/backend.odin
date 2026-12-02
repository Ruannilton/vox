package ui

import "core:log"
import "core:mem"
import mu "vendor:microui"
import vk "vendor:vulkan"
import vma "shared:vma"

Gpu_Buffer :: struct {
	handle:     vk.Buffer,
	allocation: vma.Allocation,
}

Backend :: struct {
	set_layout:      vk.DescriptorSetLayout,
	pipeline_layout: vk.PipelineLayout,
	pipeline:        vk.Pipeline,
	pool:            vk.DescriptorPool,
	set:             vk.DescriptorSet,
	sampler:         vk.Sampler,
	atlas_image:     vk.Image,
	atlas_alloc:     vma.Allocation,
	atlas_view:      vk.ImageView,
	elements:        Gpu_Buffer,
	mapped:          rawptr,
	range:           vk.DeviceSize,
	slot_stride:     vk.DeviceSize,
}

Push_Constants :: struct {
	screen_size:   [2]f32,
	element_count: u32,
	target_srgb:   u32,
}

#assert(size_of(Push_Constants) == 16)

@(private)
check :: proc(result: vk.Result, expression := #caller_expression, location := #caller_location) {
	if result != .SUCCESS {
		log.panicf("ui: falha Vulkan: {} ({})", result, expression, location = location)
	}
}

@(private)
host_buffer_create :: proc(
	allocator: vma.Allocator,
	size: vk.DeviceSize,
	usage: vk.BufferUsageFlags,
) -> (
	buffer: Gpu_Buffer,
	mapped: rawptr,
	allocation_size: u64,
) {
	buffer_info := vk.BufferCreateInfo {
		sType       = .BUFFER_CREATE_INFO,
		size        = size,
		usage       = usage,
		sharingMode = .EXCLUSIVE,
	}
	allocation_create_info := vma.AllocationCreateInfo {
		usage         = .AUTO,
		flags         = {.HOST_ACCESS_SEQUENTIAL_WRITE, .MAPPED},
		requiredFlags = {.HOST_COHERENT},
	}
	allocation_info: vma.AllocationInfo
	check(vma.CreateBuffer(allocator, buffer_info, allocation_create_info, &buffer.handle, &buffer.allocation, &allocation_info))
	return buffer, allocation_info.pMappedData, u64(allocation_info.size)
}

@(private)
backend_create :: proc(ui: ^UI) {
	setup, backend := &ui.setup, &ui.backend

	device_properties: vk.PhysicalDeviceProperties
	vk.GetPhysicalDeviceProperties(setup.physical_device, &device_properties)
	offset_alignment := device_properties.limits.minStorageBufferOffsetAlignment
	backend.range = vk.DeviceSize(setup.max_elements) * size_of(UI_Element)
	backend.slot_stride = (backend.range + offset_alignment - 1) / offset_alignment * offset_alignment
	elements_size: u64
	backend.elements, backend.mapped, elements_size = host_buffer_create(
		setup.allocator,
		backend.slot_stride * vk.DeviceSize(setup.frames_in_flight),
		{.STORAGE_BUFFER},
	)
	if setup.on_vram_alloc != nil {
		setup.on_vram_alloc(rawptr(backend.elements.allocation), elements_size)
	}

	atlas_create(ui)

	bindings := [2]vk.DescriptorSetLayoutBinding {
		{
			binding = 0,
			descriptorType = .STORAGE_BUFFER_DYNAMIC,
			descriptorCount = 1,
			stageFlags = {.MESH_EXT, .FRAGMENT},
		},
		{
			binding = 1,
			descriptorType = .COMBINED_IMAGE_SAMPLER,
			descriptorCount = 1,
			stageFlags = {.FRAGMENT},
		},
	}
	check(
		vk.CreateDescriptorSetLayout(
			setup.device,
			&vk.DescriptorSetLayoutCreateInfo {
				sType = .DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
				bindingCount = len(bindings),
				pBindings = &bindings[0],
			},
			nil,
			&backend.set_layout,
		),
	)

	pool_sizes := [2]vk.DescriptorPoolSize {
		{type = .STORAGE_BUFFER_DYNAMIC, descriptorCount = 1},
		{type = .COMBINED_IMAGE_SAMPLER, descriptorCount = 1},
	}
	check(
		vk.CreateDescriptorPool(
			setup.device,
			&vk.DescriptorPoolCreateInfo {
				sType = .DESCRIPTOR_POOL_CREATE_INFO,
				maxSets = 1,
				poolSizeCount = len(pool_sizes),
				pPoolSizes = &pool_sizes[0],
			},
			nil,
			&backend.pool,
		),
	)
	check(
		vk.AllocateDescriptorSets(
			setup.device,
			&vk.DescriptorSetAllocateInfo {
				sType = .DESCRIPTOR_SET_ALLOCATE_INFO,
				descriptorPool = backend.pool,
				descriptorSetCount = 1,
				pSetLayouts = &backend.set_layout,
			},
			&backend.set,
		),
	)

	buffer_write := vk.DescriptorBufferInfo {
		buffer = backend.elements.handle,
		offset = 0,
		range  = backend.range,
	}
	image_write := vk.DescriptorImageInfo {
		sampler     = backend.sampler,
		imageView   = backend.atlas_view,
		imageLayout = .SHADER_READ_ONLY_OPTIMAL,
	}
	writes := [2]vk.WriteDescriptorSet {
		{
			sType = .WRITE_DESCRIPTOR_SET,
			dstSet = backend.set,
			dstBinding = 0,
			descriptorCount = 1,
			descriptorType = .STORAGE_BUFFER_DYNAMIC,
			pBufferInfo = &buffer_write,
		},
		{
			sType = .WRITE_DESCRIPTOR_SET,
			dstSet = backend.set,
			dstBinding = 1,
			descriptorCount = 1,
			descriptorType = .COMBINED_IMAGE_SAMPLER,
			pImageInfo = &image_write,
		},
	}
	vk.UpdateDescriptorSets(setup.device, len(writes), &writes[0], 0, nil)

	pipeline_create(ui)
}

@(private)
pipeline_create :: proc(ui: ^UI) {
	setup, backend := &ui.setup, &ui.backend

	push_range := vk.PushConstantRange {
		stageFlags = {.MESH_EXT, .FRAGMENT},
		offset     = 0,
		size       = size_of(Push_Constants),
	}
	check(
		vk.CreatePipelineLayout(
			setup.device,
			&vk.PipelineLayoutCreateInfo {
				sType = .PIPELINE_LAYOUT_CREATE_INFO,
				setLayoutCount = 1,
				pSetLayouts = &backend.set_layout,
				pushConstantRangeCount = 1,
				pPushConstantRanges = &push_range,
			},
			nil,
			&backend.pipeline_layout,
		),
	)

	module: vk.ShaderModule
	check(
		vk.CreateShaderModule(
			setup.device,
			&vk.ShaderModuleCreateInfo {
				sType = .SHADER_MODULE_CREATE_INFO,
				codeSize = len(setup.spirv),
				pCode = cast(^u32)raw_data(setup.spirv),
			},
			nil,
			&module,
		),
	)
	defer vk.DestroyShaderModule(setup.device, module, nil)

	stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.MESH_EXT}, module = module, pName = "mesh_main"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = module, pName = "frag_main"},
	}

	viewport_state := vk.PipelineViewportStateCreateInfo {
		sType         = .PIPELINE_VIEWPORT_STATE_CREATE_INFO,
		viewportCount = 1,
		scissorCount  = 1,
	}
	rasterization := vk.PipelineRasterizationStateCreateInfo {
		sType       = .PIPELINE_RASTERIZATION_STATE_CREATE_INFO,
		polygonMode = .FILL,
		cullMode    = {},
		frontFace   = .COUNTER_CLOCKWISE,
		lineWidth   = 1,
	}
	multisample := vk.PipelineMultisampleStateCreateInfo {
		sType                = .PIPELINE_MULTISAMPLE_STATE_CREATE_INFO,
		rasterizationSamples = {._1},
	}
	blend_attachment := vk.PipelineColorBlendAttachmentState {
		blendEnable         = true,
		srcColorBlendFactor = .SRC_ALPHA,
		dstColorBlendFactor = .ONE_MINUS_SRC_ALPHA,
		colorBlendOp        = .ADD,
		srcAlphaBlendFactor = .ONE,
		dstAlphaBlendFactor = .ONE_MINUS_SRC_ALPHA,
		alphaBlendOp        = .ADD,
		colorWriteMask      = {.R, .G, .B, .A},
	}
	blend := vk.PipelineColorBlendStateCreateInfo {
		sType           = .PIPELINE_COLOR_BLEND_STATE_CREATE_INFO,
		attachmentCount = 1,
		pAttachments    = &blend_attachment,
	}
	dynamic_states := [2]vk.DynamicState{.VIEWPORT, .SCISSOR}
	dynamic_state := vk.PipelineDynamicStateCreateInfo {
		sType             = .PIPELINE_DYNAMIC_STATE_CREATE_INFO,
		dynamicStateCount = len(dynamic_states),
		pDynamicStates    = &dynamic_states[0],
	}

	color_format := setup.color_format
	rendering := vk.PipelineRenderingCreateInfo {
		sType                   = .PIPELINE_RENDERING_CREATE_INFO,
		colorAttachmentCount    = 1,
		pColorAttachmentFormats = &color_format,
	}

	check(
		vk.CreateGraphicsPipelines(
			setup.device,
			0,
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext = &rendering,
				stageCount = len(stages),
				pStages = &stages[0],
				pViewportState = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState = &multisample,
				pColorBlendState = &blend,
				pDynamicState = &dynamic_state,
				layout = backend.pipeline_layout,
			},
			nil,
			&backend.pipeline,
		),
	)
}

@(private)
atlas_create :: proc(ui: ^UI) {
	setup, backend := &ui.setup, &ui.backend
	ATLAS_W :: mu.DEFAULT_ATLAS_WIDTH
	ATLAS_H :: mu.DEFAULT_ATLAS_HEIGHT

	atlas_allocation_info: vma.AllocationInfo
	check(
		vma.CreateImage(
			setup.allocator,
			vk.ImageCreateInfo {
				sType = .IMAGE_CREATE_INFO,
				imageType = .D2,
				format = .R8_UNORM,
				extent = {ATLAS_W, ATLAS_H, 1},
				mipLevels = 1,
				arrayLayers = 1,
				samples = {._1},
				tiling = .OPTIMAL,
				usage = {.SAMPLED, .TRANSFER_DST},
				sharingMode = .EXCLUSIVE,
				initialLayout = .UNDEFINED,
			},
			vma.AllocationCreateInfo{usage = .AUTO},
			&backend.atlas_image,
			&backend.atlas_alloc,
			&atlas_allocation_info,
		),
	)
	if setup.on_vram_alloc != nil {
		setup.on_vram_alloc(rawptr(backend.atlas_alloc), u64(atlas_allocation_info.size))
	}

	subresource := vk.ImageSubresourceRange {
		aspectMask = {.COLOR},
		levelCount = 1,
		layerCount = 1,
	}
	check(
		vk.CreateImageView(
			setup.device,
			&vk.ImageViewCreateInfo {
				sType = .IMAGE_VIEW_CREATE_INFO,
				image = backend.atlas_image,
				viewType = .D2,
				format = .R8_UNORM,
				subresourceRange = subresource,
			},
			nil,
			&backend.atlas_view,
		),
	)
	check(
		vk.CreateSampler(
			setup.device,
			&vk.SamplerCreateInfo {
				sType = .SAMPLER_CREATE_INFO,
				magFilter = .NEAREST,
				minFilter = .NEAREST,
				mipmapMode = .NEAREST,
				addressModeU = .CLAMP_TO_EDGE,
				addressModeV = .CLAMP_TO_EDGE,
				addressModeW = .CLAMP_TO_EDGE,
			},
			nil,
			&backend.sampler,
		),
	)

	staging, staging_mapped, staging_size := host_buffer_create(setup.allocator, ATLAS_W * ATLAS_H, {.TRANSFER_SRC})
	if setup.on_vram_alloc != nil {
		setup.on_vram_alloc(rawptr(staging.allocation), staging_size)
	}
	mem.copy(staging_mapped, &mu.default_atlas_alpha[0], ATLAS_W * ATLAS_H)

	command_pool: vk.CommandPool
	check(
		vk.CreateCommandPool(
			setup.device,
			&vk.CommandPoolCreateInfo {
				sType = .COMMAND_POOL_CREATE_INFO,
				flags = {.TRANSIENT},
				queueFamilyIndex = setup.queue_family,
			},
			nil,
			&command_pool,
		),
	)
	command_buffer: vk.CommandBuffer
	check(
		vk.AllocateCommandBuffers(
			setup.device,
			&vk.CommandBufferAllocateInfo {
				sType = .COMMAND_BUFFER_ALLOCATE_INFO,
				commandPool = command_pool,
				level = .PRIMARY,
				commandBufferCount = 1,
			},
			&command_buffer,
		),
	)
	check(
		vk.BeginCommandBuffer(
			command_buffer,
			&vk.CommandBufferBeginInfo {
				sType = .COMMAND_BUFFER_BEGIN_INFO,
				flags = {.ONE_TIME_SUBMIT},
			},
		),
	)

	to_transfer := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		dstStageMask     = {.COPY},
		dstAccessMask    = {.TRANSFER_WRITE},
		oldLayout        = .UNDEFINED,
		newLayout        = .TRANSFER_DST_OPTIMAL,
		image            = backend.atlas_image,
		subresourceRange = subresource,
	}
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &to_transfer,
		},
	)

	region := vk.BufferImageCopy {
		imageSubresource = {aspectMask = {.COLOR}, layerCount = 1},
		imageExtent = {ATLAS_W, ATLAS_H, 1},
	}
	vk.CmdCopyBufferToImage(command_buffer, staging.handle, backend.atlas_image, .TRANSFER_DST_OPTIMAL, 1, &region)

	to_sampled := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		srcStageMask     = {.COPY},
		srcAccessMask    = {.TRANSFER_WRITE},
		dstStageMask     = {.FRAGMENT_SHADER},
		dstAccessMask    = {.SHADER_SAMPLED_READ},
		oldLayout        = .TRANSFER_DST_OPTIMAL,
		newLayout        = .SHADER_READ_ONLY_OPTIMAL,
		image            = backend.atlas_image,
		subresourceRange = subresource,
	}
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers = &to_sampled,
		},
	)
	check(vk.EndCommandBuffer(command_buffer))

	command_submit := vk.CommandBufferSubmitInfo {
		sType         = .COMMAND_BUFFER_SUBMIT_INFO,
		commandBuffer = command_buffer,
	}
	check(
		vk.QueueSubmit2(
			setup.queue,
			1,
			&vk.SubmitInfo2 {
				sType = .SUBMIT_INFO_2,
				commandBufferInfoCount = 1,
				pCommandBufferInfos = &command_submit,
			},
			0,
		),
	)
	check(vk.QueueWaitIdle(setup.queue))

	vk.DestroyCommandPool(setup.device, command_pool, nil)
	if setup.on_vram_free != nil {
		setup.on_vram_free(rawptr(staging.allocation))
	}
	vma.DestroyBuffer(setup.allocator, staging.handle, staging.allocation)
}

@(private)
backend_destroy :: proc(ui: ^UI) {
	setup, backend := &ui.setup, &ui.backend
	vk.DestroyPipeline(setup.device, backend.pipeline, nil)
	vk.DestroyPipelineLayout(setup.device, backend.pipeline_layout, nil)
	vk.DestroyDescriptorPool(setup.device, backend.pool, nil)
	vk.DestroyDescriptorSetLayout(setup.device, backend.set_layout, nil)
	vk.DestroySampler(setup.device, backend.sampler, nil)
	vk.DestroyImageView(setup.device, backend.atlas_view, nil)
	if setup.on_vram_free != nil {
		setup.on_vram_free(rawptr(backend.atlas_alloc))
	}
	vma.DestroyImage(setup.allocator, backend.atlas_image, backend.atlas_alloc)
	if setup.on_vram_free != nil {
		setup.on_vram_free(rawptr(backend.elements.allocation))
	}
	vma.DestroyBuffer(setup.allocator, backend.elements.handle, backend.elements.allocation)
}

@(private)
format_is_srgb :: proc(format: vk.Format) -> bool {
	#partial switch format {
	case .B8G8R8A8_SRGB, .R8G8B8A8_SRGB, .B8G8R8_SRGB, .R8G8B8_SRGB, .A8B8G8R8_SRGB_PACK32:
		return true
	}
	return false
}

render :: proc(ui: ^UI, info: Render_Info) {
	backend := &ui.backend
	command_buffer := info.cmd

	if info.frame_index >= ui.setup.frames_in_flight {
		log.panicf("ui: frame_index {} fora do ring de {} fatias", info.frame_index, ui.setup.frames_in_flight)
	}

	count := u32(min(len(ui.elements), int(ui.setup.max_elements)))
	ui.last_draw_count = 0
	if count == 0 && info.load_existing {
		return
	}

	slot_offset := vk.DeviceSize(info.frame_index) * backend.slot_stride
	if count > 0 {
		destination := rawptr(uintptr(backend.mapped) + uintptr(slot_offset))
		mem.copy(destination, raw_data(ui.elements), int(count) * size_of(UI_Element))
	}

	if info.load_existing {
		color_barrier := vk.MemoryBarrier2 {
			sType         = .MEMORY_BARRIER_2,
			srcStageMask  = {.COLOR_ATTACHMENT_OUTPUT},
			srcAccessMask = {.COLOR_ATTACHMENT_WRITE},
			dstStageMask  = {.COLOR_ATTACHMENT_OUTPUT},
			dstAccessMask = {.COLOR_ATTACHMENT_READ, .COLOR_ATTACHMENT_WRITE},
		}
		vk.CmdPipelineBarrier2(
			command_buffer,
			&vk.DependencyInfo {
				sType = .DEPENDENCY_INFO,
				memoryBarrierCount = 1,
				pMemoryBarriers = &color_barrier,
			},
		)
	}

	color_attachment := vk.RenderingAttachmentInfo {
		sType       = .RENDERING_ATTACHMENT_INFO,
		imageView   = info.target_view,
		imageLayout = .COLOR_ATTACHMENT_OPTIMAL,
		loadOp      = info.load_existing ? .LOAD : .CLEAR,
		storeOp     = .STORE,
		clearValue  = {color = {float32 = info.clear_color}},
	}
	vk.CmdBeginRendering(
		command_buffer,
		&vk.RenderingInfo {
			sType = .RENDERING_INFO,
			renderArea = {extent = info.extent},
			layerCount = 1,
			colorAttachmentCount = 1,
			pColorAttachments = &color_attachment,
		},
	)

	if count > 0 {
		viewport := vk.Viewport {
			width    = f32(info.extent.width),
			height   = f32(info.extent.height),
			maxDepth = 1,
		}
		scissor := vk.Rect2D {
			extent = info.extent,
		}
		vk.CmdSetViewport(command_buffer, 0, 1, &viewport)
		vk.CmdSetScissor(command_buffer, 0, 1, &scissor)

		vk.CmdBindPipeline(command_buffer, .GRAPHICS, backend.pipeline)
		dynamic_offset := u32(slot_offset)
		vk.CmdBindDescriptorSets(command_buffer, .GRAPHICS, backend.pipeline_layout, 0, 1, &backend.set, 1, &dynamic_offset)

		push_constants := Push_Constants {
			screen_size   = {f32(info.extent.width), f32(info.extent.height)},
			element_count = count,
			target_srgb   = format_is_srgb(ui.setup.color_format) ? 1 : 0,
		}
		vk.CmdPushConstants(command_buffer, backend.pipeline_layout, {.MESH_EXT, .FRAGMENT}, 0, size_of(Push_Constants), &push_constants)

		vk.CmdDrawMeshTasksEXT(command_buffer, (count + 31) / 32, 1, 1)
		ui.last_draw_count = 1
	}

	vk.CmdEndRendering(command_buffer)
}

render_in_pass :: proc(ui: ^UI, info: Render_Info) {
	backend := &ui.backend
	command_buffer := info.cmd

	if info.frame_index >= ui.setup.frames_in_flight {
		log.panicf("ui: frame_index {} fora do ring de {} fatias", info.frame_index, ui.setup.frames_in_flight)
	}

	count := u32(min(len(ui.elements), int(ui.setup.max_elements)))
	ui.last_draw_count = 0
	if count == 0 {
		return
	}

	slot_offset := vk.DeviceSize(info.frame_index) * backend.slot_stride
	destination := rawptr(uintptr(backend.mapped) + uintptr(slot_offset))
	mem.copy(destination, raw_data(ui.elements), int(count) * size_of(UI_Element))

	vk.CmdBindPipeline(command_buffer, .GRAPHICS, backend.pipeline)
	dynamic_offset := u32(slot_offset)
	vk.CmdBindDescriptorSets(command_buffer, .GRAPHICS, backend.pipeline_layout, 0, 1, &backend.set, 1, &dynamic_offset)

	push_constants := Push_Constants {
		screen_size   = {f32(info.extent.width), f32(info.extent.height)},
		element_count = count,
		target_srgb   = format_is_srgb(ui.setup.color_format) ? 1 : 0,
	}
	vk.CmdPushConstants(command_buffer, backend.pipeline_layout, {.MESH_EXT, .FRAGMENT}, 0, size_of(Push_Constants), &push_constants)

	vk.CmdDrawMeshTasksEXT(command_buffer, (count + 31) / 32, 1, 1)
	ui.last_draw_count = 1
}
