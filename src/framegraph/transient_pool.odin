package framegraph

import "core:log"
import "core:slice"
import vma "shared:vma"
import vk "vendor:vulkan"

FNV1A_OFFSET_BASIS :: u64(14695981039346656037)
FNV1A_PRIME :: u64(1099511628211)

@(private="file")
Resource_Sort_Entry :: struct {
	physical_index: int,
	estimated_size: vk.DeviceSize,
}

@(private="file")
Pending_Transient_Allocation :: struct {
	physical_index:      int,
	key_hash:            u64,
	memory_requirements: vk.MemoryRequirements,
	vk_buffer:           vk.Buffer,
	vk_image:            vk.Image,
}

transient_pool_init :: proc(pool: ^Transient_Resource_Pool, config: Transient_Pool_Config) {
	if pool == nil {
		return
	}
	pool^ = Transient_Resource_Pool {
		config           = config,
		memory_blocks    = make([dynamic]Aliased_Memory_Block),
		cached_resources = make(map[u64]Cached_Transient_Resource),
		initialized      = true,
	}
}

transient_pool_destroy :: proc(pool: ^Transient_Resource_Pool) {
	if pool == nil || !pool.initialized {
		return
	}
	clear_pool_resources(pool)
	delete(pool.memory_blocks)
	delete(pool.cached_resources)
	pool^ = {}
}

transient_pool_invalidate :: proc(pool: ^Transient_Resource_Pool, new_extent: vk.Extent2D) {
	if pool == nil || !pool.initialized {
		return
	}
	clear_pool_resources(pool)
	pool.cached_extent = new_extent
	pool.generation += 1
}

transient_pool_plan_aliasing_cpu :: proc(
	frame_graph: ^Frame_Graph,
	allocator := context.temp_allocator,
) -> (
	blocks: [dynamic]Aliased_Memory_Block,
	unaliased_bytes: u64,
	aliased_bytes: u64,
) {
	blocks = make([dynamic]Aliased_Memory_Block, allocator)
	if frame_graph == nil {
		return
	}

	active_entries := make([dynamic]Resource_Sort_Entry, context.temp_allocator)
	defer delete(active_entries)

	for &physical_resource, physical_index in frame_graph.physical_resources {
		if !is_active_transient_resource(&physical_resource) {
			continue
		}
		unaliased_bytes += u64(physical_resource.estimated_size)
		append(
			&active_entries,
			Resource_Sort_Entry {
				physical_index = physical_index,
				estimated_size = physical_resource.estimated_size,
			},
		)
	}

	slice.sort_by(active_entries[:], proc(left, right: Resource_Sort_Entry) -> bool {
		if left.estimated_size != right.estimated_size {
			return left.estimated_size > right.estimated_size
		}
		return left.physical_index < right.physical_index
	})

	for entry in active_entries {
		physical_resource := &frame_graph.physical_resources[entry.physical_index]
		lifetime := [2]int{physical_resource.first_pass, physical_resource.last_pass}
		is_depth := physical_resource.kind == .Image && (.DEPTH in physical_resource.image_desc.aspect)
		chosen_block_index := find_compatible_block(
			blocks[:],
			physical_resource.kind,
			is_depth,
			physical_resource.estimated_size,
			1,
			physical_resource.memory_type_bits,
			lifetime,
		)

		if chosen_block_index == INVALID_BLOCK {
			occupied_ranges := make([dynamic][2]int, allocator)
			append(
				&blocks,
				Aliased_Memory_Block {
					kind             = physical_resource.kind,
					is_depth         = is_depth,
					size             = physical_resource.estimated_size,
					memory_type_bits = physical_resource.memory_type_bits,
					occupied_ranges  = occupied_ranges,
				},
			)
			chosen_block_index = len(blocks) - 1
		}

		physical_resource.backing_block_index = chosen_block_index
		append(&blocks[chosen_block_index].occupied_ranges, lifetime)
	}

	for block in blocks {
		aliased_bytes += u64(block.size)
	}

	return
}

transient_pool_allocate_frame_resources :: proc(
	pool: ^Transient_Resource_Pool,
	frame_graph: ^Frame_Graph,
) {
	if pool == nil || !pool.initialized || frame_graph == nil {
		return
	}

	for &block in pool.memory_blocks {
		clear(&block.occupied_ranges)
	}

	pending_allocations := make([dynamic]Pending_Transient_Allocation, context.temp_allocator)
	defer delete(pending_allocations)

	use_concurrent :=
		pool.config.has_async_compute &&
		pool.config.graphics_family != pool.config.compute_family
	queue_families := [2]u32{pool.config.graphics_family, pool.config.compute_family}
	sharing_mode: vk.SharingMode = .CONCURRENT if use_concurrent else .EXCLUSIVE
	queue_family_count: u32 = 2 if use_concurrent else 0
	queue_family_indices: [^]u32 = &queue_families[0] if use_concurrent else nil

	cache_overlap_detected := false
	for &physical_resource in frame_graph.physical_resources {
		if !is_active_transient_resource(&physical_resource) {
			continue
		}
		key_hash := compute_resource_key_hash(&physical_resource)
		if cached_resource, found := pool.cached_resources[key_hash]; found {
			lifetime := [2]int{physical_resource.first_pass, physical_resource.last_pass}
			if cached_resource.block_index < 0 || cached_resource.block_index >= len(pool.memory_blocks) {
				cache_overlap_detected = true
				break
			}
			block := &pool.memory_blocks[cached_resource.block_index]
			if has_range_overlap(block.occupied_ranges[:], lifetime) {
				cache_overlap_detected = true
				break
			}
			append(&block.occupied_ranges, lifetime)
			physical_resource.vk_buffer = cached_resource.vk_buffer
			physical_resource.vk_image = cached_resource.vk_image
			physical_resource.vk_image_view = cached_resource.vk_image_view
			physical_resource.backing_block_index = cached_resource.block_index
			if cached_resource.size > 0 {
				physical_resource.estimated_size = cached_resource.size
			}
		}
	}

	if cache_overlap_detected {
		log.infof("framegraph: transient pool cache overlap detected, invalidating pool (gen={})", pool.generation)
		if pool.config.on_before_invalidate != nil {
			pool.config.on_before_invalidate()
		}
		transient_pool_invalidate(pool, pool.cached_extent)
	}

	for &physical_resource, physical_index in frame_graph.physical_resources {
		if !is_active_transient_resource(&physical_resource) {
			continue
		}

		key_hash := compute_resource_key_hash(&physical_resource)
		if _, found := pool.cached_resources[key_hash]; found {
			continue
		}

		pending := Pending_Transient_Allocation {
			physical_index = physical_index,
			key_hash       = key_hash,
		}

		switch physical_resource.kind {
		case .Buffer:
			buffer_usage := physical_resource.buffer_desc.usage
			if pool.config.enable_buffer_device_address && (.STORAGE_BUFFER in buffer_usage) {
				buffer_usage += {.SHADER_DEVICE_ADDRESS}
			}
			buffer_create_info := vk.BufferCreateInfo {
				sType                 = .BUFFER_CREATE_INFO,
				size                  = physical_resource.buffer_desc.size,
				usage                 = buffer_usage,
				sharingMode           = sharing_mode,
				queueFamilyIndexCount = queue_family_count,
				pQueueFamilyIndices   = queue_family_indices,
			}
			check_vulkan_result(
				vk.CreateBuffer(pool.config.device, &buffer_create_info, nil, &pending.vk_buffer),
			)
			vk.GetBufferMemoryRequirements(
				pool.config.device,
				pending.vk_buffer,
				&pending.memory_requirements,
			)
		case .Image:
			mip_levels := max(physical_resource.image_desc.mip_levels, 1)
			array_layers := max(physical_resource.image_desc.array_layers, 1)
			depth := max(physical_resource.image_desc.extent.depth, 1)
			image_type: vk.ImageType = .D3 if depth > 1 else .D2
			is_depth := .DEPTH in physical_resource.image_desc.aspect
			image_flags: vk.ImageCreateFlags = {} if is_depth else {.ALIAS}

			image_create_info := vk.ImageCreateInfo {
				sType                 = .IMAGE_CREATE_INFO,
				flags                 = image_flags,
				imageType             = image_type,
				format                = physical_resource.image_desc.format,
				extent                = vk.Extent3D {
					width  = physical_resource.image_desc.extent.width,
					height = physical_resource.image_desc.extent.height,
					depth  = depth,
				},
				mipLevels             = mip_levels,
				arrayLayers           = array_layers,
				samples               = {._1},
				tiling                = .OPTIMAL,
				usage                 = physical_resource.image_desc.usage,
				sharingMode           = sharing_mode,
				queueFamilyIndexCount = queue_family_count,
				pQueueFamilyIndices   = queue_family_indices,
				initialLayout         = .UNDEFINED,
			}
			check_vulkan_result(
				vk.CreateImage(pool.config.device, &image_create_info, nil, &pending.vk_image),
			)
			vk.GetImageMemoryRequirements(
				pool.config.device,
				pending.vk_image,
				&pending.memory_requirements,
			)
		}

		append(&pending_allocations, pending)
	}

	slice.sort_by(pending_allocations[:], proc(left, right: Pending_Transient_Allocation) -> bool {
		if left.memory_requirements.size != right.memory_requirements.size {
			return left.memory_requirements.size > right.memory_requirements.size
		}
		if left.memory_requirements.alignment != right.memory_requirements.alignment {
			return left.memory_requirements.alignment > right.memory_requirements.alignment
		}
		return left.physical_index < right.physical_index
	})

	for pending in pending_allocations {
		physical_resource := &frame_graph.physical_resources[pending.physical_index]
		lifetime := [2]int{physical_resource.first_pass, physical_resource.last_pass}
		is_depth := physical_resource.kind == .Image && (.DEPTH in physical_resource.image_desc.aspect)
		chosen_block_index := find_compatible_block(
			pool.memory_blocks[:],
			physical_resource.kind,
			is_depth,
			pending.memory_requirements.size,
			pending.memory_requirements.alignment,
			pending.memory_requirements.memoryTypeBits,
			lifetime,
		)

		if chosen_block_index == INVALID_BLOCK {
			allocation_create_info := vma.AllocationCreateInfo {
				flags          = {.CAN_ALIAS},
				usage          = .UNKNOWN,
				requiredFlags  = {.DEVICE_LOCAL},
				preferredFlags = {.DEVICE_LOCAL},
				memoryTypeBits = pending.memory_requirements.memoryTypeBits,
			}
			allocation_info: vma.AllocationInfo
			new_allocation: vma.Allocation
			check_vulkan_result(
				vma.AllocateMemory(
					pool.config.allocator,
					pending.memory_requirements,
					allocation_create_info,
					&new_allocation,
					&allocation_info,
				),
			)
			log.infof(
				"framegraph: allocated transient block {} ({}, depth={}, {} bytes, memoryType={}, offset={})",
				len(pool.memory_blocks),
				physical_resource.kind,
				is_depth,
				allocation_info.size,
				allocation_info.memoryType,
				allocation_info.offset,
			)
			if pool.config.on_vram_alloc != nil {
				pool.config.on_vram_alloc(rawptr(new_allocation), u64(allocation_info.size))
			}

			occupied_ranges := make([dynamic][2]int)
			append(
				&pool.memory_blocks,
				Aliased_Memory_Block {
					allocation       = new_allocation,
					kind             = physical_resource.kind,
					is_depth         = is_depth,
					offset           = allocation_info.offset,
					alignment        = pending.memory_requirements.alignment,
					size             = max(allocation_info.size, pending.memory_requirements.size),
					memory_type_bits = u32(1) << allocation_info.memoryType,
					occupied_ranges  = occupied_ranges,
				},
			)
			chosen_block_index = len(pool.memory_blocks) - 1
			pool.aliased_bytes += u64(allocation_info.size)
		}

		block := &pool.memory_blocks[chosen_block_index]
		append(&block.occupied_ranges, lifetime)
		log.infof(
			"framegraph: bound transient resource '{}' ({}, {} bytes) -> block {} (offset={})",
			physical_resource.name,
			physical_resource.kind,
			pending.memory_requirements.size,
			chosen_block_index,
			block.offset,
		)

		vk_image_view: vk.ImageView
		switch physical_resource.kind {
		case .Buffer:
			check_vulkan_result(
				vma.BindBufferMemory(pool.config.allocator, block.allocation, pending.vk_buffer),
			)
		case .Image:
			check_vulkan_result(
				vma.BindImageMemory(pool.config.allocator, block.allocation, pending.vk_image),
			)
			vk_image_view = create_transient_image_view(
				pool.config.device,
				pending.vk_image,
				&physical_resource.image_desc,
			)
		}

		physical_resource.vk_buffer = pending.vk_buffer
		physical_resource.vk_image = pending.vk_image
		physical_resource.vk_image_view = vk_image_view
		physical_resource.backing_block_index = chosen_block_index
		physical_resource.estimated_size = pending.memory_requirements.size
		physical_resource.memory_type_bits = pending.memory_requirements.memoryTypeBits

		pool.cached_resources[pending.key_hash] = Cached_Transient_Resource {
			key_hash      = pending.key_hash,
			kind          = physical_resource.kind,
			block_index   = chosen_block_index,
			vk_buffer     = pending.vk_buffer,
			vk_image      = pending.vk_image,
			vk_image_view = vk_image_view,
			size          = pending.memory_requirements.size,
		}
		pool.unaliased_bytes += u64(pending.memory_requirements.size)
	}

	if len(pending_allocations) > 0 {
		pool.generation += 1
	}
}

@(private="file")
clear_pool_resources :: proc(pool: ^Transient_Resource_Pool) {
	for _, cached_resource in pool.cached_resources {
		if cached_resource.vk_image_view != 0 {
			vk.DestroyImageView(pool.config.device, cached_resource.vk_image_view, nil)
		}
		if cached_resource.vk_image != 0 {
			vk.DestroyImage(pool.config.device, cached_resource.vk_image, nil)
		}
		if cached_resource.vk_buffer != 0 {
			vk.DestroyBuffer(pool.config.device, cached_resource.vk_buffer, nil)
		}
	}
	clear(&pool.cached_resources)

	for &block in pool.memory_blocks {
		if pool.config.on_vram_free != nil && block.allocation != nil {
			pool.config.on_vram_free(rawptr(block.allocation))
		}
		if block.allocation != nil {
			vma.FreeMemory(pool.config.allocator, block.allocation)
		}
		delete(block.occupied_ranges)
	}
	clear(&pool.memory_blocks)

	pool.unaliased_bytes = 0
	pool.aliased_bytes = 0
}

@(private="file")
is_active_transient_resource :: proc(physical_resource: ^Physical_Resource) -> bool {
	return(
		!physical_resource.is_external &&
		physical_resource.first_pass >= 0 &&
		physical_resource.last_pass >= physical_resource.first_pass \
	)
}

@(private="file")
has_range_overlap :: proc(used_ranges: [][2]int, lifetime: [2]int) -> bool {
	for used_range in used_ranges {
		if !(used_range[1] < lifetime[0] || lifetime[1] < used_range[0]) {
			return true
		}
	}
	return false
}

@(private)
find_compatible_block :: proc(
	blocks: []Aliased_Memory_Block,
	kind: Resource_Kind,
	is_depth: bool,
	required_size: vk.DeviceSize,
	required_alignment: vk.DeviceSize,
	memory_type_bits: u32,
	lifetime: [2]int,
) -> int {
	for block, block_index in blocks {
		if block.kind != kind || block.is_depth != is_depth {
			continue
		}
		if (block.memory_type_bits & memory_type_bits) == 0 || block.size < required_size {
			continue
		}
		if required_alignment > 0 && (block.offset % required_alignment) != 0 {
			continue
		}
		if !has_range_overlap(block.occupied_ranges[:], lifetime) {
			return block_index
		}
	}
	return INVALID_BLOCK
}

@(private="file")
create_transient_image_view :: proc(
	device: vk.Device,
	image: vk.Image,
	image_desc: ^Image_Desc,
) -> vk.ImageView {
	mip_levels := max(image_desc.mip_levels, 1)
	array_layers := max(image_desc.array_layers, 1)
	depth := max(image_desc.extent.depth, 1)

	view_type: vk.ImageViewType = .D2
	if depth > 1 {
		view_type = .D3
	} else if array_layers > 1 {
		view_type = .D2_ARRAY
	}

	aspect_mask := image_desc.aspect
	if aspect_mask == {} {
		aspect_mask = {.COLOR}
	}

	image_view_create_info := vk.ImageViewCreateInfo {
		sType    = .IMAGE_VIEW_CREATE_INFO,
		image    = image,
		viewType = view_type,
		format   = image_desc.format,
		subresourceRange = vk.ImageSubresourceRange {
			aspectMask     = aspect_mask,
			baseMipLevel   = 0,
			levelCount     = mip_levels,
			baseArrayLayer = 0,
			layerCount     = array_layers,
		},
	}

	image_view: vk.ImageView
	check_vulkan_result(
		vk.CreateImageView(device, &image_view_create_info, nil, &image_view),
	)
	return image_view
}

@(private="file")
compute_resource_key_hash :: proc(physical_resource: ^Physical_Resource) -> u64 {
	hash := FNV1A_OFFSET_BASIS
	hash = fnv1a_mix_byte(hash, u8(physical_resource.kind))
	hash = fnv1a_mix_string(hash, physical_resource.name)

	switch physical_resource.kind {
	case .Buffer:
		hash = fnv1a_mix_u64(hash, u64(physical_resource.buffer_desc.size))
		hash = fnv1a_mix_u32(hash, transmute(u32)physical_resource.buffer_desc.usage)
	case .Image:
		hash = fnv1a_mix_u32(hash, physical_resource.image_desc.extent.width)
		hash = fnv1a_mix_u32(hash, physical_resource.image_desc.extent.height)
		hash = fnv1a_mix_u32(hash, physical_resource.image_desc.extent.depth)
		hash = fnv1a_mix_u32(hash, u32(physical_resource.image_desc.format))
		hash = fnv1a_mix_u32(hash, transmute(u32)physical_resource.image_desc.usage)
		hash = fnv1a_mix_u32(hash, transmute(u32)physical_resource.image_desc.aspect)
		hash = fnv1a_mix_u32(hash, physical_resource.image_desc.mip_levels)
		hash = fnv1a_mix_u32(hash, physical_resource.image_desc.array_layers)
	}

	return hash
}

@(private="file")
fnv1a_mix_byte :: proc(hash: u64, value: u8) -> u64 {
	result := hash ~ u64(value)
	return result * FNV1A_PRIME
}

@(private="file")
fnv1a_mix_u32 :: proc(hash: u64, value: u32) -> u64 {
	result := hash
	result = fnv1a_mix_byte(result, u8(value & 0xFF))
	result = fnv1a_mix_byte(result, u8((value >> 8) & 0xFF))
	result = fnv1a_mix_byte(result, u8((value >> 16) & 0xFF))
	result = fnv1a_mix_byte(result, u8((value >> 24) & 0xFF))
	return result
}

@(private="file")
fnv1a_mix_u64 :: proc(hash: u64, value: u64) -> u64 {
	result := hash
	result = fnv1a_mix_u32(result, u32(value & 0xFFFFFFFF))
	result = fnv1a_mix_u32(result, u32((value >> 32) & 0xFFFFFFFF))
	return result
}

@(private="file")
fnv1a_mix_string :: proc(hash: u64, text: string) -> u64 {
	result := fnv1a_mix_u64(hash, u64(len(text)))
	for byte_value in transmute([]u8)text {
		result = fnv1a_mix_byte(result, byte_value)
	}
	return result
}

@(private="file")
check_vulkan_result :: proc(
	result: vk.Result,
	expression := #caller_expression,
	location := #caller_location,
) {
	if result != .SUCCESS {
		log.panicf("framegraph: Vulkan error: {} ({})", result, expression, location = location)
	}
}
