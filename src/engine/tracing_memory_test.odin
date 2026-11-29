package engine

import "base:runtime"
import "core:c"
import "core:mem"
import "core:sync"
import "core:testing"
import "core:thread"

STRESS_THREAD_COUNT :: 4
STRESS_ITERATIONS_PER_THREAD :: 1000

MockFailingResizeState :: struct {
	inner_allocator: mem.Allocator,
}

StressWorkerData :: struct {
	traced_allocator: mem.Allocator,
	worker_index:     int,
}

@(private="file")
test_registry_mutex: sync.Mutex

@(test)
test_tracing_memory_prestartup_lifecycle :: proc(test_context: ^testing.T) {
	sync.mutex_lock(&test_registry_mutex)
	defer sync.mutex_unlock(&test_registry_mutex)
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		backing_allocator := context.allocator
		traced_allocator := tracing_memory_init(backing_allocator)
		defer tracing_memory_destroy()

		first_slice, first_error := mem.alloc_bytes(128, 16, traced_allocator)
		testing.expect_value(test_context, first_error, mem.Allocator_Error.None)
		testing.expect_value(test_context, tracing_memory.ram_pool.live_bytes, u64(128))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_count, u64(1))

		second_slice, second_error := mem.alloc_bytes(256, 16, traced_allocator)
		testing.expect_value(test_context, second_error, mem.Allocator_Error.None)
		testing.expect_value(test_context, tracing_memory.ram_pool.live_bytes, u64(384))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_count, u64(2))

		resized_pointer, resize_error := mem.resize(raw_data(first_slice), 128, 512, 16, traced_allocator)
		testing.expect_value(test_context, resize_error, mem.Allocator_Error.None)
		testing.expect(test_context, resized_pointer != nil, "resized pointer must not be nil")
		testing.expect_value(test_context, tracing_memory.ram_pool.live_bytes, u64(768))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_count, u64(2))

		mem.free(raw_data(second_slice), traced_allocator)
		testing.expect_value(test_context, tracing_memory.ram_pool.live_bytes, u64(512))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_count, u64(1))

		mem.free(resized_pointer, traced_allocator)
		testing.expect_value(test_context, tracing_memory.ram_pool.live_bytes, u64(0))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_count, u64(0))
		testing.expect_value(test_context, tracing_memory.ram_pool.untracked_frees, u64(0))
	} else {
		backing_allocator := context.allocator
		returned_allocator := tracing_memory_init(backing_allocator)
		testing.expect(test_context, returned_allocator.procedure == backing_allocator.procedure, "disabled init must return backing allocator")
	}
}

@(test)
test_tracing_memory_unmatched_free :: proc(test_context: ^testing.T) {
	sync.mutex_lock(&test_registry_mutex)
	defer sync.mutex_unlock(&test_registry_mutex)
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		backing_allocator := context.allocator
		traced_allocator := tracing_memory_init(backing_allocator)
		defer tracing_memory_destroy()

		untracked_slice, allocation_error := mem.alloc_bytes(64, 16, backing_allocator)
		testing.expect_value(test_context, allocation_error, mem.Allocator_Error.None)

		mem.free(raw_data(untracked_slice), traced_allocator)
		testing.expect_value(test_context, tracing_memory.ram_pool.untracked_frees, u64(1))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_bytes, u64(0))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_count, u64(0))
	}
}

@(test)
test_tracing_memory_failed_resize_preserves_entry :: proc(test_context: ^testing.T) {
	sync.mutex_lock(&test_registry_mutex)
	defer sync.mutex_unlock(&test_registry_mutex)
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		mock_state := MockFailingResizeState {
			inner_allocator = context.allocator,
		}
		mock_allocator := mem.Allocator {
			data      = &mock_state,
			procedure = mock_failing_resize_proc,
		}
		traced_allocator := tracing_memory_init(mock_allocator)
		defer tracing_memory_destroy()

		initial_slice, allocation_error := mem.alloc_bytes(64, 16, traced_allocator)
		testing.expect_value(test_context, allocation_error, mem.Allocator_Error.None)
		initial_pointer := raw_data(initial_slice)

		resized_pointer, resize_error := mem.resize(initial_pointer, 64, 4096, 16, traced_allocator)
		testing.expect_value(test_context, resize_error, mem.Allocator_Error.Out_Of_Memory)
		testing.expect(test_context, resized_pointer == nil, "failed resize must return nil")

		preserved_size, still_tracked := tracing_memory.ram_pool.allocations[initial_pointer]
		testing.expect(test_context, still_tracked, "original allocation must remain tracked after failed resize")
		testing.expect_value(test_context, preserved_size, c.size_t(64))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_bytes, u64(64))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_count, u64(1))

		mem.free(initial_pointer, traced_allocator)
		testing.expect_value(test_context, tracing_memory.ram_pool.live_bytes, u64(0))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_count, u64(0))
		testing.expect_value(test_context, tracing_memory.ram_pool.untracked_frees, u64(0))
	}
}

@(test)
test_tracing_memory_concurrent_stress :: proc(test_context: ^testing.T) {
	sync.mutex_lock(&test_registry_mutex)
	defer sync.mutex_unlock(&test_registry_mutex)
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		traced_allocator := tracing_memory_init(runtime.heap_allocator())
		defer tracing_memory_destroy()

		workers: [STRESS_THREAD_COUNT]^thread.Thread
		worker_inputs: [STRESS_THREAD_COUNT]StressWorkerData

		for worker_index in 0 ..< STRESS_THREAD_COUNT {
			worker_inputs[worker_index] = StressWorkerData {
				traced_allocator = traced_allocator,
				worker_index     = worker_index,
			}
			workers[worker_index] = thread.create_and_start_with_poly_data(
				&worker_inputs[worker_index],
				stress_worker_proc,
			)
		}

		for worker_index in 0 ..< STRESS_THREAD_COUNT {
			thread.join(workers[worker_index])
			thread.destroy(workers[worker_index])
		}

		testing.expect_value(test_context, tracing_memory.ram_pool.live_bytes, u64(0))
		testing.expect_value(test_context, tracing_memory.ram_pool.live_count, u64(0))
		testing.expect_value(test_context, tracing_memory.ram_pool.untracked_frees, u64(0))
		testing.expect_value(test_context, len(tracing_memory.ram_pool.allocations), 0)
	}
}

@(private="file")
mock_failing_resize_proc :: proc(
	allocator_data: rawptr,
	mode: mem.Allocator_Mode,
	size: int,
	alignment: int,
	old_memory: rawptr,
	old_size: int,
	location := #caller_location,
) -> ([]byte, mem.Allocator_Error) {
	mock_state := cast(^MockFailingResizeState)allocator_data
	if mode == .Resize || mode == .Resize_Non_Zeroed {
		return nil, .Out_Of_Memory
	}
	return mock_state.inner_allocator.procedure(
		mock_state.inner_allocator.data,
		mode,
		size,
		alignment,
		old_memory,
		old_size,
		location,
	)
}

@(private="file")
stress_worker_proc :: proc(worker_data: ^StressWorkerData) {
	for iteration_index in 0 ..< STRESS_ITERATIONS_PER_THREAD {
		initial_size := 32 + ((iteration_index + worker_data.worker_index * 17) % 512)
		allocated_bytes, allocation_error := mem.alloc_bytes(initial_size, 16, worker_data.traced_allocator)
		if allocation_error != .None || raw_data(allocated_bytes) == nil do continue

		resized_size := initial_size + 64
		resized_pointer, resize_error := mem.resize(
			raw_data(allocated_bytes),
			initial_size,
			resized_size,
			16,
			worker_data.traced_allocator,
		)
		if resize_error == .None && resized_pointer != nil {
			mem.free(resized_pointer, worker_data.traced_allocator)
		} else {
			mem.free(raw_data(allocated_bytes), worker_data.traced_allocator)
		}
	}
}
