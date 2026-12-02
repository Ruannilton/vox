package engine

import "core:log"
import "core:mem"
import vk "vendor:vulkan"

debug_validate_run :: proc(ve: ^VoxelEngine) {
	debug_readback_validate(ve)
}

@(private)
debug_texture_parity :: proc() {
	chain := &voxel_assets.texture_mip_chain
	if chain.level_count == 0 || len(chain.pixels) == 0 {
		log.error("DEBUG TEXTURE PARITY FALHOU: cadeia de mipmaps CPU vazia")
		return
	}

	mip_levels := chain.level_count
	layers := chain.layers
	total_size := vk.DeviceSize(chain.total_bytes)
	readback, mapped := gpu_buffer_create_host(total_size, {.TRANSFER_DST})
	defer gpu_buffer_destroy(&readback)

	to_src := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		image            = voxel_gpu.albedo_palette_image,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
		oldLayout        = .SHADER_READ_ONLY_OPTIMAL,
		newLayout        = .TRANSFER_SRC_OPTIMAL,
		srcStageMask     = {.ALL_COMMANDS},
		srcAccessMask    = {.SHADER_READ},
		dstStageMask     = {.COPY},
		dstAccessMask    = {.TRANSFER_READ},
	}
	back_to_read := vk.ImageMemoryBarrier2 {
		sType            = .IMAGE_MEMORY_BARRIER_2,
		image            = voxel_gpu.albedo_palette_image,
		subresourceRange = {aspectMask = {.COLOR}, levelCount = mip_levels, layerCount = layers},
		oldLayout        = .TRANSFER_SRC_OPTIMAL,
		newLayout        = .SHADER_READ_ONLY_OPTIMAL,
		srcStageMask     = {.COPY},
		srcAccessMask    = {.TRANSFER_READ},
		dstStageMask     = {.ALL_COMMANDS},
		dstAccessMask    = {.SHADER_READ},
	}

	regions: [TEXTURE_MIP_LEVELS_CAP]vk.BufferImageCopy
	for level_index in 0 ..< mip_levels {
		level_info := chain.levels[level_index]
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
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType                   = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers    = &to_src,
		},
	)
	vk.CmdCopyImageToBuffer(
		command_buffer,
		voxel_gpu.albedo_palette_image,
		.TRANSFER_SRC_OPTIMAL,
		readback.handle,
		mip_levels,
		&regions[0],
	)
	vk.CmdPipelineBarrier2(
		command_buffer,
		&vk.DependencyInfo {
			sType                   = .DEPENDENCY_INFO,
			imageMemoryBarrierCount = 1,
			pImageMemoryBarriers    = &back_to_read,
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
	gpu_queue_wait_idle(.Compute)

	gpu_pixels := (cast([^]u8)mapped)[:int(chain.total_bytes)]
	total_errors: u64 = 0
	for level_index in 0 ..< mip_levels {
		level_info := chain.levels[level_index]
		start_offset := int(level_info.offset)
		end_offset := start_offset + int(level_info.size)
		cpu_level_slice := chain.pixels[start_offset:end_offset]
		gpu_level_slice := gpu_pixels[start_offset:end_offset]

		level_errors: u64 = 0
		for byte_index in 0 ..< len(cpu_level_slice) {
			if gpu_level_slice[byte_index] != cpu_level_slice[byte_index] {
				level_errors += 1
			}
		}
		cpu_hash := texture_mip_fnv1a_64(cpu_level_slice)
		gpu_hash := texture_mip_fnv1a_64(gpu_level_slice)
		total_errors += level_errors
		if level_errors == 0 {
			log.infof(
				"DEBUG TEXTURE PARITY OK [mip {}]: {}x{}x{} ({} bytes) fnv1a_64=0x{:016x}",
				level_index,
				level_info.width,
				level_info.height,
				layers,
				level_info.size,
				gpu_hash,
			)
		} else {
			log.errorf(
				"DEBUG TEXTURE PARITY FALHOU [mip {}]: {} bytes divergentes de {} (cpu=0x{:016x} gpu=0x{:016x})",
				level_index,
				level_errors,
				level_info.size,
				cpu_hash,
				gpu_hash,
			)
		}
	}

	source_label := "JSON" if voxel_assets.loaded else "built-in"
	if total_errors == 0 {
		log.infof(
			"DEBUG TEXTURE PARITY OK ({}): {} níveis, {}x{}x{} camadas, {} bytes totais, 0 bytes divergentes",
			source_label,
			mip_levels,
			chain.width,
			chain.height,
			layers,
			chain.total_bytes,
		)
	} else {
		log.errorf(
			"DEBUG TEXTURE PARITY FALHOU ({}): {} bytes divergentes de {}",
			source_label,
			total_errors,
			chain.total_bytes,
		)
	}
}

@(private)
debug_texture_validate :: proc() {
	debug_texture_parity()
}

@(private)
debug_readback_decode_voxels :: proc(
	ve: ^VoxelEngine,
	chunk_coord: ChunkCoordinate,
	local_voxels: [][3]i32,
	tag: string,
) {
	record, found := ve.active_chunks[chunk_coord]
	if !found || record.state == .GENERATING || record.state == .EMPTY {
		log.infof("DEBUG VOXEL {}: chunk {} ausente/gerando/vazio", tag, chunk_coord)
		return
	}
	slot := record.storage_slot_index

	header_size := vk.DeviceSize(size_of(ChunkHeader))
	planes_size := vk.DeviceSize(MATERIAL_WORDS_PER_CHUNK * size_of(u32))
	total := header_size + planes_size
	readback, mapped := gpu_buffer_create_host(total, {.TRANSFER_DST})
	defer gpu_buffer_destroy(&readback)

	gpu_device_wait_idle()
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
	copies := [2]vk.BufferCopy {
		{srcOffset = vk.DeviceSize(slot) * header_size, dstOffset = 0, size = header_size},
		{
			srcOffset = vk.DeviceSize(slot) * planes_size,
			dstOffset = header_size,
			size      = planes_size,
		},
	}
	vk.CmdCopyBuffer(cmd, voxel_gpu.chunk_headers.handle, readback.handle, 1, &copies[0])
	vk.CmdCopyBuffer(cmd, voxel_gpu.material_plane_pool.handle, readback.handle, 1, &copies[1])
	vk_check(vk.EndCommandBuffer(cmd))
	submit_info := vk.SubmitInfo2 {
		sType                  = .SUBMIT_INFO_2,
		commandBufferInfoCount = 1,
		pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
			sType         = .COMMAND_BUFFER_SUBMIT_INFO,
			commandBuffer = cmd,
		},
	}
	vk_check(gpu_queue_submit2(.Compute, &submit_info))
	gpu_device_wait_idle()

	header := cast(^ChunkHeader)mapped
	planes := cast([^]u32)mem.ptr_offset(cast(^u8)mapped, int(header_size))
	for lv in local_voxels {
		brick_idx := int(lv.x / 4 + 8 * (lv.z / 4 + 8 * (lv.y / 2)))
		bit_idx := int(lv.x % 4 + 4 * (lv.z % 4 + 4 * (lv.y % 2)))
		palette_index: u32 = 0
		for plane in 0 ..< header.plane_count {
			word := planes[int(plane) * BRICKS_PER_CHUNK + brick_idx]
			palette_index |= ((word >> uint(bit_idx)) & 1) << plane
		}
		clamped := min(palette_index, max(header.palette_size, 1) - 1)
		log.infof(
			"DEBUG VOXEL {}: chunk {} voxel {} -> id {} (palette_size={}, planes={}, flags={})",
			tag,
			chunk_coord,
			lv,
			header.palette[clamped],
			header.palette_size,
			header.plane_count,
			header.flags,
		)
	}
}

@(private)
debug_mirror_parity :: proc(ve: ^VoxelEngine, chunk_coord: ChunkCoordinate) {
	page, found := ve.mirror.pages[chunk_coord]
	if !found || page.state != .MATERIALIZED {
		log.warnf("DEBUG MIRROR PARITY: chunk {} sem página materializada", chunk_coord)
		return
	}
	record, active := ve.active_chunks[chunk_coord]
	if !active || record.state == .GENERATING || record.state == .EMPTY {
		log.warnf("DEBUG MIRROR PARITY: chunk {} ausente/gerando/vazio", chunk_coord)
		return
	}
	slot := record.storage_slot_index

	header_size := vk.DeviceSize(size_of(ChunkHeader))
	planes_size := vk.DeviceSize(MATERIAL_WORDS_PER_CHUNK * size_of(u32))
	total := header_size + planes_size
	readback, mapped := gpu_buffer_create_host(total, {.TRANSFER_DST})
	defer gpu_buffer_destroy(&readback)

	gpu_device_wait_idle()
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
	copies := [2]vk.BufferCopy {
		{srcOffset = vk.DeviceSize(slot) * header_size, dstOffset = 0, size = header_size},
		{
			srcOffset = vk.DeviceSize(slot) * planes_size,
			dstOffset = header_size,
			size      = planes_size,
		},
	}
	vk.CmdCopyBuffer(cmd, voxel_gpu.chunk_headers.handle, readback.handle, 1, &copies[0])
	vk.CmdCopyBuffer(cmd, voxel_gpu.material_plane_pool.handle, readback.handle, 1, &copies[1])
	vk_check(vk.EndCommandBuffer(cmd))
	submit_info := vk.SubmitInfo2 {
		sType                  = .SUBMIT_INFO_2,
		commandBufferInfoCount = 1,
		pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
			sType         = .COMMAND_BUFFER_SUBMIT_INFO,
			commandBuffer = cmd,
		},
	}
	vk_check(gpu_queue_submit2(.Compute, &submit_info))
	gpu_device_wait_idle()

	header := cast(^ChunkHeader)mapped
	planes := cast([^]u32)mem.ptr_offset(cast(^u8)mapped, int(header_size))
	divergences := 0
	for y in 0 ..< CHUNK_SIZE {
		for z in 0 ..< CHUNK_SIZE {
			for x in 0 ..< CHUNK_SIZE {
				brick_idx := x / 4 + 8 * (z / 4 + 8 * (y / 2))
				bit_idx := x % 4 + 4 * (z % 4 + 4 * (y % 2))
				palette_index: u32 = 0
				for plane in 0 ..< header.plane_count {
					word := planes[int(plane) * BRICKS_PER_CHUNK + brick_idx]
					palette_index |= ((word >> uint(bit_idx)) & 1) << plane
				}
				clamped := min(palette_index, max(header.palette_size, 1) - 1)
				gpu_id := header.palette[clamped]
				mirror_idx := u32(y) | (u32(z) << 5) | (u32(x) << 10)
				if u32(page.ids[mirror_idx]) != gpu_id {
					divergences += 1
				}
			}
		}
	}
	if divergences == 0 {
		log.infof(
			"DEBUG MIRROR PARITY OK: chunk {} — 32768 voxels GPU == mirror (edit_seq {})",
			chunk_coord,
			page.edit_seq,
		)
	} else {
		log.errorf(
			"DEBUG MIRROR PARITY FALHOU: chunk {} — {} divergências",
			chunk_coord,
			divergences,
		)
	}
}

@(private="file")
debug_readback_validate :: proc(ve: ^VoxelEngine) {
	coord: ChunkCoordinate
	record: ChunkRecord
	page: ^MirrorChunkPage
	found := false

	for c, r in ve.active_chunks {
		p, ok := ve.mirror.pages[c]
		if r.state != .GENERATING &&
		   ok &&
		   p.state == .MATERIALIZED &&
		   c.y * CHUNK_SIZE <= 1 &&
		   (c.y + 1) * CHUNK_SIZE > 0 {
			coord, record, page, found = c, r, p, true
			break
		}
	}
	if !found {
		for c, r in ve.active_chunks {
			p, ok := ve.mirror.pages[c]
			if r.state != .GENERATING && ok && p.state == .MATERIALIZED {
				coord, record, page, found = c, r, p, true
				break
			}
		}
	}
	if !found {
		for c, r in ve.active_chunks {
			if r.state != .GENERATING {
				coord, record, found = c, r, true
				break
			}
		}
	}
	if !found {
		log.warn("DEBUG READBACK: nenhum chunk concluído para inspecionar")
		return
	}
	slot := record.storage_slot_index

	{
		vertex_count := 32
		uv_count := 0
		if voxel_assets.loaded {
			vertex_count = len(voxel_assets.vertices)
			uv_count = len(voxel_assets.uvs)
		}
		vtx_size := vk.DeviceSize(vertex_count * 4 * size_of(f32))
		uv_size := vk.DeviceSize(uv_count * 2 * size_of(f32))
		rb_size := vtx_size + uv_size
		vtx_rb, vtx_mapped := gpu_buffer_create_host(rb_size, {.TRANSFER_DST})
		gpu_device_wait_idle()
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
		vk.CmdCopyBuffer(
			cmd,
			voxel_gpu.template_vertices.handle,
			vtx_rb.handle,
			1,
			&vk.BufferCopy{size = vtx_size},
		)

		if uv_size > 0 {
			uv_copy := vk.BufferCopy {
				dstOffset = vtx_size,
				size      = uv_size,
			}
			vk.CmdCopyBuffer(cmd, voxel_gpu.template_uvs.handle, vtx_rb.handle, 1, &uv_copy)
		}
		vk_check(vk.EndCommandBuffer(cmd))
		submit_info := vk.SubmitInfo2 {
			sType                  = .SUBMIT_INFO_2,
			commandBufferInfoCount = 1,
			pCommandBufferInfos    = &vk.CommandBufferSubmitInfo {
				sType         = .COMMAND_BUFFER_SUBMIT_INFO,
				commandBuffer = cmd,
			},
		}
		vk_check(gpu_queue_submit2(.Compute, &submit_info))
		gpu_device_wait_idle()

		gpu_vertices := cast([^][4]f32)vtx_mapped
		vtx_errors := 0
		if voxel_assets.loaded {
			for v, i in voxel_assets.vertices {
				if gpu_vertices[i] != v {vtx_errors += 1}
			}
		} else {
			for v, i in BUILTIN_CUBE_VERTICES {
				if gpu_vertices[i].xyz != v {vtx_errors += 1}
			}
			for v, i in BUILTIN_PLANT_VERTICES {
				if gpu_vertices[24 + i].xyz != v {vtx_errors += 1}
			}
		}
		if vtx_errors == 0 {
			if voxel_assets.loaded {
				log.infof(
					"DEBUG READBACK OK: template_vertices ({} vértices, stride 16) == assets JSON",
					vertex_count,
				)
			} else {
				log.info(
					"DEBUG READBACK OK: template_vertices (32 vértices, stride 16) == built-ins (cubo 24 + planta 8)",
				)
			}
		} else {
			log.errorf(
				"DEBUG READBACK FALHOU: template_vertices — {} vértices divergentes",
				vtx_errors,
			)
		}

		if uv_size > 0 {
			gpu_uvs := cast([^][2]f32)mem.ptr_offset(cast(^u8)vtx_mapped, int(vtx_size))
			uv_errors := 0
			for uv, i in voxel_assets.uvs {
				if gpu_uvs[i] != uv {uv_errors += 1}
			}
			if uv_errors == 0 {
				log.infof(
					"DEBUG READBACK OK: template_uvs ({} UVs, stride 8) == assets JSON",
					uv_count,
				)
			} else {
				log.errorf("DEBUG READBACK FALHOU: template_uvs — {} UVs divergentes", uv_errors)
			}
		}
		gpu_buffer_destroy(&vtx_rb)
	}

	header_size := vk.DeviceSize(size_of(ChunkHeader))
	occupancy_size := vk.DeviceSize(OCCUPANCY_WORDS_PER_CHUNK * size_of(u32))
	planes_size := vk.DeviceSize(MATERIAL_WORDS_PER_CHUNK * size_of(u32))
	total := header_size + occupancy_size + planes_size

	readback, readback_mapped := gpu_buffer_create_host(total, {.TRANSFER_DST})
	defer gpu_buffer_destroy(&readback)

	gpu_device_wait_idle()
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
	copies := [3]vk.BufferCopy {
		{
			srcOffset = vk.DeviceSize(slot) * header_size,
			dstOffset = 0,
			size      = header_size,
		},
		{
			srcOffset = vk.DeviceSize(slot) * occupancy_size,
			dstOffset = header_size,
			size      = occupancy_size,
		},
		{
			srcOffset = vk.DeviceSize(slot) * planes_size,
			dstOffset = header_size + occupancy_size,
			size      = planes_size,
		},
	}
	src_buffers := [3]vk.Buffer {
		voxel_gpu.chunk_headers.handle,
		voxel_gpu.occupancy_pool.handle,
		voxel_gpu.material_plane_pool.handle,
	}
	for i in 0 ..< 3 {
		vk.CmdCopyBuffer(cmd, src_buffers[i], readback.handle, 1, &copies[i])
	}
	vk_check(vk.EndCommandBuffer(cmd))
	cmd_info := vk.CommandBufferSubmitInfo {
		sType         = .COMMAND_BUFFER_SUBMIT_INFO,
		commandBuffer = cmd,
	}
	submit_info := vk.SubmitInfo2 {
		sType                  = .SUBMIT_INFO_2,
		commandBufferInfoCount = 1,
		pCommandBufferInfos    = &cmd_info,
	}
	vk_check(gpu_queue_submit2(.Compute, &submit_info))
	gpu_device_wait_idle()

	header := cast(^ChunkHeader)readback_mapped
	occupancy := cast([^]u32)mem.ptr_offset(cast(^u8)readback_mapped, int(header_size))
	planes := cast([^]u32)mem.ptr_offset(
		cast(^u8)readback_mapped,
		int(header_size + occupancy_size),
	)

	errors := 0
	solid := 0
	dense_checked := false
	if page != nil && page.state == .MATERIALIZED {
		dense_checked = true
		for y in 0 ..< CHUNK_SIZE {
			for z in 0 ..< CHUNK_SIZE {
				for x in 0 ..< CHUNK_SIZE {
					brick_idx := x / 4 + 8 * (z / 4 + 8 * (y / 2))
					bit_idx := x % 4 + 4 * (z % 4 + 4 * (y % 2))
					palette_index: u32 = 0
					for plane in 0 ..< header.plane_count {
						word := planes[int(plane) * BRICKS_PER_CHUNK + brick_idx]
						palette_index |= ((word >> uint(bit_idx)) & 1) << plane
					}
					clamped := min(palette_index, max(header.palette_size, 1) - 1)
					decoded := header.palette[clamped]
					if decoded != 0 do solid += 1

					mi := u32(y) | (u32(z) << 5) | (u32(x) << 10)
					if u32(page.ids[mi]) != decoded {
						errors += 1
					} else if mirror_bit_test(page.solid[:], mi) != block_is_solid(decoded) {
						errors += 1
					}
					solid_word := occupancy[SOLID_WORD_BASE + brick_idx]
					if ((solid_word >> uint(bit_idx)) & 1 != 0) != block_is_solid(decoded) {
						errors += 1
					}
				}
			}
		}
	} else {
		log.info(
			"DEBUG READBACK: chunk sem página MATERIALIZED no mirror — checagem denso pulada (invariantes estruturais mantidas)",
		)
	}

	if header.palette[0] != 0 {
		errors += 1
		log.errorf("DEBUG READBACK: palette[0] = {} (invariante AR violada)", header.palette[0])
	}
	if dense_checked {
		if errors == 0 {
			log.infof(
				"DEBUG READBACK OK: chunk {} slot {} — packed == mirror denso ({} voxels, {} sólidos, paleta {}, planos {}, flags {})",
				coord,
				slot,
				CHUNK_VOXEL_COUNT,
				solid,
				header.palette_size,
				header.plane_count,
				header.flags,
			)
		} else {
			log.errorf(
				"DEBUG READBACK FALHOU: chunk {} slot {} — {} divergências packed×denso",
				coord,
				slot,
				errors,
			)
		}
	} else if errors == 0 {
		log.infof(
			"DEBUG READBACK OK: chunk {} slot {} — invariantes estruturais (paleta {}, planos {}, flags {})",
			coord,
			slot,
			header.palette_size,
			header.plane_count,
			header.flags,
		)
	} else {
		log.errorf(
			"DEBUG READBACK FALHOU: chunk {} slot {} — {} divergências estruturais",
			coord,
			slot,
			errors,
		)
	}
}
