package engine

import "core:c"
import "core:fmt"
import "core:log"
import mu "vendor:microui"
import "vendor:glfw"
import vk "vendor:vulkan"
import ui "../ui"

UI_HUD_FPS_SAMPLE_COUNT :: 60

ui_hud: ^ui.UI

ui_hud_state: struct {
	mode:                bool,
	spirv:               []byte,
	color_format:        vk.Format,
	scroll_pending:      [2]f32,
	fps_samples:         [UI_HUD_FPS_SAMPLE_COUNT]f64,
	fps_sample_count:    int,
	fps_sample_position: int,
}

ui_hud_init :: proc() {
	ui_hud_state.spirv = load_file("./ui.spv", context.allocator)
	ui_hud_create_with_format(app.presentation.format)
	log.info("VS-25: UI inicializada (HUD de estatísticas; F1 alterna o modo UI)")
}

ui_hud_destroy :: proc() {
	if ui_hud == nil do return
	vk_check(vk.DeviceWaitIdle(app.vkDevice))
	ui.destroy(ui_hud)
	ui_hud = nil
	delete(ui_hud_state.spirv)
}

ui_hud_mode_active :: proc() -> bool {
	return ui_hud_state.mode
}

ui_hud_capture_mouse :: proc() -> bool {
	return ui_hud_state.mode && ui_hud != nil && ui.want_capture_mouse(ui_hud)
}

ui_hud_capture_keyboard :: proc() -> bool {
	return ui_hud_state.mode && ui_hud != nil && ui.want_capture_keyboard(ui_hud)
}

ui_hud_toggle_mode :: proc() {
	ui_hud_state.mode = !ui_hud_state.mode
	if ui_hud_state.mode {
		glfw.SetInputMode(app.glfwWindow, glfw.CURSOR, glfw.CURSOR_NORMAL)
	} else {
		glfw.SetInputMode(app.glfwWindow, glfw.CURSOR, glfw.CURSOR_DISABLED)
		cursor_x, cursor_y := glfw.GetCursorPos(app.glfwWindow)
		last_cursor_position_x, last_cursor_position_y = cursor_x, cursor_y
		is_first_cursor_event = true
	}
	log.infof("VS-25: modo UI {}", "ATIVO" if ui_hud_state.mode else "inativo")
}

ui_hud_on_scroll :: proc "c" (offset_x, offset_y: f64) {
	ui_hud_state.scroll_pending.x += f32(offset_x)
	ui_hud_state.scroll_pending.y += f32(offset_y)
}

ui_hud_frame_build :: proc(visible_count, loaded_count: u32) {
	if ui_hud == nil do return
	{
		ZoneN("ui_begin")
		ui.begin(ui_hud, ui_hud_poll_input())
	}
	{
		ZoneN("ui_hud_build")
		ui_hud_build_window(visible_count, loaded_count)
	}
	{
		ZoneN("ui_end_translate")
		ui.end(ui_hud)
	}
}

ui_hud_render :: proc(command_buffer: vk.CommandBuffer, frame_index: u32, swapchain_frame: SwapChainFrameData, visible_count: u32) {
	if ui_hud == nil do return
	if app.presentation.format != ui_hud_state.color_format {
		vk_check(vk.DeviceWaitIdle(app.vkDevice))
		ui.destroy(ui_hud)
		ui_hud_create_with_format(app.presentation.format)
	}
	if TracingIsConnected() {
		PlotInt("ui_elements", i64(len(ui_hud.elements)))
		PlotInt("ui_draw_calls", i64(ui_hud.last_draw_count))
		PlotInt("ui_overflow", i64(ui_hud.overflowed ? 1 : 0))
	}
	tracing_gpu_record_context(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS)
	render_info := ui.Render_Info {
		cmd           = command_buffer,
		frame_index   = frame_index,
		target_view   = swapchain_frame.image_view,
		extent        = {app.presentation.width, app.presentation.height},
		load_existing = visible_count > 0,
		clear_color   = {0.02, 0.02, 0.03, 1.0},
	}
	{
		ZoneN("ui_render_record")
		ui_pass_query := tracing_gpu_zone_begin(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, "ui_pass")
		ui.render(ui_hud, render_info)
		tracing_gpu_zone_end(command_buffer, TRACING_GPU_CONTEXT_GRAPHICS, ui_pass_query)
	}
}

@(private)
ui_hud_create_with_format :: proc(color_format: vk.Format) {
	on_vram_alloc: proc(allocation_pointer: rawptr, memory_size: u64) = nil
	on_vram_free: proc(allocation_pointer: rawptr) = nil
	when TRACY_ENABLE && TRACY_MEMORY_ENABLE {
		on_vram_alloc = ui_hud_on_vram_alloc
		on_vram_free = ui_hud_on_vram_free
	}
	setup := ui.Setup {
		device           = app.vkDevice,
		physical_device  = app.vkPhysicalDevice,
		allocator        = app.vmaAllocator,
		queue            = app.queues[.Graphics].queue,
		queue_family     = app.queues[.Graphics].familyIndex,
		color_format     = color_format,
		frames_in_flight = config.frames_in_flight,
		max_elements     = 0,
		spirv            = ui_hud_state.spirv,
		on_vram_alloc    = on_vram_alloc,
		on_vram_free     = on_vram_free,
	}
	ui_hud = ui.create(setup)
	ui_hud_state.color_format = color_format
}

@(private)
ui_hud_poll_input :: proc() -> ui.Input {
	input := ui.Input {
		mouse_pos = {-1000, -1000},
	}
	if !ui_hud_state.mode do return input

	window_width, window_height := glfw.GetWindowSize(app.glfwWindow)
	framebuffer_width, framebuffer_height := glfw.GetFramebufferSize(app.glfwWindow)
	cursor_x, cursor_y := glfw.GetCursorPos(app.glfwWindow)
	if window_width > 0 && window_height > 0 {
		scale_x := f32(framebuffer_width) / f32(window_width)
		scale_y := f32(framebuffer_height) / f32(window_height)
		input.mouse_pos = {f32(cursor_x) * scale_x, f32(cursor_y) * scale_y}
	}

	if glfw.GetMouseButton(app.glfwWindow, glfw.MOUSE_BUTTON_LEFT) == glfw.PRESS do input.mouse_down += {.LEFT}
	if glfw.GetMouseButton(app.glfwWindow, glfw.MOUSE_BUTTON_RIGHT) == glfw.PRESS do input.mouse_down += {.RIGHT}
	if glfw.GetMouseButton(app.glfwWindow, glfw.MOUSE_BUTTON_MIDDLE) == glfw.PRESS do input.mouse_down += {.MIDDLE}

	input.scroll = ui_hud_state.scroll_pending
	ui_hud_state.scroll_pending = {}

	ui_hud_poll_key(&input, glfw.KEY_LEFT_SHIFT, .SHIFT)
	ui_hud_poll_key(&input, glfw.KEY_RIGHT_SHIFT, .SHIFT)
	ui_hud_poll_key(&input, glfw.KEY_LEFT_CONTROL, .CTRL)
	ui_hud_poll_key(&input, glfw.KEY_RIGHT_CONTROL, .CTRL)
	ui_hud_poll_key(&input, glfw.KEY_LEFT_ALT, .ALT)
	ui_hud_poll_key(&input, glfw.KEY_RIGHT_ALT, .ALT)
	ui_hud_poll_key(&input, glfw.KEY_BACKSPACE, .BACKSPACE)
	ui_hud_poll_key(&input, glfw.KEY_DELETE, .DELETE)
	ui_hud_poll_key(&input, glfw.KEY_ENTER, .RETURN)
	ui_hud_poll_key(&input, glfw.KEY_LEFT, .LEFT)
	ui_hud_poll_key(&input, glfw.KEY_RIGHT, .RIGHT)
	ui_hud_poll_key(&input, glfw.KEY_HOME, .HOME)
	ui_hud_poll_key(&input, glfw.KEY_END, .END)
	ui_hud_poll_key(&input, glfw.KEY_A, .A)
	ui_hud_poll_key(&input, glfw.KEY_X, .X)
	ui_hud_poll_key(&input, glfw.KEY_C, .C)
	ui_hud_poll_key(&input, glfw.KEY_V, .V)
	return input
}

@(private)
ui_hud_poll_key :: proc(input: ^ui.Input, glfw_key: c.int, key: mu.Key) {
	if glfw.GetKey(app.glfwWindow, glfw_key) == glfw.PRESS do input.keys_down += {key}
}

@(private)
ui_hud_fps_average :: proc() -> f64 {
	if app.deltaTime > 0 {
		ui_hud_state.fps_samples[ui_hud_state.fps_sample_position] = app.deltaTime
		ui_hud_state.fps_sample_position = (ui_hud_state.fps_sample_position + 1) % UI_HUD_FPS_SAMPLE_COUNT
		ui_hud_state.fps_sample_count = min(ui_hud_state.fps_sample_count + 1, UI_HUD_FPS_SAMPLE_COUNT)
	}
	if ui_hud_state.fps_sample_count < UI_HUD_FPS_SAMPLE_COUNT do return 0
	total: f64 = 0
	for index in 0 ..< ui_hud_state.fps_sample_count do total += ui_hud_state.fps_samples[index]
	return total / f64(ui_hud_state.fps_sample_count)
}

@(private)
ui_hud_build_window :: proc(visible_count, loaded_count: u32) {
	ui_context := ui_hud.ctx
	fps_average := ui_hud_fps_average()
	gpu_milliseconds, gpu_available := telemetry_last_frame_total_ms()

	fps_text := "aquecendo"
	cpu_text := "aquecendo"
	if fps_average > 0 {
		fps_text = fmt.tprintf("%.1f", 1.0 / fps_average)
		cpu_text = fmt.tprintf("%.2f", fps_average * 1000.0)
	}
	gpu_text := gpu_available ? fmt.tprintf("%.2f", gpu_milliseconds) : "n/d"
	loaded_text := fmt.tprintf("%d", loaded_count)
	visible_text := fmt.tprintf("%d", visible_count)
	block_text := fmt.tprintf("%d", selected_block)
	if voxel_assets.loaded && int(selected_block) < len(voxel_assets.block_names) && voxel_assets.block_names[selected_block] != "" {
		block_text = fmt.tprintf("{} ({})", voxel_assets.block_names[selected_block], selected_block)
	}

	if mu.begin_window(ui_context, "Estatisticas", {10, 10, 250, 200}, {.NO_RESIZE, .NO_CLOSE}) {
		mu.layout_row(ui_context, {-1}, 0)
		mu.label(ui_context, fmt.tprintf("FPS: {}", fps_text))
		mu.label(ui_context, fmt.tprintf("CPU: {} ms", cpu_text))
		mu.label(ui_context, fmt.tprintf("GPU: {} ms", gpu_text))
		mu.label(ui_context, fmt.tprintf("Chunks carregados: {}", loaded_text))
		mu.label(ui_context, fmt.tprintf("Chunks renderizados: {}", visible_text))
		mu.label(ui_context, fmt.tprintf("Bloco selecionado: {}", block_text))
		if ui_hud.overflowed {
			mu.label(ui_context, "OVERFLOW de elementos")
		}
		if voxel_gpu.heavy_queue_overflowed {
			mu.label(ui_context, "OVERFLOW fila heavy")
		}
		mu.end_window(ui_context)
	}
}

@(private="file")
ui_hud_on_vram_alloc :: proc(allocation_pointer: rawptr, memory_size: u64) {
	tracing_vram_alloc(allocation_pointer, c.size_t(memory_size))
}

@(private="file")
ui_hud_on_vram_free :: proc(allocation_pointer: rawptr) {
	tracing_vram_free(allocation_pointer)
}
