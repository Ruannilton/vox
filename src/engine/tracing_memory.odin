package engine

import "base:runtime"
import "core:c"
import "core:log"
import "core:mem"
import "core:sync"
import "core:sys/windows"
import "core:time"
import tracy "../../vendor/tracy"
import vma "shared:vma"
import vk "vendor:vulkan"

TRACY_MEMORY_ENABLE :: #config(TRACY_MEMORY_ENABLE, TRACY_ENABLE)
TRACY_MEMORY_CALLSTACK :: #config(TRACY_MEMORY_CALLSTACK, tracy.TRACY_CALLSTACK when TRACY_ENABLE else 0)
TRACY_POOL_VRAM :: cstring("VRAM")
TRACY_POOL_VRAM_BLOCKS :: cstring("VRAM_Blocks")
TRACY_PROCESS_MEMORY_INTERVAL_MS :: 250.0

MemoryShadowPool :: struct {
	mutex:           sync.Mutex,
	allocations:     map[rawptr]c.size_t,
	live_bytes:      u64,
	live_count:      u64,
	untracked_frees: u64,
}

TracingMemoryRegistry :: struct {
	initialized:               bool,
	profiler_ready:            bool,
	backing_allocator:         mem.Allocator,
	ram_pool:                  MemoryShadowPool,
	vram_pool:                 MemoryShadowPool,
	vram_block_pool:           MemoryShadowPool,
	device_local_heap_index:   int,
	has_process_memory_sample: bool,
	last_process_memory_tick:  time.Tick,
	cached_working_set_bytes:  i64,
	cached_private_bytes:      i64,
}

@(private)
tracing_memory: TracingMemoryRegistry = {
	device_local_heap_index = -1,
}

@(private="file")
vma_device_memory_callbacks := vma.DeviceMemoryCallbacks {
	pfnAllocate = vma_device_memory_allocate_callback,
	pfnFree     = vma_device_memory_free_callback,
	pUserData   = nil,
}

tracing_memory_init :: proc(backing_allocator: mem.Allocator) -> mem.Allocator {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		tracing_memory = {
			initialized             = true,
			backing_allocator       = backing_allocator,
			device_local_heap_index = -1,
		}
		tracing_memory.ram_pool.allocations = make(map[rawptr]c.size_t, 4096, backing_allocator)
		tracing_memory.vram_pool.allocations = make(map[rawptr]c.size_t, 256, backing_allocator)
		tracing_memory.vram_block_pool.allocations = make(map[rawptr]c.size_t, 64, backing_allocator)
		return mem.Allocator{
			data      = &tracing_memory,
			procedure = tracing_allocator_proc,
		}
	} else {
		return backing_allocator
	}
}

tracing_memory_destroy :: proc() {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !tracing_memory.initialized do return

		ram_untracked_frees := read_untracked_frees(&tracing_memory.ram_pool)
		vram_untracked_frees := read_untracked_frees(&tracing_memory.vram_pool)
		vram_block_untracked_frees := read_untracked_frees(&tracing_memory.vram_block_pool)

		sync.mutex_lock(&tracing_memory.ram_pool.mutex)
		delete(tracing_memory.ram_pool.allocations)
		tracing_memory.ram_pool.allocations = nil
		sync.mutex_unlock(&tracing_memory.ram_pool.mutex)

		sync.mutex_lock(&tracing_memory.vram_pool.mutex)
		delete(tracing_memory.vram_pool.allocations)
		tracing_memory.vram_pool.allocations = nil
		sync.mutex_unlock(&tracing_memory.vram_pool.mutex)

		sync.mutex_lock(&tracing_memory.vram_block_pool.mutex)
		delete(tracing_memory.vram_block_pool.allocations)
		tracing_memory.vram_block_pool.allocations = nil
		sync.mutex_unlock(&tracing_memory.vram_block_pool.mutex)

		tracing_memory.initialized = false
		tracing_memory.profiler_ready = false

		log.infof(
			"tracing_memory_destroy: untracked_frees ram=%d vram=%d vram_blocks=%d",
			ram_untracked_frees,
			vram_untracked_frees,
			vram_block_untracked_frees,
		)
	}
}

tracing_memory_plot_frame :: proc() {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !TracingIsConnected() do return
		zone := ZoneN("tracing_memory_plot")
		_ = zone

		ram_bytes, ram_count := read_shadow_pool_totals(&tracing_memory.ram_pool)
		vram_bytes, vram_count := read_shadow_pool_totals(&tracing_memory.vram_pool)
		vram_block_bytes, vram_block_count := read_shadow_pool_totals(&tracing_memory.vram_block_pool)

		PlotInt("RAM/odin_heap", i64(ram_bytes))
		PlotInt("RAM/odin_alloc_count", i64(ram_count))
		PlotInt("VRAM/vma_allocations", i64(vram_bytes))
		PlotInt("VRAM/vma_allocation_count", i64(vram_count))
		PlotInt("VRAM/vma_blocks", i64(vram_block_bytes))
		PlotInt("VRAM/vma_block_count", i64(vram_block_count))

		emit_vram_heap_budget_plots()
		update_process_memory_counters()
	} else when TRACY_ENABLE {
		if !TracingIsConnected() do return
		emit_vram_heap_budget_plots()
	}
}

@(private)
tracing_vram_alloc :: proc(allocation_pointer: rawptr, memory_size: c.size_t) {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !tracing_memory.initialized || allocation_pointer == nil || memory_size == 0 do return
		shadow_pool_alloc_named(&tracing_memory.vram_pool, allocation_pointer, memory_size, TRACY_POOL_VRAM)
	}
}

@(private)
tracing_vram_free :: proc(allocation_pointer: rawptr) {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !tracing_memory.initialized || allocation_pointer == nil do return
		shadow_pool_free_named(&tracing_memory.vram_pool, allocation_pointer, TRACY_POOL_VRAM)
	}
}

@(private)
tracing_vma_device_memory_callbacks_ptr :: proc() -> ^vma.DeviceMemoryCallbacks {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		return &vma_device_memory_callbacks
	} else {
		return nil
	}
}

@(private)
tracing_memory_on_startup :: proc() {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !tracing_memory.initialized do return

		flush_shadow_pool(&tracing_memory.ram_pool, nil)
		flush_shadow_pool(&tracing_memory.vram_pool, TRACY_POOL_VRAM)
		flush_shadow_pool(&tracing_memory.vram_block_pool, TRACY_POOL_VRAM_BLOCKS)
		tracing_memory.profiler_ready = true

		resolve_device_local_heap_index()
		configure_memory_plots()
	}
}

@(private)
tracing_memory_on_shutdown :: proc() {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !tracing_memory.initialized do return

		sync.mutex_lock(&tracing_memory.ram_pool.mutex)
		sync.mutex_lock(&tracing_memory.vram_pool.mutex)
		sync.mutex_lock(&tracing_memory.vram_block_pool.mutex)
		tracing_memory.profiler_ready = false
		ram_untracked_frees := tracing_memory.ram_pool.untracked_frees
		vram_untracked_frees := tracing_memory.vram_pool.untracked_frees
		vram_block_untracked_frees := tracing_memory.vram_block_pool.untracked_frees
		sync.mutex_unlock(&tracing_memory.vram_block_pool.mutex)
		sync.mutex_unlock(&tracing_memory.vram_pool.mutex)
		sync.mutex_unlock(&tracing_memory.ram_pool.mutex)

		log.infof(
			"tracing_memory_on_shutdown: untracked_frees ram=%d vram=%d vram_blocks=%d",
			ram_untracked_frees,
			vram_untracked_frees,
			vram_block_untracked_frees,
		)
	}
}

@(private="file")
tracing_allocator_proc :: proc(
	allocator_data: rawptr,
	mode: mem.Allocator_Mode,
	size: int,
	alignment: int,
	old_memory: rawptr,
	old_size: int,
	location := #caller_location,
) -> ([]byte, mem.Allocator_Error) {
	registry := cast(^TracingMemoryRegistry)allocator_data
	switch mode {
	case .Alloc, .Alloc_Non_Zeroed:
		sync.mutex_lock(&registry.ram_pool.mutex)
		result, allocation_error := registry.backing_allocator.procedure(
			registry.backing_allocator.data,
			mode,
			size,
			alignment,
			old_memory,
			old_size,
			location,
		)
		if allocation_error == .None && raw_data(result) != nil && size > 0 {
			allocation_pointer := raw_data(result)
			if existing_size, exists := registry.ram_pool.allocations[allocation_pointer]; exists {
				registry.ram_pool.live_bytes -= u64(existing_size)
				registry.ram_pool.live_count -= 1
				if registry.profiler_ready {
					tracy.Free(allocation_pointer, 0)
				}
			}
			registry.ram_pool.allocations[allocation_pointer] = c.size_t(size)
			registry.ram_pool.live_bytes += u64(size)
			registry.ram_pool.live_count += 1
			if registry.profiler_ready {
				tracy.Alloc(allocation_pointer, c.size_t(size), TRACY_MEMORY_CALLSTACK)
			}
		}
		sync.mutex_unlock(&registry.ram_pool.mutex)
		return result, allocation_error

	case .Free:
		sync.mutex_lock(&registry.ram_pool.mutex)
		if old_memory != nil {
			if tracked_size, exists := registry.ram_pool.allocations[old_memory]; exists {
				delete_key(&registry.ram_pool.allocations, old_memory)
				registry.ram_pool.live_bytes -= u64(tracked_size)
				registry.ram_pool.live_count -= 1
				if registry.profiler_ready {
					tracy.Free(old_memory, TRACY_MEMORY_CALLSTACK)
				}
			} else {
				registry.ram_pool.untracked_frees += 1
			}
		}
		result, allocation_error := registry.backing_allocator.procedure(
			registry.backing_allocator.data,
			mode,
			size,
			alignment,
			old_memory,
			old_size,
			location,
		)
		sync.mutex_unlock(&registry.ram_pool.mutex)
		return result, allocation_error

	case .Resize, .Resize_Non_Zeroed:
		sync.mutex_lock(&registry.ram_pool.mutex)
		was_tracked := false
		tracked_old_size: c.size_t = 0
		if old_memory != nil {
			if found_size, exists := registry.ram_pool.allocations[old_memory]; exists {
				was_tracked = true
				tracked_old_size = found_size
				delete_key(&registry.ram_pool.allocations, old_memory)
				registry.ram_pool.live_bytes -= u64(tracked_old_size)
				registry.ram_pool.live_count -= 1
				if registry.profiler_ready {
					tracy.Free(old_memory, TRACY_MEMORY_CALLSTACK)
				}
			}
		}
		result, allocation_error := registry.backing_allocator.procedure(
			registry.backing_allocator.data,
			mode,
			size,
			alignment,
			old_memory,
			old_size,
			location,
		)
		if allocation_error == .None {
			if raw_data(result) != nil && size > 0 {
				new_pointer := raw_data(result)
				if existing_size, exists := registry.ram_pool.allocations[new_pointer]; exists {
					registry.ram_pool.live_bytes -= u64(existing_size)
					registry.ram_pool.live_count -= 1
					if registry.profiler_ready {
						tracy.Free(new_pointer, 0)
					}
				}
				registry.ram_pool.allocations[new_pointer] = c.size_t(size)
				registry.ram_pool.live_bytes += u64(size)
				registry.ram_pool.live_count += 1
				if registry.profiler_ready {
					tracy.Alloc(new_pointer, c.size_t(size), TRACY_MEMORY_CALLSTACK)
				}
			}
		} else if was_tracked {
			registry.ram_pool.allocations[old_memory] = tracked_old_size
			registry.ram_pool.live_bytes += u64(tracked_old_size)
			registry.ram_pool.live_count += 1
			if registry.profiler_ready {
				tracy.Alloc(old_memory, tracked_old_size, 0)
			}
		}
		sync.mutex_unlock(&registry.ram_pool.mutex)
		return result, allocation_error

	case .Free_All, .Query_Features, .Query_Info:
		return registry.backing_allocator.procedure(
			registry.backing_allocator.data,
			mode,
			size,
			alignment,
			old_memory,
			old_size,
			location,
		)
	}
	return nil, .Mode_Not_Implemented
}

@(private="file")
vma_device_memory_allocate_callback :: proc "c" (
	allocator: vma.Allocator,
	memory_type: u32,
	memory: vk.DeviceMemory,
	size: vk.DeviceSize,
	user_data: rawptr,
) {
	context = runtime.default_context()
	_ = allocator
	_ = memory_type
	_ = user_data
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !tracing_memory.initialized do return
		memory_pointer := rawptr(uintptr(memory))
		if memory_pointer == nil || size == 0 do return
		shadow_pool_alloc_named(&tracing_memory.vram_block_pool, memory_pointer, c.size_t(size), TRACY_POOL_VRAM_BLOCKS)
	}
}

@(private="file")
vma_device_memory_free_callback :: proc "c" (
	allocator: vma.Allocator,
	memory_type: u32,
	memory: vk.DeviceMemory,
	size: vk.DeviceSize,
	user_data: rawptr,
) {
	context = runtime.default_context()
	_ = allocator
	_ = memory_type
	_ = size
	_ = user_data
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !tracing_memory.initialized do return
		memory_pointer := rawptr(uintptr(memory))
		if memory_pointer == nil do return
		shadow_pool_free_named(&tracing_memory.vram_block_pool, memory_pointer, TRACY_POOL_VRAM_BLOCKS)
	}
}

@(private="file")
shadow_pool_alloc_named :: proc(pool: ^MemoryShadowPool, allocation_pointer: rawptr, memory_size: c.size_t, pool_name: cstring) {
	sync.mutex_lock(&pool.mutex)
	if existing_size, exists := pool.allocations[allocation_pointer]; exists {
		pool.live_bytes -= u64(existing_size)
		pool.live_count -= 1
		if tracing_memory.profiler_ready {
			tracy.FreeN(allocation_pointer, pool_name, 0)
		}
	}
	pool.allocations[allocation_pointer] = memory_size
	pool.live_bytes += u64(memory_size)
	pool.live_count += 1
	if tracing_memory.profiler_ready {
		tracy.AllocN(allocation_pointer, memory_size, pool_name, TRACY_MEMORY_CALLSTACK)
	}
	sync.mutex_unlock(&pool.mutex)
}

@(private="file")
shadow_pool_free_named :: proc(pool: ^MemoryShadowPool, allocation_pointer: rawptr, pool_name: cstring) {
	sync.mutex_lock(&pool.mutex)
	if tracked_size, exists := pool.allocations[allocation_pointer]; exists {
		delete_key(&pool.allocations, allocation_pointer)
		pool.live_bytes -= u64(tracked_size)
		pool.live_count -= 1
		if tracing_memory.profiler_ready {
			tracy.FreeN(allocation_pointer, pool_name, TRACY_MEMORY_CALLSTACK)
		}
	} else {
		pool.untracked_frees += 1
	}
	sync.mutex_unlock(&pool.mutex)
}

@(private="file")
flush_shadow_pool :: proc(pool: ^MemoryShadowPool, pool_name: cstring) {
	sync.mutex_lock(&pool.mutex)
	for allocation_pointer, memory_size in pool.allocations {
		if pool_name == nil {
			tracy.Alloc(allocation_pointer, memory_size, 0)
		} else {
			tracy.AllocN(allocation_pointer, memory_size, pool_name, 0)
		}
	}
	sync.mutex_unlock(&pool.mutex)
}

@(private="file")
read_shadow_pool_totals :: proc(pool: ^MemoryShadowPool) -> (u64, u64) {
	sync.mutex_lock(&pool.mutex)
	live_bytes := pool.live_bytes
	live_count := pool.live_count
	sync.mutex_unlock(&pool.mutex)
	return live_bytes, live_count
}

@(private="file")
read_untracked_frees :: proc(pool: ^MemoryShadowPool) -> u64 {
	sync.mutex_lock(&pool.mutex)
	untracked_frees := pool.untracked_frees
	sync.mutex_unlock(&pool.mutex)
	return untracked_frees
}

@(private="file")
resolve_device_local_heap_index :: proc() {
	if tracing_memory.device_local_heap_index >= 0 do return
	if app.vkPhysicalDevice == nil do return
	memory_properties: vk.PhysicalDeviceMemoryProperties
	vk.GetPhysicalDeviceMemoryProperties(app.vkPhysicalDevice, &memory_properties)
	tracing_memory.device_local_heap_index = 0
	for heap_index in 0 ..< memory_properties.memoryHeapCount {
		if .DEVICE_LOCAL in memory_properties.memoryHeaps[heap_index].flags {
			tracing_memory.device_local_heap_index = int(heap_index)
			break
		}
	}
}

@(private="file")
configure_memory_plots :: proc() {
	PlotConfig("RAM/odin_heap", .Memory, false, true, 0)
	PlotConfig("RAM/process_working_set", .Memory, false, true, 0)
	PlotConfig("RAM/process_private", .Memory, false, true, 0)
	PlotConfig("VRAM/vma_allocations", .Memory, false, true, 0)
	PlotConfig("VRAM/vma_blocks", .Memory, false, true, 0)
	PlotConfig("VRAM/device_local_used", .Memory, false, true, 0)
	PlotConfig("VRAM/device_local_budget", .Memory, false, true, 0)
	PlotConfig("RAM/odin_alloc_count", .Number, false, true, 0)
	PlotConfig("VRAM/vma_allocation_count", .Number, false, true, 0)
	PlotConfig("VRAM/vma_block_count", .Number, false, true, 0)
}

@(private="file")
emit_vram_heap_budget_plots :: proc() {
	if app.vmaAllocator == nil do return
	resolve_device_local_heap_index()
	if tracing_memory.device_local_heap_index < 0 do return
	budgets: [vk.MAX_MEMORY_HEAPS]vma.Budget
	vma.GetHeapBudgets(app.vmaAllocator, &budgets[0])
	device_local := budgets[tracing_memory.device_local_heap_index]
	PlotInt("VRAM/device_local_used", i64(device_local.usage))
	PlotInt("VRAM/device_local_budget", i64(device_local.budget))
}

@(private="file")
update_process_memory_counters :: proc() {
	when ODIN_OS == .Windows {
		should_sample := !tracing_memory.has_process_memory_sample || time.duration_milliseconds(time.tick_since(tracing_memory.last_process_memory_tick)) >= TRACY_PROCESS_MEMORY_INTERVAL_MS
		if should_sample {
			counters: windows.PROCESS_MEMORY_COUNTERS_EX
			counters.cb = size_of(windows.PROCESS_MEMORY_COUNTERS_EX)
			if windows.GetProcessMemoryInfo(windows.GetCurrentProcess(), &counters.counter, counters.cb) != windows.FALSE {
				tracing_memory.cached_working_set_bytes = i64(counters.WorkingSetSize)
				tracing_memory.cached_private_bytes = i64(counters.PrivateUsage)
				tracing_memory.has_process_memory_sample = true
				tracing_memory.last_process_memory_tick = time.tick_now()
			}
		}
		if tracing_memory.has_process_memory_sample {
			PlotInt("RAM/process_working_set", tracing_memory.cached_working_set_bytes)
			PlotInt("RAM/process_private", tracing_memory.cached_private_bytes)
		}
	}
}
