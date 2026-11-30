package engine

import "core:c"
import "core:log"
import vma "shared:vma"
import vk "vendor:vulkan"

ENTITY_LIGHT_RADIANCE_FORMAT :: vk.Format.R16G16B16A16_SFLOAT
ENTITY_LIGHT_IMAGE_USAGE :: vk.ImageUsageFlags{.STORAGE, .TRANSFER_DST}
ENTITY_LIGHT_COLLECT_GRID_X :: 19
ENTITY_LIGHT_COLLECT_GRID_Y :: 11
ENTITY_LIGHT_COLLECT_GRID_Z :: 19
ENTITY_LIGHT_ALLOCATE_GROUPS :: 512

VoxelEntityLight :: struct {
	light_state:                      GpuBuffer,
	light_state_readback:             GpuBuffer,
	light_state_readback_mapped:      [^]u32,
	light_instances:                  GpuBuffer,
	dynamic_entity_lights:            GpuBuffer,
	dynamic_entity_lights_mapped:     [^]LightInstance,
	light_id_table:                   GpuBuffer,
	light_grid_headers:               GpuBuffer,
	light_grid_indices:               GpuBuffer,
	di_reservoirs_a:                  GpuBuffer,
	di_reservoirs_b:                  GpuBuffer,
	direct_radiance:                  RtScreenImage,
	direct_filtered:                  RtScreenImage,
	descriptor_pool:                  vk.DescriptorPool,
	descriptor_set:                   vk.DescriptorSet,
	shader_module:                    vk.ShaderModule,
	collect_dynamic_pipeline:         vk.Pipeline,
	collect_chunks_pipeline:          vk.Pipeline,
	grid_count_pipeline:              vk.Pipeline,
	grid_allocate_pipeline:           vk.Pipeline,
	grid_scatter_pipeline:            vk.Pipeline,
	direct_initial_temporal_pipeline: vk.Pipeline,
	direct_spatial_pipeline:          vk.Pipeline,
	direct_atrous_pipelines:          [3]vk.Pipeline,
	submitted_entity_count:           [MAX_FRAMES_IN_FLIGHT]u32,
	active_frame_slot:                u32,
	previous_camera_position:         [3]f32,
	history_valid:                    bool,
	history_index:                    u32,
	frames_recorded:                  u64,
	overflow_logged:                  bool,
	initialized:                      bool,
}

voxel_entity_light: VoxelEntityLight

voxel_light_submit_entity :: proc(instance: LightInstance) {
	if !voxel_entity_light.initialized do return
	frame_slot := voxel_entity_light.active_frame_slot
	count := voxel_entity_light.submitted_entity_count[frame_slot]
	if count >= MAX_DYNAMIC_ENTITY_LIGHTS do return
	base_offset := frame_slot * MAX_DYNAMIC_ENTITY_LIGHTS
	voxel_entity_light.dynamic_entity_lights_mapped[base_offset + count] = instance
	voxel_entity_light.submitted_entity_count[frame_slot] = count + 1
}

voxel_entity_light_invalidate :: proc() {
	voxel_entity_light.history_valid = false
}

@(private)
voxel_entity_light_init :: proc() {
	log.info("Inicializando recursos de emissores de luz unificados (VS-31)")
	frames := u64(config.frames_in_flight)

	voxel_entity_light.light_state = gpu_buffer_create(
		vk.DeviceSize(frames * u64(LIGHT_STATE_WORDS_PER_FRAME) * size_of(u32)),
		{.STORAGE_BUFFER, .TRANSFER_SRC, .TRANSFER_DST},
		"vram/entity_light_state",
	)
	mapped_readback: rawptr
	voxel_entity_light.light_state_readback, mapped_readback = gpu_buffer_create_host(
		vk.DeviceSize(frames * u64(LIGHT_STATE_WORDS_PER_FRAME) * size_of(u32)),
		{.TRANSFER_DST},
		"ram/entity_light_state_readback",
	)
	voxel_entity_light.light_state_readback_mapped = cast([^]u32)mapped_readback
	readback_word_count := int(frames) * LIGHT_STATE_WORDS_PER_FRAME
	for word_index in 0 ..< readback_word_count {
		voxel_entity_light.light_state_readback_mapped[word_index] = 0
	}

	voxel_entity_light.light_instances = gpu_buffer_create(
		vk.DeviceSize(u64(config.max_light_instances) * size_of(LightInstance)),
		{.STORAGE_BUFFER},
		"vram/entity_light_instances",
	)

	mapped_dynamic: rawptr
	voxel_entity_light.dynamic_entity_lights, mapped_dynamic = gpu_buffer_create_host(
		vk.DeviceSize(frames * u64(MAX_DYNAMIC_ENTITY_LIGHTS) * size_of(LightInstance)),
		{.STORAGE_BUFFER},
		"ram/dynamic_entity_lights",
	)
	voxel_entity_light.dynamic_entity_lights_mapped = cast([^]LightInstance)mapped_dynamic

	voxel_entity_light.light_id_table = gpu_buffer_create(
		vk.DeviceSize(u64(LIGHT_ID_TABLE_CAPACITY) * 2 * size_of(u32)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/entity_light_id_table",
	)
	voxel_entity_light.light_grid_headers = gpu_buffer_create(
		vk.DeviceSize(u64(ENTITY_LIGHT_GRID_CELL_COUNT) * 2 * size_of(u32)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/entity_light_grid_headers",
	)
	voxel_entity_light.light_grid_indices = gpu_buffer_create(
		vk.DeviceSize(u64(MAX_ENTITY_LIGHT_GRID_INDICES) * size_of(u32)),
		{.STORAGE_BUFFER},
		"vram/entity_light_grid_indices",
	)

	entity_light_screen_resources_create(app.presentation.width, app.presentation.height)

	pool_sizes := [2]vk.DescriptorPoolSize {
		{type = .STORAGE_BUFFER, descriptorCount = ENTITY_LIGHT_DESCRIPTOR_BINDING_IMAGE_START},
		{type = .STORAGE_IMAGE, descriptorCount = ENTITY_LIGHT_DESCRIPTOR_SET_BINDING_COUNT - ENTITY_LIGHT_DESCRIPTOR_BINDING_IMAGE_START},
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
			&voxel_entity_light.descriptor_pool,
		),
	)

	entity_light_set_layout := app.entityLightDescriptorSetLayout
	vk_check(
		vk.AllocateDescriptorSets(
			app.vkDevice,
			&vk.DescriptorSetAllocateInfo {
				sType              = .DESCRIPTOR_SET_ALLOCATE_INFO,
				descriptorPool     = voxel_entity_light.descriptor_pool,
				descriptorSetCount = 1,
				pSetLayouts        = &entity_light_set_layout,
			},
			&voxel_entity_light.descriptor_set,
		),
	)

	entity_light_descriptor_set_write()
	entity_light_pipelines_create()

	voxel_entity_light.history_valid = false
	voxel_entity_light.history_index = 0
	voxel_entity_light.initialized = true
	log.info("Recursos de emissores de luz unificados inicializados")
}

@(private)
voxel_entity_light_destroy :: proc() {
	if !voxel_entity_light.initialized do return
	for &pipeline in voxel_entity_light.direct_atrous_pipelines {
		if pipeline != {} {
			vk.DestroyPipeline(app.vkDevice, pipeline, nil)
		}
	}
	if voxel_entity_light.direct_spatial_pipeline != {} {
		vk.DestroyPipeline(app.vkDevice, voxel_entity_light.direct_spatial_pipeline, nil)
	}
	if voxel_entity_light.direct_initial_temporal_pipeline != {} {
		vk.DestroyPipeline(app.vkDevice, voxel_entity_light.direct_initial_temporal_pipeline, nil)
	}
	if voxel_entity_light.grid_scatter_pipeline != {} {
		vk.DestroyPipeline(app.vkDevice, voxel_entity_light.grid_scatter_pipeline, nil)
	}
	if voxel_entity_light.grid_allocate_pipeline != {} {
		vk.DestroyPipeline(app.vkDevice, voxel_entity_light.grid_allocate_pipeline, nil)
	}
	if voxel_entity_light.grid_count_pipeline != {} {
		vk.DestroyPipeline(app.vkDevice, voxel_entity_light.grid_count_pipeline, nil)
	}
	if voxel_entity_light.collect_chunks_pipeline != {} {
		vk.DestroyPipeline(app.vkDevice, voxel_entity_light.collect_chunks_pipeline, nil)
	}
	if voxel_entity_light.collect_dynamic_pipeline != {} {
		vk.DestroyPipeline(app.vkDevice, voxel_entity_light.collect_dynamic_pipeline, nil)
	}
	if voxel_entity_light.shader_module != {} {
		vk.DestroyShaderModule(app.vkDevice, voxel_entity_light.shader_module, nil)
	}
	if voxel_entity_light.descriptor_pool != {} {
		vk.DestroyDescriptorPool(app.vkDevice, voxel_entity_light.descriptor_pool, nil)
	}
	entity_light_screen_resources_destroy()
	gpu_buffer_destroy(&voxel_entity_light.light_grid_indices)
	gpu_buffer_destroy(&voxel_entity_light.light_grid_headers)
	gpu_buffer_destroy(&voxel_entity_light.light_id_table)
	gpu_buffer_destroy(&voxel_entity_light.dynamic_entity_lights)
	gpu_buffer_destroy(&voxel_entity_light.light_instances)
	gpu_buffer_destroy(&voxel_entity_light.light_state_readback)
	gpu_buffer_destroy(&voxel_entity_light.light_state)
	voxel_entity_light = {}
}

@(private)
voxel_entity_light_resize :: proc() {
	if !voxel_entity_light.initialized do return
	entity_light_screen_resources_destroy()
	entity_light_screen_resources_create(app.presentation.width, app.presentation.height)
	entity_light_descriptor_set_write()
	voxel_entity_light.history_valid = false
}

@(private)
voxel_entity_light_begin_frame :: proc(frame_index: u32, camera_position: [3]f32) {
	if !voxel_entity_light.initialized do return
	frame_slot := frame_index % config.frames_in_flight
	voxel_entity_light.active_frame_slot = frame_slot
	voxel_entity_light.submitted_entity_count[frame_slot] = 0

	if !config.lighting_direct_restir {
		voxel_entity_light.history_valid = false
	} else if voxel_entity_light.history_valid {
		camera_delta := camera_position - voxel_entity_light.previous_camera_position
		camera_delta_squared := camera_delta.x * camera_delta.x + camera_delta.y * camera_delta.y + camera_delta.z * camera_delta.z
		if camera_delta_squared > RT_CAMERA_CUT_DISTANCE_SQUARED {
			voxel_entity_light.history_valid = false
		}
	}

	if voxel_entity_light.light_state_readback_mapped != nil && voxel_entity_light.frames_recorded >= u64(config.frames_in_flight) {
		base := int(frame_slot) * LIGHT_STATE_WORDS_PER_FRAME
		active_instances := voxel_entity_light.light_state_readback_mapped[base + 0]
		instance_overflow := voxel_entity_light.light_state_readback_mapped[base + 1]
		grid_index_count := voxel_entity_light.light_state_readback_mapped[base + 2]
		grid_overflow := voxel_entity_light.light_state_readback_mapped[base + 3]
		grid_nonempty_cells := voxel_entity_light.light_state_readback_mapped[base + 4]
		dynamic_entities := voxel_entity_light.light_state_readback_mapped[base + 5]
		if (instance_overflow != 0 || grid_overflow != 0) && !voxel_entity_light.overflow_logged {
			log.warnf(
				"VS-31 overflow em iluminação: instâncias={} (ov={}) grid_índices={} (ov={})",
				active_instances,
				instance_overflow,
				grid_index_count,
				grid_overflow,
			)
			voxel_entity_light.overflow_logged = true
		} else if instance_overflow == 0 && grid_overflow == 0 {
			voxel_entity_light.overflow_logged = false
		}
		if TracingIsConnected() {
			PlotInt("light_active_instances", i64(active_instances))
			PlotInt("light_dynamic_entities", i64(dynamic_entities))
			PlotInt("light_instances_overflow", i64(instance_overflow))
			PlotInt("light_grid_nonempty_cells", i64(grid_nonempty_cells))
		}
	}
}

@(private)
voxel_entity_light_record :: proc(
	command_buffer: vk.CommandBuffer,
	frame_index: u32,
	view_projection: matrix[4, 4]f32,
	camera_position: [3]f32,
) {
	if !voxel_entity_light.initialized do return

	frame_slot := frame_index % config.frames_in_flight
	state_offset := vk.DeviceSize(u64(frame_slot) * u64(LIGHT_STATE_WORDS_PER_FRAME) * size_of(u32))
	state_bytes := vk.DeviceSize(u64(LIGHT_STATE_WORDS_PER_FRAME) * size_of(u32))

	tracing_gpu_record_context(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS)

	highlight_offset := u32(voxel_gpu.target_highlight_alignment) * frame_index
	light_offset := u32(voxel_gpu.light_globals_alignment) * frame_index
	rt_offset := u32(voxel_rt.rt_globals_alignment) * frame_slot
	hiz_offset := u32(voxel_hiz.globals_alignment) * frame_slot
	dynamic_offsets := [4]u32{highlight_offset, light_offset, rt_offset, hiz_offset}
	bound_sets := [4]vk.DescriptorSet{
		voxel_gpu.descriptor_set,
		voxel_gpu.descriptor_set_rt,
		voxel_hiz.descriptor_set,
		voxel_entity_light.descriptor_set,
	}
	push_constants := VoxelPushConstants {
		view_projection_matrix = view_projection,
		camera_position        = camera_position,
		visible_chunk_offset   = frame_index * config.visible_capacity,
		batch_job_offset       = frame_index * config.coarse_visible_capacity,
		edit_job_offset        = frame_index * config.coarse_work_queue_slot_words,
		visible_chunk_capacity = config.visible_capacity,
	}
	vk.CmdBindDescriptorSets(command_buffer, .COMPUTE, app.computePipelineLayout, 0, 4, &bound_sets[0], 4, &dynamic_offsets[0])
	vk.CmdPushConstants(command_buffer, app.computePipelineLayout, {.COMPUTE}, 0, PUSH_CONSTANTS_SIZE, &push_constants)

	vk.CmdFillBuffer(command_buffer, voxel_entity_light.light_state.handle, state_offset, state_bytes, 0)
	vk.CmdFillBuffer(command_buffer, voxel_entity_light.light_id_table.handle, 0, voxel_entity_light.light_id_table.size, 0)
	vk.CmdFillBuffer(command_buffer, voxel_entity_light.light_grid_headers.handle, 0, voxel_entity_light.light_grid_headers.size, 0)
	entity_light_buffer_barrier(
		command_buffer,
		{.TRANSFER},
		{.TRANSFER_WRITE},
		{.COMPUTE_SHADER},
		{.SHADER_READ, .SHADER_WRITE},
	)

	{
		telemetry_begin_label(command_buffer, "light_collect_emitters")
		ZoneN("light_collect_emitters_record")
		collect_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, "light_collect_emitters")

		dynamic_count := voxel_entity_light.submitted_entity_count[frame_slot]
		if dynamic_count > 0 {
			vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.collect_dynamic_pipeline)
			vk.CmdDispatch(command_buffer, (dynamic_count + 63) / 64, 1, 1)
		}
		vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.collect_chunks_pipeline)
		vk.CmdDispatch(command_buffer, ENTITY_LIGHT_COLLECT_GRID_X, ENTITY_LIGHT_COLLECT_GRID_Y, ENTITY_LIGHT_COLLECT_GRID_Z)

		tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, collect_query)
		telemetry_end_label(command_buffer)
	}

	entity_light_memory_barrier(command_buffer, {.COMPUTE_SHADER}, {.SHADER_WRITE}, {.COMPUTE_SHADER}, {.SHADER_READ, .SHADER_WRITE})

	{
		telemetry_begin_label(command_buffer, "light_grid_build")
		ZoneN("light_grid_build_record")
		grid_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, "light_grid_build")

		instance_groups := (config.max_light_instances + 63) / 64
		vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.grid_count_pipeline)
		vk.CmdDispatch(command_buffer, instance_groups, 1, 1)

		entity_light_memory_barrier(command_buffer, {.COMPUTE_SHADER}, {.SHADER_WRITE}, {.COMPUTE_SHADER}, {.SHADER_READ, .SHADER_WRITE})

		vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.grid_allocate_pipeline)
		vk.CmdDispatch(command_buffer, ENTITY_LIGHT_ALLOCATE_GROUPS, 1, 1)

		entity_light_memory_barrier(command_buffer, {.COMPUTE_SHADER}, {.SHADER_WRITE}, {.COMPUTE_SHADER}, {.SHADER_READ, .SHADER_WRITE})

		vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.grid_scatter_pipeline)
		vk.CmdDispatch(command_buffer, instance_groups, 1, 1)

		tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, grid_query)
		telemetry_end_label(command_buffer)
	}

	entity_light_memory_barrier(command_buffer, {.COMPUTE_SHADER}, {.SHADER_WRITE}, {.COMPUTE_SHADER}, {.SHADER_READ, .SHADER_WRITE})

	group_count_x := (app.presentation.width + 7) / 8
	group_count_y := (app.presentation.height + 7) / 8

	{
		telemetry_begin_label(command_buffer, "light_direct_restir")
		ZoneN("light_direct_restir_record")
		restir_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, "light_direct_restir")

		vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.direct_initial_temporal_pipeline)
		vk.CmdDispatch(command_buffer, group_count_x, group_count_y, 1)

		if config.lighting_direct_restir {
			entity_light_memory_barrier(command_buffer, {.COMPUTE_SHADER}, {.SHADER_WRITE}, {.COMPUTE_SHADER}, {.SHADER_READ, .SHADER_WRITE})

			vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.direct_spatial_pipeline)
			vk.CmdDispatch(command_buffer, group_count_x, group_count_y, 1)
		}

		tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, restir_query)
		telemetry_end_label(command_buffer)
	}

	if config.lighting_direct_restir {
		entity_light_memory_barrier(command_buffer, {.COMPUTE_SHADER}, {.SHADER_WRITE}, {.COMPUTE_SHADER}, {.SHADER_READ, .SHADER_WRITE})

		{
			telemetry_begin_label(command_buffer, "light_direct_denoise")
			ZoneN("light_direct_denoise_record")
			denoise_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, "light_direct_denoise")

			for pass_index in 0 ..< 3 {
				vk.CmdBindPipeline(command_buffer, .COMPUTE, voxel_entity_light.direct_atrous_pipelines[pass_index])
				vk.CmdDispatch(command_buffer, group_count_x, group_count_y, 1)
				if pass_index < 2 {
					entity_light_memory_barrier(command_buffer, {.COMPUTE_SHADER}, {.SHADER_WRITE}, {.COMPUTE_SHADER}, {.SHADER_READ, .SHADER_WRITE})
				}
			}

			tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, denoise_query)
			telemetry_end_label(command_buffer)
		}
	}

	readback_barrier := vk.BufferMemoryBarrier2 {
		sType         = .BUFFER_MEMORY_BARRIER_2,
		srcStageMask  = {.COMPUTE_SHADER},
		srcAccessMask = {.SHADER_WRITE},
		dstStageMask  = {.TRANSFER},
		dstAccessMask = {.TRANSFER_READ},
		buffer        = voxel_entity_light.light_state.handle,
		offset        = state_offset,
		size          = state_bytes,
	}
	filtered_barrier := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		image            = voxel_entity_light.direct_filtered.image,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = 1, layerCount = 1},
		oldLayout        = .GENERAL,
		newLayout        = .GENERAL,
		srcStageMask     = {.COMPUTE_SHADER},
		srcAccessMask    = {.SHADER_WRITE},
		dstStageMask     = {.FRAGMENT_SHADER},
		dstAccessMask    = {.SHADER_READ},
	}
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = 1,
			pBufferMemoryBarriers    = &readback_barrier,
			imageMemoryBarrierCount  = 1,
			pImageMemoryBarriers     = &filtered_barrier,
		},
	)
	copy_region := vk.BufferCopy {
		srcOffset = state_offset,
		dstOffset = state_offset,
		size      = state_bytes,
	}
	vk.CmdCopyBuffer(command_buffer, voxel_entity_light.light_state.handle, voxel_entity_light.light_state_readback.handle, 1, &copy_region)

	voxel_entity_light.previous_camera_position = camera_position
	voxel_entity_light.history_valid = config.lighting_direct_restir
	voxel_entity_light.history_index = (voxel_entity_light.history_index + 1) % 2
	voxel_entity_light.frames_recorded += 1
}

@(private="file")
entity_light_screen_resources_create :: proc(width: u32, height: u32) {
	pixel_count := max(u64(width), 1) * max(u64(height), 1)
	reservoir_bytes := vk.DeviceSize(pixel_count * 4 * size_of(u32))

	voxel_entity_light.di_reservoirs_a = gpu_buffer_create(
		reservoir_bytes,
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/entity_light_reservoirs_a",
	)
	voxel_entity_light.di_reservoirs_b = gpu_buffer_create(
		reservoir_bytes,
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/entity_light_reservoirs_b",
	)
	voxel_entity_light.direct_radiance = rt_image_create(
		width,
		height,
		ENTITY_LIGHT_RADIANCE_FORMAT,
		ENTITY_LIGHT_IMAGE_USAGE,
		"vram/entity_light_direct_radiance",
	)
	voxel_entity_light.direct_filtered = rt_image_create(
		width,
		height,
		ENTITY_LIGHT_RADIANCE_FORMAT,
		ENTITY_LIGHT_IMAGE_USAGE,
		"vram/entity_light_direct_filtered",
	)
	entity_light_clear_screen_resources(reservoir_bytes)
}

@(private="file")
entity_light_screen_resources_destroy :: proc() {
	rt_image_destroy(&voxel_entity_light.direct_filtered)
	rt_image_destroy(&voxel_entity_light.direct_radiance)
	gpu_buffer_destroy(&voxel_entity_light.di_reservoirs_b)
	gpu_buffer_destroy(&voxel_entity_light.di_reservoirs_a)
}

@(private="file")
entity_light_clear_screen_resources :: proc(reservoir_bytes: vk.DeviceSize) {
	command_buffer := voxel_gpu.compute_command_buffers[0]
	vk_check(vk.ResetCommandBuffer(command_buffer, {}))
	vk_check(
		vk.BeginCommandBuffer(
			command_buffer,
			&vk.CommandBufferBeginInfo {
				sType = .COMMAND_BUFFER_BEGIN_INFO,
				flags = {.ONE_TIME_SUBMIT},
			},
		),
	)
	vk.CmdFillBuffer(command_buffer, voxel_entity_light.di_reservoirs_a.handle, 0, reservoir_bytes, 0)
	vk.CmdFillBuffer(command_buffer, voxel_entity_light.di_reservoirs_b.handle, 0, reservoir_bytes, 0)

	clear_value := vk.ClearColorValue{float32 = {0, 0, 0, 0}}
	clear_range := vk.ImageSubresourceRange{aspectMask = {.COLOR}, levelCount = 1, layerCount = 1}
	images := [2]vk.Image{voxel_entity_light.direct_radiance.image, voxel_entity_light.direct_filtered.image}
	for image in images {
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
	vk_check(vk.EndCommandBuffer(command_buffer))
	vk_check(
		vk.QueueSubmit2(
			app.queues[.Compute].queue,
			1,
			&vk.SubmitInfo2 {
				sType                  = .SUBMIT_INFO_2,
				commandBufferInfoCount = 1,
				pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
					sType         = .COMMAND_BUFFER_SUBMIT_INFO,
					commandBuffer = command_buffer,
				},
			},
			{},
		),
	)
	vk_check(vk.QueueWaitIdle(app.queues[.Compute].queue))
}

@(private="file")
entity_light_descriptor_set_write :: proc() {
	buffers := [ENTITY_LIGHT_DESCRIPTOR_BINDING_IMAGE_START]vk.Buffer {
		voxel_entity_light.light_state.handle,
		voxel_entity_light.light_instances.handle,
		voxel_entity_light.dynamic_entity_lights.handle,
		voxel_entity_light.light_id_table.handle,
		voxel_entity_light.light_grid_headers.handle,
		voxel_entity_light.light_grid_indices.handle,
		voxel_entity_light.di_reservoirs_a.handle,
		voxel_entity_light.di_reservoirs_b.handle,
	}
	buffer_infos: [ENTITY_LIGHT_DESCRIPTOR_BINDING_IMAGE_START]vk.DescriptorBufferInfo
	image_infos := [2]vk.DescriptorImageInfo {
		{imageView = voxel_entity_light.direct_radiance.view, imageLayout = .GENERAL},
		{imageView = voxel_entity_light.direct_filtered.view, imageLayout = .GENERAL},
	}
	writes: [ENTITY_LIGHT_DESCRIPTOR_SET_BINDING_COUNT]vk.WriteDescriptorSet
	for buffer, index in buffers {
		buffer_infos[index] = {
			buffer = buffer,
			offset = 0,
			range  = vk.DeviceSize(vk.WHOLE_SIZE),
		}
		writes[index] = {
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_entity_light.descriptor_set,
			dstBinding      = u32(index),
			dstArrayElement = 0,
			descriptorType  = .STORAGE_BUFFER,
			descriptorCount = 1,
			pBufferInfo     = &buffer_infos[index],
		}
	}
	for index in 0 ..< 2 {
		writes[ENTITY_LIGHT_DESCRIPTOR_BINDING_IMAGE_START + index] = {
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_entity_light.descriptor_set,
			dstBinding      = u32(ENTITY_LIGHT_DESCRIPTOR_BINDING_IMAGE_START + index),
			dstArrayElement = 0,
			descriptorType  = .STORAGE_IMAGE,
			descriptorCount = 1,
			pImageInfo      = &image_infos[index],
		}
	}
	vk.UpdateDescriptorSets(
		app.vkDevice,
		ENTITY_LIGHT_DESCRIPTOR_SET_BINDING_COUNT,
		raw_data(&writes),
		0,
		nil,
	)
}

@(private="file")
entity_light_pipelines_create :: proc() {
	voxel_entity_light.shader_module = load_shader_module("./entity_light.spv")
	voxel_entity_light.collect_dynamic_pipeline = entity_light_create_compute_pipeline(voxel_entity_light.shader_module, "light_collect_dynamic")
	voxel_entity_light.collect_chunks_pipeline = entity_light_create_compute_pipeline(voxel_entity_light.shader_module, "light_collect_chunks")
	voxel_entity_light.grid_count_pipeline = entity_light_create_compute_pipeline(voxel_entity_light.shader_module, "light_grid_count")
	voxel_entity_light.grid_allocate_pipeline = entity_light_create_compute_pipeline(voxel_entity_light.shader_module, "light_grid_allocate")
	voxel_entity_light.grid_scatter_pipeline = entity_light_create_compute_pipeline(voxel_entity_light.shader_module, "light_grid_scatter")
	voxel_entity_light.direct_initial_temporal_pipeline = entity_light_create_compute_pipeline(voxel_entity_light.shader_module, "light_direct_initial_temporal")
	voxel_entity_light.direct_spatial_pipeline = entity_light_create_compute_pipeline(voxel_entity_light.shader_module, "light_direct_spatial")
	atrous_entries := [3]cstring{"light_direct_atrous_1", "light_direct_atrous_2", "light_direct_atrous_3"}
	for entry_point, index in atrous_entries {
		voxel_entity_light.direct_atrous_pipelines[index] = entity_light_create_compute_pipeline(voxel_entity_light.shader_module, entry_point)
	}
}

@(private="file")
entity_light_create_compute_pipeline :: proc(shader_module: vk.ShaderModule, entry_point: cstring) -> (pipeline: vk.Pipeline) {
	stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = shader_module,
		pName  = entry_point,
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&pipeline,
		),
	)
	return pipeline
}

@(private="file")
entity_light_buffer_barrier :: proc(
	command_buffer: vk.CommandBuffer,
	source_stage: vk.PipelineStageFlags2,
	source_access: vk.AccessFlags2,
	destination_stage: vk.PipelineStageFlags2,
	destination_access: vk.AccessFlags2,
) {
	barriers := [3]vk.BufferMemoryBarrier2 {
		{
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = source_stage,
			srcAccessMask = source_access,
			dstStageMask  = destination_stage,
			dstAccessMask = destination_access,
			buffer        = voxel_entity_light.light_state.handle,
			offset        = 0,
			size          = vk.DeviceSize(vk.WHOLE_SIZE),
		},
		{
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = source_stage,
			srcAccessMask = source_access,
			dstStageMask  = destination_stage,
			dstAccessMask = destination_access,
			buffer        = voxel_entity_light.light_id_table.handle,
			offset        = 0,
			size          = vk.DeviceSize(vk.WHOLE_SIZE),
		},
		{
			sType         = .BUFFER_MEMORY_BARRIER_2,
			srcStageMask  = source_stage,
			srcAccessMask = source_access,
			dstStageMask  = destination_stage,
			dstAccessMask = destination_access,
			buffer        = voxel_entity_light.light_grid_headers.handle,
			offset        = 0,
			size          = vk.DeviceSize(vk.WHOLE_SIZE),
		},
	}
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType                    = .DEPENDENCY_INFO,
			bufferMemoryBarrierCount = len(barriers),
			pBufferMemoryBarriers    = &barriers[0],
		},
	)
}

@(private="file")
entity_light_memory_barrier :: proc(
	command_buffer: vk.CommandBuffer,
	source_stage: vk.PipelineStageFlags2,
	source_access: vk.AccessFlags2,
	destination_stage: vk.PipelineStageFlags2,
	destination_access: vk.AccessFlags2,
) {
	barrier := vk.MemoryBarrier2 {
		sType         = .MEMORY_BARRIER_2,
		srcStageMask  = source_stage,
		srcAccessMask = source_access,
		dstStageMask  = destination_stage,
		dstAccessMask = destination_access,
	}
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType              = .DEPENDENCY_INFO,
			memoryBarrierCount = 1,
			pMemoryBarriers    = &barrier,
		},
	)
}
