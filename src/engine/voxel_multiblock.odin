package engine

import "core:sync"
import "core:time"
import vpack "../vpack"

MULTIBLOCK_HANDLE_INVALID :: MultiblockHandle {
	index      = max(u32),
	generation = 0,
}
STRUCTURE_HANDLER_INVALID :: StructureHandlerId(max(u32))

StructureHandlerId :: distinct u32

MultiblockHandle :: struct {
	index:      u32,
	generation: u32,
}

AabbI32 :: struct {
	min_point: [3]i32,
	max_point: [3]i32,
}

MultiblockEventKind :: enum u8 {
	SPAWNED,
	VOXEL_BROKEN,
	VOXEL_REPLACED,
	TICK,
}

MultiblockEvent :: struct {
	kind:         MultiblockEventKind,
	handle:       MultiblockHandle,
	world_voxel:  [3]i32,
	old_block_id: u16,
	new_block_id: u16,
}

MultiblockVoxelEntry :: struct {
	world_voxel: [3]i32,
	block_id:    u16,
}

MultiblockContext :: struct {
	engine:           ^VoxelEngine,
	handle:           MultiblockHandle,
	definition_index: u32,
	anchor:           [3]i32,
	rotation_yaw:     u32,
	instance_seed:    u32,
	is_generating:    bool,
	emit_buffer:      ^[dynamic]MultiblockVoxelEntry,
}

StructureGenerateProc :: #type proc(ctx: ^MultiblockContext)
StructureEventProc :: #type proc(ctx: ^MultiblockContext, event: MultiblockEvent)
StructureUnloadProc :: #type proc(ctx: ^MultiblockContext)

StructureHandler :: struct {
	on_generate: StructureGenerateProc,
	on_event:    StructureEventProc,
	on_unload:   StructureUnloadProc,
}

MultiblockHeader :: struct {
	generation:          u32,
	active:              bool,
	definition_index:    u32,
	handler_id:          StructureHandlerId,
	event_mask:          u32,
	flags:               u32,
	anchor:              [3]i32,
	rotation_yaw:        u32,
	instance_seed:       u32,
	cell_coord:          [2]i32,
	has_cell_coord:      bool,
	bounds:              AabbI32,
	voxel_count:         u32,
	active_chunk_count:  u32,
	next_tick_ms:        u64,
	tick_interval_ms:    u32,
	state_words:         [4]u64,
	state_blob:          []u8,
	occupancy_bits:      [dynamic]u64,
	local_blocks:        map[[3]i32]u16,
	intersecting_chunks: [dynamic]ChunkCoordinate,
}

CellBlueprint :: struct {
	has_structure:       bool,
	definition_index:    u32,
	anchor:              [3]i32,
	rotation_yaw:        u32,
	instance_seed:       u32,
	bounds:              AabbI32,
	voxels:              [dynamic]MultiblockVoxelEntry,
	full_stamps:         map[ChunkCoordinate][dynamic]u32,
	coarse_stamps:       map[ChunkCoordinate][dynamic]u32,
	intersecting_chunks: [dynamic]ChunkCoordinate,
}

PendingVoxelMutation :: struct {
	world_voxel: [3]i32,
	block_id:    u16,
}

MultiblockRegistry :: struct {
	initialized:             bool,
	mutex:                   sync.Mutex,
	init_tick:               time.Tick,
	instances:               [dynamic]MultiblockHeader,
	free_indices:            [dynamic]u32,
	voxel_to_mb:             map[[3]i32]MultiblockHandle,
	chunk_to_mbs:            map[ChunkCoordinate][dynamic]MultiblockHandle,
	active_chunks_set:       map[ChunkCoordinate]struct{},
	pending_chunk_mutations: map[ChunkCoordinate][dynamic]PendingVoxelMutation,
	cell_blueprints:         map[[2]i32]CellBlueprint,
	cell_to_handle:          map[[2]i32]MultiblockHandle,
	event_queue:             [dynamic]MultiblockEvent,
	handlers:                [dynamic]StructureHandler,
	handler_names:           map[string]StructureHandlerId,
	bfs_queue:               [dynamic][3]i32,
	bfs_visited:             map[[3]i32]struct{},
	active_instance_count:   i64,
	pending_mutation_count:  i64,
}

@(private="file")
PendingUnloadCallback :: struct {
	on_unload:          StructureUnloadProc,
	multiblock_context: MultiblockContext,
}

multiblock_init :: proc(voxel_engine: ^VoxelEngine) {
	registry := &voxel_engine.multiblock
	registry^ = MultiblockRegistry {
		initialized             = true,
		init_tick               = time.tick_now(),
		instances               = make([dynamic]MultiblockHeader),
		free_indices            = make([dynamic]u32),
		voxel_to_mb             = make(map[[3]i32]MultiblockHandle),
		chunk_to_mbs            = make(map[ChunkCoordinate][dynamic]MultiblockHandle),
		active_chunks_set       = make(map[ChunkCoordinate]struct{}),
		pending_chunk_mutations = make(map[ChunkCoordinate][dynamic]PendingVoxelMutation),
		cell_blueprints         = make(map[[2]i32]CellBlueprint),
		cell_to_handle          = make(map[[2]i32]MultiblockHandle),
		event_queue             = make([dynamic]MultiblockEvent),
		handlers                = make([dynamic]StructureHandler),
		handler_names           = make(map[string]StructureHandlerId),
		bfs_queue               = make([dynamic][3]i32),
		bfs_visited             = make(map[[3]i32]struct{}),
	}
}

multiblock_destroy :: proc(voxel_engine: ^VoxelEngine) {
	registry := &voxel_engine.multiblock
	if !registry.initialized do return

	for &header in registry.instances {
		multiblock_free_header_storage(&header)
	}
	delete(registry.instances)
	delete(registry.free_indices)
	delete(registry.voxel_to_mb)

	for _, handles in registry.chunk_to_mbs {
		delete(handles)
	}
	delete(registry.chunk_to_mbs)
	delete(registry.active_chunks_set)

	for _, mutations in registry.pending_chunk_mutations {
		delete(mutations)
	}
	delete(registry.pending_chunk_mutations)

	for _, &blueprint in registry.cell_blueprints {
		multiblock_free_blueprint_storage(&blueprint)
	}
	delete(registry.cell_blueprints)
	delete(registry.cell_to_handle)
	delete(registry.event_queue)
	delete(registry.handlers)
	delete(registry.handler_names)
	delete(registry.bfs_queue)
	delete(registry.bfs_visited)

	registry^ = {}
}

multiblock_register_handler :: proc(
	voxel_engine: ^VoxelEngine,
	name: string,
	handler: StructureHandler,
) -> StructureHandlerId {
	registry := &voxel_engine.multiblock
	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	defer tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	if existing_id, found := registry.handler_names[name]; found {
		registry.handlers[int(existing_id)] = handler
		return existing_id
	}
	handler_id := StructureHandlerId(len(registry.handlers))
	append(&registry.handlers, handler)
	registry.handler_names[name] = handler_id
	return handler_id
}

multiblock_emit_voxel :: proc(ctx: ^MultiblockContext, relative_offset: [3]i32, block_id: u16) {
	if ctx == nil || !ctx.is_generating || ctx.emit_buffer == nil || block_id == 0 do return
	append(ctx.emit_buffer, MultiblockVoxelEntry {
		world_voxel = ctx.anchor + relative_offset,
		block_id    = block_id,
	})
}

multiblock_spawn :: proc(
	voxel_engine: ^VoxelEngine,
	definition_index: u32,
	anchor: [3]i32,
	rotation_yaw: u32,
	instance_seed: u32,
	handler_override: StructureHandlerId = STRUCTURE_HANDLER_INVALID,
) -> MultiblockHandle {
	registry := &voxel_engine.multiblock
	if !registry.initialized do return MULTIBLOCK_HANDLE_INVALID

	definition: StructureDefinition
	has_definition := int(definition_index) < len(voxel_assets.structure_definitions)
	if has_definition {
		definition = voxel_assets.structure_definitions[definition_index]
	}

	resolved_handler_id := handler_override
	generate_proc: StructureGenerateProc = nil

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	if resolved_handler_id == STRUCTURE_HANDLER_INVALID && int(definition_index) < len(voxel_assets.structure_handlers) {
		handler_name := voxel_assets.structure_handlers[definition_index]
		if handler_name != "" {
			if registered_id, found := registry.handler_names[handler_name]; found {
				resolved_handler_id = registered_id
			}
		}
	}
	if resolved_handler_id != STRUCTURE_HANDLER_INVALID && int(resolved_handler_id) < len(registry.handlers) {
		generate_proc = registry.handlers[int(resolved_handler_id)].on_generate
	}
	tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	emitted_voxels := make([dynamic]MultiblockVoxelEntry, context.temp_allocator)
	if has_definition && definition.kind == vpack.STRUCTURE_KIND_STATIC {
		multiblock_emit_static_voxels(definition, anchor, rotation_yaw, &emitted_voxels)
	} else if generate_proc != nil {
		generate_context := MultiblockContext {
			engine           = voxel_engine,
			handle           = MULTIBLOCK_HANDLE_INVALID,
			definition_index = definition_index,
			anchor           = anchor,
			rotation_yaw     = rotation_yaw,
			instance_seed    = instance_seed,
			is_generating    = true,
			emit_buffer      = &emitted_voxels,
		}
		generate_proc(&generate_context)
	}

	immediate_edits := make([dynamic]PendingVoxelMutation, context.temp_allocator)

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	handle := multiblock_create_instance_locked(
		registry,
		definition_index,
		resolved_handler_id,
		definition.event_mask,
		definition.flags,
		definition.tick_interval_ms,
		anchor,
		rotation_yaw,
		instance_seed,
		{},
		false,
		emitted_voxels[:],
	)
	if handle != MULTIBLOCK_HANDLE_INVALID {
		for entry in emitted_voxels {
			chunk_coord, _ := voxel_chunk_and_index(entry.world_voxel)
			if chunk_coord in registry.active_chunks_set {
				append(&immediate_edits, PendingVoxelMutation{entry.world_voxel, entry.block_id})
			} else {
				multiblock_record_pending_mutation_locked(registry, chunk_coord, entry.world_voxel, entry.block_id)
			}
		}
	}
	tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	for edit in immediate_edits {
		ve_request_voxel_edit_internal(voxel_engine, edit.world_voxel, u32(edit.block_id))
	}
	return handle
}

multiblock_set_voxel :: proc(
	voxel_engine: ^VoxelEngine,
	handle: MultiblockHandle,
	world_voxel: [3]i32,
	block_id: u16,
) -> bool {
	registry := &voxel_engine.multiblock
	if !registry.initialized do return false

	chunk_coord, _ := voxel_chunk_and_index(world_voxel)
	emit_immediately := false

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	header := multiblock_get_header_locked(registry, handle)
	if header == nil {
		tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)
		return false
	}

	if block_id == 0 {
		if _, exists := header.local_blocks[world_voxel]; exists {
			delete_key(&header.local_blocks, world_voxel)
			if header.voxel_count > 0 {
				header.voxel_count -= 1
			}
			multiblock_set_occupancy_bit(header, world_voxel, false)
			if owner, has_owner := registry.voxel_to_mb[world_voxel]; has_owner && owner == handle {
				delete_key(&registry.voxel_to_mb, world_voxel)
			}
		}
	} else {
		_, existed := header.local_blocks[world_voxel]
		header.local_blocks[world_voxel] = block_id
		if !existed {
			header.voxel_count += 1
		}
		if !multiblock_aabb_contains(header.bounds, world_voxel) {
			multiblock_expand_bounds_and_rebuild_occupancy(header, world_voxel)
		} else {
			multiblock_set_occupancy_bit(header, world_voxel, true)
		}
		registry.voxel_to_mb[world_voxel] = handle
		multiblock_ensure_chunk_link_locked(registry, header, handle, chunk_coord)
	}

	if chunk_coord in registry.active_chunks_set {
		emit_immediately = true
	} else {
		multiblock_record_pending_mutation_locked(registry, chunk_coord, world_voxel, block_id)
	}
	tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	if emit_immediately {
		ve_request_voxel_edit_internal(voxel_engine, world_voxel, u32(block_id))
	}
	return true
}

multiblock_remove_voxel :: proc(
	voxel_engine: ^VoxelEngine,
	handle: MultiblockHandle,
	world_voxel: [3]i32,
) -> bool {
	return multiblock_set_voxel(voxel_engine, handle, world_voxel, 0)
}

multiblock_get_voxel :: proc(
	voxel_engine: ^VoxelEngine,
	handle: MultiblockHandle,
	world_voxel: [3]i32,
) -> (block_id: u16, found: bool) {
	registry := &voxel_engine.multiblock
	if !registry.initialized do return 0, false

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	defer tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	header := multiblock_get_header_locked(registry, handle)
	if header == nil do return 0, false
	return header.local_blocks[world_voxel]
}

multiblock_header_state :: proc(
	voxel_engine: ^VoxelEngine,
	handle: MultiblockHandle,
) -> (state_words: ^[4]u64, ok: bool) {
	registry := &voxel_engine.multiblock
	if !registry.initialized do return nil, false

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	defer tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	header := multiblock_get_header_locked(registry, handle)
	if header == nil do return nil, false
	return &header.state_words, true
}

multiblock_palette_block :: proc(definition_index: u32, key: string) -> (block_id: u16, ok: bool) {
	if int(definition_index) >= len(voxel_assets.structure_definitions) do return 0, false
	definition := voxel_assets.structure_definitions[definition_index]
	start := int(definition.palette_offset)
	end := start + int(definition.palette_count)
	if end > len(voxel_assets.structure_palette_entries) do return 0, false
	for index in start ..< end {
		entry := voxel_assets.structure_palette_entries[index]
		entry_key := string(entry.key[:min(int(entry.key_length), len(entry.key))])
		if entry_key == key {
			return u16(entry.block_id), true
		}
	}
	return 0, false
}

multiblock_param :: proc(definition_index: u32, key: string, default_value: f32) -> f32 {
	if int(definition_index) >= len(voxel_assets.structure_definitions) do return default_value
	definition := voxel_assets.structure_definitions[definition_index]
	start := int(definition.param_offset)
	end := start + int(definition.param_count)
	if end > len(voxel_assets.structure_params) do return default_value
	for index in start ..< end {
		param := voxel_assets.structure_params[index]
		param_key := string(param.key[:min(int(param.key_length), len(param.key))])
		if param_key == key {
			return param.value
		}
	}
	return default_value
}

multiblock_schedule_tick :: proc(voxel_engine: ^VoxelEngine, handle: MultiblockHandle, delay_ms: u32) {
	registry := &voxel_engine.multiblock
	if !registry.initialized do return

	now_ms := multiblock_now_ms(registry)
	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	defer tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	header := multiblock_get_header_locked(registry, handle)
	if header == nil do return
	header.next_tick_ms = now_ms + u64(delay_ms)
}

multiblock_find_disconnected_bfs6 :: proc(
	voxel_engine: ^VoxelEngine,
	handle: MultiblockHandle,
	root_voxels: [][3]i32,
	allocator := context.temp_allocator,
) -> [dynamic][3]i32 {
	ZoneN("multiblock_bfs6")
	disconnected := make([dynamic][3]i32, allocator)
	registry := &voxel_engine.multiblock
	if !registry.initialized do return disconnected

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	defer tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	header := multiblock_get_header_locked(registry, handle)
	if header == nil || len(header.local_blocks) == 0 do return disconnected

	clear(&registry.bfs_queue)
	clear(&registry.bfs_visited)

	for root in root_voxels {
		if root in header.local_blocks && root not_in registry.bfs_visited {
			registry.bfs_visited[root] = struct{}{}
			append(&registry.bfs_queue, root)
		}
	}

	head := 0
	for head < len(registry.bfs_queue) {
		current := registry.bfs_queue[head]
		head += 1
		for offset in NEIGHBOR_OFFSETS {
			neighbor := current + offset
			if neighbor in header.local_blocks && neighbor not_in registry.bfs_visited {
				registry.bfs_visited[neighbor] = struct{}{}
				append(&registry.bfs_queue, neighbor)
			}
		}
	}

	for voxel_coord in header.local_blocks {
		if voxel_coord not_in registry.bfs_visited {
			append(&disconnected, voxel_coord)
		}
	}
	return disconnected
}

multiblock_gameplay_update :: proc(voxel_engine: ^VoxelEngine) {
	ZoneN("multiblock_gameplay_update")
	registry := &voxel_engine.multiblock
	if !registry.initialized do return

	now_ms := multiblock_now_ms(registry)
	dispatched_events := make([dynamic]MultiblockEvent, context.temp_allocator)
	dispatched_contexts := make([dynamic]MultiblockContext, context.temp_allocator)
	dispatched_procs := make([dynamic]StructureEventProc, context.temp_allocator)

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	for &header, index in registry.instances {
		if !header.active do continue
		if (header.event_mask & vpack.STRUCTURE_EVENT_ON_TICK) == 0 do continue
		if header.next_tick_ms == 0 || now_ms < header.next_tick_ms do continue

		handle := MultiblockHandle{index = u32(index), generation = header.generation}
		append(&registry.event_queue, MultiblockEvent {
			kind        = .TICK,
			handle      = handle,
			world_voxel = header.anchor,
		})
		if header.tick_interval_ms > 0 {
			header.next_tick_ms = now_ms + u64(header.tick_interval_ms)
		} else {
			header.next_tick_ms = 0
		}
	}

	for event in registry.event_queue {
		header := multiblock_get_header_locked(registry, event.handle)
		if header == nil do continue
		if header.handler_id == STRUCTURE_HANDLER_INVALID || int(header.handler_id) >= len(registry.handlers) {
			continue
		}
		event_proc := registry.handlers[int(header.handler_id)].on_event
		if event_proc == nil do continue

		append(&dispatched_events, event)
		append(&dispatched_contexts, MultiblockContext {
			engine           = voxel_engine,
			handle           = event.handle,
			definition_index = header.definition_index,
			anchor           = header.anchor,
			rotation_yaw     = header.rotation_yaw,
			instance_seed    = header.instance_seed,
			is_generating    = false,
		})
		append(&dispatched_procs, event_proc)
	}
	clear(&registry.event_queue)
	active_count := registry.active_instance_count
	tracked_voxels := i64(len(registry.voxel_to_mb))
	pending_count := registry.pending_mutation_count
	tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	for i in 0 ..< len(dispatched_events) {
		ctx := dispatched_contexts[i]
		dispatched_procs[i](&ctx, dispatched_events[i])
	}

	if TracingIsConnected() {
		PlotInt("mb_active_instances", active_count)
		PlotInt("mb_tracked_voxels", tracked_voxels)
		PlotInt("mb_pending_chunk_mutations", pending_count)
	}
}

multiblock_on_chunk_activated :: proc(voxel_engine: ^VoxelEngine, coordinate: ChunkCoordinate) {
	ZoneN("multiblock_chunk_activate")
	registry := &voxel_engine.multiblock
	if !registry.initialized do return

	flushed_mutations := make([dynamic]PendingVoxelMutation, context.temp_allocator)

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	if coordinate not_in registry.active_chunks_set {
		registry.active_chunks_set[coordinate] = struct{}{}
		if handles, found := registry.chunk_to_mbs[coordinate]; found {
			for handle in handles {
				header := multiblock_get_header_locked(registry, handle)
				if header != nil {
					header.active_chunk_count += 1
				}
			}
		}
	}

	if mutations, has_pending := registry.pending_chunk_mutations[coordinate]; has_pending {
		for mutation in mutations {
			append(&flushed_mutations, mutation)
		}
		registry.pending_mutation_count -= i64(len(mutations))
		delete(mutations)
		delete_key(&registry.pending_chunk_mutations, coordinate)
	}
	tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	for mutation in flushed_mutations {
		ve_request_voxel_edit_internal(voxel_engine, mutation.world_voxel, u32(mutation.block_id))
	}
}

multiblock_on_chunk_unloaded :: proc(voxel_engine: ^VoxelEngine, coordinate: ChunkCoordinate) {
	ZoneN("multiblock_chunk_unload")
	registry := &voxel_engine.multiblock
	if !registry.initialized do return

	unload_callbacks := make([dynamic]PendingUnloadCallback, context.temp_allocator)

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	if coordinate in registry.active_chunks_set {
		delete_key(&registry.active_chunks_set, coordinate)
		if handles, found := registry.chunk_to_mbs[coordinate]; found {
			handles_snapshot := make([dynamic]MultiblockHandle, len(handles), context.temp_allocator)
			copy(handles_snapshot[:], handles[:])
			for handle in handles_snapshot {
				header := multiblock_get_header_locked(registry, handle)
				if header == nil do continue
				if header.active_chunk_count > 0 {
					header.active_chunk_count -= 1
				}
				if header.active_chunk_count == 0 {
					if header.handler_id != STRUCTURE_HANDLER_INVALID && int(header.handler_id) < len(registry.handlers) {
						unload_proc := registry.handlers[int(header.handler_id)].on_unload
						if unload_proc != nil {
							append(&unload_callbacks, PendingUnloadCallback {
								on_unload          = unload_proc,
								multiblock_context = MultiblockContext {
									engine           = voxel_engine,
									handle           = handle,
									definition_index = header.definition_index,
									anchor           = header.anchor,
									rotation_yaw     = header.rotation_yaw,
									instance_seed    = header.instance_seed,
									is_generating    = false,
								},
							})
						}
					}
					multiblock_destroy_instance_locked(registry, handle)
				}
			}
		}
	}
	tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	for &pending in unload_callbacks {
		pending.on_unload(&pending.multiblock_context)
	}
}

multiblock_on_external_voxel_edit :: proc(
	voxel_engine: ^VoxelEngine,
	world_voxel: [3]i32,
	new_block_id: u32,
) {
	registry := &voxel_engine.multiblock
	if !registry.initialized do return

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	defer tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)

	handle, found := registry.voxel_to_mb[world_voxel]
	if !found do return

	header := multiblock_get_header_locked(registry, handle)
	if header == nil {
		delete_key(&registry.voxel_to_mb, world_voxel)
		return
	}

	old_block_id, had_voxel := header.local_blocks[world_voxel]
	if !had_voxel {
		delete_key(&registry.voxel_to_mb, world_voxel)
		return
	}

	new_block_u16 := u16(new_block_id)
	event_kind := MultiblockEventKind.VOXEL_BROKEN if new_block_u16 == 0 else MultiblockEventKind.VOXEL_REPLACED
	event_flag := u32(vpack.STRUCTURE_EVENT_ON_BROKEN) if new_block_u16 == 0 else u32(vpack.STRUCTURE_EVENT_ON_REPLACED)

	if new_block_u16 == 0 {
		delete_key(&header.local_blocks, world_voxel)
		delete_key(&registry.voxel_to_mb, world_voxel)
		multiblock_set_occupancy_bit(header, world_voxel, false)
		if header.voxel_count > 0 {
			header.voxel_count -= 1
		}
	} else {
		header.local_blocks[world_voxel] = new_block_u16
		multiblock_set_occupancy_bit(header, world_voxel, true)
	}

	if (header.event_mask & event_flag) != 0 {
		append(&registry.event_queue, MultiblockEvent {
			kind         = event_kind,
			handle       = handle,
			world_voxel  = world_voxel,
			old_block_id = old_block_id,
			new_block_id = new_block_u16,
		})
	}
}

multiblock_build_full_batch_stamps :: proc(
	voxel_engine: ^VoxelEngine,
	ring_index: int,
	tasks: []GenerationTask,
) -> u32 {
	ZoneN("multiblock_stamp_build_full")
	if voxel_engine == nil || !voxel_engine.multiblock.initialized do return 0
	if !voxel_assets.loaded || !voxel_biomes.loaded do return 0
	if len(voxel_assets.structure_definitions) == 0 || len(voxel_assets.biome_structures) == 0 do return 0

	registry := &voxel_engine.multiblock
	job_base := ring_index * int(config.chunks_per_batch)
	edit_base := ring_index * MAX_STAMP_EDITS_PER_BATCH
	stamp_job_count: u32 = 0
	edit_cursor := 0

	for task, task_index in tasks {
		chunk_origin := task.coordinate * CHUNK_SIZE
		min_cell_x := floor_div_i32(chunk_origin.x - i32(vpack.MAX_STRUCTURE_EXTENT_XZ), i32(vpack.STRUCTURE_CELL_SIZE))
		max_cell_x := floor_div_i32(chunk_origin.x + CHUNK_SIZE - 1 + i32(vpack.MAX_STRUCTURE_EXTENT_XZ), i32(vpack.STRUCTURE_CELL_SIZE))
		min_cell_z := floor_div_i32(chunk_origin.z - i32(vpack.MAX_STRUCTURE_EXTENT_XZ), i32(vpack.STRUCTURE_CELL_SIZE))
		max_cell_z := floor_div_i32(chunk_origin.z + CHUNK_SIZE - 1 + i32(vpack.MAX_STRUCTURE_EXTENT_XZ), i32(vpack.STRUCTURE_CELL_SIZE))

		first_local_edit := edit_cursor
		task_edit_count := 0

		for cell_x in min_cell_x ..= max_cell_x {
			for cell_z in min_cell_z ..= max_cell_z {
				cell_coord := [2]i32{cell_x, cell_z}
				multiblock_ensure_cell_blueprint(voxel_engine, cell_coord)

				tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
				blueprint, has_blueprint := &registry.cell_blueprints[cell_coord]
				if has_blueprint && blueprint.has_structure {
					if edits, has_chunk := blueprint.full_stamps[task.coordinate]; has_chunk && len(edits) > 0 {
						multiblock_ensure_cell_instance_locked(registry, cell_coord, blueprint)
						for packed_edit in edits {
							if edit_cursor >= MAX_STAMP_EDITS_PER_BATCH do break
							voxel_gpu.full_stamp_edits_mapped[edit_base + edit_cursor] = packed_edit
							edit_cursor += 1
							task_edit_count += 1
						}
					}
				}
				tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)
			}
		}

		if task_edit_count > 0 {
			voxel_gpu.full_stamp_jobs_mapped[job_base + int(stamp_job_count)] = StampChunkJob {
				batch_chunk_index = u32(task_index),
				mirror_ring_slot  = task.mirror_ring_slot,
				first_edit        = u32(edit_base + first_local_edit),
				edit_count        = u32(task_edit_count),
			}
			stamp_job_count += 1
		}
	}

	return stamp_job_count
}

multiblock_build_coarse_batch_stamps :: proc(
	voxel_engine: ^VoxelEngine,
	ring_index: int,
	tasks: []CoarseTask,
) -> u32 {
	ZoneN("multiblock_stamp_build_coarse")
	if voxel_engine == nil || !voxel_engine.multiblock.initialized do return 0
	if !voxel_assets.loaded || !voxel_biomes.loaded do return 0
	if len(voxel_assets.structure_definitions) == 0 || len(voxel_assets.biome_structures) == 0 do return 0

	registry := &voxel_engine.multiblock
	job_base := ring_index * COARSE_CHUNKS_PER_BATCH
	cell_base := ring_index * MAX_COARSE_STAMP_CELLS_PER_BATCH
	stamp_job_count: u32 = 0
	cell_cursor := 0

	for task in tasks {
		if task.source_full_slot != SLOT_INDEX_INVALID do continue

		chunk_origin := task.coordinate * CHUNK_SIZE
		min_cell_x := floor_div_i32(chunk_origin.x - i32(vpack.MAX_STRUCTURE_EXTENT_XZ), i32(vpack.STRUCTURE_CELL_SIZE))
		max_cell_x := floor_div_i32(chunk_origin.x + CHUNK_SIZE - 1 + i32(vpack.MAX_STRUCTURE_EXTENT_XZ), i32(vpack.STRUCTURE_CELL_SIZE))
		min_cell_z := floor_div_i32(chunk_origin.z - i32(vpack.MAX_STRUCTURE_EXTENT_XZ), i32(vpack.STRUCTURE_CELL_SIZE))
		max_cell_z := floor_div_i32(chunk_origin.z + CHUNK_SIZE - 1 + i32(vpack.MAX_STRUCTURE_EXTENT_XZ), i32(vpack.STRUCTURE_CELL_SIZE))

		first_local_cell := cell_cursor
		task_cell_count := 0

		for cell_x in min_cell_x ..= max_cell_x {
			for cell_z in min_cell_z ..= max_cell_z {
				cell_coord := [2]i32{cell_x, cell_z}
				multiblock_ensure_cell_blueprint(voxel_engine, cell_coord)

				tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
				blueprint, has_blueprint := &registry.cell_blueprints[cell_coord]
				if has_blueprint && blueprint.has_structure {
					if cells, has_chunk := blueprint.coarse_stamps[task.coordinate]; has_chunk && len(cells) > 0 {
						for packed_cell in cells {
							if cell_cursor >= MAX_COARSE_STAMP_CELLS_PER_BATCH do break
							voxel_gpu.coarse_stamp_cells_mapped[cell_base + cell_cursor] = packed_cell
							cell_cursor += 1
							task_cell_count += 1
						}
					}
				}
				tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)
			}
		}

		if task_cell_count > 0 {
			voxel_gpu.coarse_stamp_jobs_mapped[job_base + int(stamp_job_count)] = CoarseStampJob {
				storage_slot_index = task.storage_slot_index,
				first_cell         = u32(cell_base + first_local_cell),
				cell_count         = u32(task_cell_count),
			}
			stamp_job_count += 1
		}
	}

	return stamp_job_count
}

@(private="file")
multiblock_now_ms :: proc(registry: ^MultiblockRegistry) -> u64 {
	return 1 + u64(max(time.duration_milliseconds(time.tick_since(registry.init_tick)), 0.0))
}

@(private="file")
multiblock_get_header_locked :: proc(
	registry: ^MultiblockRegistry,
	handle: MultiblockHandle,
) -> ^MultiblockHeader {
	if handle.index == max(u32) || int(handle.index) >= len(registry.instances) do return nil
	header := &registry.instances[int(handle.index)]
	if !header.active || header.generation != handle.generation do return nil
	return header
}

@(private="file")
multiblock_free_header_storage :: proc(header: ^MultiblockHeader) {
	delete(header.occupancy_bits)
	delete(header.local_blocks)
	delete(header.intersecting_chunks)
	if len(header.state_blob) > 0 {
		delete(header.state_blob)
	}
	header.occupancy_bits = nil
	header.local_blocks = nil
	header.intersecting_chunks = nil
	header.state_blob = nil
}

@(private="file")
multiblock_free_blueprint_storage :: proc(blueprint: ^CellBlueprint) {
	delete(blueprint.voxels)
	for _, edits in blueprint.full_stamps {
		delete(edits)
	}
	delete(blueprint.full_stamps)
	for _, cells in blueprint.coarse_stamps {
		delete(cells)
	}
	delete(blueprint.coarse_stamps)
	delete(blueprint.intersecting_chunks)
}

@(private="file")
multiblock_aabb_contains :: proc "contextless" (bounds: AabbI32, point: [3]i32) -> bool {
	return point.x >= bounds.min_point.x && point.x <= bounds.max_point.x &&
		point.y >= bounds.min_point.y && point.y <= bounds.max_point.y &&
		point.z >= bounds.min_point.z && point.z <= bounds.max_point.z
}

@(private="file")
multiblock_set_occupancy_bit :: proc(header: ^MultiblockHeader, world_voxel: [3]i32, occupied: bool) {
	if !multiblock_aabb_contains(header.bounds, world_voxel) do return
	extent := header.bounds.max_point - header.bounds.min_point + [3]i32{1, 1, 1}
	local := world_voxel - header.bounds.min_point
	linear_index := int(local.x) + int(local.z) * int(extent.x) + int(local.y) * int(extent.x) * int(extent.z)
	word_index := linear_index / 64
	bit_index := u64(linear_index % 64)
	if word_index < 0 || word_index >= len(header.occupancy_bits) do return
	if occupied {
		header.occupancy_bits[word_index] |= (u64(1) << bit_index)
	} else {
		header.occupancy_bits[word_index] &= ~(u64(1) << bit_index)
	}
}

@(private="file")
multiblock_rebuild_occupancy_bits :: proc(header: ^MultiblockHeader) {
	clear(&header.occupancy_bits)
	if len(header.local_blocks) == 0 do return
	extent := header.bounds.max_point - header.bounds.min_point + [3]i32{1, 1, 1}
	total_bits := int(extent.x) * int(extent.y) * int(extent.z)
	word_count := (total_bits + 63) / 64
	resize(&header.occupancy_bits, word_count)
	for i in 0 ..< word_count {
		header.occupancy_bits[i] = 0
	}
	for voxel_coord in header.local_blocks {
		multiblock_set_occupancy_bit(header, voxel_coord, true)
	}
}

@(private="file")
multiblock_expand_bounds_and_rebuild_occupancy :: proc(header: ^MultiblockHeader, point: [3]i32) {
	if len(header.local_blocks) <= 1 {
		header.bounds = AabbI32{min_point = point, max_point = point}
	} else {
		header.bounds.min_point.x = min(header.bounds.min_point.x, point.x)
		header.bounds.min_point.y = min(header.bounds.min_point.y, point.y)
		header.bounds.min_point.z = min(header.bounds.min_point.z, point.z)
		header.bounds.max_point.x = max(header.bounds.max_point.x, point.x)
		header.bounds.max_point.y = max(header.bounds.max_point.y, point.y)
		header.bounds.max_point.z = max(header.bounds.max_point.z, point.z)
	}
	multiblock_rebuild_occupancy_bits(header)
}

@(private="file")
multiblock_ensure_chunk_link_locked :: proc(
	registry: ^MultiblockRegistry,
	header: ^MultiblockHeader,
	handle: MultiblockHandle,
	chunk_coord: ChunkCoordinate,
) {
	for existing in header.intersecting_chunks {
		if existing == chunk_coord do return
	}
	append(&header.intersecting_chunks, chunk_coord)
	if chunk_coord in registry.active_chunks_set {
		header.active_chunk_count += 1
	}
	handles, found := &registry.chunk_to_mbs[chunk_coord]
	if !found {
		new_list := make([dynamic]MultiblockHandle)
		append(&new_list, handle)
		registry.chunk_to_mbs[chunk_coord] = new_list
	} else {
		append(handles, handle)
	}
}

@(private="file")
multiblock_record_pending_mutation_locked :: proc(
	registry: ^MultiblockRegistry,
	chunk_coord: ChunkCoordinate,
	world_voxel: [3]i32,
	block_id: u16,
) {
	mutations, found := &registry.pending_chunk_mutations[chunk_coord]
	if !found {
		new_list := make([dynamic]PendingVoxelMutation)
		append(&new_list, PendingVoxelMutation{world_voxel, block_id})
		registry.pending_chunk_mutations[chunk_coord] = new_list
		registry.pending_mutation_count += 1
		return
	}
	for &existing in mutations^ {
		if existing.world_voxel == world_voxel {
			existing.block_id = block_id
			return
		}
	}
	append(mutations, PendingVoxelMutation{world_voxel, block_id})
	registry.pending_mutation_count += 1
}

@(private="file")
multiblock_emit_static_voxels :: proc(
	definition: StructureDefinition,
	anchor: [3]i32,
	rotation_yaw: u32,
	out_voxels: ^[dynamic]MultiblockVoxelEntry,
) {
	size_x := definition.size[0]
	size_y := definition.size[1]
	size_z := definition.size[2]
	total := u64(size_x) * u64(size_y) * u64(size_z)
	if u64(definition.voxel_offset) + total > u64(len(voxel_assets.structure_voxels)) do return

	for y in u32(0) ..< size_y {
		for z in u32(0) ..< size_z {
			for x in u32(0) ..< size_x {
				linear_index := definition.voxel_offset + (y * size_z + z) * size_x + x
				block_id := voxel_assets.structure_voxels[linear_index]
				if block_id == 0 do continue
				rotated := vpack.structure_rotate_local_coordinate({x, y, z}, definition.size, rotation_yaw)
				world_voxel := anchor + definition.anchor_offset + [3]i32{i32(rotated[0]), i32(rotated[1]), i32(rotated[2])}
				append(out_voxels, MultiblockVoxelEntry{world_voxel = world_voxel, block_id = u16(block_id)})
			}
		}
	}
}

@(private="file")
multiblock_create_instance_locked :: proc(
	registry: ^MultiblockRegistry,
	definition_index: u32,
	handler_id: StructureHandlerId,
	event_mask: u32,
	flags: u32,
	tick_interval_ms: u32,
	anchor: [3]i32,
	rotation_yaw: u32,
	instance_seed: u32,
	cell_coord: [2]i32,
	has_cell_coord: bool,
	voxels: []MultiblockVoxelEntry,
) -> MultiblockHandle {
	slot_index: u32
	generation: u32 = 1
	if len(registry.free_indices) > 0 {
		slot_index = pop(&registry.free_indices)
		generation = registry.instances[int(slot_index)].generation + 1
	} else {
		slot_index = u32(len(registry.instances))
		append(&registry.instances, MultiblockHeader{})
	}

	bounds := AabbI32{min_point = anchor, max_point = anchor}
	if len(voxels) > 0 {
		bounds.min_point = voxels[0].world_voxel
		bounds.max_point = voxels[0].world_voxel
		for entry in voxels[1:] {
			bounds.min_point.x = min(bounds.min_point.x, entry.world_voxel.x)
			bounds.min_point.y = min(bounds.min_point.y, entry.world_voxel.y)
			bounds.min_point.z = min(bounds.min_point.z, entry.world_voxel.z)
			bounds.max_point.x = max(bounds.max_point.x, entry.world_voxel.x)
			bounds.max_point.y = max(bounds.max_point.y, entry.world_voxel.y)
			bounds.max_point.z = max(bounds.max_point.z, entry.world_voxel.z)
		}
	}

	now_ms := multiblock_now_ms(registry)
	next_tick: u64 = 0
	if (event_mask & vpack.STRUCTURE_EVENT_ON_TICK) != 0 && tick_interval_ms > 0 {
		next_tick = now_ms + u64(tick_interval_ms)
	}

	header := &registry.instances[int(slot_index)]
	header^ = MultiblockHeader {
		generation          = generation,
		active              = true,
		definition_index    = definition_index,
		handler_id          = handler_id,
		event_mask          = event_mask,
		flags               = flags,
		anchor              = anchor,
		rotation_yaw        = rotation_yaw,
		instance_seed       = instance_seed,
		cell_coord          = cell_coord,
		has_cell_coord      = has_cell_coord,
		bounds              = bounds,
		voxel_count         = 0,
		active_chunk_count  = 0,
		next_tick_ms        = next_tick,
		tick_interval_ms    = tick_interval_ms,
		occupancy_bits      = make([dynamic]u64),
		local_blocks        = make(map[[3]i32]u16, max(len(voxels), 8)),
		intersecting_chunks = make([dynamic]ChunkCoordinate),
	}

	handle := MultiblockHandle{index = slot_index, generation = generation}
	for entry in voxels {
		if entry.block_id == 0 do continue
		if _, existed := header.local_blocks[entry.world_voxel]; !existed {
			header.voxel_count += 1
		}
		header.local_blocks[entry.world_voxel] = entry.block_id
		registry.voxel_to_mb[entry.world_voxel] = handle
		chunk_coord, _ := voxel_chunk_and_index(entry.world_voxel)
		multiblock_ensure_chunk_link_locked(registry, header, handle, chunk_coord)
	}
	multiblock_rebuild_occupancy_bits(header)

	if has_cell_coord {
		registry.cell_to_handle[cell_coord] = handle
	}
	registry.active_instance_count += 1

	if (event_mask & vpack.STRUCTURE_EVENT_ON_SPAWN) != 0 {
		append(&registry.event_queue, MultiblockEvent {
			kind        = .SPAWNED,
			handle      = handle,
			world_voxel = anchor,
		})
	}
	return handle
}

@(private="file")
multiblock_destroy_instance_locked :: proc(
	registry: ^MultiblockRegistry,
	handle: MultiblockHandle,
) {
	header := multiblock_get_header_locked(registry, handle)
	if header == nil do return

	for voxel_coord in header.local_blocks {
		if owner, found := registry.voxel_to_mb[voxel_coord]; found && owner == handle {
			delete_key(&registry.voxel_to_mb, voxel_coord)
		}
	}

	for chunk_coord in header.intersecting_chunks {
		if handles, found := &registry.chunk_to_mbs[chunk_coord]; found {
			for index := len(handles^) - 1; index >= 0; index -= 1 {
				if handles^[index] == handle {
					unordered_remove(handles, index)
				}
			}
			if len(handles^) == 0 {
				delete(handles^)
				delete_key(&registry.chunk_to_mbs, chunk_coord)
			}
		}
	}

	if header.has_cell_coord {
		delete_key(&registry.cell_to_handle, header.cell_coord)
	}

	// TODO(BLK-22): persistir estado e mutações pendentes antes de liberar instância
	multiblock_free_header_storage(header)
	header.active = false
	header.generation += 1
	append(&registry.free_indices, handle.index)
	registry.active_instance_count -= 1
}

@(private="file")
multiblock_ensure_cell_blueprint :: proc(voxel_engine: ^VoxelEngine, cell_coord: [2]i32) {
	registry := &voxel_engine.multiblock

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	_, already_cached := registry.cell_blueprints[cell_coord]
	tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)
	if already_cached do return

	candidate := vpack.structure_cell_candidate(voxel_biomes.globals.semente, cell_coord.x, cell_coord.y)
	anchor_x := cell_coord.x * i32(vpack.STRUCTURE_CELL_SIZE) + candidate.local_x
	anchor_z := cell_coord.y * i32(vpack.STRUCTURE_CELL_SIZE) + candidate.local_z
	terrain_y, biome_index := vpack.worldgen_column_cpu(
		voxel_biomes.globals,
		voxel_biomes.biomes,
		voxel_biomes.layers,
		anchor_x,
		anchor_z,
	)

	blueprint := CellBlueprint{}
	selected := false
	selected_structure_index: u32 = 0

	if int(biome_index) < len(voxel_biomes.biomes) {
		biome := voxel_biomes.biomes[biome_index]
		first_entry := biome.packed_structures & 0xFFFF
		entry_count := (biome.packed_structures >> 16) & 0xFFFF
		if entry_count > 0 && int(first_entry + entry_count) <= len(voxel_assets.biome_structures) {
			accumulated_chance: u32 = 0
			for entry_offset in u32(0) ..< entry_count {
				entry := voxel_assets.biome_structures[first_entry + entry_offset]
				if i32(terrain_y) < entry.min_terrain_y || i32(terrain_y) > entry.max_terrain_y do continue
				accumulated_chance += entry.spawn_chance_per_mille
				if candidate.roll_per_mille < accumulated_chance {
					selected = true
					selected_structure_index = entry.structure_index
					break
				}
			}
		}
	}

	if selected && int(selected_structure_index) < len(voxel_assets.structure_definitions) {
		definition := voxel_assets.structure_definitions[selected_structure_index]
		rotation_yaw := candidate.rotation_steps if (definition.flags & vpack.STRUCTURE_FLAG_RANDOM_YAW) != 0 else u32(0)
		anchor := [3]i32{anchor_x, i32(terrain_y), anchor_z}
		emitted_voxels := make([dynamic]MultiblockVoxelEntry)

		if definition.kind == vpack.STRUCTURE_KIND_STATIC {
			multiblock_emit_static_voxels(definition, anchor, rotation_yaw, &emitted_voxels)
		} else if definition.kind == vpack.STRUCTURE_KIND_PROCEDURAL {
			generate_proc: StructureGenerateProc = nil
			if int(selected_structure_index) < len(voxel_assets.structure_handlers) {
				handler_name := voxel_assets.structure_handlers[selected_structure_index]
				if handler_name != "" {
					tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
					if handler_id, found := registry.handler_names[handler_name]; found && int(handler_id) < len(registry.handlers) {
						generate_proc = registry.handlers[int(handler_id)].on_generate
					}
					tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)
				}
			}
			if generate_proc != nil {
				generate_context := MultiblockContext {
					engine           = voxel_engine,
					handle           = MULTIBLOCK_HANDLE_INVALID,
					definition_index = selected_structure_index,
					anchor           = anchor,
					rotation_yaw     = rotation_yaw,
					instance_seed    = candidate.cell_hash,
					is_generating    = true,
					emit_buffer      = &emitted_voxels,
				}
				generate_proc(&generate_context)
			}
		}

		if len(emitted_voxels) > 0 {
			blueprint = multiblock_build_cell_blueprint(
				selected_structure_index,
				anchor,
				rotation_yaw,
				candidate.cell_hash,
				emitted_voxels,
			)
		} else {
			delete(emitted_voxels)
		}
	}

	tracing_mutex_lock(&registry.mutex, &tracing_multiblock_lock)
	if cell_coord in registry.cell_blueprints {
		multiblock_free_blueprint_storage(&blueprint)
	} else {
		registry.cell_blueprints[cell_coord] = blueprint
	}
	tracing_mutex_unlock(&registry.mutex, &tracing_multiblock_lock)
}

@(private="file")
multiblock_build_cell_blueprint :: proc(
	definition_index: u32,
	anchor: [3]i32,
	rotation_yaw: u32,
	instance_seed: u32,
	voxels: [dynamic]MultiblockVoxelEntry,
) -> CellBlueprint {
	bounds := AabbI32{min_point = voxels[0].world_voxel, max_point = voxels[0].world_voxel}
	full_stamps := make(map[ChunkCoordinate][dynamic]u32)
	coarse_accumulators := make(map[ChunkCoordinate]map[u32]u16, 4, context.temp_allocator)
	intersecting_chunks := make([dynamic]ChunkCoordinate)

	for entry in voxels {
		bounds.min_point.x = min(bounds.min_point.x, entry.world_voxel.x)
		bounds.min_point.y = min(bounds.min_point.y, entry.world_voxel.y)
		bounds.min_point.z = min(bounds.min_point.z, entry.world_voxel.z)
		bounds.max_point.x = max(bounds.max_point.x, entry.world_voxel.x)
		bounds.max_point.y = max(bounds.max_point.y, entry.world_voxel.y)
		bounds.max_point.z = max(bounds.max_point.z, entry.world_voxel.z)

		chunk_coord, dense_index := voxel_chunk_and_index(entry.world_voxel)
		packed_edit := pack_voxel_edit(dense_index, u32(entry.block_id))

		chunk_edits, found_full := &full_stamps[chunk_coord]
		if !found_full {
			new_edits := make([dynamic]u32)
			append(&new_edits, packed_edit)
			full_stamps[chunk_coord] = new_edits
			append(&intersecting_chunks, chunk_coord)
		} else {
			append(chunk_edits, packed_edit)
		}

		if multiblock_is_coarse_opaque_full_cube(entry.block_id) {
			local_x := entry.world_voxel.x - chunk_coord.x * CHUNK_SIZE
			local_y := entry.world_voxel.y - chunk_coord.y * CHUNK_SIZE
			local_z := entry.world_voxel.z - chunk_coord.z * CHUNK_SIZE
			coarse_x := u32(local_x >> 2)
			coarse_y := u32(local_y >> 2)
			coarse_z := u32(local_z >> 2)
			cell_index := coarse_x | (coarse_z << 3) | (coarse_y << 6)
			cells_map, found_coarse := &coarse_accumulators[chunk_coord]
			if !found_coarse {
				new_map := make(map[u32]u16, 16, context.temp_allocator)
				new_map[cell_index] = entry.block_id
				coarse_accumulators[chunk_coord] = new_map
			} else {
				cells_map^[cell_index] = entry.block_id
			}
		}
	}

	coarse_stamps := make(map[ChunkCoordinate][dynamic]u32)
	for chunk_coord, cells_map in coarse_accumulators {
		packed_cells := make([dynamic]u32, 0, len(cells_map))
		for cell_index, block_id in cells_map {
			packed_cell := (cell_index & 0x1FF) | (u32(block_id) << 16)
			append(&packed_cells, packed_cell)
		}
		coarse_stamps[chunk_coord] = packed_cells
	}

	return CellBlueprint {
		has_structure       = true,
		definition_index    = definition_index,
		anchor              = anchor,
		rotation_yaw        = rotation_yaw,
		instance_seed       = instance_seed,
		bounds              = bounds,
		voxels              = voxels,
		full_stamps         = full_stamps,
		coarse_stamps       = coarse_stamps,
		intersecting_chunks = intersecting_chunks,
	}
}

@(private="file")
multiblock_is_coarse_opaque_full_cube :: proc(block_id: u16) -> bool {
	if block_id == 0 || int(block_id) >= len(voxel_assets.registry) do return false
	block_definition := voxel_assets.registry[int(block_id)]
	if (block_definition.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) != 0 do return false
	if int(block_definition.mesh_template_index) >= len(voxel_assets.templates) do return false
	template := voxel_assets.templates[int(block_definition.mesh_template_index)]
	return (template.flags & TEMPLATE_FLAG_FULL_CUBE) != 0
}

@(private="file")
multiblock_ensure_cell_instance_locked :: proc(
	registry: ^MultiblockRegistry,
	cell_coord: [2]i32,
	blueprint: ^CellBlueprint,
) {
	if existing_handle, found := registry.cell_to_handle[cell_coord]; found {
		if multiblock_get_header_locked(registry, existing_handle) != nil {
			return
		}
		delete_key(&registry.cell_to_handle, cell_coord)
	}

	definition := voxel_assets.structure_definitions[blueprint.definition_index]
	handler_id := STRUCTURE_HANDLER_INVALID
	if int(blueprint.definition_index) < len(voxel_assets.structure_handlers) {
		handler_name := voxel_assets.structure_handlers[blueprint.definition_index]
		if handler_name != "" {
			if registered_id, found := registry.handler_names[handler_name]; found {
				handler_id = registered_id
			}
		}
	}

	multiblock_create_instance_locked(
		registry,
		blueprint.definition_index,
		handler_id,
		definition.event_mask,
		definition.flags,
		definition.tick_interval_ms,
		blueprint.anchor,
		blueprint.rotation_yaw,
		blueprint.instance_seed,
		cell_coord,
		true,
		blueprint.voxels[:],
	)
}
