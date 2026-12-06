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
