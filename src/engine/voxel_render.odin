package engine

import "core:log"
import vk "vendor:vulkan"

PUSH_CONSTANT_STAGES_GRAPHICS :: vk.ShaderStageFlags{.MESH_EXT, .FRAGMENT}

voxel_render_pipeline_create :: proc() {
	stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.MESH_EXT}, module = voxel_gpu.render_shader_module, pName = "build_brick_mesh"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = voxel_gpu.render_shader_module, pName = "shade_voxel"},
	}
	prepass_stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.MESH_EXT}, module = voxel_gpu.render_shader_module, pName = "build_brick_mesh"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = voxel_gpu.render_shader_module, pName = "depth_prepass"},
	}
	phase_two_value: u32 = 1
	phase_two_map := vk.SpecializationMapEntry {
		constantID = 0,
		offset     = 0,
		size       = size_of(u32),
	}
	phase_two_specialization := vk.SpecializationInfo {
		mapEntryCount = 1,
		pMapEntries   = &phase_two_map,
		dataSize      = size_of(u32),
		pData         = &phase_two_value,
	}
	prepass_p2_stages := prepass_stages
	prepass_p2_stages[0].pSpecializationInfo = &phase_two_specialization

	gbuffer_formats := [3]vk.Format{RT_GBUFFER0_FORMAT, RT_GBUFFER1_FORMAT, RT_GBUFFER2_FORMAT}
	rendering_info := vk.PipelineRenderingCreateInfo {
		sType                   = .PIPELINE_RENDERING_CREATE_INFO,
		colorAttachmentCount    = 3,
		pColorAttachmentFormats = &gbuffer_formats[0],
		depthAttachmentFormat   = app.depthBuffer.format,
	}
	prepass_rendering_info := vk.PipelineRenderingCreateInfo {
		sType                 = .PIPELINE_RENDERING_CREATE_INFO,
		colorAttachmentCount  = 0,
		pColorAttachmentFormats = nil,
		depthAttachmentFormat = app.depthBuffer.format,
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

	prepass_depth_stencil := vk.PipelineDepthStencilStateCreateInfo {
		sType            = .PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO,
		depthTestEnable  = true,
		depthWriteEnable = true,
		depthCompareOp   = .LESS,
	}
	depth_stencil := vk.PipelineDepthStencilStateCreateInfo {
		sType            = .PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO,
		depthTestEnable  = true,
		depthWriteEnable = false,
		depthCompareOp   = .LESS_OR_EQUAL,
	}
	blend_attachments := [3]vk.PipelineColorBlendAttachmentState {
		{colorWriteMask = {.R, .G, .B, .A}},
		{colorWriteMask = {.R, .G, .B, .A}},
		{colorWriteMask = {.R, .G, .B, .A}},
	}
	color_blend := vk.PipelineColorBlendStateCreateInfo {
		sType           = .PIPELINE_COLOR_BLEND_STATE_CREATE_INFO,
		attachmentCount = len(blend_attachments),
		pAttachments    = &blend_attachments[0],
	}

	vk_check(
		vk.CreateGraphicsPipelines(
			app.vkDevice,
			{},
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType               = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext               = &prepass_rendering_info,
				stageCount          = len(prepass_stages),
				pStages             = &prepass_stages[0],
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pDepthStencilState  = &prepass_depth_stencil,
				pColorBlendState    = nil,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_gpu.mesh_prepass_pipeline,
		),
	)
	vk_check(
		vk.CreateGraphicsPipelines(
			app.vkDevice,
			{},
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType               = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext               = &prepass_rendering_info,
				stageCount          = len(prepass_p2_stages),
				pStages             = &prepass_p2_stages[0],
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pDepthStencilState  = &prepass_depth_stencil,
				pColorBlendState    = nil,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_gpu.mesh_prepass_p2_pipeline,
		),
	)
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
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pDepthStencilState  = &depth_stencil,
				pColorBlendState    = &color_blend,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_gpu.mesh_pipeline,
		),
	)

	heavy_stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.MESH_EXT}, module = voxel_gpu.heavy_shader_module, pName = "build_heavy_meshlet"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = voxel_gpu.render_shader_module, pName = "shade_voxel"},
	}
	heavy_prepass_stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.MESH_EXT}, module = voxel_gpu.heavy_shader_module, pName = "build_heavy_meshlet"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = voxel_gpu.render_shader_module, pName = "depth_prepass"},
	}
	heavy_prepass_p2_stages := heavy_prepass_stages
	heavy_prepass_p2_stages[0].pSpecializationInfo = &phase_two_specialization

	vk_check(
		vk.CreateGraphicsPipelines(
			app.vkDevice,
			{},
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType               = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext               = &prepass_rendering_info,
				stageCount          = len(heavy_prepass_stages),
				pStages             = &heavy_prepass_stages[0],
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pDepthStencilState  = &prepass_depth_stencil,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_gpu.heavy_mesh_prepass_pipeline,
		),
	)
	vk_check(
		vk.CreateGraphicsPipelines(
			app.vkDevice,
			{},
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType               = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext               = &prepass_rendering_info,
				stageCount          = len(heavy_prepass_p2_stages),
				pStages             = &heavy_prepass_p2_stages[0],
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pDepthStencilState  = &prepass_depth_stencil,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_gpu.heavy_mesh_prepass_p2_pipeline,
		),
	)

	vk_check(
		vk.CreateGraphicsPipelines(
			app.vkDevice,
			{},
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType               = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext               = &rendering_info,
				stageCount          = len(heavy_stages),
				pStages             = &heavy_stages[0],
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pDepthStencilState  = &depth_stencil,
				pColorBlendState    = &color_blend,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_gpu.heavy_mesh_pipeline,
		),
	)
	log.info("Pipelines mesh criadas (depth pre-pass + pass principal)")

	coarse_stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.MESH_EXT}, module = voxel_gpu.lod_shader_module, pName = "build_coarse_region_mesh"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = voxel_gpu.render_shader_module, pName = "shade_voxel"},
	}
	coarse_prepass_stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.MESH_EXT}, module = voxel_gpu.lod_shader_module, pName = "build_coarse_region_mesh"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = voxel_gpu.render_shader_module, pName = "depth_prepass"},
	}
	coarse_prepass_p2_stages := coarse_prepass_stages
	coarse_prepass_p2_stages[0].pSpecializationInfo = &phase_two_specialization
	vk_check(
		vk.CreateGraphicsPipelines(
			app.vkDevice,
			{},
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType               = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext               = &prepass_rendering_info,
				stageCount          = len(coarse_prepass_stages),
				pStages             = &coarse_prepass_stages[0],
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pDepthStencilState  = &prepass_depth_stencil,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_gpu.coarse_mesh_prepass_pipeline,
		),
	)
	vk_check(
		vk.CreateGraphicsPipelines(
			app.vkDevice,
			{},
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType               = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext               = &prepass_rendering_info,
				stageCount          = len(coarse_prepass_p2_stages),
				pStages             = &coarse_prepass_p2_stages[0],
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pDepthStencilState  = &prepass_depth_stencil,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_gpu.coarse_mesh_prepass_p2_pipeline,
		),
	)
	vk_check(
		vk.CreateGraphicsPipelines(
			app.vkDevice,
			{},
			1,
			&vk.GraphicsPipelineCreateInfo {
				sType               = .GRAPHICS_PIPELINE_CREATE_INFO,
				pNext               = &rendering_info,
				stageCount          = len(coarse_stages),
				pStages             = &coarse_stages[0],
				pViewportState      = &viewport_state,
				pRasterizationState = &rasterization,
				pMultisampleState   = &multisample,
				pDepthStencilState  = &depth_stencil,
				pColorBlendState    = &color_blend,
				pDynamicState       = &dynamic_state,
				layout              = app.graphicsPipelineLayout,
			},
			nil,
			&voxel_gpu.coarse_mesh_pipeline,
		),
	)
	log.info("Pipelines coarse criadas (VS-27: depth pre-pass + G-buffer)")
}

voxel_render_prepare :: proc(
	cmd: vk.CommandBuffer,
	camera_position: [3]f32,
	visible_count: u32,
	coarse_visible_count: u32,
	frame_index: u32,
	edit_job_count: u32,
	light_job_count: u32,
) {
	vp: matrix[4, 4]f32 = camera_get_view_projection(active_ve.view_camera)
	if !config.occlusion_hiz {
		voxel_hiz.hiz_valid = false
	} else if voxel_hiz.hiz_valid {
		camera_delta := camera_position - voxel_hiz.previous_camera_position
		camera_delta_squared := camera_delta.x * camera_delta.x + camera_delta.y * camera_delta.y + camera_delta.z * camera_delta.z
		if camera_delta_squared > RT_CAMERA_CUT_DISTANCE_SQUARED {
			voxel_hiz.hiz_valid = false
		}
	}
	hiz_active := config.occlusion_hiz && voxel_hiz.hiz_valid
	voxel_hiz_update_globals(frame_index, hiz_active)
	if TracingIsConnected() {
		PlotInt("hiz_valid", i64(1 if hiz_active else 0))
	}
	if visible_count == 0 && coarse_visible_count == 0 && edit_job_count == 0 && light_job_count == 0 do return

	if voxel_gpu.heavy_queue_readback_mapped != nil {
		readback_base := int(frame_index) * WORK_QUEUE_STATE_WORDS
		heavy_append_count := voxel_gpu.heavy_queue_readback_mapped[readback_base + WORK_QUEUE_APPEND_COUNT_WORD]
		heavy_overflow := voxel_gpu.heavy_queue_readback_mapped[readback_base + WORK_QUEUE_OVERFLOW_WORD]
		voxel_gpu.heavy_queue_overflowed = heavy_overflow != 0
		if voxel_gpu.heavy_queue_overflowed && !voxel_gpu.heavy_queue_overflow_logged {
			log.warnf(
				"Overflow na fila heavy: {} itens solicitados (capacidade {})",
				heavy_append_count,
				HEAVY_QUEUE_CAPACITY,
			)
			voxel_gpu.heavy_queue_overflow_logged = true
		} else if !voxel_gpu.heavy_queue_overflowed {
			voxel_gpu.heavy_queue_overflow_logged = false
		}
		if TracingIsConnected() {
			PlotInt("heavy_queue_items", i64(heavy_append_count))
			PlotInt("heavy_queue_overflow", i64(heavy_overflow))
		}
	}

	tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_GRAPHICS)

	push_constants := VoxelPushConstants {
		view_projection_matrix = vp,
		camera_position        = camera_position,
		visible_chunk_offset   = frame_index * config.visible_capacity,
		edit_job_offset        = frame_index * MAX_EDIT_JOBS_PER_FLUSH,
		visible_chunk_capacity = config.visible_capacity,
	}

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
	vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &push_constants)

	if !voxel_hiz.pyramid_layout_ready && voxel_hiz.pyramid_image != 0 {
		pyramid_init_barrier := vk.ImageMemoryBarrier2 {
			sType            = .IMAGE_MEMORY_BARRIER_2,
			image            = voxel_hiz.pyramid_image,
			subresourceRange = {aspectMask = {.COLOR}, baseMipLevel = 0, levelCount = voxel_hiz.pyramid_mip_levels, layerCount = 1},
			oldLayout        = .UNDEFINED,
			newLayout        = .SHADER_READ_ONLY_OPTIMAL,
			srcStageMask     = {.TOP_OF_PIPE},
			srcAccessMask    = {},
			dstStageMask     = {.COMPUTE_SHADER},
			dstAccessMask    = {.SHADER_READ},
		}
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType                   = .DEPENDENCY_INFO,
				imageMemoryBarrierCount = 1,
				pImageMemoryBarriers    = &pyramid_init_barrier,
			},
		)
		voxel_hiz.pyramid_layout_ready = true
	}

	rejected_buffers := [6]vk.Buffer {
		voxel_hiz.rejected_full_chunks.handle,
		voxel_hiz.rejected_full_bricks.handle,
		voxel_hiz.rejected_coarse_chunks.handle,
		voxel_hiz.rejected_coarse_regions.handle,
		voxel_hiz.rejected_heavy_chunks.handle,
		voxel_hiz.rejected_heavy_items.handle,
	}
	rejected_offsets := voxel_hiz_rejected_slot_offsets(frame_index)
	rejected_fill_bytes := vk.DeviceSize(HIZ_REJECTED_STATE_WORDS * 4)
	rejected_fill_barriers: [6]vk.BufferMemoryBarrier2
	for index in 0 ..< 6 {
		vk.CmdFillBuffer(cmd, rejected_buffers[index], rejected_offsets[index], rejected_fill_bytes, 0)
		rejected_fill_barriers[index] = {
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.CLEAR},
			srcAccessMask = {.TRANSFER_WRITE},
			dstStageMask  = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
			buffer        = rejected_buffers[index],
			offset        = rejected_offsets[index],
			size          = rejected_fill_bytes,
		}
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = len(rejected_fill_barriers),
			pBufferMemoryBarriers    = &rejected_fill_barriers[0],
		},
	)

	if edit_job_count > 0 {
		tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_GRAPHICS)

		gfx_pool := telemetry.gfx_pools[frame_index]
		telemetry_timestamp_begin(cmd, gfx_pool, 2)
		telemetry_begin_label(cmd, "apply_voxel_edits")
		ZoneN("apply_edits_record")
		apply_edits_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "apply_edits")
		vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.edit_pipeline)
		vk.CmdDispatch(cmd, edit_job_count, 1, 1)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, apply_edits_query)
		telemetry_end_label(cmd)
		telemetry_timestamp_end(cmd, gfx_pool, 3)
	}

	if light_job_count > 0 {

		ZoneN("light.relight_record")
		tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_GRAPHICS)
		vk.CmdPushConstants(
			cmd,
			app.computePipelineLayout,
			{.COMPUTE},
			0,
			PUSH_CONSTANTS_SIZE,
			&VoxelPushConstants {
				batch_job_offset       = u32(int(frame_index % config.frames_in_flight) * MAX_LIGHT_JOBS_PER_FLUSH),
				visible_chunk_capacity = config.visible_capacity,
			},
		)
		telemetry_begin_label(cmd, "light_relight")
		relight_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "light_relight")
		light_seed_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "light_seed")
		vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.light_seed_pipeline)
		vk.CmdDispatch(cmd, 4, 4, 4 * light_job_count)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, light_seed_query)
		light_barrier := vk.MemoryBarrier2 {
			sType         = .MEMORY_BARRIER_2,
			srcStageMask  = {.COMPUTE_SHADER},
			srcAccessMask = {.SHADER_WRITE},
			dstStageMask  = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
		}
		vk.CmdPipelineBarrier2(cmd, &vk.DependencyInfo{sType = .DEPENDENCY_INFO, memoryBarrierCount = 1, pMemoryBarriers = &light_barrier})
		light_propagate_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "light_propagate")
		for pass in 0 ..< LIGHT_PROPAGATION_PASSES {
			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.light_propagate_pipeline)
			vk.CmdDispatch(cmd, 4, 4, 4 * light_job_count)
			if pass < LIGHT_PROPAGATION_PASSES - 1 {
				vk.CmdPipelineBarrier2(cmd, &vk.DependencyInfo{sType = .DEPENDENCY_INFO, memoryBarrierCount = 1, pMemoryBarriers = &light_barrier})
			}
		}
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, light_propagate_query)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, relight_query)
		telemetry_end_label(cmd)

		vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &push_constants)
	}

	if edit_job_count > 0 || light_job_count > 0 {

		tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_GRAPHICS)
		edit_barrier := vk.MemoryBarrier2 {
			sType         = .MEMORY_BARRIER_2,
			srcStageMask  = {.COMPUTE_SHADER},
			srcAccessMask = {.SHADER_WRITE},
			dstStageMask  = {.COMPUTE_SHADER, .FRAGMENT_SHADER},
			dstAccessMask = {.SHADER_READ},
		}
		ZoneN("barriers_record")
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType               = .DEPENDENCY_INFO,
				memoryBarrierCount  = 1,
				pMemoryBarriers     = &edit_barrier,
			},
		)
	}

	if coarse_visible_count > 0 {
		coarse_visible_offset := frame_index * config.coarse_visible_capacity
		coarse_queue_base := frame_index * config.coarse_work_queue_slot_words
		coarse_push_constants := VoxelPushConstants {
			view_projection_matrix = vp,
			camera_position        = camera_position,
			batch_job_offset       = coarse_visible_offset,
			edit_job_offset        = coarse_queue_base,
			visible_chunk_capacity = config.coarse_visible_capacity,
		}
		vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &coarse_push_constants)

		coarse_state_offset := vk.DeviceSize(u64(coarse_queue_base) * size_of(u32))
		vk.CmdFillBuffer(cmd, voxel_gpu.coarse_work_queue.handle, coarse_state_offset, COARSE_WORK_QUEUE_STATE_WORDS * 4, 0)

		ZoneN("lod_barriers_record")
		coarse_fill_barrier := vk.BufferMemoryBarrier2 {
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.CLEAR},
			srcAccessMask = {.TRANSFER_WRITE},
			dstStageMask  = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
			buffer        = voxel_gpu.coarse_work_queue.handle,
			offset        = coarse_state_offset,
			size          = COARSE_WORK_QUEUE_STATE_WORDS * 4,
		}
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType                    = .DEPENDENCY_INFO,
				bufferMemoryBarrierCount = 1,
				pBufferMemoryBarriers    = &coarse_fill_barrier,
			},
		)

		telemetry_begin_label(cmd, "build_coarse_work_queue")
		ZoneN("lod_builder_record")
		coarse_builder_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "lod_build_work_queue")
		vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.coarse_build_queue_pipeline)
		vk.CmdDispatch(cmd, coarse_visible_count, 1, 1)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, coarse_builder_query)
		telemetry_end_label(cmd)

		coarse_builder_barrier := vk.BufferMemoryBarrier2 {
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.COMPUTE_SHADER},
			srcAccessMask = {.SHADER_WRITE},
			dstStageMask  = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ},
			buffer        = voxel_gpu.coarse_work_queue.handle,
			offset        = coarse_state_offset,
			size          = vk.DeviceSize(u64(config.coarse_work_queue_slot_words) * size_of(u32)),
		}
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType                    = .DEPENDENCY_INFO,
				bufferMemoryBarrierCount = 1,
				pBufferMemoryBarriers    = &coarse_builder_barrier,
			},
		)

		telemetry_begin_label(cmd, "finalize_coarse_work_queue")
		ZoneN("lod_finalize_record")
		coarse_finalize_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "lod_finalize_work_queue")
		vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.coarse_finalize_queue_pipeline)
		vk.CmdDispatch(cmd, 1, 1, 1)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, coarse_finalize_query)
		telemetry_end_label(cmd)

		coarse_draw_barrier := vk.BufferMemoryBarrier2 {
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.COMPUTE_SHADER},
			srcAccessMask = {.SHADER_WRITE},
			dstStageMask  = {.DRAW_INDIRECT, .MESH_SHADER_EXT},
			dstAccessMask = {.INDIRECT_COMMAND_READ, .SHADER_READ},
			buffer        = voxel_gpu.coarse_work_queue.handle,
			offset        = coarse_state_offset,
			size          = vk.DeviceSize(u64(config.coarse_work_queue_slot_words) * size_of(u32)),
		}
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType                    = .DEPENDENCY_INFO,
				bufferMemoryBarrierCount = 1,
				pBufferMemoryBarriers    = &coarse_draw_barrier,
			},
		)

		vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &push_constants)
	}

	if visible_count == 0 do return

	if edit_job_count == 0 && light_job_count == 0 {
		tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_GRAPHICS)
	}

	state_offset := vk.DeviceSize(frame_index * config.work_queue_slot_words * size_of(u32))
	vk.CmdFillBuffer(cmd, voxel_gpu.work_queue.handle, state_offset, WORK_QUEUE_STATE_WORDS * 4, 0)

	ZoneN("barriers_record")
	fill_barrier := vk.BufferMemoryBarrier2 {
		sType         = .BUFFER_MEMORY_BARRIER_2,
		srcStageMask  = {.CLEAR},
		srcAccessMask = {.TRANSFER_WRITE},
		dstStageMask  = {.COMPUTE_SHADER},
		dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
		buffer        = voxel_gpu.work_queue.handle,
		offset        = state_offset,
		size          = WORK_QUEUE_STATE_WORDS * 4,
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = 1,
			pBufferMemoryBarriers    = &fill_barrier,
		},
	)

	telemetry_timestamp_begin(cmd, telemetry.gfx_pools[frame_index], 4)
	telemetry_begin_label(cmd, "build_work_queue")
	ZoneN("builder_record")
	builder_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "build_work_queue")
	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.build_work_queue_pipeline)
	vk.CmdDispatch(cmd, visible_count, 1, 1)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, builder_query)
	telemetry_end_label(cmd)
	telemetry_timestamp_end(cmd, telemetry.gfx_pools[frame_index], 5)

	builder_barrier := vk.BufferMemoryBarrier2 {
		sType         = .BUFFER_MEMORY_BARRIER_2,
		srcStageMask  = {.COMPUTE_SHADER},
		srcAccessMask = {.SHADER_WRITE},
		dstStageMask  = {.COMPUTE_SHADER},
		dstAccessMask = {.SHADER_READ},
		buffer        = voxel_gpu.work_queue.handle,
		offset        = state_offset,
		size          = vk.DeviceSize(config.work_queue_slot_words * size_of(u32)),
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = 1,
			pBufferMemoryBarriers    = &builder_barrier,
		},
	)

	telemetry_timestamp_begin(cmd, telemetry.gfx_pools[frame_index], 6)
	telemetry_begin_label(cmd, "finalize_work_queue")
	ZoneN("finalize_record")
	finalize_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "finalize_work_queue")
	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.finalize_work_queue_pipeline)
	vk.CmdDispatch(cmd, 1, 1, 1)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, finalize_query)
	telemetry_end_label(cmd)
	telemetry_timestamp_end(cmd, telemetry.gfx_pools[frame_index], 7)

	draw_barrier := vk.BufferMemoryBarrier2 {
		sType         = .BUFFER_MEMORY_BARRIER_2,
		srcStageMask  = {.COMPUTE_SHADER},
		srcAccessMask = {.SHADER_WRITE},
		dstStageMask  = {.DRAW_INDIRECT, .MESH_SHADER_EXT},
		dstAccessMask = {.INDIRECT_COMMAND_READ, .SHADER_READ},
		buffer        = voxel_gpu.work_queue.handle,
		offset        = state_offset,
		size          = vk.DeviceSize(config.work_queue_slot_words * size_of(u32)),
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = 1,
			pBufferMemoryBarriers    = &draw_barrier,
		},
	)

	heavy_state_offset := heavy_state_offset_for(frame_index)
	heavy_state_bytes  := vk.DeviceSize(WORK_QUEUE_STATE_WORDS * size_of(u32))

	vk.CmdFillBuffer(cmd, voxel_gpu.heavy_queue_state.handle, heavy_state_offset, heavy_state_bytes, 0)

	heavy_fill_barrier := vk.BufferMemoryBarrier2 {
		sType         = .BUFFER_MEMORY_BARRIER_2,
		srcStageMask  = {.ALL_TRANSFER},
		srcAccessMask = {.TRANSFER_WRITE},
		dstStageMask  = {.COMPUTE_SHADER},
		dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
		buffer        = voxel_gpu.heavy_queue_state.handle,
		offset        = heavy_state_offset,
		size          = heavy_state_bytes,
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = 1,
			pBufferMemoryBarriers    = &heavy_fill_barrier,
		},
	)

	telemetry_begin_label(cmd, "build_heavy_queue")
	ZoneN("heavy_builder_record")
	heavy_builder_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "build_heavy_queue")
	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.build_heavy_queue_pipeline)
	vk.CmdDispatch(cmd, visible_count, 1, 1)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, heavy_builder_query)
	telemetry_end_label(cmd)

	heavy_build_barrier := vk.BufferMemoryBarrier2 {
		sType         = .BUFFER_MEMORY_BARRIER_2,
		srcStageMask  = {.COMPUTE_SHADER},
		srcAccessMask = {.SHADER_WRITE},
		dstStageMask  = {.COMPUTE_SHADER},
		dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
		buffer        = voxel_gpu.heavy_queue_state.handle,
		offset        = heavy_state_offset,
		size          = heavy_state_bytes,
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = 1,
			pBufferMemoryBarriers    = &heavy_build_barrier,
		},
	)

	telemetry_begin_label(cmd, "finalize_heavy_queue")
	ZoneN("heavy_finalize_record")
	heavy_finalize_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "finalize_heavy_queue")
	vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.finalize_heavy_queue_pipeline)
	vk.CmdDispatch(cmd, 1, 1, 1)
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, heavy_finalize_query)
	telemetry_end_label(cmd)

	heavy_draw_barriers := [2]vk.BufferMemoryBarrier2 {
		{
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.COMPUTE_SHADER},
			srcAccessMask = {.SHADER_WRITE},
			dstStageMask  = {.DRAW_INDIRECT},
			dstAccessMask = {.INDIRECT_COMMAND_READ},
			buffer        = voxel_gpu.heavy_queue_state.handle,
			offset        = heavy_state_offset,
			size          = heavy_state_bytes,
		},
		{
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.COMPUTE_SHADER},
			srcAccessMask = {.SHADER_WRITE},
			dstStageMask  = {.MESH_SHADER_EXT},
			dstAccessMask = {.SHADER_READ},
			buffer        = voxel_gpu.heavy_queue_items.handle,
			offset        = 0,
			size          = vk.DeviceSize(vk.WHOLE_SIZE),
		},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = 2,
			pBufferMemoryBarriers    = &heavy_draw_barriers[0],
		},
	)
}


voxel_render_record :: proc(
	cmd: vk.CommandBuffer,
	camera_position: [3]f32,
	visible_count: u32,
	coarse_visible_count: u32,
	frame_index: u32,
	swapchain_frame: SwapChainFrameData,
) {
	if visible_count == 0 && coarse_visible_count == 0 {
		voxel_hiz.hiz_valid = false
		return
	}
	tracing_gpu_record_context(cmd, TRACING_GPU_CONTEXT_GRAPHICS)
	vp: matrix[4, 4]f32 = camera_get_view_projection(active_ve.view_camera)
	viewport := vk.Viewport {
		width    = f32(app.presentation.width),
		height   = f32(app.presentation.height),
		maxDepth = 1.0,
	}
	vk.CmdSetViewport(cmd, 0, 1, &viewport)
	scissor := vk.Rect2D{extent = {app.presentation.width, app.presentation.height}}
	vk.CmdSetScissor(cmd, 0, 1, &scissor)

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
	vk.CmdBindDescriptorSets(cmd, .GRAPHICS, app.graphicsPipelineLayout, 0, 4, &bound_sets[0], 4, &dynamic_offsets[0])

	push_constants := VoxelPushConstants {
		view_projection_matrix = vp,
		camera_position        = camera_position,
		visible_chunk_offset   = frame_index * config.visible_capacity,
		batch_job_offset       = frame_index * config.coarse_visible_capacity,
		edit_job_offset        = frame_index * config.coarse_work_queue_slot_words,
		visible_chunk_capacity = config.visible_capacity,
	}
	vk.CmdPushConstants(
		cmd,
		app.graphicsPipelineLayout,
		PUSH_CONSTANT_STAGES_GRAPHICS,
		0,
		PUSH_CONSTANTS_SIZE,
		&push_constants,
	)
	state_offset := vk.DeviceSize(frame_index * config.work_queue_slot_words * size_of(u32))
	state_size := vk.DeviceSize(config.work_queue_slot_words * size_of(u32))
	heavy_state_offset := heavy_state_offset_for(frame_index)
	heavy_state_size := vk.DeviceSize(WORK_QUEUE_STATE_WORDS * size_of(u32))
	coarse_state_offset := vk.DeviceSize(u64(frame_index) * u64(config.coarse_work_queue_slot_words) * size_of(u32))
	coarse_state_size := vk.DeviceSize(u64(config.coarse_work_queue_slot_words) * size_of(u32))
	hiz_active := config.occlusion_hiz && voxel_hiz.hiz_valid

	telemetry_timestamp_begin(cmd, telemetry.gfx_pools[frame_index], 8)
	prepass_depth_attachment := vk.RenderingAttachmentInfo {
		sType              = .RENDERING_ATTACHMENT_INFO,
		imageView          = app.depthBuffer.vkImageView,
		imageLayout        = .DEPTH_ATTACHMENT_OPTIMAL,
		loadOp             = .CLEAR,
		storeOp              = .STORE,
		clearValue         = {depthStencil = {depth = 1, stencil = 0}},
	}
	prepass_info := vk.RenderingInfo {
		sType              = .RENDERING_INFO,
		renderArea         = {offset = {0, 0}, extent = {app.presentation.width, app.presentation.height}},
		layerCount         = 1,
		colorAttachmentCount = 0,
		pColorAttachments  = nil,
		pDepthAttachment   = &prepass_depth_attachment,
	}
	vk.CmdBeginRendering(cmd, &prepass_info)
	telemetry_begin_label(cmd, "depth_prepass")
	prepass_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "depth_prepass")
	if visible_count > 0 {
		mesh_prepass_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "mesh_prepass")
		vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_gpu.mesh_prepass_pipeline)
		vk.CmdDrawMeshTasksIndirectEXT(
			cmd,
			voxel_gpu.work_queue.handle,
			state_offset + WORK_QUEUE_INDIRECT_X_WORD * 4,
			1,
			12,
		)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, mesh_prepass_query)
	}
	if visible_count > 0 {
		heavy_prepass_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "heavy_mesh_prepass")
		vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_gpu.heavy_mesh_prepass_pipeline)
		vk.CmdDrawMeshTasksIndirectEXT(
			cmd,
			voxel_gpu.heavy_queue_state.handle,
			heavy_state_offset + vk.DeviceSize(WORK_QUEUE_INDIRECT_X_WORD * 4),
			1,
			12,
		)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, heavy_prepass_query)
	}
	if coarse_visible_count > 0 {
		coarse_prepass_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "coarse_mesh_prepass")
		vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_gpu.coarse_mesh_prepass_pipeline)
		vk.CmdDrawMeshTasksIndirectEXT(
			cmd,
			voxel_gpu.coarse_work_queue.handle,
			vk.DeviceSize(u64(frame_index) * u64(config.coarse_work_queue_slot_words) * size_of(u32)) + WORK_QUEUE_INDIRECT_X_WORD * 4,
			1,
			12,
		)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, coarse_prepass_query)
	}
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, prepass_query)
	telemetry_end_label(cmd)
	vk.CmdEndRendering(cmd)

	transition_depth_buffer(
		cmd,
		.DEPTH_ATTACHMENT_OPTIMAL,
		.SHADER_READ_ONLY_OPTIMAL,
		{.EARLY_FRAGMENT_TESTS, .LATE_FRAGMENT_TESTS},
		{.DEPTH_STENCIL_ATTACHMENT_WRITE},
		{.COMPUTE_SHADER},
		{.SHADER_READ},
	)

	if config.occlusion_hiz {
		voxel_hiz_build_pyramid(cmd, frame_index, "hiz_build_p1")
	}

	if hiz_active {
		rejected_buffers := [6]vk.Buffer {
			voxel_hiz.rejected_full_chunks.handle,
			voxel_hiz.rejected_full_bricks.handle,
			voxel_hiz.rejected_coarse_chunks.handle,
			voxel_hiz.rejected_coarse_regions.handle,
			voxel_hiz.rejected_heavy_chunks.handle,
			voxel_hiz.rejected_heavy_items.handle,
		}
		rejected_offsets := voxel_hiz_rejected_slot_offsets(frame_index)
		phase2_input_barriers: [10]vk.BufferMemoryBarrier2
		for index in 0 ..< 6 {
			phase2_input_barriers[index] = {
				sType         = .BUFFER_MEMORY_BARRIER_2,
				srcStageMask  = {.COMPUTE_SHADER},
				srcAccessMask = {.SHADER_WRITE},
				dstStageMask  = {.DRAW_INDIRECT, .COMPUTE_SHADER, .MESH_SHADER_EXT},
				dstAccessMask = {.INDIRECT_COMMAND_READ, .SHADER_READ},
				buffer        = rejected_buffers[index],
				offset        = 0,
				size          = vk.DeviceSize(vk.WHOLE_SIZE),
			}
		}
		phase2_input_barriers[6] = {
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.DRAW_INDIRECT, .MESH_SHADER_EXT},
			srcAccessMask = {},
			dstStageMask  = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
			buffer        = voxel_gpu.work_queue.handle,
			offset        = state_offset,
			size          = state_size,
		}
		phase2_input_barriers[7] = {
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.DRAW_INDIRECT, .MESH_SHADER_EXT},
			srcAccessMask = {},
			dstStageMask  = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
			buffer        = voxel_gpu.coarse_work_queue.handle,
			offset        = coarse_state_offset,
			size          = coarse_state_size,
		}
		phase2_input_barriers[8] = {
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.DRAW_INDIRECT},
			srcAccessMask = {},
			dstStageMask  = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
			buffer        = voxel_gpu.heavy_queue_state.handle,
			offset        = heavy_state_offset,
			size          = heavy_state_size,
		}
		phase2_input_barriers[9] = {
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.MESH_SHADER_EXT},
			srcAccessMask = {},
			dstStageMask  = {.COMPUTE_SHADER},
			dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
			buffer        = voxel_gpu.heavy_queue_items.handle,
			offset        = 0,
			size          = vk.DeviceSize(vk.WHOLE_SIZE),
		}
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType                    = .DEPENDENCY_INFO,
				bufferMemoryBarrierCount = len(phase2_input_barriers),
				pBufferMemoryBarriers    = &phase2_input_barriers[0],
			},
		)

		vk.CmdBindDescriptorSets(cmd, .COMPUTE, app.computePipelineLayout, 0, 4, &bound_sets[0], 4, &dynamic_offsets[0])
		vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &push_constants)

		if visible_count > 0 {
			ZoneN("build_work_queue_p2_record")
			telemetry_begin_label(cmd, "build_work_queue_p2")
			build_p2_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "build_work_queue_p2")

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.build_work_queue_p2_chunks_pipeline)
			vk.CmdDispatchIndirect(
				cmd,
				voxel_hiz.rejected_full_chunks.handle,
				rejected_offsets[0] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
			)
			buffer_barrier(
				cmd,
				voxel_gpu.work_queue.handle,
				state_offset,
				state_size,
				{.COMPUTE_SHADER},
				{.SHADER_WRITE},
				{.COMPUTE_SHADER},
				{.SHADER_READ, .SHADER_WRITE},
			)

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.build_work_queue_p2_bricks_pipeline)
			vk.CmdDispatchIndirect(
				cmd,
				voxel_hiz.rejected_full_bricks.handle,
				rejected_offsets[1] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
			)
			buffer_barrier(
				cmd,
				voxel_gpu.work_queue.handle,
				state_offset,
				state_size,
				{.COMPUTE_SHADER},
				{.SHADER_WRITE},
				{.COMPUTE_SHADER},
				{.SHADER_READ, .SHADER_WRITE},
			)

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.finalize_work_queue_p2_pipeline)
			vk.CmdDispatch(cmd, 1, 1, 1)
			buffer_barrier(
				cmd,
				voxel_gpu.work_queue.handle,
				state_offset,
				state_size,
				{.COMPUTE_SHADER},
				{.SHADER_WRITE},
				{.DRAW_INDIRECT, .MESH_SHADER_EXT},
				{.INDIRECT_COMMAND_READ, .SHADER_READ},
			)

			tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, build_p2_query)
			telemetry_end_label(cmd)
		}

		if coarse_visible_count > 0 {
			coarse_push_constants := VoxelPushConstants {
				view_projection_matrix = vp,
				camera_position        = camera_position,
				batch_job_offset       = frame_index * config.coarse_visible_capacity,
				edit_job_offset        = frame_index * config.coarse_work_queue_slot_words,
				visible_chunk_capacity = config.coarse_visible_capacity,
			}
			vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &coarse_push_constants)

			ZoneN("lod_build_work_queue_p2_record")
			telemetry_begin_label(cmd, "lod_build_work_queue_p2")
			coarse_p2_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "lod_build_work_queue_p2")

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.coarse_build_queue_p2_chunks_pipeline)
			vk.CmdDispatchIndirect(
				cmd,
				voxel_hiz.rejected_coarse_chunks.handle,
				rejected_offsets[2] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
			)
			buffer_barrier(
				cmd,
				voxel_gpu.coarse_work_queue.handle,
				coarse_state_offset,
				coarse_state_size,
				{.COMPUTE_SHADER},
				{.SHADER_WRITE},
				{.COMPUTE_SHADER},
				{.SHADER_READ, .SHADER_WRITE},
			)

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.coarse_build_queue_p2_regions_pipeline)
			vk.CmdDispatchIndirect(
				cmd,
				voxel_hiz.rejected_coarse_regions.handle,
				rejected_offsets[3] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
			)
			buffer_barrier(
				cmd,
				voxel_gpu.coarse_work_queue.handle,
				coarse_state_offset,
				coarse_state_size,
				{.COMPUTE_SHADER},
				{.SHADER_WRITE},
				{.COMPUTE_SHADER},
				{.SHADER_READ, .SHADER_WRITE},
			)

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.coarse_finalize_queue_p2_pipeline)
			vk.CmdDispatch(cmd, 1, 1, 1)
			buffer_barrier(
				cmd,
				voxel_gpu.coarse_work_queue.handle,
				coarse_state_offset,
				coarse_state_size,
				{.COMPUTE_SHADER},
				{.SHADER_WRITE},
				{.DRAW_INDIRECT, .MESH_SHADER_EXT},
				{.INDIRECT_COMMAND_READ, .SHADER_READ},
			)

			tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, coarse_p2_query)
			telemetry_end_label(cmd)

			if visible_count > 0 {
				vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &push_constants)
			}
		}

		if visible_count > 0 {
			ZoneN("build_heavy_queue_p2_record")
			telemetry_begin_label(cmd, "build_heavy_queue_p2")
			heavy_p2_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "build_heavy_queue_p2")

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.build_heavy_queue_p2_chunks_pipeline)
			vk.CmdDispatchIndirect(
				cmd,
				voxel_hiz.rejected_heavy_chunks.handle,
				rejected_offsets[4] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
			)
			heavy_compute_barriers := [2]vk.BufferMemoryBarrier2 {
				{
					sType         = .BUFFER_MEMORY_BARRIER_2,
					srcStageMask  = {.COMPUTE_SHADER},
					srcAccessMask = {.SHADER_WRITE},
					dstStageMask  = {.COMPUTE_SHADER},
					dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
					buffer        = voxel_gpu.heavy_queue_state.handle,
					offset        = heavy_state_offset,
					size          = heavy_state_size,
				},
				{
					sType         = .BUFFER_MEMORY_BARRIER_2,
					srcStageMask  = {.COMPUTE_SHADER},
					srcAccessMask = {.SHADER_WRITE},
					dstStageMask  = {.COMPUTE_SHADER},
					dstAccessMask = {.SHADER_READ, .SHADER_WRITE},
					buffer        = voxel_gpu.heavy_queue_items.handle,
					offset        = 0,
					size          = vk.DeviceSize(vk.WHOLE_SIZE),
				},
			}
			vk.CmdPipelineBarrier2(
				cmd,
				&vk.DependencyInfo {
					sType                    = .DEPENDENCY_INFO,
					bufferMemoryBarrierCount = len(heavy_compute_barriers),
					pBufferMemoryBarriers    = &heavy_compute_barriers[0],
				},
			)

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.build_heavy_queue_p2_items_pipeline)
			vk.CmdDispatchIndirect(
				cmd,
				voxel_hiz.rejected_heavy_items.handle,
				rejected_offsets[5] + vk.DeviceSize(HIZ_REJECTED_INDIRECT_X_WORD * 4),
			)
			vk.CmdPipelineBarrier2(
				cmd,
				&vk.DependencyInfo {
					sType                    = .DEPENDENCY_INFO,
					bufferMemoryBarrierCount = len(heavy_compute_barriers),
					pBufferMemoryBarriers    = &heavy_compute_barriers[0],
				},
			)

			vk.CmdBindPipeline(cmd, .COMPUTE, voxel_gpu.finalize_heavy_queue_p2_pipeline)
			vk.CmdDispatch(cmd, 1, 1, 1)
			heavy_draw_barriers := [2]vk.BufferMemoryBarrier2 {
				{
					sType         = .BUFFER_MEMORY_BARRIER_2,
					srcStageMask  = {.COMPUTE_SHADER},
					srcAccessMask = {.SHADER_WRITE},
					dstStageMask  = {.DRAW_INDIRECT},
					dstAccessMask = {.INDIRECT_COMMAND_READ},
					buffer        = voxel_gpu.heavy_queue_state.handle,
					offset        = heavy_state_offset,
					size          = heavy_state_size,
				},
				{
					sType         = .BUFFER_MEMORY_BARRIER_2,
					srcStageMask  = {.COMPUTE_SHADER},
					srcAccessMask = {.SHADER_WRITE},
					dstStageMask  = {.MESH_SHADER_EXT},
					dstAccessMask = {.SHADER_READ},
					buffer        = voxel_gpu.heavy_queue_items.handle,
					offset        = 0,
					size          = vk.DeviceSize(vk.WHOLE_SIZE),
				},
			}
			vk.CmdPipelineBarrier2(
				cmd,
				&vk.DependencyInfo {
					sType                    = .DEPENDENCY_INFO,
					bufferMemoryBarrierCount = len(heavy_draw_barriers),
					pBufferMemoryBarriers    = &heavy_draw_barriers[0],
				},
			)

			tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, heavy_p2_query)
			telemetry_end_label(cmd)
		}

		transition_depth_buffer(
			cmd,
			.SHADER_READ_ONLY_OPTIMAL,
			.DEPTH_ATTACHMENT_OPTIMAL,
			{.COMPUTE_SHADER},
			{},
			{.EARLY_FRAGMENT_TESTS, .LATE_FRAGMENT_TESTS},
			{.DEPTH_STENCIL_ATTACHMENT_READ, .DEPTH_STENCIL_ATTACHMENT_WRITE},
		)

		prepass_p2_depth_attachment := vk.RenderingAttachmentInfo {
			sType       = .RENDERING_ATTACHMENT_INFO,
			imageView   = app.depthBuffer.vkImageView,
			imageLayout = .DEPTH_ATTACHMENT_OPTIMAL,
			loadOp      = .LOAD,
			storeOp     = .STORE,
		}
		prepass_p2_info := vk.RenderingInfo {
			sType                = .RENDERING_INFO,
			renderArea           = {offset = {0, 0}, extent = {app.presentation.width, app.presentation.height}},
			layerCount           = 1,
			colorAttachmentCount = 0,
			pColorAttachments    = nil,
			pDepthAttachment     = &prepass_p2_depth_attachment,
		}
		vk.CmdBeginRendering(cmd, &prepass_p2_info)
		ZoneN("depth_prepass_p2_record")
		telemetry_begin_label(cmd, "depth_prepass_p2")
		prepass_p2_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "depth_prepass_p2")
		if visible_count > 0 {
			vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_gpu.mesh_prepass_p2_pipeline)
			vk.CmdDrawMeshTasksIndirectEXT(
				cmd,
				voxel_gpu.work_queue.handle,
				state_offset + vk.DeviceSize(HIZ_P2_INDIRECT_X_WORD * 4),
				1,
				12,
			)
			vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_gpu.heavy_mesh_prepass_p2_pipeline)
			vk.CmdDrawMeshTasksIndirectEXT(
				cmd,
				voxel_gpu.heavy_queue_state.handle,
				heavy_state_offset + vk.DeviceSize(HIZ_P2_INDIRECT_X_WORD * 4),
				1,
				12,
			)
		}
		if coarse_visible_count > 0 {
			vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_gpu.coarse_mesh_prepass_p2_pipeline)
			vk.CmdDrawMeshTasksIndirectEXT(
				cmd,
				voxel_gpu.coarse_work_queue.handle,
				coarse_state_offset + vk.DeviceSize(HIZ_P2_INDIRECT_X_WORD * 4),
				1,
				12,
			)
		}
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, prepass_p2_query)
		telemetry_end_label(cmd)
		vk.CmdEndRendering(cmd)

		transition_depth_buffer(
			cmd,
			.DEPTH_ATTACHMENT_OPTIMAL,
			.SHADER_READ_ONLY_OPTIMAL,
			{.EARLY_FRAGMENT_TESTS, .LATE_FRAGMENT_TESTS},
			{.DEPTH_STENCIL_ATTACHMENT_WRITE},
			{.COMPUTE_SHADER},
			{.SHADER_READ},
		)

		voxel_hiz_build_pyramid(cmd, frame_index, "hiz_build_p2")
	}

	transition_depth_buffer(
		cmd,
		.SHADER_READ_ONLY_OPTIMAL,
		.DEPTH_READ_ONLY_OPTIMAL,
		{.COMPUTE_SHADER},
		{},
		{.EARLY_FRAGMENT_TESTS, .LATE_FRAGMENT_TESTS},
		{.DEPTH_STENCIL_ATTACHMENT_READ},
	)

	gbuffer_transition_barriers := [3]vk.ImageMemoryBarrier2 {
		{
			sType = .IMAGE_MEMORY_BARRIER_2,
			image = voxel_rt.gbuffer0.image,
			subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
			oldLayout = .UNDEFINED,
			newLayout = .COLOR_ATTACHMENT_OPTIMAL,
			srcStageMask = {.ALL_COMMANDS},
			srcAccessMask = {.MEMORY_READ},
			dstStageMask = {.COLOR_ATTACHMENT_OUTPUT},
			dstAccessMask = {.COLOR_ATTACHMENT_WRITE},
		},
		{
			sType = .IMAGE_MEMORY_BARRIER_2,
			image = voxel_rt.gbuffer1.image,
			subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
			oldLayout = .UNDEFINED,
			newLayout = .COLOR_ATTACHMENT_OPTIMAL,
			srcStageMask = {.ALL_COMMANDS},
			srcAccessMask = {.MEMORY_READ},
			dstStageMask = {.COLOR_ATTACHMENT_OUTPUT},
			dstAccessMask = {.COLOR_ATTACHMENT_WRITE},
		},
		{
			sType = .IMAGE_MEMORY_BARRIER_2,
			image = voxel_rt.gbuffer2.image,
			subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
			oldLayout = .UNDEFINED,
			newLayout = .COLOR_ATTACHMENT_OPTIMAL,
			srcStageMask = {.ALL_COMMANDS},
			srcAccessMask = {.MEMORY_READ},
			dstStageMask = {.COLOR_ATTACHMENT_OUTPUT},
			dstAccessMask = {.COLOR_ATTACHMENT_WRITE},
		},
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = len(gbuffer_transition_barriers),
			pImageMemoryBarriers = &gbuffer_transition_barriers[0],
		},
	)

	clear_zero := vk.ClearValue{color = {float32 = {0, 0, 0, 0}}}
	gbuffer_attachments := [3]vk.RenderingAttachmentInfo {
		{
			sType              = .RENDERING_ATTACHMENT_INFO,
			imageView          = voxel_rt.gbuffer0.view,
			imageLayout        = .COLOR_ATTACHMENT_OPTIMAL,
			loadOp             = .CLEAR,
			storeOp            = .STORE,
			clearValue         = clear_zero,
		},
		{
			sType              = .RENDERING_ATTACHMENT_INFO,
			imageView          = voxel_rt.gbuffer1.view,
			imageLayout        = .COLOR_ATTACHMENT_OPTIMAL,
			loadOp             = .CLEAR,
			storeOp            = .STORE,
			clearValue         = clear_zero,
		},
		{
			sType              = .RENDERING_ATTACHMENT_INFO,
			imageView          = voxel_rt.gbuffer2.view,
			imageLayout        = .COLOR_ATTACHMENT_OPTIMAL,
			loadOp             = .CLEAR,
			storeOp            = .STORE,
			clearValue         = clear_zero,
		},
	}
	depth_attachment := vk.RenderingAttachmentInfo {
		sType              = .RENDERING_ATTACHMENT_INFO,
		imageView          = app.depthBuffer.vkImageView,
		imageLayout        = .DEPTH_READ_ONLY_OPTIMAL,
		loadOp             = .LOAD,
		storeOp            = .DONT_CARE,
	}
	rendering_info := vk.RenderingInfo {
		sType                = .RENDERING_INFO,
		renderArea           = {offset = {0, 0}, extent = {app.presentation.width, app.presentation.height}},
		layerCount           = 1,
		colorAttachmentCount = 3,
		pColorAttachments    = &gbuffer_attachments[0],
		pDepthAttachment     = &depth_attachment,
	}

	vk.CmdBeginRendering(cmd, &rendering_info)
	telemetry_begin_label(cmd, "render_pass")
	ZoneN("mesh_draw_record")
	draw_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "draw_mesh")
	if visible_count > 0 {
		mesh_draw_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "mesh_draw")
		vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_gpu.mesh_pipeline)
		vk.CmdDrawMeshTasksIndirectEXT(
			cmd,
			voxel_gpu.work_queue.handle,
			state_offset + WORK_QUEUE_INDIRECT_X_WORD * 4,
			1,
			12,
		)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, mesh_draw_query)
		heavy_draw_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "heavy_mesh_draw")
		vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_gpu.heavy_mesh_pipeline)
		vk.CmdDrawMeshTasksIndirectEXT(
			cmd,
			voxel_gpu.heavy_queue_state.handle,
			heavy_state_offset + vk.DeviceSize(WORK_QUEUE_INDIRECT_X_WORD * 4),
			1,
			12,
		)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, heavy_draw_query)
	}
	tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, draw_query)
	if coarse_visible_count > 0 {
		ZoneN("lod_draw_record")
		coarse_draw_query := tracing_gpu_zone_begin(cmd, TRACING_GPU_CONTEXT_GRAPHICS, "lod_draw_mesh")
		vk.CmdBindPipeline(cmd, .GRAPHICS, voxel_gpu.coarse_mesh_pipeline)
		vk.CmdDrawMeshTasksIndirectEXT(
			cmd,
			voxel_gpu.coarse_work_queue.handle,
			vk.DeviceSize(u64(frame_index) * u64(config.coarse_work_queue_slot_words) * size_of(u32)) + WORK_QUEUE_INDIRECT_X_WORD * 4,
			1,
			12,
		)
		tracing_gpu_zone_end(cmd, TRACING_GPU_CONTEXT_GRAPHICS, coarse_draw_query)
	}
	telemetry_end_label(cmd)
	vk.CmdEndRendering(cmd)
	telemetry_timestamp_end(cmd, telemetry.gfx_pools[frame_index], 9)

	if visible_count > 0 && voxel_gpu.heavy_queue_readback.handle != 0 {
		readback_offset := heavy_state_offset_for(frame_index)
		readback_bytes := vk.DeviceSize(WORK_QUEUE_STATE_WORDS * size_of(u32))
		readback_barrier := vk.BufferMemoryBarrier2 {
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = {.COMPUTE_SHADER},
			srcAccessMask = {.SHADER_WRITE},
			dstStageMask  = {.TRANSFER},
			dstAccessMask = {.TRANSFER_READ},
			buffer        = voxel_gpu.heavy_queue_state.handle,
			offset        = readback_offset,
			size          = readback_bytes,
		}
		vk.CmdPipelineBarrier2(
			cmd,
			&vk.DependencyInfo {
				sType                    = .DEPENDENCY_INFO,
				bufferMemoryBarrierCount = 1,
				pBufferMemoryBarriers    = &readback_barrier,
			},
		)
		readback_copy := vk.BufferCopy {
			srcOffset = readback_offset,
			dstOffset = readback_offset,
			size      = readback_bytes,
		}
		vk.CmdCopyBuffer(cmd, voxel_gpu.heavy_queue_state.handle, voxel_gpu.heavy_queue_readback.handle, 1, &readback_copy)
	}

	voxel_hiz.previous_view_projection = vp
	voxel_hiz.previous_camera_position = camera_position
	voxel_hiz.hiz_valid = config.occlusion_hiz

	voxel_rt_record_composite(cmd, swapchain_frame, frame_index, vp, camera_position)
}

@(private="file")
heavy_state_offset_for :: proc(frame_index: u32) -> vk.DeviceSize {
	return vk.DeviceSize(u64(frame_index) * u64(WORK_QUEUE_STATE_WORDS) * size_of(u32))
}

@(private="file")
transition_depth_buffer :: proc(
	cmd: vk.CommandBuffer,
	old_layout: vk.ImageLayout,
	new_layout: vk.ImageLayout,
	source_stage: vk.PipelineStageFlags2,
	source_access: vk.AccessFlags2,
	destination_stage: vk.PipelineStageFlags2,
	destination_access: vk.AccessFlags2,
) {
	depth_barrier := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		image            = app.depthBuffer.vkImage,
		subresourceRange = {aspectMask = {.DEPTH}, levelCount = 1, layerCount = 1},
		oldLayout        = old_layout,
		newLayout        = new_layout,
		srcStageMask     = source_stage,
		srcAccessMask    = source_access,
		dstStageMask     = destination_stage,
		dstAccessMask    = destination_access,
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                   = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers    = &depth_barrier,
		},
	)
}

@(private="file")
buffer_barrier :: proc(
	cmd: vk.CommandBuffer,
	buffer: vk.Buffer,
	offset: vk.DeviceSize,
	size: vk.DeviceSize,
	source_stage: vk.PipelineStageFlags2,
	source_access: vk.AccessFlags2,
	destination_stage: vk.PipelineStageFlags2,
	destination_access: vk.AccessFlags2,
) {
	barrier := vk.BufferMemoryBarrier2 {
		sType         = .BUFFER_MEMORY_BARRIER_2,
		srcStageMask  = source_stage,
		srcAccessMask = source_access,
		dstStageMask  = destination_stage,
		dstAccessMask = destination_access,
		buffer        = buffer,
		offset        = offset,
		size          = size,
	}
	vk.CmdPipelineBarrier2(
		cmd,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = 1,
			pBufferMemoryBarriers    = &barrier,
		},
	)
}
