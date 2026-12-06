package engine

import "core:sync"
import "core:testing"
import vpack "../vpack"

@(private="file")
test_multiblock_mutex: sync.Mutex

@(private="file")
TestPubSubCounts :: struct {
	spawned:  int,
	broken:   int,
	replaced: int,
	ticked:   int,
	unloaded: int,
}

@(private="file")
test_pubsub_counts: TestPubSubCounts

@(private="file")
test_silent_counts: TestPubSubCounts

@(private="file")
test_generate_cross_four_chunks :: proc(ctx: ^MultiblockContext) {
	multiblock_emit_voxel(ctx, {0, 0, 0}, 2)
	multiblock_emit_voxel(ctx, {1, 0, 0}, 2)
	multiblock_emit_voxel(ctx, {0, 0, 1}, 3)
	multiblock_emit_voxel(ctx, {1, 0, 1}, 3)
}

@(private="file")
test_generate_t_bridge :: proc(ctx: ^MultiblockContext) {
	multiblock_emit_voxel(ctx, {0, 0, 0}, 1)
	multiblock_emit_voxel(ctx, {0, 1, 0}, 1)
	multiblock_emit_voxel(ctx, {0, 2, 0}, 1)
	multiblock_emit_voxel(ctx, {-1, 2, 0}, 2)
	multiblock_emit_voxel(ctx, {1, 2, 0}, 2)
}

@(private="file")
test_on_event_subscriber :: proc(ctx: ^MultiblockContext, event: MultiblockEvent) {
	switch event.kind {
	case .SPAWNED:
		test_pubsub_counts.spawned += 1
	case .VOXEL_BROKEN:
		test_pubsub_counts.broken += 1
	case .VOXEL_REPLACED:
		test_pubsub_counts.replaced += 1
	case .TICK:
		test_pubsub_counts.ticked += 1
	}
}

@(private="file")
test_on_unload_subscriber :: proc(ctx: ^MultiblockContext) {
	test_pubsub_counts.unloaded += 1
}

@(private="file")
test_on_event_silent :: proc(ctx: ^MultiblockContext, event: MultiblockEvent) {
	switch event.kind {
	case .SPAWNED:
		test_silent_counts.spawned += 1
	case .VOXEL_BROKEN:
		test_silent_counts.broken += 1
	case .VOXEL_REPLACED:
		test_silent_counts.replaced += 1
	case .TICK:
		test_silent_counts.ticked += 1
	}
}

@(private="file")
test_setup_engine_and_defs :: proc() -> (^VoxelEngine, []StructureDefinition, []string) {
	sync.mutex_lock(&test_multiblock_mutex)
	ve := new(VoxelEngine)
	edit_manager_init(ve)
	multiblock_init(ve)

	previous_defs := voxel_assets.structure_definitions
	previous_handlers := voxel_assets.structure_handlers
	return ve, previous_defs, previous_handlers
}

@(private="file")
test_teardown_engine_and_defs :: proc(
	ve: ^VoxelEngine,
	previous_defs: []StructureDefinition,
	previous_handlers: []string,
) {
	voxel_assets.structure_definitions = previous_defs
	voxel_assets.structure_handlers = previous_handlers
	multiblock_destroy(ve)
	edit_manager_destroy(ve)
	free(ve)
	sync.mutex_unlock(&test_multiblock_mutex)
}

@(test)
test_multiblock_procedural_cross_chunk_and_stamps :: proc(t: ^testing.T) {
	ve, prev_defs, prev_handlers := test_setup_engine_and_defs()
	defer test_teardown_engine_and_defs(ve, prev_defs, prev_handlers)

	defs := [1]StructureDefinition {
		{
			kind       = vpack.STRUCTURE_KIND_PROCEDURAL,
			event_mask = vpack.STRUCTURE_EVENT_NONE,
		},
	}
	handlers := [1]string{"cross_four"}
	voxel_assets.structure_definitions = defs[:]
	voxel_assets.structure_handlers = handlers[:]

	multiblock_register_handler(ve, "cross_four", StructureHandler{
		on_generate = test_generate_cross_four_chunks,
	})

	handle := multiblock_spawn(ve, 0, {31, 10, 31}, 0, 1234)
	testing.expect(t, handle != MULTIBLOCK_HANDLE_INVALID, "handle deve ser válido")

	header := &ve.multiblock.instances[int(handle.index)]
	testing.expect_value(t, len(header.intersecting_chunks), 4)
	testing.expect_value(t, header.voxel_count, u32(4))
	testing.expect_value(t, header.active_chunk_count, u32(0))
	testing.expect_value(t, len(ve.multiblock.voxel_to_mb), 4)

	multiblock_on_chunk_activated(ve, {0, 0, 0})
	multiblock_on_chunk_activated(ve, {1, 0, 0})
	testing.expect_value(t, header.active_chunk_count, u32(2))

	multiblock_on_chunk_activated(ve, {0, 0, 1})
	multiblock_on_chunk_activated(ve, {1, 0, 1})
	testing.expect_value(t, header.active_chunk_count, u32(4))
	testing.expect_value(t, len(ve.edit.queue), 4)
}

@(test)
test_multiblock_pubsub_selective :: proc(t: ^testing.T) {
	ve, prev_defs, prev_handlers := test_setup_engine_and_defs()
	defer test_teardown_engine_and_defs(ve, prev_defs, prev_handlers)

	test_pubsub_counts = {}
	test_silent_counts = {}

	defs := [2]StructureDefinition {
		{
			kind       = vpack.STRUCTURE_KIND_PROCEDURAL,
			event_mask = vpack.STRUCTURE_EVENT_NONE,
		},
		{
			kind             = vpack.STRUCTURE_KIND_PROCEDURAL,
			event_mask       = vpack.STRUCTURE_EVENT_ON_SPAWN |
				vpack.STRUCTURE_EVENT_ON_BROKEN |
				vpack.STRUCTURE_EVENT_ON_REPLACED |
				vpack.STRUCTURE_EVENT_ON_TICK,
			tick_interval_ms = 0,
		},
	}
	handlers := [2]string{"silent_handler", "sub_handler"}
	voxel_assets.structure_definitions = defs[:]
	voxel_assets.structure_handlers = handlers[:]

	multiblock_register_handler(ve, "silent_handler", StructureHandler{
		on_generate = test_generate_cross_four_chunks,
		on_event    = test_on_event_silent,
	})
	multiblock_register_handler(ve, "sub_handler", StructureHandler{
		on_generate = test_generate_cross_four_chunks,
		on_event    = test_on_event_subscriber,
		on_unload   = test_on_unload_subscriber,
	})

	multiblock_on_chunk_activated(ve, {0, 0, 0})
	silent_handle := multiblock_spawn(ve, 0, {2, 2, 2}, 0, 1)
	sub_handle := multiblock_spawn(ve, 1, {10, 2, 10}, 0, 2)
	testing.expect(t, silent_handle != MULTIBLOCK_HANDLE_INVALID, "silent handle válido")
	testing.expect(t, sub_handle != MULTIBLOCK_HANDLE_INVALID, "sub handle válido")

	multiblock_on_external_voxel_edit(ve, {2, 2, 2}, 0)
	multiblock_on_external_voxel_edit(ve, {10, 2, 10}, 5)
	multiblock_on_external_voxel_edit(ve, {11, 2, 10}, 0)
	multiblock_schedule_tick(ve, sub_handle, 0)

	multiblock_gameplay_update(ve)

	testing.expect_value(t, test_silent_counts.spawned, 0)
	testing.expect_value(t, test_silent_counts.broken, 0)
	testing.expect_value(t, test_silent_counts.replaced, 0)
	testing.expect_value(t, test_silent_counts.ticked, 0)

	testing.expect_value(t, test_pubsub_counts.spawned, 1)
	testing.expect_value(t, test_pubsub_counts.replaced, 1)
	testing.expect_value(t, test_pubsub_counts.broken, 1)
	testing.expect_value(t, test_pubsub_counts.ticked, 1)
}

@(test)
test_multiblock_inactive_chunk_pending_mutations :: proc(t: ^testing.T) {
	ve, prev_defs, prev_handlers := test_setup_engine_and_defs()
	defer test_teardown_engine_and_defs(ve, prev_defs, prev_handlers)

	defs := [1]StructureDefinition {
		{
			kind       = vpack.STRUCTURE_KIND_PROCEDURAL,
			event_mask = vpack.STRUCTURE_EVENT_NONE,
		},
	}
	handlers := [1]string{"labyrinth"}
	voxel_assets.structure_definitions = defs[:]
	voxel_assets.structure_handlers = handlers[:]

	multiblock_register_handler(ve, "labyrinth", StructureHandler{
		on_generate = test_generate_cross_four_chunks,
	})

	multiblock_on_chunk_activated(ve, {0, 0, 0})
	handle := multiblock_spawn(ve, 0, {31, 4, 2}, 0, 99)
	clear(&ve.edit.queue)
	clear(&ve.edit.lookup)

	ok := multiblock_set_voxel(ve, handle, {35, 4, 2}, 7)
	testing.expect(t, ok, "set_voxel em chunk inativo deve suceder")
	testing.expect_value(t, len(ve.edit.queue), 0)

	pending_list, has_pending := ve.multiblock.pending_chunk_mutations[{1, 0, 0}]
	testing.expect(t, has_pending, "deve haver mutações pendentes para chunk (1,0,0)")
	testing.expect(t, len(pending_list) >= 1, "ao menos 1 mutação pendente")

	multiblock_on_chunk_activated(ve, {1, 0, 0})
	_, still_pending := ve.multiblock.pending_chunk_mutations[{1, 0, 0}]
	testing.expect(t, !still_pending, "mutações pendentes devem ser drenadas na ativação")
	testing.expect(t, len(ve.edit.queue) >= 1, "mutações drenadas devem ir para edit.queue")
}

@(test)
test_multiblock_bfs6_disconnection :: proc(t: ^testing.T) {
	ve, prev_defs, prev_handlers := test_setup_engine_and_defs()
	defer test_teardown_engine_and_defs(ve, prev_defs, prev_handlers)

	defs := [1]StructureDefinition {
		{
			kind       = vpack.STRUCTURE_KIND_PROCEDURAL,
			event_mask = vpack.STRUCTURE_EVENT_NONE,
		},
	}
	handlers := [1]string{"t_bridge"}
	voxel_assets.structure_definitions = defs[:]
	voxel_assets.structure_handlers = handlers[:]

	multiblock_register_handler(ve, "t_bridge", StructureHandler{
		on_generate = test_generate_t_bridge,
	})

	multiblock_on_chunk_activated(ve, {0, 0, 0})
	handle := multiblock_spawn(ve, 0, {10, 10, 10}, 0, 42)
	roots := [1][3]i32{{10, 10, 10}}

	initial_disconnected := multiblock_find_disconnected_bfs6(ve, handle, roots[:], context.allocator)
	defer delete(initial_disconnected)
	testing.expect_value(t, len(initial_disconnected), 0)

	multiblock_remove_voxel(ve, handle, {10, 11, 10})
	after_cut := multiblock_find_disconnected_bfs6(ve, handle, roots[:], context.allocator)
	defer delete(after_cut)
	testing.expect_value(t, len(after_cut), 3)

	multiblock_remove_voxel(ve, handle, {10, 10, 10})
	after_root_cut := multiblock_find_disconnected_bfs6(ve, handle, roots[:], context.allocator)
	defer delete(after_root_cut)
	testing.expect_value(t, len(after_root_cut), 3)
}

@(test)
test_multiblock_unload_cleanup_no_leaks :: proc(t: ^testing.T) {
	ve, prev_defs, prev_handlers := test_setup_engine_and_defs()
	defer test_teardown_engine_and_defs(ve, prev_defs, prev_handlers)

	test_pubsub_counts = {}

	defs := [1]StructureDefinition {
		{
			kind       = vpack.STRUCTURE_KIND_PROCEDURAL,
			event_mask = vpack.STRUCTURE_EVENT_NONE,
		},
	}
	handlers := [1]string{"unload_test"}
	voxel_assets.structure_definitions = defs[:]
	voxel_assets.structure_handlers = handlers[:]

	multiblock_register_handler(ve, "unload_test", StructureHandler{
		on_generate = test_generate_cross_four_chunks,
		on_unload   = test_on_unload_subscriber,
	})

	multiblock_on_chunk_activated(ve, {0, 0, 0})
	multiblock_on_chunk_activated(ve, {1, 0, 0})
	handle := multiblock_spawn(ve, 0, {31, 5, 5}, 0, 77)
	testing.expect_value(t, ve.multiblock.active_instance_count, i64(1))

	multiblock_on_chunk_unloaded(ve, {0, 0, 0})
	testing.expect_value(t, ve.multiblock.active_instance_count, i64(1))
	testing.expect_value(t, test_pubsub_counts.unloaded, 0)

	multiblock_on_chunk_unloaded(ve, {1, 0, 0})
	testing.expect_value(t, ve.multiblock.active_instance_count, i64(0))
	testing.expect_value(t, test_pubsub_counts.unloaded, 1)
	testing.expect_value(t, len(ve.multiblock.voxel_to_mb), 0)
	testing.expect_value(t, len(ve.multiblock.chunk_to_mbs), 0)

	_, still_found := multiblock_get_voxel(ve, handle, {31, 5, 5})
	testing.expect(t, !still_found, "handle antigo deve estar inválido após unload")
}

@(test)
test_procedural_tree_variety :: proc(t: ^testing.T) {
	ve, prev_defs, prev_handlers := test_setup_engine_and_defs()
	defer test_teardown_engine_and_defs(ve, prev_defs, prev_handlers)

	prev_palette := voxel_assets.structure_palette_entries
	prev_params := voxel_assets.structure_params
	defer {
		voxel_assets.structure_palette_entries = prev_palette
		voxel_assets.structure_params = prev_params
	}

	log_entry := StructurePaletteEntry{key_length = 3, block_id = 10}
	copy(log_entry.key[:], "log")
	leaves_entry := StructurePaletteEntry{key_length = 6, block_id = 17}
	copy(leaves_entry.key[:], "leaves")
	palette := [2]StructurePaletteEntry{log_entry, leaves_entry}

	defs := [1]StructureDefinition {
		{
			kind           = vpack.STRUCTURE_KIND_PROCEDURAL,
			event_mask     = vpack.STRUCTURE_EVENT_NONE,
			palette_offset = 0,
			palette_count  = 2,
		},
	}
	handlers := [1]string{"core:procedural_tree"}
	voxel_assets.structure_definitions = defs[:]
	voxel_assets.structure_handlers = handlers[:]
	voxel_assets.structure_palette_entries = palette[:]
	voxel_assets.structure_params = nil

	structure_tree_register(ve)

	spawned_handle := multiblock_spawn(ve, 0, {16, 40, 16}, 0, 12345)
	testing.expect(t, spawned_handle != MULTIBLOCK_HANDLE_INVALID, "multiblock_spawn deve resolver handler canônico core:procedural_tree")
	testing.expect(t, ve.multiblock.instances[int(spawned_handle.index)].voxel_count > 10, "árvore gerada via multiblock_spawn deve emitir voxels")

	saw_radius_1 := false
	saw_radius_2 := false
	saw_radius_3 := false
	saw_with_roots := false
	saw_without_roots := false
	min_voxels := max(int)
	max_voxels := 0

	for seed_index in u32(1) ..= u32(48) {
		emitted := make([dynamic]MultiblockVoxelEntry, context.temp_allocator)
		ctx := MultiblockContext {
			engine           = ve,
			handle           = MULTIBLOCK_HANDLE_INVALID,
			definition_index = 0,
			anchor           = {0, 40, 0},
			rotation_yaw     = seed_index & 3,
			instance_seed    = seed_index * u32(2654435761),
			is_generating    = true,
			emit_buffer      = &emitted,
		}
		structure_tree_generate(&ctx)

		log_count := 0
		leaves_count := 0
		base_y0_logs := 0
		below_ground_logs := 0
		seen_coords := make(map[[3]i32]struct{}, len(emitted), context.temp_allocator)
		for entry in emitted {
			testing.expect(t, entry.world_voxel not_in seen_coords, "árvore não deve emitir coordenadas duplicadas")
			seen_coords[entry.world_voxel] = struct{}{}
			rel := entry.world_voxel - ctx.anchor
			testing.expect(t, abs(rel.x) <= TREE_MAX_OFFSET_XZ && abs(rel.z) <= TREE_MAX_OFFSET_XZ, "XZ dentro dos limites")
			testing.expect(t, rel.y >= TREE_MIN_OFFSET_Y && rel.y <= TREE_MAX_OFFSET_Y, "Y dentro dos limites")
			if entry.block_id == 10 {
				log_count += 1
				if rel.y == 3 && abs(rel.x) <= 3 && abs(rel.z) <= 3 {
					base_y0_logs += 1
				}
				if rel.y <= -2 {
					below_ground_logs += 1
				}
			} else if entry.block_id == 17 {
				leaves_count += 1
			}
		}

		testing.expect(t, log_count > 0 && leaves_count > 0, "árvore deve conter tronco e folhas")
		if base_y0_logs == 1 {
			saw_radius_1 = true
		} else if base_y0_logs <= 9 {
			saw_radius_2 = true
		} else {
			saw_radius_3 = true
		}
		if below_ground_logs > 0 {
			saw_with_roots = true
		} else {
			saw_without_roots = true
		}
		min_voxels = min(min_voxels, len(emitted))
		max_voxels = max(max_voxels, len(emitted))
	}

	testing.expect(t, saw_radius_1, "deve gerar árvores de raio 1")
	testing.expect(t, saw_radius_2, "deve gerar árvores de raio 2")
	testing.expect(t, saw_radius_3, "deve gerar árvores de raio 3")
	testing.expect(t, saw_with_roots, "deve gerar árvores com raízes")
	testing.expect(t, saw_without_roots, "deve gerar árvores sem raízes")
	testing.expect(t, max_voxels > min_voxels * 2, "deve haver variedade significativa de tamanho/galhos")
}
