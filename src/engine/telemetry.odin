package engine

import "core:fmt"
import "core:log"
import "core:os"
import "core:strings"
import "core:sync"
import "core:time"
import vma "shared:vma"
import vk "vendor:vulkan"

TELEMETRY_DEFAULT_ENABLED :: true
TELEMETRY_CSV_INTERVAL_MILLISECONDS :: 500.0
TELEMETRY_GFX_QUERY_COUNT :: 16
TELEMETRY_COMPUTE_QUERY_COUNT :: 8
TELEMETRY_OPERATION_COUNT :: 7

TelemetryOperation :: enum {
	Generate,
	Pack,
	ApplyEdits,
	BuildWorkQueue,
	FinalizeWorkQueue,
	MeshDraw,
	FrameTotal,
}

TelemetryHeapSample :: struct {
	used_bytes:       u64,
	budget_bytes:     u64,
	block_bytes:      u64,
	allocation_bytes: u64,
	block_count:      u32,
	allocation_count: u32,
}

Telemetry :: struct {
	enabled:             bool,
	times_available:     bool,
	timestamp_period_ns: f64,
	gfx_pools:           [MAX_FRAMES_IN_FLIGHT]vk.QueryPool,
	gfx_slot_submitted:  [MAX_FRAMES_IN_FLIGHT]bool,
	compute_pools:       [dynamic]vk.QueryPool,
	results_mutex:       sync.Mutex,
	last_times_us:       [TELEMETRY_OPERATION_COUNT]f64,
	heap_count:          u32,
	heaps:               [vk.MAX_MEMORY_HEAPS]TelemetryHeapSample,
	csv_file:            ^os.File,
	last_csv_tick:       time.Tick,
}

telemetry: Telemetry

@(private)
session_start_tick := time.tick_now()

telemetry_init :: proc() {
	telemetry.enabled = TELEMETRY_DEFAULT_ENABLED
	if !telemetry.enabled do return

	memory_properties: vk.PhysicalDeviceMemoryProperties
	vk.GetPhysicalDeviceMemoryProperties(app.vkPhysicalDevice, &memory_properties)
	telemetry.heap_count = memory_properties.memoryHeapCount

	telemetry_csv_open()

	device_properties: vk.PhysicalDeviceProperties
	vk.GetPhysicalDeviceProperties(app.vkPhysicalDevice, &device_properties)
	telemetry.timestamp_period_ns = f64(device_properties.limits.timestampPeriod)

	queue_family_count: u32
	vk.GetPhysicalDeviceQueueFamilyProperties(app.vkPhysicalDevice, &queue_family_count, nil)
	queue_families := make([]vk.QueueFamilyProperties, queue_family_count, context.temp_allocator)
	vk.GetPhysicalDeviceQueueFamilyProperties(app.vkPhysicalDevice, &queue_family_count, raw_data(queue_families))

	graphics_timestamp_valid_bits := queue_families[app.queues[.Graphics].familyIndex].timestampValidBits
	compute_timestamp_valid_bits := queue_families[app.queues[.Compute].familyIndex].timestampValidBits
	telemetry.times_available =
		telemetry.timestamp_period_ns > 0 &&
		bool(device_properties.limits.timestampComputeAndGraphics) &&
		graphics_timestamp_valid_bits > 0 &&
		compute_timestamp_valid_bits > 0

	if !telemetry.times_available {
		return
	}

	graphics_query_pool_info := vk.QueryPoolCreateInfo {
		sType      = .QUERY_POOL_CREATE_INFO,
		queryType  = .TIMESTAMP,
		queryCount = TELEMETRY_GFX_QUERY_COUNT,
	}
	for &graphics_pool in telemetry.gfx_pools {
		vk_check(vk.CreateQueryPool(app.vkDevice, &graphics_query_pool_info, nil, &graphics_pool))
	}

	compute_query_pool_info := vk.QueryPoolCreateInfo {
		sType      = .QUERY_POOL_CREATE_INFO,
		queryType  = .TIMESTAMP,
		queryCount = TELEMETRY_COMPUTE_QUERY_COUNT,
	}
	telemetry.compute_pools = make([dynamic]vk.QueryPool, 0, config.batches_in_flight)
	for batch_index in 0 ..< config.batches_in_flight {
		compute_pool: vk.QueryPool
		vk_check(vk.CreateQueryPool(app.vkDevice, &compute_query_pool_info, nil, &compute_pool))
		append(&telemetry.compute_pools, compute_pool)
	}
}

telemetry_destroy :: proc() {
	for graphics_pool in telemetry.gfx_pools {
		if graphics_pool != 0 do vk.DestroyQueryPool(app.vkDevice, graphics_pool, nil)
	}
	for compute_pool in telemetry.compute_pools {
		if compute_pool != 0 do vk.DestroyQueryPool(app.vkDevice, compute_pool, nil)
	}
	delete(telemetry.compute_pools)
	if telemetry.csv_file != nil {
		os.close(telemetry.csv_file)
	}
}

telemetry_toggle :: proc() {
	telemetry.enabled = !telemetry.enabled
}

telemetry_last_frame_total_ms :: proc() -> (f64, bool) {
	if !telemetry.enabled || !telemetry.times_available do return 0, false
	tracing_mutex_lock(&telemetry.results_mutex, &tracing_results_lock)
	frame_total_microseconds := telemetry.last_times_us[TelemetryOperation.FrameTotal]
	tracing_mutex_unlock(&telemetry.results_mutex, &tracing_results_lock)
	return frame_total_microseconds / 1000.0, true
}

telemetry_begin_label :: proc(command_buffer: vk.CommandBuffer, label_name: cstring) {
	if !telemetry.enabled do return
	vk.CmdBeginDebugUtilsLabelEXT(
		command_buffer,
		&vk.DebugUtilsLabelEXT {
			sType      = .DEBUG_UTILS_LABEL_EXT,
			pLabelName = label_name,
		},
	)
}

telemetry_end_label :: proc(command_buffer: vk.CommandBuffer) {
	if !telemetry.enabled do return
	vk.CmdEndDebugUtilsLabelEXT(command_buffer)
}

telemetry_name_object :: proc(object_handle: u64, object_type: vk.ObjectType, name: cstring) {
	if !telemetry.enabled do return
	vk.SetDebugUtilsObjectNameEXT(
		app.vkDevice,
		&vk.DebugUtilsObjectNameInfoEXT {
			sType        = .DEBUG_UTILS_OBJECT_NAME_INFO_EXT,
			objectType   = object_type,
			objectHandle = object_handle,
			pObjectName  = name,
		},
	)
}

telemetry_timestamp_begin :: proc(command_buffer: vk.CommandBuffer, query_pool: vk.QueryPool, query_index: u32) {
	if !telemetry.enabled || !telemetry.times_available do return
	vk.CmdWriteTimestamp2(command_buffer, {.TOP_OF_PIPE}, query_pool, query_index)
}

telemetry_timestamp_end :: proc(command_buffer: vk.CommandBuffer, query_pool: vk.QueryPool, query_index: u32) {
	if !telemetry.enabled || !telemetry.times_available do return
	vk.CmdWriteTimestamp2(command_buffer, {.BOTTOM_OF_PIPE}, query_pool, query_index)
}

telemetry_reset_pool :: proc(command_buffer: vk.CommandBuffer, query_pool: vk.QueryPool, query_count: u32) {
	if !telemetry.enabled || !telemetry.times_available do return
	vk.CmdResetQueryPool(command_buffer, query_pool, 0, query_count)
}

telemetry_collect_graphics :: proc(frame_index: u32) {
	if !telemetry.enabled || !telemetry.times_available do return
	query_pool := telemetry.gfx_pools[frame_index]
	if query_pool == 0 do return
	if !telemetry.gfx_slot_submitted[frame_index] do return

	OperationQueryMapping :: struct {
		operation:   TelemetryOperation,
		first_query: u32,
	}
	graphics_operations := [?]OperationQueryMapping {
		{.FrameTotal, 0},
		{.ApplyEdits, 2},
		{.BuildWorkQueue, 4},
		{.FinalizeWorkQueue, 6},
		{.MeshDraw, 8},
	}
	for mapping in graphics_operations {
		query_values: [4]u64
		result := vk.GetQueryPoolResults(
			app.vkDevice,
			query_pool,
			mapping.first_query,
			2,
			size_of(query_values),
			raw_data(&query_values),
			16,
			{._64, .WITH_AVAILABILITY},
		)
		if result != .SUCCESS do continue
		telemetry_publish_pair(mapping.operation, query_values[:])
	}
}

telemetry_collect_compute :: proc(ring_index: int) {
	if !telemetry.enabled || !telemetry.times_available do return
	query_pool := telemetry.compute_pools[ring_index]
	if query_pool == 0 do return

	QUERY_COUNT :: 4
	query_values: [QUERY_COUNT * 2]u64
	result := vk.GetQueryPoolResults(
		app.vkDevice,
		query_pool,
		0,
		QUERY_COUNT,
		size_of(query_values),
		raw_data(&query_values),
		16,
		{._64, .WITH_AVAILABILITY},
	)
	if result != .SUCCESS do return

	telemetry_publish_pair(.Generate, query_values[0:4])
	telemetry_publish_pair(.Pack, query_values[4:8])
}

telemetry_service :: proc() {
	if !telemetry.enabled || telemetry.csv_file == nil do return
	if time.duration_milliseconds(time.tick_since(telemetry.last_csv_tick)) < TELEMETRY_CSV_INTERVAL_MILLISECONDS do return
	telemetry.last_csv_tick = time.tick_now()

	telemetry_collect_vram()

	tracing_mutex_lock(&telemetry.results_mutex, &tracing_results_lock)
	times := telemetry.last_times_us
	tracing_mutex_unlock(&telemetry.results_mutex, &tracing_results_lock)

	builder := strings.builder_make(context.temp_allocator)
	fmt.sbprintf(&builder, "%d,%d", i64(time.duration_milliseconds(time.tick_since(session_start_tick))), app.tick)
	for operation in TelemetryOperation {
		fmt.sbprintf(&builder, ",%.2f", times[operation])
	}
	for heap_index in 0 ..< telemetry.heap_count {
		sample := telemetry.heaps[heap_index]
		fmt.sbprintf(&builder, ",%.1f,%.1f", f64(sample.used_bytes) / 1048576.0, f64(sample.budget_bytes) / 1048576.0)
	}
	fmt.sbprintln(&builder)
	os.write_string(telemetry.csv_file, strings.to_string(builder))
}

telemetry_snapshot :: proc() {
	if !telemetry.enabled do return

	telemetry_collect_vram()
	statistics_string: cstring
	vma.BuildStatsString(app.vmaAllocator, &statistics_string, true)
	defer vma.FreeStatsString(app.vmaAllocator, statistics_string)

	tracing_mutex_lock(&telemetry.results_mutex, &tracing_results_lock)
	times := telemetry.last_times_us
	tracing_mutex_unlock(&telemetry.results_mutex, &tracing_results_lock)

	builder := strings.builder_make(context.temp_allocator)

	strings.write_string(&builder, "{\n")
	fmt.sbprintf(&builder, "  \"captured_at\": \"%s\",\n", telemetry_timestamp_string())
	fmt.sbprintf(&builder, "  \"tick\": %d,\n", app.tick)
	fmt.sbprintf(&builder, "  \"times_available\": %t,\n", telemetry.times_available)
	strings.write_string(&builder, "  \"times_us\": {")
	for operation, index in TelemetryOperation {
		if index > 0 do fmt.sbprintf(&builder, ", ")
		fmt.sbprintf(&builder, "\"%s\": %.2f", fmt.tprint(operation), times[operation])
	}
	strings.write_string(&builder, "},\n")
	strings.write_string(&builder, "  \"heaps\": [\n")
	for heap_index in 0 ..< telemetry.heap_count {
		sample := telemetry.heaps[heap_index]
		strings.write_string(&builder, "    {\"heap\": ")
		fmt.sbprintf(
			&builder,
			"%d, \"used_mib\": %.1f, \"budget_mib\": %.1f, \"block_mib\": %.1f, \"allocation_mib\": %.1f, \"blocks\": %d, \"allocations\": %d",
			heap_index,
			f64(sample.used_bytes) / 1048576.0,
			f64(sample.budget_bytes) / 1048576.0,
			f64(sample.block_bytes) / 1048576.0,
			f64(sample.allocation_bytes) / 1048576.0,
			sample.block_count,
			sample.allocation_count,
		)
		if heap_index + 1 < telemetry.heap_count {
			strings.write_string(&builder, "},\n")
		} else {
			strings.write_string(&builder, "}\n")
		}
	}
	strings.write_string(&builder, "  ],\n")
	fmt.sbprintf(&builder, "  \"vma_detailed_map\": %s\n", statistics_string)
	strings.write_string(&builder, "}\n")

	os.make_directory(telemetry_output_directory)
	snapshot_path := fmt.tprintf("%s/telemetry_%s_snapshot.json", telemetry_output_directory, telemetry_timestamp_string())
	file_handle, open_error := os.open(snapshot_path, os.O_CREATE | os.O_WRONLY | os.O_TRUNC)
	if open_error != nil {
		log.warnf("VS-05: não foi possível abrir o snapshot em {}: {}", snapshot_path, open_error)
		return
	}
	os.write_string(file_handle, strings.to_string(builder))
	os.close(file_handle)
	log.infof("VS-05: snapshot de telemetria em {}", snapshot_path)
}

@(private)
telemetry_collect_vram :: proc() {
	if !telemetry.enabled do return

	budgets: [vk.MAX_MEMORY_HEAPS]vma.Budget
	vma.GetHeapBudgets(app.vmaAllocator, &budgets[0])
	total_statistics: vma.TotalStatistics
	vma.CalculateStatistics(app.vmaAllocator, &total_statistics)

	for heap_index in 0 ..< telemetry.heap_count {
		budget := budgets[heap_index]
		heap_statistics := total_statistics.memoryHeap[heap_index].statistics
		telemetry.heaps[heap_index] = TelemetryHeapSample {
			used_bytes       = u64(budget.usage),
			budget_bytes     = u64(budget.budget),
			block_bytes      = u64(heap_statistics.blockBytes),
			allocation_bytes = u64(heap_statistics.allocationBytes),
			block_count      = heap_statistics.blockCount,
			allocation_count = heap_statistics.allocationCount,
		}
	}
}

@(private)
telemetry_csv_open :: proc() {
	if TELEMETRY_CSV_INTERVAL_MILLISECONDS <= 0 do return
	os.make_directory(telemetry_output_directory)
	csv_path := fmt.tprintf("%s/telemetry_%s.csv", telemetry_output_directory, telemetry_timestamp_string())
	file_handle, open_error := os.open(csv_path, os.O_CREATE | os.O_WRONLY | os.O_APPEND)
	if open_error != nil {
		log.warnf("VS-05: não foi possível abrir o CSV de telemetria em {}: {}", csv_path, open_error)
		return
	}
	telemetry.csv_file = file_handle
	telemetry.last_csv_tick = time.tick_now()

	builder := strings.builder_make(context.temp_allocator)
	fmt.sbprintf(&builder, "timestamp_ms,tick,generate_us,pack_us,apply_edits_us,build_work_queue_us,finalize_work_queue_us,mesh_draw_us,frame_total_us")
	for heap_index in 0 ..< telemetry.heap_count {
		fmt.sbprintf(&builder, ",heap%d_used_mib,heap%d_budget_mib", heap_index, heap_index)
	}
	fmt.sbprintln(&builder)
	os.write_string(file_handle, strings.to_string(builder))
	log.infof("VS-05: série temporal de telemetria em {}", csv_path)
}

@(private)
telemetry_publish_pair :: proc(operation: TelemetryOperation, query_values: []u64) {
	begin_value, begin_available := query_values[0], query_values[1]
	end_value, end_available := query_values[2], query_values[3]
	if begin_available == 0 || end_available == 0 do return
	if end_value <= begin_value do return
	tracing_mutex_lock(&telemetry.results_mutex, &tracing_results_lock)
	telemetry.last_times_us[operation] = f64(end_value - begin_value) * telemetry.timestamp_period_ns / 1000.0
	tracing_mutex_unlock(&telemetry.results_mutex, &tracing_results_lock)
}

@(private)
telemetry_timestamp_string :: proc() -> string {
	now := time.now()
	year, month, day := time.date(now)
	hour, minute, second := time.clock(now)
	return fmt.tprintf("%04d%02d%02d_%02d%02d%02d", year, int(month), day, hour, minute, second)
}
