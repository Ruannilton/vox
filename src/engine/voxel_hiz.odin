package engine

import "core:c"
import "core:log"
import vma "shared:vma"
import vk "vendor:vulkan"
import fg "../framegraph"

HIZ_MAX_MIP_LEVELS :: 16
HIZ_REJECTED_STATE_WORDS :: 8
HIZ_FLAG_VALID :: u32(1)
HIZ_FLAG_USE_MINMAX_SAMPLER :: u32(2)
HIZ_REJECTED_INDIRECT_X_WORD :: 2
HIZ_P2_INDIRECT_X_WORD :: 5

HiZPushConstants :: struct {
	source_width:       u32,
	source_height:      u32,
	destination_width:  u32,
	destination_height: u32,
}

#assert(size_of(HiZPushConstants) == 16)

HiZGlobals :: struct {
	prev_view_projection:             matrix[4, 4]f32,
	hiz_dims:                         [4]u32,
	full_dims:                        [4]u32,
	rejected_full_chunks_address:     u64,
	rejected_full_bricks_address:     u64,
	rejected_coarse_chunks_address:   u64,
	rejected_coarse_regions_address:  u64,
	rejected_heavy_chunks_address:    u64,
	rejected_heavy_items_address:     u64,
	padding_0:                        u64,
	padding_1:                        u64,
}

#assert(size_of(HiZGlobals) == 160)
#assert(offset_of(HiZGlobals, hiz_dims) == 64)
#assert(offset_of(HiZGlobals, full_dims) == 80)
#assert(offset_of(HiZGlobals, rejected_full_chunks_address) == 96)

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
	hiz_shader_module:        vk.ShaderModule,
	build_mip0_pipeline:      vk.Pipeline,
	downsample_pipeline:      vk.Pipeline,
	previous_view_projection: matrix[4, 4]f32,
	previous_camera_position: [3]f32,
	hiz_valid:                bool,
	pyramid_layout_ready:     bool,
	pyramid_current_layout:   vk.ImageLayout,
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

	hiz_pyramid_create(app.presentation.width, app.presentation.height)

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
	hiz_pyramid_destroy()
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
	voxel_hiz.hiz_valid = false
}

voxel_hiz_invalidate :: proc() {
	voxel_hiz.hiz_valid = false
}

voxel_hiz_update_globals :: proc(frame_index: u32, hiz_active: bool, rejected_addresses: [6]vk.DeviceAddress) {
	if !voxel_hiz.initialized do return
	flags: u32 = 0
	if hiz_active && voxel_hiz.hiz_valid {
		flags |= HIZ_FLAG_VALID
	}
	if app.device_sampler_filter_minmax_supported {
		flags |= HIZ_FLAG_USE_MINMAX_SAMPLER
	}
	globals := HiZGlobals {
		prev_view_projection            = voxel_hiz.previous_view_projection,
		hiz_dims                        = {voxel_hiz.pyramid_width, voxel_hiz.pyramid_height, voxel_hiz.pyramid_mip_levels, flags},
		full_dims                       = {app.presentation.width, app.presentation.height, 0, 0},
		rejected_full_chunks_address    = u64(rejected_addresses[0]),
		rejected_full_bricks_address    = u64(rejected_addresses[1]),
		rejected_coarse_chunks_address  = u64(rejected_addresses[2]),
		rejected_coarse_regions_address = u64(rejected_addresses[3]),
		rejected_heavy_chunks_address   = u64(rejected_addresses[4]),
		rejected_heavy_items_address    = u64(rejected_addresses[5]),
	}
	slot_index := int(frame_index % config.frames_in_flight)
	slot := voxel_hiz.globals_ubo_mapped[slot_index * int(voxel_hiz.globals_alignment):]
	(cast(^HiZGlobals)&slot[0])^ = globals
}

voxel_hiz_record_mip_chain :: proc(cmd: vk.CommandBuffer, depth_view: vk.ImageView) {
	if !voxel_hiz.initialized || voxel_hiz.pyramid_mip_levels == 0 do return

	resolved_depth_view := depth_view if depth_view != 0 else voxel_hiz.pyramid_view
	depth_image_info := vk.DescriptorImageInfo {
		sampler     = voxel_hiz.point_sampler,
		imageView   = resolved_depth_view,
		imageLayout = .SHADER_READ_ONLY_OPTIMAL,
	}
	mip0_image_info := vk.DescriptorImageInfo {
		imageView   = voxel_hiz.pyramid_mip_views[0],
		imageLayout = .GENERAL,
	}
	mip0_writes := [2]vk.WriteDescriptorSet {
		{
			sType           = .WRITE_DESCRIPTOR_SET,
			dstBinding      = 0,
			descriptorType  = .COMBINED_IMAGE_SAMPLER,
			descriptorCount = 1,
			pImageInfo      = &depth_image_info,
		},
		{
			sType           = .WRITE_DESCRIPTOR_SET,
			dstBinding      = 2,
			descriptorType  = .STORAGE_IMAGE,
			descriptorCount = 1,
			pImageInfo      = &mip0_image_info,
		},
	}
	fg.frame_graph_push_descriptors(cmd, .COMPUTE, app.hizPipelineLayout, 0, mip0_writes[:])

	mip0_push := HiZPushConstants {
		source_width       = app.presentation.width,
		source_height      = app.presentation.height,
		destination_width  = voxel_hiz.pyramid_width,
		destination_height = voxel_hiz.pyramid_height,
	}
	vk.CmdPushConstants(cmd, app.hizPipelineLayout, {.COMPUTE}, 0, size_of(HiZPushConstants), &mip0_push)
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
		source_mip_info := vk.DescriptorImageInfo {
			imageView   = voxel_hiz.pyramid_mip_views[destination_mip - 1],
			imageLayout = .GENERAL,
		}
		destination_mip_info := vk.DescriptorImageInfo {
			imageView   = voxel_hiz.pyramid_mip_views[destination_mip],
			imageLayout = .GENERAL,
		}
		downsample_writes := [2]vk.WriteDescriptorSet {
			{
				sType           = .WRITE_DESCRIPTOR_SET,
				dstBinding      = 1,
				descriptorType  = .STORAGE_IMAGE,
				descriptorCount = 1,
				pImageInfo      = &source_mip_info,
			},
			{
				sType           = .WRITE_DESCRIPTOR_SET,
				dstBinding      = 2,
				descriptorType  = .STORAGE_IMAGE,
				descriptorCount = 1,
				pImageInfo      = &destination_mip_info,
			},
		}
		fg.frame_graph_push_descriptors(cmd, .COMPUTE, app.hizPipelineLayout, 0, downsample_writes[:])

		downsample_push := HiZPushConstants {
			source_width       = source_width,
			source_height      = source_height,
			destination_width  = destination_width,
			destination_height = destination_height,
		}
		vk.CmdPushConstants(cmd, app.hizPipelineLayout, {.COMPUTE}, 0, size_of(HiZPushConstants), &downsample_push)
		vk.CmdBindPipeline(cmd, .COMPUTE, voxel_hiz.downsample_pipeline)
		vk.CmdDispatch(cmd, (destination_width + 7) / 8, (destination_height + 7) / 8, 1)

		source_width = destination_width
		source_height = destination_height
	}
	voxel_hiz.pyramid_layout_ready = true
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
				layout = app.hizPipelineLayout,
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
				layout = app.hizPipelineLayout,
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
	voxel_hiz.pyramid_current_layout = .UNDEFINED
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
