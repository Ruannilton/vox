package engine

import "core:sync"
import tracy "../../vendor/tracy"

TRACY_ENABLE :: #config(TRACY_ENABLE, false)

when TRACY_ENABLE {
	when ODIN_OS == .Windows {
		@(require)
		foreign import tracy_crt {
			"system:msvcrt.lib",
			"system:ucrt.lib",
		}
	}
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
tracing_light_lock: TracingLock
tracing_multiblock_lock: TracingLock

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

	@(private)
	light_lock_source_location := tracy.SourceLocationData {
		name     = "light_stage_mutex",
		function = "light_stage_mutex",
		file     = "src/engine/voxel_light.odin",
		line     = 0,
		color    = 0,
	}

	@(private)
	multiblock_lock_source_location := tracy.SourceLocationData {
		name     = "multiblock_mutex",
		function = "multiblock_mutex",
		file     = "src/engine/voxel_multiblock.odin",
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

PlotConfig :: #force_inline proc(name: cstring, format: tracy.TracyPlotFormatEnum, step, fill: b32, color: u32) {
	when TRACY_ENABLE {
		tracy.PlotConfig(name, format, step, fill, color)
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
		return tracy.ProfilerStarted() && tracy.IsConnected()
	} else {
		return false
	}
}

TracingStartup :: #force_inline proc() {
	when TRACY_ENABLE {
		tracy.StartupProfiler()
		tracing_memory_on_startup()
		tracing_gpu_init()
		tracing_locks_init()
	}
}

TracingShutdown :: #force_inline proc(full_teardown := true) {
	when TRACY_ENABLE {
		if full_teardown do tracing_gpu_shutdown()
		tracing_memory_on_shutdown()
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
		tracing_light_lock.ctx = tracy.LockAnnounce(&light_lock_source_location)
		tracing_multiblock_lock.ctx = tracy.LockAnnounce(&multiblock_lock_source_location)
		tracing_queue_lock.announced = true
		tracing_results_lock.announced = true
		tracing_frame_lock.announced = true
		tracing_command_lock.announced = true
		tracing_mirror_lock.announced = true
		tracing_edit_lock.announced = true
		tracing_light_lock.announced = true
		tracing_multiblock_lock.announced = true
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
