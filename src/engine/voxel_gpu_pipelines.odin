package engine

import vk "vendor:vulkan"

@(private)
voxel_gpu_init_pipelines_and_descriptors :: proc() {
	voxel_gpu.shader_module = load_shader_module("./voxel.spv")
	voxel_gpu.edit_shader_module = load_shader_module("./edit.spv")
	voxel_gpu.render_shader_module = load_shader_module("./render.spv")
	voxel_gpu.rt_shader_module = load_shader_module("./rt.spv")
	voxel_gpu.light_shader_module = load_shader_module("./light.spv")
	voxel_gpu.heavy_shader_module = load_shader_module("./heavy.spv")
	voxel_gpu.lod_shader_module = load_shader_module("./lod.spv")

	generation_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.shader_module,
		pName  = "generate_voxels",
	}
	packing_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.shader_module,
		pName  = "pack_chunk",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = generation_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.generation_pipeline,
		),
	)
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = packing_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.packing_pipeline,
		),
	)
	voxel_gpu.stamp_pipeline = create_compute_pipeline(voxel_gpu.shader_module, "stamp_chunk_voxels")

	build_queue_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.render_shader_module,
		pName  = "build_work_queue",
	}
	finalize_queue_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.render_shader_module,
		pName  = "finalize_work_queue",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = build_queue_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.build_work_queue_pipeline,
		),
	)
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = finalize_queue_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.finalize_work_queue_pipeline,
		),
	)
	voxel_gpu.build_work_queue_p2_chunks_pipeline = create_compute_pipeline(voxel_gpu.render_shader_module, "build_work_queue_p2_chunks")
	voxel_gpu.build_work_queue_p2_bricks_pipeline = create_compute_pipeline(voxel_gpu.render_shader_module, "build_work_queue_p2_bricks")
	voxel_gpu.finalize_work_queue_p2_pipeline = create_compute_pipeline(voxel_gpu.render_shader_module, "finalize_work_queue_p2")

	edit_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.edit_shader_module,
		pName  = "main",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = edit_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.edit_pipeline,
		),
	)

	build_heavy_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.heavy_shader_module,
		pName  = "build_heavy_queue",
	}
	finalize_heavy_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.heavy_shader_module,
		pName  = "finalize_heavy_queue",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = build_heavy_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.build_heavy_queue_pipeline,
		),
	)
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = finalize_heavy_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.finalize_heavy_queue_pipeline,
		),
	)
	voxel_gpu.build_heavy_queue_p2_chunks_pipeline = create_compute_pipeline(voxel_gpu.heavy_shader_module, "build_heavy_queue_p2_chunks")
	voxel_gpu.build_heavy_queue_p2_items_pipeline = create_compute_pipeline(voxel_gpu.heavy_shader_module, "build_heavy_queue_p2_items")
	voxel_gpu.finalize_heavy_queue_p2_pipeline = create_compute_pipeline(voxel_gpu.heavy_shader_module, "finalize_heavy_queue_p2")

	voxel_render_pipeline_create()

	lod_generate_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.lod_shader_module,
		pName  = "lod_generate",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = lod_generate_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.lod_generate_pipeline,
		),
	)
	voxel_gpu.coarse_stamp_pipeline = create_compute_pipeline(voxel_gpu.lod_shader_module, "lod_stamp_cells")
	coarse_build_queue_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.lod_shader_module,
		pName  = "build_coarse_work_queue",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = coarse_build_queue_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.coarse_build_queue_pipeline,
		),
	)
	coarse_finalize_queue_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.lod_shader_module,
		pName  = "finalize_coarse_work_queue",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = coarse_finalize_queue_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.coarse_finalize_queue_pipeline,
		),
	)
	voxel_gpu.coarse_build_queue_p2_chunks_pipeline = create_compute_pipeline(voxel_gpu.lod_shader_module, "build_coarse_work_queue_p2_chunks")
	voxel_gpu.coarse_build_queue_p2_regions_pipeline = create_compute_pipeline(voxel_gpu.lod_shader_module, "build_coarse_work_queue_p2_regions")
	voxel_gpu.coarse_finalize_queue_p2_pipeline = create_compute_pipeline(voxel_gpu.lod_shader_module, "finalize_coarse_work_queue_p2")

	light_seed_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.light_shader_module,
		pName  = "light_seed",
	}
	light_propagate_stage := vk.PipelineShaderStageCreateInfo {
		sType  = .PIPELINE_SHADER_STAGE_CREATE_INFO,
		stage  = {.COMPUTE},
		module = voxel_gpu.light_shader_module,
		pName  = "light_propagate",
	}
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = light_seed_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.light_seed_pipeline,
		),
	)
	vk_check(
		vk.CreateComputePipelines(
			app.vkDevice,
			{},
			1,
			&vk.ComputePipelineCreateInfo {
				sType  = .COMPUTE_PIPELINE_CREATE_INFO,
				stage  = light_propagate_stage,
				layout = app.computePipelineLayout,
			},
			nil,
			&voxel_gpu.light_propagate_pipeline,
		),
	)

	pool_sizes := [3]vk.DescriptorPoolSize {
		{type = .STORAGE_BUFFER, descriptorCount = DESCRIPTOR_SET_BINDING_COUNT},
		{type = .COMBINED_IMAGE_SAMPLER, descriptorCount = 2},
		{type = .UNIFORM_BUFFER_DYNAMIC, descriptorCount = 2},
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
			&voxel_gpu.descriptor_pool,
		),
	)
	set_layout := app.descriptorSetLayout
	vk_check(
		vk.AllocateDescriptorSets(
			app.vkDevice,
			&vk.DescriptorSetAllocateInfo {
				sType              = .DESCRIPTOR_SET_ALLOCATE_INFO,
				descriptorPool     = voxel_gpu.descriptor_pool,
				descriptorSetCount = 1,
				pSetLayouts        = &set_layout,
			},
			&voxel_gpu.descriptor_set,
		),
	)

	binding_buffers := [DESCRIPTOR_SET_BINDING_COUNT]vk.Buffer {
		0  = voxel_gpu.scratch.handle,
		1  = voxel_gpu.generation_jobs.handle,
		2  = voxel_gpu.occupancy_pool.handle,
		3  = voxel_gpu.material_plane_pool.handle,
		4  = voxel_gpu.chunk_headers.handle,
		5  = voxel_gpu.special_voxel_records.handle,
		6  = voxel_gpu.visible_chunks.handle,
		7  = voxel_gpu.block_registry.handle,
		10 = voxel_gpu.mesh_templates.handle,
		11 = voxel_gpu.template_vertices.handle,
		12 = voxel_gpu.template_triangles.handle,
		13 = voxel_gpu.edit_jobs.handle,
		14 = voxel_gpu.voxel_edits.handle,
		15 = voxel_gpu.edit_results.handle,
		16 = voxel_gpu.mirror_export_ring.handle,
		17 = voxel_gpu.work_queue.handle,
		18 = voxel_gpu.chunk_result_flags.handle,
		19 = voxel_gpu.template_uvs.handle,
		20 = voxel_gpu.mirror_heightmap_ring.handle,
		21 = voxel_gpu.target_highlight_ubo.handle,
		22 = voxel_gpu.biome_definitions.handle,
		23 = voxel_gpu.biome_noise_layers.handle,
		24 = voxel_gpu.biome_globals.handle,
		26 = voxel_gpu.chunk_grid.handle,
		27 = voxel_gpu.light_pool.handle if config.legacy_block_light else voxel_gpu.dummy_buffer.handle,
		28 = voxel_gpu.light_jobs.handle if config.legacy_block_light else voxel_gpu.dummy_buffer.handle,
		29 = voxel_gpu.heavy_templates.handle,
		30 = voxel_gpu.template_meshlets.handle,
		31 = voxel_gpu.heavy_queue_state.handle,
		32 = voxel_gpu.heavy_queue_items.handle,
		33 = voxel_gpu.template_colors.handle,
		34 = voxel_gpu.coarse_generation_jobs.handle,
		35 = voxel_gpu.coarse_occupancy_pool.handle,
		36 = voxel_gpu.coarse_material_pool.handle,
		37 = voxel_gpu.coarse_chunk_headers.handle,
		38 = voxel_gpu.coarse_visible_chunks.handle,
		39 = voxel_gpu.coarse_work_queue.handle,
		40 = voxel_gpu.light_emitter_definitions.handle,
		41 = voxel_gpu.chunk_emitter_masks.handle,
		42 = voxel_gpu.sparse_template_descriptors.handle,
		43 = voxel_gpu.sparse_bitmasks.handle,
		44 = voxel_gpu.sparse_palettes.handle,
		45 = voxel_gpu.sparse_color_indices.handle,
		46 = voxel_gpu.full_stamp_jobs.handle,
		47 = voxel_gpu.full_stamp_edits.handle,
		48 = voxel_gpu.coarse_stamp_jobs.handle,
		49 = voxel_gpu.coarse_stamp_cells.handle,
	}
	buffer_infos: [DESCRIPTOR_SET_BINDING_COUNT]vk.DescriptorBufferInfo
	writes: [DESCRIPTOR_SET_BINDING_COUNT]vk.WriteDescriptorSet
	write_count := 0
	for buffer, i in binding_buffers {
		if i == 8 || i == 9 do continue
		if i == 21 || i == 25 do continue
		buffer_infos[i] = {
			buffer = buffer,
			offset = 0,
			range  = vk.DeviceSize(vk.WHOLE_SIZE),
		}
		writes[write_count] = {
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_gpu.descriptor_set,
			dstBinding      = u32(i),
			dstArrayElement = 0,
			descriptorType  = .STORAGE_BUFFER,
			descriptorCount = 1,
			pBufferInfo     = &buffer_infos[i],
		}
		write_count += 1
	}

	image_infos := [2]vk.DescriptorImageInfo {
		{
			sampler     = voxel_gpu.texture_sampler,
			imageView   = voxel_gpu.albedo_palette_view,
			imageLayout = .SHADER_READ_ONLY_OPTIMAL,
		},
		{
			sampler     = voxel_gpu.texture_sampler,
			imageView   = voxel_gpu.pbr_dummy_view,
			imageLayout = .SHADER_READ_ONLY_OPTIMAL,
		},
	}
	buffer_infos[21] = {
		buffer = voxel_gpu.target_highlight_ubo.handle,
		offset = 0,
		range  = voxel_gpu.target_highlight_alignment,
	}
	writes[write_count] = {
		sType           = .WRITE_DESCRIPTOR_SET,
		dstSet          = voxel_gpu.descriptor_set,
		dstBinding      = 21,
		dstArrayElement = 0,
		descriptorType  = .UNIFORM_BUFFER_DYNAMIC,
		descriptorCount = 1,
		pBufferInfo     = &buffer_infos[21],
	}
	write_count += 1

	buffer_infos[25] = {
		buffer = voxel_gpu.light_globals_ubo.handle,
		offset = 0,
		range  = voxel_gpu.light_globals_alignment,
	}
	writes[write_count] = {
		sType           = .WRITE_DESCRIPTOR_SET,
		dstSet          = voxel_gpu.descriptor_set,
		dstBinding      = 25,
		dstArrayElement = 0,
		descriptorType  = .UNIFORM_BUFFER_DYNAMIC,
		descriptorCount = 1,
		pBufferInfo     = &buffer_infos[25],
	}
	write_count += 1
	for binding in 8 ..= 9 {
		writes[write_count] = {
			sType           = .WRITE_DESCRIPTOR_SET,
			dstSet          = voxel_gpu.descriptor_set,
			dstBinding      = u32(binding),
			dstArrayElement = 0,
			descriptorType  = .COMBINED_IMAGE_SAMPLER,
			descriptorCount = 1,
			pImageInfo      = &image_infos[binding - 8],
		}
		write_count += 1
	}
	vk.UpdateDescriptorSets(app.vkDevice, u32(write_count), raw_data(&writes), 0, nil)
}

@(private)
load_shader_module :: proc(path: string) -> (module: vk.ShaderModule) {
	shader_code := load_file(path, context.temp_allocator)
	vk_check(
		vk.CreateShaderModule(
			app.vkDevice,
			&vk.ShaderModuleCreateInfo {
				sType    = .SHADER_MODULE_CREATE_INFO,
				codeSize = len(shader_code),
				pCode    = cast(^u32)raw_data(shader_code),
			},
			nil,
			&module,
		),
	)
	return
}

@(private="file")
create_compute_pipeline :: proc(shader_module: vk.ShaderModule, entry_point: cstring) -> (pipeline: vk.Pipeline) {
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
	return
}
