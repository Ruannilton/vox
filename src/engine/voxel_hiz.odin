package engine

import "core:c"
import "core:log"
import vma "shared:vma"
import vk "vendor:vulkan"

HIZ_MAX_MIP_LEVELS :: 16
HIZ_REJECTED_STATE_WORDS :: 8
HIZ_FLAG_VALID :: u32(1)
HIZ_FLAG_USE_MINMAX_SAMPLER :: u32(2)
HIZ_REJECTED_INDIRECT_X_WORD :: 2
HIZ_P2_INDIRECT_X_WORD :: 5

HiZGlobals :: struct {
	prev_view_projection: matrix[4, 4]f32,
	hiz_dims:             [4]u32,
	full_dims:            [4]u32,
	reserved:             [2][4]u32,
}

#assert(size_of(HiZGlobals) == 128)
#assert(offset_of(HiZGlobals, hiz_dims) == 64)
#assert(offset_of(HiZGlobals, full_dims) == 80)
#assert(offset_of(HiZGlobals, reserved) == 96)

VoxelHiZ :: struct {
	pyramid_image:            vk.Image,
	pyramid_allocation:       vma.Allocation,
	pyramid_view:             vk.ImageView,
	pyramid_mip_views:        [HIZ_MAX_MIP_LEVELS]vk.ImageView,
	pyramid_width:            u32,
	pyramid_height:           u32,
	pyramid_mip_levels:       u32,
	point_sampler:            vk.Sampler,
	minmax_sampler:           vk.Sampler,
	globals_ubo:              GpuBuffer,
	globals_ubo_mapped:       [^]u8,
	globals_alignment:        vk.DeviceSize,
	rejected_full_chunks:     GpuBuffer,
	rejected_full_bricks:     GpuBuffer,
	rejected_coarse_chunks:   GpuBuffer,
	rejected_coarse_regions:  GpuBuffer,
	rejected_heavy_chunks:    GpuBuffer,
	rejected_heavy_items:     GpuBuffer,
	descriptor_pool:          vk.DescriptorPool,
	descriptor_set:           vk.DescriptorSet,
	hiz_shader_module:        vk.ShaderModule,
	build_mip0_pipeline:      vk.Pipeline,
	downsample_pipeline:      vk.Pipeline,
	previous_view_projection: matrix[4, 4]f32,
	previous_camera_position: [3]f32,
	hiz_valid:                bool,
	pyramid_layout_ready:     bool,
	initialized:              bool,
}

voxel_hiz: VoxelHiZ

voxel_hiz_init :: proc() {
	log.info("Inicializando recursos Hi-Z (VS-30)")

	point_sampler_info := vk.SamplerCreateInfo {
		sType        = .SAMPLER_CREATE_INFO,
		magFilter    = .NEAREST,
		minFilter    = .NEAREST,
		mipmapMode   = .NEAREST,
		addressModeU = .CLAMP_TO_EDGE,
		addressModeV = .CLAMP_TO_EDGE,
		addressModeW = .CLAMP_TO_EDGE,
		minLod       = 0.0,
		maxLod       = f32(HIZ_MAX_MIP_LEVELS),
	}
	vk_check(vk.CreateSampler(app.vkDevice, &point_sampler_info, nil, &voxel_hiz.point_sampler))

	if app.device_sampler_filter_minmax_supported {
		reduction_mode_info := vk.SamplerReductionModeCreateInfo {
			sType         = .SAMPLER_REDUCTION_MODE_CREATE_INFO,
			reductionMode = .MAX,
		}
		minmax_sampler_info := vk.SamplerCreateInfo {
			sType        = .SAMPLER_CREATE_INFO,
			pNext        = &reduction_mode_info,
			magFilter    = .LINEAR,
			minFilter    = .LINEAR,
			mipmapMode   = .NEAREST,
			addressModeU = .CLAMP_TO_EDGE,
			addressModeV = .CLAMP_TO_EDGE,
			addressModeW = .CLAMP_TO_EDGE,
			minLod       = 0.0,
			maxLod       = f32(HIZ_MAX_MIP_LEVELS),
		}
		vk_check(vk.CreateSampler(app.vkDevice, &minmax_sampler_info, nil, &voxel_hiz.minmax_sampler))
	} else {
		voxel_hiz.minmax_sampler = voxel_hiz.point_sampler
	}

	alignment: vk.DeviceSize = 256
	properties: vk.PhysicalDeviceProperties
	vk.GetPhysicalDeviceProperties(app.vkPhysicalDevice, &properties)
	alignment = max(alignment, vk.DeviceSize(properties.limits.minUniformBufferOffsetAlignment))
	voxel_hiz.globals_alignment = alignment

	mapped_globals: rawptr
	voxel_hiz.globals_ubo, mapped_globals = gpu_buffer_create_host_flags(
		vk.DeviceSize(config.frames_in_flight) * alignment,
		{.UNIFORM_BUFFER},
		{.HOST_ACCESS_SEQUENTIAL_WRITE, .MAPPED},
		"ram/hiz_globals_ubo",
	)
	voxel_hiz.globals_ubo_mapped = cast([^]u8)mapped_globals

	rejected_buffer_usage := vk.BufferUsageFlags{.STORAGE_BUFFER, .INDIRECT_BUFFER, .TRANSFER_DST, .TRANSFER_SRC}
	frames_count := u64(config.frames_in_flight)

	voxel_hiz.rejected_full_chunks = gpu_buffer_create(
		vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.visible_capacity)) * size_of(u32)),
		rejected_buffer_usage,
		"vram/hiz_rejected_full_chunks",
	)
	voxel_hiz.rejected_full_bricks = gpu_buffer_create(
		vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.visible_capacity) * u64(BRICKS_PER_CHUNK)) * size_of(u32)),
		rejected_buffer_usage,
		"vram/hiz_rejected_full_bricks",
	)
	voxel_hiz.rejected_coarse_chunks = gpu_buffer_create(
		vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.coarse_visible_capacity)) * size_of(u32)),
		rejected_buffer_usage,
		"vram/hiz_rejected_coarse_chunks",
	)
	voxel_hiz.rejected_coarse_regions = gpu_buffer_create(
		vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.coarse_visible_capacity) * u64(COARSE_REGIONS_PER_CHUNK)) * size_of(u32)),
		rejected_buffer_usage,
		"vram/hiz_rejected_coarse_regions",
	)
	voxel_hiz.rejected_heavy_chunks = gpu_buffer_create(
		vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.visible_capacity)) * size_of(u32)),
		rejected_buffer_usage,
		"vram/hiz_rejected_heavy_chunks",
	)
	voxel_hiz.rejected_heavy_items = gpu_buffer_create(
		vk.DeviceSize(frames_count * (u64(HIZ_REJECTED_STATE_WORDS) * size_of(u32) + u64(HEAVY_QUEUE_CAPACITY) * size_of(HeavyWorkItem))),
		rejected_buffer_usage,
		"vram/hiz_rejected_heavy_items",
	)

	hiz_pyramid_create(app.presentation.width, app.presentation.height)

	pool_sizes := [4]vk.DescriptorPoolSize {
		{type = .COMBINED_IMAGE_SAMPLER, descriptorCount = 2},
		{type = .STORAGE_IMAGE, descriptorCount = HIZ_MAX_MIP_LEVELS},
		{type = .UNIFORM_BUFFER_DYNAMIC, descriptorCount = 1},
		{type = .STORAGE_BUFFER, descriptorCount = 6},
	}
	vk_check(
		vk.CreateDescriptorPool(
			app.vkDevice,
			&vk.DescriptorPoolCreateInfo {
				sType         = .DESCRIPTOR_POOL_CREATE_INFO,
				poolSizeCount = len(pool_sizes),
				pPoolSizes    = &pool_sizes[0],
				maxSets       = 1,
			},
			nil,
			&voxel_hiz.descriptor_pool,
		),
	)

	hiz_set_layout := app.hizDescriptorSetLayout
	vk_check(
		vk.AllocateDescriptorSets(
			app.vkDevice,
			&vk.DescriptorSetAllocateInfo {
				sType              = .DESCRIPTOR_SET_ALLOCATE_INFO,
				descriptorPool     = voxel_hiz.descriptor_pool,
				descriptorSetCount = 1,
				pSetLayouts        = &hiz_set_layout,
			},
			&voxel_hiz.descriptor_set,
		),
	)

	hiz_descriptor_set_write_all()

	voxel_hiz.previous_view_projection = 1
	voxel_hiz.previous_camera_position = {}
	voxel_hiz.hiz_valid = false
	voxel_hiz_pipelines_create()
	voxel_hiz.initialized = true
	log.info("Recursos Hi-Z inicializados")
}

voxel_hiz_destroy :: proc() {
	if !voxel_hiz.initialized do return
	if voxel_hiz.downsample_pipeline != {} {
		vk.DestroyPipeline(app.vkDevice, voxel_hiz.downsample_pipeline, nil)
	}
	if voxel_hiz.build_mip0_pipeline != {} {
		vk.DestroyPipeline(app.vkDevice, voxel_hiz.build_mip0_pipeline, nil)
	}
	if voxel_hiz.hiz_shader_module != {} {
		vk.DestroyShaderModule(app.vkDevice, voxel_hiz.hiz_shader_module, nil)
	}
	if voxel_hiz.descriptor_pool != {} {
		vk.DestroyDescriptorPool(app.vkDevice, voxel_hiz.descriptor_pool, nil)
	}
	hiz_pyramid_destroy()
	gpu_buffer_destroy(&voxel_hiz.rejected_heavy_items)
	gpu_buffer_destroy(&voxel_hiz.rejected_heavy_chunks)
	gpu_buffer_destroy(&voxel_hiz.rejected_coarse_regions)
	gpu_buffer_destroy(&voxel_hiz.rejected_coarse_chunks)
	gpu_buffer_destroy(&voxel_hiz.rejected_full_bricks)
	gpu_buffer_destroy(&voxel_hiz.rejected_full_chunks)
	gpu_buffer_destroy(&voxel_hiz.globals_ubo)
	if voxel_hiz.minmax_sampler != {} && voxel_hiz.minmax_sampler != voxel_hiz.point_sampler {
		vk.DestroySampler(app.vkDevice, voxel_hiz.minmax_sampler, nil)
	}
	if voxel_hiz.point_sampler != {} {
		vk.DestroySampler(app.vkDevice, voxel_hiz.point_sampler, nil)
	}
	voxel_hiz = {}
}

voxel_hiz_resize :: proc() {
	if !voxel_hiz.initialized do return
	hiz_pyramid_destroy()
	hiz_pyramid_create(app.presentation.width, app.presentation.height)
	hiz_descriptor_set_write_images()
	voxel_hiz.hiz_valid = false
}

voxel_hiz_invalidate :: proc() {
	voxel_hiz.hiz_valid = false
}

voxel_hiz_update_globals :: proc(frame_index: u32, hiz_active: bool) {
	if !voxel_hiz.initialized do return
	flags: u32 = 0
	if hiz_active && voxel_hiz.hiz_valid {
		flags |= HIZ_FLAG_VALID
	}
	if app.device_sampler_filter_minmax_supported {
		flags |= HIZ_FLAG_USE_MINMAX_SAMPLER
	}
	globals := HiZGlobals {
		prev_view_projection = voxel_hiz.previous_view_projection,
		hiz_dims             = {voxel_hiz.pyramid_width, voxel_hiz.pyramid_height, voxel_hiz.pyramid_mip_levels, flags},
		full_dims            = {app.presentation.width, app.presentation.height, 0, 0},
	}
	slot_index := int(frame_index % config.frames_in_flight)
	slot := voxel_hiz.globals_ubo_mapped[slot_index * int(voxel_hiz.globals_alignment):]
	(cast(^HiZGlobals)&slot[0])^ = globals
}

voxel_hiz_build_pyramid :: proc(cmd: vk.CommandBuffer, frame_index: u32, zone_name: cstring) {
	if !voxel_hiz.initialized || voxel_hiz.pyramid_mip_levels == 0 do return

	ZoneN(string(zone_name))
	tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_GRAPHICS)
	telemetry_begin_label(cmd, zone_name)
	pyramid_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, string(zone_name))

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
	vk.CmdBindDescriptorSets(cmd, .COMPUTE, app.computePipelineLayout, 0, 4, &bound_sets[0], 4, &dynamic_offsets[0])

	initial_barrier := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		image            = voxel_hiz.pyramid_image,
		subresourceRange = {aspectMask = {.COLOR}, baseMipLevel = 0, levelCount = voxel_hiz.pyramid_mip_levels, layerCount = 1},
		oldLayout        = .UNDEFINED,
		newLayout        = .GENERAL,
		srcStageMask     = {.COMPUTE_SHADER},
		srcAccessMask    = {},
		dstStageMask     = {.COMPUTE_SHADER},
		dstAccessMask    = {.SHADER_WRITE},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                   = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers    = &initial_barrier,
		},
	)

	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_hiz.build_mip0_pipeline)
	vk.CmdDispatch(cmd, (voxel_hiz.pyramid_width + 7) / 8, (voxel_hiz.pyramid_height + 7) / 8, 1)

	source_width := voxel_hiz.pyramid_width
	source_height := voxel_hiz.pyramid_height
	for destination_mip in 1 ..< voxel_hiz.pyramid_mip_levels {
		mip_barrier := vk.ImageMemoryBarrier2 {
			sType            = .IMAGE_MEMORY_BARRIER_2,
			image            = voxel_hiz.pyramid_image,
			subresourceRange = {aspectMask = {.COLOR}, baseMipLevel = destination_mip - 1, levelCount = 1, layerCount = 1},
			oldLayout        = .GENERAL,
			newLayout        = .GENERAL,
			srcStageMask     = {.COMPUTE_SHADER},
			srcAccessMask    = {.SHADER_WRITE},
			dstStageMask     = {.COMPUTE_SHADER},
			dstAccessMask    = {.SHADER_READ},
		}
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType                   = .DEPENDENCY_INFO,
				imageMemoryBarrierCount = 1,
				pImageMemoryBarriers    = &mip_barrier,
			},
		)

		destination_width := max(u32(1), (source_width + 1) / 2)
		destination_height := max(u32(1), (source_height + 1) / 2)
		downsample_push := VoxelPushConstants {
			visible_chunk_offset   = destination_mip - 1,
			batch_job_offset       = destination_mip,
			edit_job_offset        = source_width,
			visible_chunk_capacity = source_height,
		}
		vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &downsample_push)
		vk.CmdBindPipeline(cmd, .COMPUTE, voxel_hiz.downsample_pipeline)
		vk.CmdDispatch(cmd, (destination_width + 7) / 8, (destination_height + 7) / 8, 1)

		source_width = destination_width
		source_height = destination_height
	}

	final_barrier := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		image            = voxel_hiz.pyramid_image,
		subresourceRange = {aspectMask = {.COLOR}, baseMipLevel = 0, levelCount = voxel_hiz.pyramid_mip_levels, layerCount = 1},
		oldLayout        = .GENERAL,
		newLayout        = .SHADER_READ_ONLY_OPTIMAL,
		srcStageMask     = {.COMPUTE_SHADER},
		srcAccessMask    = {.SHADER_WRITE},
		dstStageMask     = {.COMPUTE_SHADER},
		dstAccessMask    = {.SHADER_READ},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                   = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers    = &final_barrier,
		},
	)
	voxel_hiz.pyramid_layout_ready = true

	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, pyramid_query)
	telemetry_end_label(cmd)
}

voxel_hiz_rejected_slot_offsets :: proc(frame_index: u32) -> [6]vk.DeviceSize {
	slot_index := u64(frame_index % config.frames_in_flight)
	return [6]vk.DeviceSize {
		vk.DeviceSize(slot_index * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.visible_capacity)) * size_of(u32)),
		vk.DeviceSize(slot_index * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.visible_capacity) * u64(BRICKS_PER_CHUNK)) * size_of(u32)),
		vk.DeviceSize(slot_index * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.coarse_visible_capacity)) * size_of(u32)),
		vk.DeviceSize(slot_index * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.coarse_visible_capacity) * u64(COARSE_REGIONS_PER_CHUNK)) * size_of(u32)),
		vk.DeviceSize(slot_index * (u64(HIZ_REJECTED_STATE_WORDS) + u64(config.visible_capacity)) * size_of(u32)),
		vk.DeviceSize(slot_index * (u64(HIZ_REJECTED_STATE_WORDS) * size_of(u32) + u64(HEAVY_QUEUE_CAPACITY) * size_of(HeavyWorkItem))),
	}
}

@(private="file")
voxel_hiz_pipelines_create :: proc() {
	shader_code := load_file("./hiz.spv", context.temp_allocator)
	vk_check(
		vk.CreateShaderModule(
			app.vkDevice,
			&vk.ShaderModuleCreateInfo {
				sType    = .SHADER_MODULE_CREATE_INFO,
				codeSize = len(shader_code),
				pCode    = cast(^u32)raw_data(shader_code),
			},
			nil,
			&voxel_hiz.hiz_shader_module,
		),
	)

	build_mip0_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_hiz.hiz_shader_module,
		pName  = "hiz_build_mip0",
	}
	downsample_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_hiz.hiz_shader_module,
		pName  = "hiz_downsample",
	}

	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = build_mip0_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_hiz.build_mip0_pipeline,
		),
	)
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = downsample_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_hiz.downsample_pipeline,
		),
	)

	telemetry_name_object(cast(u64)cast(uintptr)voxel_hiz.build_mip0_pipeline, .PIPELINE, "pipeline_hiz_build_mip0")
	telemetry_name_object(cast(u64)cast(uintptr)voxel_hiz.downsample_pipeline, .PIPELINE, "pipeline_hiz_downsample")
}

@(private="file")
hiz_pyramid_create :: proc(width, height: u32) {
	pyramid_width := max(u32(1), (width + 1) / 2)
	pyramid_height := max(u32(1), (height + 1) / 2)
	mip_levels := min(u32(HIZ_MAX_MIP_LEVELS), texture_mip_chain_level_count(pyramid_width, pyramid_height, 0, true))

	image_create_info := vk.ImageCreateInfo {
		sType         = .IMAGE_CREATE_INFO,
		imageType     = .D2,
		format        = .R32_SFLOAT,
		extent        = {width = pyramid_width, height = pyramid_height, depth = 1},
		mipLevels     = mip_levels,
		arrayLayers   = 1,
		samples       = {._1},
		tiling        = .OPTIMAL,
		usage         = {.SAMPLED, .STORAGE},
		initialLayout = .UNDEFINED,
	}
	allocation_create_info := vma.AllocationCreateInfo {
		usage = .AUTO,
	}
	allocation_info: vma.AllocationInfo
	vk_check(
		vma.CreateImage(
			app.vmaAllocator,
			image_create_info,
			allocation_create_info,
			&voxel_hiz.pyramid_image,
			&voxel_hiz.pyramid_allocation,
			&allocation_info,
		),
	)
	tracing_vram_alloc(rawptr(voxel_hiz.pyramid_allocation), c.size_t(allocation_info.size))

	vk_check(
		vk.CreateImageView(
			app.vkDevice,
			&vk.ImageViewCreateInfo {
				sType            = .IMAGE_VIEW_CREATE_INFO,
				image            = voxel_hiz.pyramid_image,
				viewType         = .D2,
				format           = .R32_SFLOAT,
				subresourceRange = {aspectMask = {.COLOR}, baseMipLevel = 0, levelCount = mip_levels, layerCount = 1},
			},
			nil,
			&voxel_hiz.pyramid_view,
		),
	)

	for mip_index in 0 ..< mip_levels {
		vk_check(
			vk.CreateImageView(
				app.vkDevice,
				&vk.ImageViewCreateInfo {
					sType            = .IMAGE_VIEW_CREATE_INFO,
					image            = voxel_hiz.pyramid_image,
					viewType         = .D2,
					format           = .R32_SFLOAT,
					subresourceRange = {aspectMask = {.COLOR}, baseMipLevel = mip_index, levelCount = 1, layerCount = 1},
				},
				nil,
				&voxel_hiz.pyramid_mip_views[mip_index],
			),
		)
	}

	voxel_hiz.pyramid_width = pyramid_width
	voxel_hiz.pyramid_height = pyramid_height
	voxel_hiz.pyramid_mip_levels = mip_levels
	voxel_hiz.pyramid_layout_ready = false
}

@(private="file")
hiz_pyramid_destroy :: proc() {
	if voxel_hiz.pyramid_image == 0 do return
	tracing_vram_free(rawptr(voxel_hiz.pyramid_allocation))
	for mip_index in 0 ..< voxel_hiz.pyramid_mip_levels {
		if voxel_hiz.pyramid_mip_views[mip_index] != 0 {
			vk.DestroyImageView(app.vkDevice, voxel_hiz.pyramid_mip_views[mip_index], nil)
			voxel_hiz.pyramid_mip_views[mip_index] = 0
		}
	}
	if voxel_hiz.pyramid_view != 0 {
		vk.DestroyImageView(app.vkDevice, voxel_hiz.pyramid_view, nil)
		voxel_hiz.pyramid_view = 0
	}
	vma.DestroyImage(app.vmaAllocator, voxel_hiz.pyramid_image, voxel_hiz.pyramid_allocation)
	voxel_hiz.pyramid_image = 0
	voxel_hiz.pyramid_allocation = nil
	voxel_hiz.pyramid_width = 0
	voxel_hiz.pyramid_height = 0
	voxel_hiz.pyramid_mip_levels = 0
}

@(private="file")
hiz_descriptor_set_write_all :: proc() {
	depth_image_info := vk.DescriptorImageInfo {
		sampler     = voxel_hiz.point_sampler,
		imageView   = app.depthBuffer.vkImageView,
		imageLayout = .SHADER_READ_ONLY_OPTIMAL,
	}
	pyramid_image_info := vk.DescriptorImageInfo {
		sampler     = voxel_hiz.minmax_sampler,
		imageView   = voxel_hiz.pyramid_view,
		imageLayout = .SHADER_READ_ONLY_OPTIMAL,
	}
	mip_image_infos: [HIZ_MAX_MIP_LEVELS]vk.DescriptorImageInfo
	for mip_index in 0 ..< HIZ_MAX_MIP_LEVELS {
		mip_view := voxel_hiz.pyramid_mip_views[mip_index] if u32(mip_index) < voxel_hiz.pyramid_mip_levels else voxel_hiz.pyramid_mip_views[0]
		mip_image_infos[mip_index] = {
			imageView   = mip_view,
			imageLayout = .GENERAL,
		}
	}
	globals_buffer_info := vk.DescriptorBufferInfo {
		buffer = voxel_hiz.globals_ubo.handle,
		offset = 0,
		range  = voxel_hiz.globals_alignment,
	}
	rejected_buffers := [6]vk.Buffer {
		voxel_hiz.rejected_full_chunks.handle,
		voxel_hiz.rejected_full_bricks.handle,
		voxel_hiz.rejected_coarse_chunks.handle,
		voxel_hiz.rejected_coarse_regions.handle,
		voxel_hiz.rejected_heavy_chunks.handle,
		voxel_hiz.rejected_heavy_items.handle,
	}
	rejected_buffer_infos: [6]vk.DescriptorBufferInfo
	for buffer_handle, index in rejected_buffers {
		rejected_buffer_infos[index] = {
			buffer = buffer_handle,
			offset = 0,
			range  = vk.DeviceSize(vk.WHOLE_SIZE),
		}
	}

	descriptor_writes: [HIZ_DESCRIPTOR_SET_BINDING_COUNT]vk.WriteDescriptorSet
	descriptor_writes[HIZ_DESCRIPTOR_BINDING_DEPTH_SAMPLED] = {
		sType           = .WRITE_DESCRIPTOR_SET,
		dstSet          = voxel_hiz.descriptor_set,
		dstBinding      = HIZ_DESCRIPTOR_BINDING_DEPTH_SAMPLED,
		dstArrayElement = 0,
		descriptorType  = .COMBINED_IMAGE_SAMPLER,
		descriptorCount = 1,
		pImageInfo      = &depth_image_info,
	}
	descriptor_writes[HIZ_DESCRIPTOR_BINDING_PYRAMID_SAMPLED] = {
		sType           = .WRITE_DESCRIPTOR_SET,
		dstSet          = voxel_hiz.descriptor_set,
		dstBinding      = HIZ_DESCRIPTOR_BINDING_PYRAMID_SAMPLED,
		dstArrayElement = 0,
		descriptorType  = .COMBINED_IMAGE_SAMPLER,
		descriptorCount = 1,
		pImageInfo      = &pyramid_image_info,
	}
	descriptor_writes[HIZ_DESCRIPTOR_BINDING_MIPS] = {
		sType           = .WRITE_DESCRIPTOR_SET,
		dstSet          = voxel_hiz.descriptor_set,
		dstBinding      = HIZ_DESCRIPTOR_BINDING_MIPS,
		dstArrayElement = 0,
		descriptorType  = .STORAGE_IMAGE,
		descriptorCount = HIZ_MAX_MIP_LEVELS,
		pImageInfo      = &mip_image_infos[0],
	}
	descriptor_writes[HIZ_DESCRIPTOR_BINDING_GLOBALS] = {
		sType           = .WRITE_DESCRIPTOR_SET,
		dstSet          = voxel_hiz.descriptor_set,
		dstBinding      = HIZ_DESCRIPTOR_BINDING_GLOBALS,
		dstArrayElement = 0,
		descriptorType  = .UNIFORM_BUFFER_DYNAMIC,
		descriptorCount = 1,
		pBufferInfo     = &globals_buffer_info,
	}
	for index in 0 ..< 6 {
		descriptor_writes[HIZ_DESCRIPTOR_BINDING_REJECTED_START + index] = {
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_hiz.descriptor_set,
			dstBinding      = u32(HIZ_DESCRIPTOR_BINDING_REJECTED_START + index),
			dstArrayElement = 0,
			descriptorType  = .STORAGE_BUFFER,
			descriptorCount = 1,
			pBufferInfo     = &rejected_buffer_infos[index],
		}
	}

	vk.UpdateDescriptorSets(app.vkDevice, u32(len(descriptor_writes)), raw_data(&descriptor_writes), 0, nil)
}

@(private="file")
hiz_descriptor_set_write_images :: proc() {
	depth_image_info := vk.DescriptorImageInfo {
		sampler     = voxel_hiz.point_sampler,
		imageView   = app.depthBuffer.vkImageView,
		imageLayout = .SHADER_READ_ONLY_OPTIMAL,
	}
	pyramid_image_info := vk.DescriptorImageInfo {
		sampler     = voxel_hiz.minmax_sampler,
		imageView   = voxel_hiz.pyramid_view,
		imageLayout = .SHADER_READ_ONLY_OPTIMAL,
	}
	mip_image_infos: [HIZ_MAX_MIP_LEVELS]vk.DescriptorImageInfo
	for mip_index in 0 ..< HIZ_MAX_MIP_LEVELS {
		mip_view := voxel_hiz.pyramid_mip_views[mip_index] if u32(mip_index) < voxel_hiz.pyramid_mip_levels else voxel_hiz.pyramid_mip_views[0]
		mip_image_infos[mip_index] = {
			imageView   = mip_view,
			imageLayout = .GENERAL,
		}
	}

	descriptor_writes := [3]vk.WriteDescriptorSet {
		{
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_hiz.descriptor_set,
			dstBinding      = HIZ_DESCRIPTOR_BINDING_DEPTH_SAMPLED,
			dstArrayElement = 0,
			descriptorType  = .COMBINED_IMAGE_SAMPLER,
			descriptorCount = 1,
			pImageInfo      = &depth_image_info,
		},
		{
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_hiz.descriptor_set,
			dstBinding      = HIZ_DESCRIPTOR_BINDING_PYRAMID_SAMPLED,
			dstArrayElement = 0,
			descriptorType  = .COMBINED_IMAGE_SAMPLER,
			descriptorCount = 1,
			pImageInfo      = &pyramid_image_info,
		},
		{
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_hiz.descriptor_set,
			dstBinding      = HIZ_DESCRIPTOR_BINDING_MIPS,
			dstArrayElement = 0,
			descriptorType  = .STORAGE_IMAGE,
			descriptorCount = HIZ_MAX_MIP_LEVELS,
			pImageInfo      = &mip_image_infos[0],
		},
	}

	vk.UpdateDescriptorSets(app.vkDevice, u32(len(descriptor_writes)), raw_data(&descriptor_writes), 0, nil)
}
