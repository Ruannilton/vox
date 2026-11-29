package engine

import "core:c"
import "core:sync"
import tracy "../../vendor/tracy"
import vma "shared:vma"
import vk "vendor:vulkan"

TRACY_ENABLE :: #config(TRACY_ENABLE, false)

when TRACY_ENABLE {
	ZoneCtx :: tracy.ZoneCtx
	TracingLock :: struct {
		ctx:       ^tracy.LockCtx,
		announced: bool,
	}
} else {
	ZoneCtx :: struct {}
	TracingLock :: struct {}
}

tracing_queue_lock: TracingLock
tracing_results_lock: TracingLock
tracing_frame_lock: TracingLock
tracing_command_lock: TracingLock
tracing_mirror_lock: TracingLock
tracing_edit_lock: TracingLock

when TRACY_ENABLE {
	@(private)
	queue_lock_source_location := tracy.SourceLocationData {
		name     = "queue_mutex",
		function = "queue_mutex",
		file     = "src/engine/voxel_engine.odin",
		line     = 0,
		color    = 0,
	}

	@(private)
	results_lock_source_location := tracy.SourceLocationData {
		name     = "results_mutex",
		function = "results_mutex",
		file     = "src/engine/telemetry.odin",
		line     = 0,
		color    = 0,
	}

	@(private)
	frame_lock_source_location := tracy.SourceLocationData {
		name     = "frame_mutex",
		function = "frame_mutex",
		file     = "src/engine/voxel_engine.odin",
		line     = 0,
		color    = 0,
	}

	@(private)
	command_lock_source_location := tracy.SourceLocationData {
		name     = "command_mutex",
		function = "command_mutex",
		file     = "src/engine/physics.odin",
		line     = 0,
		color    = 0,
	}

	@(private)
	mirror_lock_source_location := tracy.SourceLocationData {
		name     = "mirror_mutex",
		function = "mirror_mutex",
		file     = "src/engine/voxel_mirror.odin",
		line     = 0,
		color    = 0,
	}

	@(private)
	edit_lock_source_location := tracy.SourceLocationData {
		name     = "edit_mutex",
		function = "edit_mutex",
		file     = "src/engine/voxel_edit.odin",
		line     = 0,
		color    = 0,
	}

	@(deferred_out=zone_end)
	ZoneN :: #force_inline proc(name: string, active := true, location := #caller_location) -> (ctx: ZoneCtx) {
		if !tracy.ProfilerStarted() do return
		return tracy.ZoneBegin(active, tracy.TRACY_CALLSTACK, name, 0, location)
	}

	@(deferred_out=zone_end)
	Zone :: #force_inline proc(name: string = "", active := true, location := #caller_location) -> (ctx: ZoneCtx) {
		if !tracy.ProfilerStarted() do return
		return tracy.ZoneBegin(active, tracy.TRACY_CALLSTACK, name, 0, location)
	}
} else {
	@(deferred_out=zone_end)
	ZoneN :: #force_inline proc(name: string, active := true) -> (ctx: ZoneCtx) {
		return
	}

	@(deferred_out=zone_end)
	Zone :: #force_inline proc(name: string = "", active := true) -> (ctx: ZoneCtx) {
		return
	}
}

FrameMark :: #force_inline proc() {
	when TRACY_ENABLE {
		tracy.FrameMark()
	}
}

PlotInt :: #force_inline proc(name: cstring, value: i64) {
	when TRACY_ENABLE {
		tracy.PlotI(name, value)
	}
}

SetThreadName :: #force_inline proc(name: cstring) {
	when TRACY_ENABLE {
		tracy.SetThreadName(name)
	}
}

Message :: #force_inline proc(text: string) {
	when TRACY_ENABLE {
		tracy.MessageS(text)
	}
}

AppInfo :: #force_inline proc(text: string) {
	when TRACY_ENABLE {
		tracy.AppInfo(text)
	}
}

TracingIsConnected :: #force_inline proc() -> bool {
	when TRACY_ENABLE {
		return tracy.IsConnected()
	} else {
		return false
	}
}

// VS-16 (instrumentação contínua): memory profiling por alocação (AllocN/FreeN)
// DESATIVADO por padrão — frees sem alloc correspondente na sessão terminam a
// captura no profiler ("Memory free event without a matching allocation").
// Reative com -define:TRACY_MEMORY_ENABLE=true para investigar; os plots
// vram_* (estatísticas VMA por frame) não são afetados por esta chave.
TRACY_MEMORY_ENABLE :: #config(TRACY_MEMORY_ENABLE, false)

when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
	@(private)
	TracedAllocation :: struct {
		ptr:  rawptr,
		size: c.size_t,
		name: cstring,
	}

	@(private)
	traced_allocations: [dynamic]TracedAllocation

	@(private)
	traced_allocations_mutex: sync.Mutex

	@(private)
	tracing_was_connected: bool
}

tracing_memory_alloc :: proc(ptr: rawptr, size: c.size_t, name: cstring) -> bool {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !tracy.ProfilerStarted() || !tracy.IsConnected() do return false
		tracy.AllocN(ptr, size, name)
		sync.mutex_lock(&traced_allocations_mutex)
		append(&traced_allocations, TracedAllocation{ptr = ptr, size = size, name = name})
		sync.mutex_unlock(&traced_allocations_mutex)
		return true
	} else {
		return false
	}
}

tracing_memory_free :: proc(ptr: rawptr, traced: bool) {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !traced do return
		found := false
		sync.mutex_lock(&traced_allocations_mutex)
		for allocation, index in traced_allocations {
			if allocation.ptr == ptr {
				unordered_remove(&traced_allocations, index)
				found = true
				break
			}
		}
		sync.mutex_unlock(&traced_allocations_mutex)
		if !found {
			tracy.MessageS("tracing: free suprimido sem alloc registrada (par alloc/free inconsistente)")
			return
		}
		if !tracy.ProfilerStarted() || !tracy.IsConnected() do return
		tracy.Free(ptr)
	}
}

// Re-emite as allocs vivas a cada transição desconectado→conectado, para que a
// nova sessão de captura tenha o par alloc/free completo dos recursos existentes.
tracing_memory_sync_connection :: proc() {
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		if !tracy.ProfilerStarted() do return
		connected := tracy.IsConnected()
		if connected && !tracing_was_connected {
			sync.mutex_lock(&traced_allocations_mutex)
			for allocation in traced_allocations {
				tracy.AllocN(allocation.ptr, allocation.size, allocation.name)
			}
			sync.mutex_unlock(&traced_allocations_mutex)
		}
		tracing_was_connected = connected
	}
}

// VS-16 (instrumentação contínua): estatísticas VMA 1×/frame — 1 chamada
// CalculateStatistics (lenta, ~µs) somente com o profiler conectado.
tracing_vram_plot_frame :: proc() {
	if !TracingIsConnected() do return
	statistics: vma.TotalStatistics
	vma.CalculateStatistics(app.vmaAllocator, &statistics)
	tracy.PlotI("vram_total_mb", i64(statistics.total.statistics.allocationBytes >> 20))
	tracy.PlotI("vram_block_mb", i64(statistics.total.statistics.blockBytes >> 20))
	tracy.PlotI("vram_blocks", i64(statistics.total.statistics.blockCount))
	tracy.PlotI("vram_allocations", i64(statistics.total.statistics.allocationCount))
	if tracing_device_local_heap_index < 0 {
		memory_properties: vk.PhysicalDeviceMemoryProperties
		vk.GetPhysicalDeviceMemoryProperties(app.vkPhysicalDevice, &memory_properties)
		tracing_device_local_heap_index = 0
		for heap_index in 0 ..< memory_properties.memoryHeapCount {
			if .DEVICE_LOCAL in memory_properties.memoryHeaps[heap_index].flags {
				tracing_device_local_heap_index = int(heap_index)
				break
			}
		}
	}
	device_local := statistics.memoryHeap[tracing_device_local_heap_index]
	tracy.PlotI("vram_device_local_mb", i64(device_local.statistics.allocationBytes >> 20))
}

@(private)
tracing_device_local_heap_index: int = -1

TracingStartup :: #force_inline proc() {
	when TRACY_ENABLE {
		tracy.StartupProfiler()
		tracing_gpu_init()
		tracing_locks_init()
	}
}

TracingShutdown :: #force_inline proc(full_teardown := true) {
	when TRACY_ENABLE {
		if full_teardown do tracing_gpu_shutdown()
		tracy.ShutdownProfiler()
	}
}

tracing_locks_init :: proc() {
	when TRACY_ENABLE {
		tracing_queue_lock.ctx = tracy.LockAnnounce(&queue_lock_source_location)
		tracing_results_lock.ctx = tracy.LockAnnounce(&results_lock_source_location)
		tracing_frame_lock.ctx = tracy.LockAnnounce(&frame_lock_source_location)
		tracing_command_lock.ctx = tracy.LockAnnounce(&command_lock_source_location)
		tracing_mirror_lock.ctx = tracy.LockAnnounce(&mirror_lock_source_location)
		tracing_edit_lock.ctx = tracy.LockAnnounce(&edit_lock_source_location)
		tracing_queue_lock.announced = true
		tracing_results_lock.announced = true
		tracing_frame_lock.announced = true
		tracing_command_lock.announced = true
		tracing_mirror_lock.announced = true
		tracing_edit_lock.announced = true
	}
}

tracing_mutex_lock :: proc(mutex: ^sync.Mutex, lock: ^TracingLock) {
	when TRACY_ENABLE {
		if lock.announced && tracy.ProfilerStarted() do tracy.LockBefore(lock.ctx)
	}
	sync.mutex_lock(mutex)
	when TRACY_ENABLE {
		if lock.announced && tracy.ProfilerStarted() do tracy.LockAfter(lock.ctx)
	}
}

tracing_mutex_unlock :: proc(mutex: ^sync.Mutex, lock: ^TracingLock) {
	sync.mutex_unlock(mutex)
	when TRACY_ENABLE {
		if lock.announced && tracy.ProfilerStarted() do tracy.LockAfterUnlock(lock.ctx)
	}
}

@(private)
zone_end :: #force_inline proc(ctx: ZoneCtx) {
	when TRACY_ENABLE {
		if !tracy.ProfilerStarted() do return
		tracy.ZoneEnd(ctx)
	}
}
