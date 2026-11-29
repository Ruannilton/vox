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

	// VS-24/T2.1: pass principal escreve o G-buffer (3 targets); composite vai à swapchain.
	gbuffer_formats := [3]vk.Format{RT_GBUFFER0_FORMAT, RT_GBUFFER1_FORMAT, RT_GBUFFER2_FORMAT}
	rendering_info := vk.PipelineRenderingCreateInfo {
		sType                   = .PIPELINE_RENDERING_CREATE_INFO,
		colorAttachmentCount    = 3,
		pColorAttachmentFormats = &gbuffer_formats[0],
		depthAttachmentFormat   = app.depthBuffer.format,
	}
	// VS-23/T1.3: pre-pass de profundidade sem color attachment.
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
		cullMode    = {}, // NONE: culling direcional por tags no mesh shader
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

	// VS-27/T2.2: pipelines coarse — mesh greedy do lod.slang + fragment full compartilhado.
	coarse_stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.MESH_EXT}, module = voxel_gpu.lod_shader_module, pName = "build_coarse_region_mesh"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = voxel_gpu.render_shader_module, pName = "shade_voxel"},
	}
	coarse_prepass_stages := [2]vk.PipelineShaderStageCreateInfo {
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.MESH_EXT}, module = voxel_gpu.lod_shader_module, pName = "build_coarse_region_mesh"},
		{sType = .PIPELINE_SHADER_STAGE_CREATE_INFO, stage = {.FRAGMENT}, module = voxel_gpu.render_shader_module, pName = "depth_prepass"},
	}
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

@(private)
heavy_state_offset_for :: proc(frame_index: u32) -> vk.DeviceSize {
	return vk.DeviceSize(u64(frame_index) * u64(WORK_QUEUE_STATE_WORDS) * size_of(u32))
}

voxel_render_prepare :: proc(
	cmd: vk.CommandBuffer,
	camera_position: [3]f32,
	visible_count: u32,
	coarse_visible_count: u32,
	frame_index: u32,
	edit_job_count: u32,
) {
	vp: matrix[4, 4]f32 = camera_get_view_projection(active_ve.view_camera)
	light_job_count := active_ve.light_job_counts[int(frame_index % config.frames_in_flight)]
	if visible_count == 0 && coarse_visible_count == 0 && edit_job_count == 0 && light_job_count == 0 do return

	push_constants := VoxelPushConstants {
		view_projection_matrix = vp,
		camera_position        = camera_position,
		visible_chunk_offset   = frame_index * config.visible_capacity,
		edit_job_offset        = frame_index * MAX_EDIT_JOBS_PER_FLUSH,
		visible_chunk_capacity = config.visible_capacity,
	}

	dynamic_offsets := [2]u32{0, 0}
	vk.CmdBindDescriptorSets(cmd, .COMPUTE, app.computePipelineLayout, 0, 1, &voxel_gpu.descriptor_set, 2, &dynamic_offsets[0])
	vk.CmdPushConstants(cmd, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &push_constants)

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
		// VS-27/T2.1: fila coarse — clear → build → finalize, espelhando a fila full.
		// Convenção do lod.slang: batch_job_offset = base do ring de visíveis coarse
		// (entradas), edit_job_offset = base da fatia da fila coarse do frame (words).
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
	if visible_count == 0 && coarse_visible_count == 0 do return
	vp: matrix[4, 4]f32 = camera_get_view_projection(active_ve.view_camera)
	viewport := vk.Viewport {
		width    = f32(app.presentation.width),
		height   = f32(app.presentation.height),
		maxDepth = 1.0,
	}
	vk.CmdSetViewport(cmd, 0, 1, &viewport)
	scissor := vk.Rect2D{extent = {app.presentation.width, app.presentation.height}}
	vk.CmdSetScissor(cmd, 0, 1, &scissor)

	// VS-20/VS-23/VS-24: offsets dinâmicos dos UBOs (21 realce, 25 luz, RtGlobals do set 1).
	highlight_offset := u32(voxel_gpu.target_highlight_alignment) * frame_index
	light_offset := u32(voxel_gpu.light_globals_alignment) * frame_index
	rt_offset := u32(voxel_rt.rt_globals_alignment) * (frame_index % config.frames_in_flight)
	dynamic_offsets := [3]u32{highlight_offset, light_offset, rt_offset}
	bound_sets := [2]vk.DescriptorSet{voxel_gpu.descriptor_set, voxel_gpu.descriptor_set_rt}
	vk.CmdBindDescriptorSets(cmd, .GRAPHICS, app.graphicsPipelineLayout, 0, 2, &bound_sets[0], 3, &dynamic_offsets[0])

	push_constants := VoxelPushConstants {
		view_projection_matrix = vp,
		camera_position        = camera_position,
		visible_chunk_offset   = frame_index * config.visible_capacity,
		// VS-27/T2.2: convenção do lod.slang no passe gráfico — base do ring de
		// visíveis coarse (entradas) e base da fatia da fila coarse (words).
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

	telemetry_timestamp_begin(cmd, telemetry.gfx_pools[frame_index], 8)
	// ---- depth pre-pass: mesmo mesh shader, sem color attachment ----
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
	heavy_state_offset := heavy_state_offset_for(frame_index)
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

	// ---- pass principal: G-buffer MRT + profundidade do pre-pass (load, <=) ----
	// VS-24/T2.1: transição das imagens do G-buffer para attachment de cor.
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
		imageLayout        = .DEPTH_ATTACHMENT_OPTIMAL,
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

	// ---- VS-24/T2.2: composite deferred na swapchain (direto + GI × albedo) ----
	voxel_rt_record_composite(cmd, swapchain_frame, frame_index, vp, camera_position)
}
