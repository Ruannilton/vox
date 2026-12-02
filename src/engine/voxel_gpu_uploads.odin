package engine

import "core:c"
import "core:log"
import "core:mem"
import tracy "../../vendor/tracy"
import vma "shared:vma"
import vk "vendor:vulkan"

@(private)
voxel_gpu_init_uploads :: proc() {
	if voxel_assets.loaded {
		upload_asset_templates()
		upload_asset_registry()
		upload_asset_textures()
	} else {
		upload_builtin_templates()
		upload_block_registry()
		upload_palette_textures()
	}

	upload_sparse_template_pools()
	upload_biome_tables()
}

@(private="file")
upload_asset_templates :: proc() {
	if len(voxel_assets.templates) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.templates),
			vk.DeviceSize(len(voxel_assets.templates) * size_of(MeshTemplate)),
			voxel_gpu.mesh_templates.handle,
		)
	}
	if len(voxel_assets.vertices) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.vertices),
			vk.DeviceSize(len(voxel_assets.vertices) * size_of([4]f32)),
			voxel_gpu.template_vertices.handle,
		)
	}
	if len(voxel_assets.triangles) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.triangles),
			vk.DeviceSize(len(voxel_assets.triangles) * size_of(u32)),
			voxel_gpu.template_triangles.handle,
		)
	}
	if len(voxel_assets.uvs) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.uvs),
			vk.DeviceSize(len(voxel_assets.uvs) * size_of([2]f32)),
			voxel_gpu.template_uvs.handle,
		)
	}
	if len(voxel_assets.heavy_templates) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.heavy_templates),
			vk.DeviceSize(len(voxel_assets.heavy_templates) * size_of(HeavyTemplate)),
			voxel_gpu.heavy_templates.handle,
		)
	}
	if len(voxel_assets.meshlets) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.meshlets),
			vk.DeviceSize(len(voxel_assets.meshlets) * size_of(TemplateMeshlet)),
			voxel_gpu.template_meshlets.handle,
		)
	}
	if len(voxel_assets.colors) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.colors),
			vk.DeviceSize(len(voxel_assets.colors) * size_of(u32)),
			voxel_gpu.template_colors.handle,
		)
	}
}

@(private="file")
upload_asset_registry :: proc() {
	upload_to_device_buffer(
		&voxel_assets.registry,
		size_of(voxel_assets.registry),
		voxel_gpu.block_registry.handle,
	)
}

@(private="file")
upload_sparse_template_pools :: proc() {
	descriptors_size := vk.DeviceSize(MESH_TEMPLATE_CAPACITY * size_of(SparseTemplateDescriptor))
	voxel_gpu.sparse_template_descriptors = gpu_buffer_create(descriptors_size, {.STORAGE_BUFFER, .TRANSFER_DST}, "vram/sparse_template_descriptors")
	upload_to_device_buffer(&voxel_assets.sparse_descriptors, descriptors_size, voxel_gpu.sparse_template_descriptors.handle)

	voxel_gpu.sparse_bitmasks = gpu_buffer_create(
		vk.DeviceSize(max(len(voxel_assets.sparse_bitmasks) * size_of(u32), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/sparse_bitmasks",
	)
	if len(voxel_assets.sparse_bitmasks) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.sparse_bitmasks),
			vk.DeviceSize(len(voxel_assets.sparse_bitmasks) * size_of(u32)),
			voxel_gpu.sparse_bitmasks.handle,
		)
	}

	voxel_gpu.sparse_palettes = gpu_buffer_create(
		vk.DeviceSize(max(len(voxel_assets.sparse_palettes) * size_of(u32), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/sparse_palettes",
	)
	if len(voxel_assets.sparse_palettes) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.sparse_palettes),
			vk.DeviceSize(len(voxel_assets.sparse_palettes) * size_of(u32)),
			voxel_gpu.sparse_palettes.handle,
		)
	}

	voxel_gpu.sparse_color_indices = gpu_buffer_create(
		vk.DeviceSize(max(len(voxel_assets.sparse_colors) * size_of(u8), 16)),
		{.STORAGE_BUFFER, .TRANSFER_DST},
		"vram/sparse_color_indices",
	)
	if len(voxel_assets.sparse_colors) > 0 {
		upload_to_device_buffer(
			raw_data(voxel_assets.sparse_colors),
			vk.DeviceSize(len(voxel_assets.sparse_colors) * size_of(u8)),
			voxel_gpu.sparse_color_indices.handle,
		)
	}

	log.infof(
		"VS-26: pools sparse publicados — {} descritores | {} words bitmask | {} cores | {} índices",
		MESH_TEMPLATE_CAPACITY,
		len(voxel_assets.sparse_bitmasks),
		len(voxel_assets.sparse_palettes),
		len(voxel_assets.sparse_colors),
	)
}

@(private="file")
upload_biome_tables :: proc() {
	upload_to_device_buffer(
		raw_data(&voxel_biomes.biomes),
		vk.DeviceSize(MAX_BIOMES * size_of(BiomeDefinition)),
		voxel_gpu.biome_definitions.handle,
	)
	upload_to_device_buffer(
		raw_data(&voxel_biomes.layers),
		vk.DeviceSize(MAX_BIOME_LAYERS_TOTAL * size_of(BiomeNoiseLayer)),
		voxel_gpu.biome_noise_layers.handle,
	)
	upload_to_device_buffer(
		&voxel_biomes.globals,
		vk.DeviceSize(size_of(BiomeGlobals)),
		voxel_gpu.biome_globals.handle,
	)
}

@(private="file")
upload_asset_textures :: proc() {
	ZoneN("assets_texture_decode")
	voxel_assets.texture_mip_chain = texture_mip_chain_generate(
		voxel_assets.texture_pixels,
		voxel_assets.texture_width,
		voxel_assets.texture_height,
		voxel_assets.texture_layers,
		config.texture_max_mip_levels,
		config.texture_mipmaps,
	)
	texture_mip_chain_log("JSON", &voxel_assets.texture_mip_chain)
	upload_albedo_and_dummy_textures(&voxel_assets.texture_mip_chain)
}

@(private="file")
upload_builtin_templates :: proc() {
	cube_tris, plant_tris: [12]u32
	for t, i in BUILTIN_CUBE_TRIANGLES {
		cube_tris[i] = pack_template_triangle(t[0], t[1], t[2], t[3])
	}
	for t, i in BUILTIN_PLANT_TRIANGLES {
		plant_tris[i] = pack_template_triangle(t[0], t[1], t[2], t[3])
	}

	cube_verts := BUILTIN_CUBE_VERTICES
	plant_verts := BUILTIN_PLANT_VERTICES

	cube_uvs: [24][2]f32 = {
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{1, 0},
		{1, 1},
		{0, 1},
		{0, 0},
		{0, 1},
		{1, 0},
		{1, 1},
	}
	plant_uvs := [8][2]f32{{0, 0}, {1, 0}, {1, 1}, {0, 1}, {0, 0}, {1, 0}, {1, 1}, {0, 1}}
	log.assert(validate_template(cube_verts[:], cube_tris[:]), "template cubo inválido")
	log.assert(validate_template(plant_verts[:], plant_tris[:4]), "template planta inválido")
	log.assert(validate_template_uvs(1, cube_uvs[:]), "UVs do template cubo fora de [0,1]²")
	log.assert(validate_template_uvs(2, plant_uvs[:]), "UVs do template planta fora de [0,1]²")

	templates := [3]MeshTemplate {
		{uv_offset = NO_TEMPLATE_UV_OFFSET},
		{
			vertex_offset   = 0,
			vertex_count    = 24,
			triangle_offset = 0,
			triangle_count  = 12,
			worst_case_tris = compute_worst_case_tris(cube_tris[:]),
			flags           = TEMPLATE_FLAG_HAS_FLUSH_FACES | TEMPLATE_FLAG_FULL_CUBE,
			uv_offset       = 0,
		},
		{
			vertex_offset   = 24,
			vertex_count    = 8,
			triangle_offset = 12,
			triangle_count  = 4,
			worst_case_tris = compute_worst_case_tris(plant_tris[:4]),
			flags           = 0,
			uv_offset       = 24,
		},
	}

	vertices: [32][4]f32
	for v, i in cube_verts do vertices[i] = {v[0], v[1], v[2], 0}
	for v, i in plant_verts do vertices[24 + i] = {v[0], v[1], v[2], 0}
	triangles: [16]u32
	copy(triangles[0:12], cube_tris[:])
	copy(triangles[12:16], plant_tris[:4])
	uvs: [32][2]f32
	copy(uvs[0:24], cube_uvs[:])
	copy(uvs[24:32], plant_uvs[:])

	upload_to_device_buffer(&templates, size_of(templates), voxel_gpu.mesh_templates.handle)
	upload_to_device_buffer(&vertices, size_of(vertices), voxel_gpu.template_vertices.handle)
	upload_to_device_buffer(&triangles, size_of(triangles), voxel_gpu.template_triangles.handle)
	upload_to_device_buffer(&uvs, size_of(uvs), voxel_gpu.template_uvs.handle)
}

@(private="file")
upload_block_registry :: proc() {
	registry: [BLOCK_REGISTRY_CAPACITY]BlockDefinition

	registry[1] = BlockDefinition {
		mesh_template_index = 1,
		albedo_faces        = {2, 2, 1, 2, 2, 2},
	}
	registry[2] = BlockDefinition {
		mesh_template_index = 1,
		albedo_faces        = {2, 2, 2, 2, 2, 2},
	}
	registry[3] = BlockDefinition {
		mesh_template_index = 1,
		albedo_faces        = {3, 3, 3, 3, 3, 3},
	}

	registry[4] = BlockDefinition {
		mesh_template_index = 2,
		flags               = BLOCK_DEFINITION_FLAG_TRANSPARENT | BLOCK_DEFINITION_FLAG_NON_SOLID,
		albedo_faces        = {4, 4, 4, 4, 4, 4},
	}
	upload_to_device_buffer(&registry, size_of(registry), voxel_gpu.block_registry.handle)
	log.infof(
		"VS-21 fallback grama albedo_faces FACE_NORMALS(+X,-X,+Y,-Y,+Z,-Z) = {} (camadas: 1=grama, 2=terra)",
		registry[1].albedo_faces,
	)
}

@(private="file")
gpu_image_2d_array_create :: proc(
	width, height, layers, mip_levels: u32,
	name: cstring,
) -> (
	image: vk.Image,
	allocation: vma.Allocation,
) {
	families := [2]u32{app.queues[.Graphics].familyIndex, app.queues[.Compute].familyIndex}
	image_info := vk.ImageCreateInfo {
		sType       = .IMAGE_CREATE_INFO,
		imageType   = .D2,
		format      = .R8G8B8A8_UNORM,
		extent      = {width = width, height = height, depth = 1},
		mipLevels   = mip_levels,
		arrayLayers = layers,
		samples     = {._1},
		tiling      = .OPTIMAL,
		usage       = {.SAMPLED, .TRANSFER_DST, .TRANSFER_SRC},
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
		vma.CreateImage(app.vmaAllocator, image_info, allocation_create_info, &image, &allocation, &allocation_info),
	)
	tracing_vram_alloc(rawptr(allocation), c.size_t(allocation_info.size))
	return
}

@(private="file")
gpu_image_2d_array_view_create :: proc(image: vk.Image, layers, mip_levels: u32) -> (view: vk.ImageView) {
	vk_check(
		vk.CreateImageView(
			app.vkDevice,
			&vk.ImageViewCreateInfo {
				sType            = .IMAGE_VIEW_CREATE_INFO,
				image            = image,
				viewType         = .D2_ARRAY,
				format           = .R8G8B8A8_UNORM,
				subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
			},
			nil,
			&view,
		),
	)
	return
}

@(private="file")
upload_to_device_image :: proc(
	pixels: rawptr,
	size: vk.DeviceSize,
	dst: vk.Image,
	levels: []Texture_Mip_Level_Info,
	layers: u32,
) {
	mip_levels := u32(len(levels))
	assert(mip_levels >= 1 && mip_levels <= TEXTURE_MIP_LEVELS_CAP)

	staging, staging_mapped := gpu_buffer_create_host(size, {.TRANSFER_SRC})
	mem.copy(staging_mapped, pixels, int(size))
	defer gpu_buffer_destroy(&staging)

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

	to_transfer := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		image            = dst,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
		oldLayout        = .UNDEFINED,
		newLayout        = .TRANSFER_DST_OPTIMAL,
		srcStageMask     = {},
		srcAccessMask    = {},
		dstStageMask     = {.COPY},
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

	regions: [TEXTURE_MIP_LEVELS_CAP]vk.BufferImageCopy
	for level_index in 0 ..< mip_levels {
		level_info := levels[level_index]
		regions[level_index] = vk.BufferImageCopy {
			bufferOffset = vk.DeviceSize(level_info.offset),
			imageSubresource = {
				aspectMask     = {.COLOR},
				mipLevel       = level_index,
				baseArrayLayer = 0,
				layerCount     = layers,
			},
			imageExtent = {width = level_info.width, height = level_info.height, depth = 1},
		}
	}
	vk.CmdCopyBufferToImage(command_buffer, staging.handle, dst, .TRANSFER_DST_OPTIMAL, mip_levels, &regions[0])

	to_read := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		image            = dst,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
		oldLayout        = .TRANSFER_DST_OPTIMAL,
		newLayout        = .SHADER_READ_ONLY_OPTIMAL,
		srcStageMask     = {.COPY},
		srcAccessMask    = {.TRANSFER_WRITE},
		dstStageMask     = {.ALL_COMMANDS},
		dstAccessMask    = {.SHADER_READ},
	}
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType                   = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers    = &to_read,
		},
	)
	vk_check(vk.EndCommandBuffer(command_buffer))

	submit_info := vk.SubmitInfo2 {
		sType                  = .SUBMIT_INFO_2,
		commandBufferInfoCount = 1,
		pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
			sType         = .COMMAND_BUFFER_SUBMIT_INFO,
			commandBuffer = command_buffer,
		},
	}
	vk_check(gpu_queue_submit2(.Compute, &submit_info))
	gpu_device_wait_idle()
}

@(private="file")
upload_palette_textures :: proc() {
	LAYER :: ALBEDO_PALETTE_LAYER_SIZE
	LAYERS :: ALBEDO_PALETTE_LAYERS

	colors: [LAYERS][3]u8
	for &color in colors do color = {128, 128, 128}
	colors[0] = {0, 0, 0}
	colors[1] = {89, 191, 64}
	colors[2] = {128, 89, 51}
	colors[3] = {140, 140, 148}
	colors[4] = {60, 160, 60}

	mip0_pixels := make([]u8, LAYERS * LAYER * LAYER * 4, context.allocator)
	defer delete(mip0_pixels)
	for layer_index in 0 ..< LAYERS {
		layer_base := layer_index * LAYER * LAYER * 4
		layer_color := colors[layer_index]
		for texel_index in 0 ..< LAYER * LAYER {
			pixel_offset := layer_base + texel_index * 4
			mip0_pixels[pixel_offset + 0] = layer_color[0]
			mip0_pixels[pixel_offset + 1] = layer_color[1]
			mip0_pixels[pixel_offset + 2] = layer_color[2]
			mip0_pixels[pixel_offset + 3] = 255
		}
	}

	voxel_assets.texture_width = LAYER
	voxel_assets.texture_height = LAYER
	voxel_assets.texture_layers = LAYERS
	voxel_assets.texture_mip_chain = texture_mip_chain_generate(
		mip0_pixels,
		LAYER,
		LAYER,
		LAYERS,
		config.texture_max_mip_levels,
		config.texture_mipmaps,
	)
	texture_mip_chain_log("built-in", &voxel_assets.texture_mip_chain)
	upload_albedo_and_dummy_textures(&voxel_assets.texture_mip_chain)
}

@(private="file")
upload_albedo_and_dummy_textures :: proc(chain: ^Texture_Mip_Chain) {
	voxel_gpu.albedo_mip_levels = chain.level_count

	voxel_gpu.albedo_palette_image, voxel_gpu.albedo_palette_allocation =
		gpu_image_2d_array_create(chain.width, chain.height, chain.layers, chain.level_count, "vram/albedo_palette")
	voxel_gpu.albedo_palette_view = gpu_image_2d_array_view_create(
		voxel_gpu.albedo_palette_image,
		chain.layers,
		chain.level_count,
	)

	voxel_gpu.pbr_dummy_image, voxel_gpu.pbr_dummy_allocation = gpu_image_2d_array_create(1, 1, 1, 1, "vram/pbr_dummy")
	voxel_gpu.pbr_dummy_view = gpu_image_2d_array_view_create(voxel_gpu.pbr_dummy_image, 1, 1)

	voxel_gpu.texture_sampler = create_block_texture_sampler(chain.level_count)

	{
		ZoneN("assets_texture_mip_upload")
		upload_to_device_image(
			raw_data(chain.pixels),
			vk.DeviceSize(chain.total_bytes),
			voxel_gpu.albedo_palette_image,
			chain.levels[:chain.level_count],
			chain.layers,
		)
	}

	black := [4]u8{0, 0, 0, 255}
	dummy_levels := [1]Texture_Mip_Level_Info {
		{width = 1, height = 1, offset = 0, size = 4},
	}
	upload_to_device_image(&black, vk.DeviceSize(4), voxel_gpu.pbr_dummy_image, dummy_levels[:], 1)
}

@(private="file")
create_block_texture_sampler :: proc(mip_levels: u32) -> (sampler: vk.Sampler) {
	min_filter: vk.Filter = .NEAREST
	mipmap_mode: vk.SamplerMipmapMode = .NEAREST
	max_lod: f32 = 0.0
	mip_lod_bias: f32 = 0.0
	anisotropy_enable: b32 = false
	max_anisotropy: f32 = 1.0

	if config.texture_mipmaps {
		switch config.texture_filter {
		case .TRILINEAR:
			min_filter = .LINEAR
			mipmap_mode = .LINEAR
		case .NEAREST_MIP_LINEAR:
			min_filter = .NEAREST
			mipmap_mode = .LINEAR
		case .NEAREST:
			min_filter = .NEAREST
			mipmap_mode = .NEAREST
		}
		effective_levels := max(u32(1), mip_levels)
		max_lod = f32(effective_levels - 1)
		mip_lod_bias = clamp(config.texture_lod_bias, -app.device_max_sampler_lod_bias, app.device_max_sampler_lod_bias)

		if config.texture_anisotropy > 1 {
			if app.device_sampler_anisotropy_supported {
				anisotropy_enable = true
				max_anisotropy = min(f32(config.texture_anisotropy), app.device_max_sampler_anisotropy)
			} else {
				log.warnf(
					"VS-29: anisotropia solicitada ({}) mas samplerAnisotropy indisponível no device; usando anisotropyEnable=false",
					config.texture_anisotropy,
				)
			}
		}
	}

	sampler_info := vk.SamplerCreateInfo {
		sType            = .SAMPLER_CREATE_INFO,
		magFilter        = .NEAREST,
		minFilter        = min_filter,
		mipmapMode       = mipmap_mode,
		addressModeU     = .REPEAT,
		addressModeV     = .REPEAT,
		addressModeW     = .REPEAT,
		mipLodBias       = mip_lod_bias,
		anisotropyEnable = anisotropy_enable,
		maxAnisotropy    = max_anisotropy,
		minLod           = 0.0,
		maxLod           = max_lod,
	}
	vk_check(vk.CreateSampler(app.vkDevice, &sampler_info, nil, &sampler))

	log.infof(
		"VS-29 sampler criado: magFilter=NEAREST minFilter={} mipmapMode={} minLod={:.1f} maxLod={:.1f} mipLodBias={:.2f} anisotropyEnable={} maxAnisotropy={:.1f}",
		min_filter,
		mipmap_mode,
		sampler_info.minLod,
		sampler_info.maxLod,
		sampler_info.mipLodBias,
		bool(sampler_info.anisotropyEnable),
		sampler_info.maxAnisotropy,
	)
	return sampler
}
