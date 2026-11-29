package ui

import mu "vendor:microui"
import vk "vendor:vulkan"
import vma "shared:vma"

DEFAULT_MAX_ELEMENTS :: 16384

Setup :: struct {
	device:           vk.Device,
	physical_device:  vk.PhysicalDevice,
	allocator:        vma.Allocator,
	queue:            vk.Queue,
	queue_family:     u32,
	color_format:     vk.Format,
	frames_in_flight: u32,
	max_elements:     u32,
	spirv:            []byte,
	on_vram_alloc:    proc(allocation_pointer: rawptr, memory_size: u64),
	on_vram_free:     proc(allocation_pointer: rawptr),
}

Input :: struct {
	mouse_pos:  [2]f32,
	mouse_down: mu.Mouse_Set,
	scroll:     [2]f32,
	keys_down:  mu.Key_Set,
	text:       string,
}

Render_Info :: struct {
	cmd:           vk.CommandBuffer,
	frame_index:   u32,
	target_view:   vk.ImageView,
	extent:        vk.Extent2D,
	load_existing: bool,
	clear_color:   [4]f32,
}

UI_Element :: struct {
	pos_size:      [4]f32,
	uv_rect:       [4]f32,
	clip_rect:     [4]f32,
	color:         u32,
	corner_radius: f32,
	flags:         u32,
	reserved:      u32,
}

#assert(size_of(UI_Element) == 64)

// FLAG_TEXTURED: elemento amostra o atlas (R8) como cobertura (texto/ícones)
FLAG_TEXTURED :: u32(1) << 0

UI :: struct {
	ctx:             ^mu.Context,
	corner_radius:   f32,
	overflowed:      bool,
	last_draw_count: u32,

	setup:      Setup,
	backend:    Backend,
	elements:   [dynamic]UI_Element,
	prev_input: Input,
}

create :: proc(setup: Setup) -> ^UI {
	ui := new(UI)
	ui.setup = setup
	if ui.setup.max_elements == 0 {
		ui.setup.max_elements = DEFAULT_MAX_ELEMENTS
	}
	ui.corner_radius = 3

	ui.ctx = new(mu.Context)
	mu.init(ui.ctx)
	ui.ctx.text_width = mu.default_atlas_text_width
	ui.ctx.text_height = mu.default_atlas_text_height
	ui.ctx.draw_frame = draw_frame

	ui.elements = make([dynamic]UI_Element, 0, ui.setup.max_elements)
	backend_create(ui)
	return ui
}

destroy :: proc(ui: ^UI) {
	backend_destroy(ui)
	delete(ui.elements)
	free(ui.ctx)
	free(ui)
}

begin :: proc(ui: ^UI, input: Input) {
	ctx := ui.ctx
	prev := &ui.prev_input

	mouse_x, mouse_y := i32(input.mouse_pos.x), i32(input.mouse_pos.y)
	mu.input_mouse_move(ctx, mouse_x, mouse_y)
	for button in mu.Mouse {
		was_down, is_down := button in prev.mouse_down, button in input.mouse_down
		if is_down && !was_down {
			mu.input_mouse_down(ctx, mouse_x, mouse_y, button)
		} else if !is_down && was_down {
			mu.input_mouse_up(ctx, mouse_x, mouse_y, button)
		}
	}

	if input.scroll.x != 0 || input.scroll.y != 0 {
		mu.input_scroll(ctx, i32(-input.scroll.x * 30), i32(-input.scroll.y * 30))
	}

	for key in mu.Key {
		was_down, is_down := key in prev.keys_down, key in input.keys_down
		if is_down && !was_down {
			mu.input_key_down(ctx, key)
		} else if !is_down && was_down {
			mu.input_key_up(ctx, key)
		}
	}

	if len(input.text) > 0 {
		mu.input_text(ctx, input.text)
	}

	prev^ = input
	prev.text = ""

	mu.begin(ctx)
}

end :: proc(ui: ^UI) {
	mu.end(ui.ctx)
	translate(ui)
}

want_capture_mouse :: proc(ui: ^UI) -> bool {
	return ui.ctx.hover_root != nil || ui.ctx.focus_id != 0
}

want_capture_keyboard :: proc(ui: ^UI) -> bool {
	return ui.ctx.focus_id != 0
}

@(private)
draw_frame :: proc(ctx: ^mu.Context, rect: mu.Rect, colorid: mu.Color_Type) {
	has_border := colorid != .SCROLL_BASE && colorid != .SCROLL_THUMB && colorid != .TITLE_BG
	if has_border && ctx.style.colors[.BORDER].a != 0 {
		mu.draw_rect(ctx, mu.expand_rect(rect, 1), ctx.style.colors[.BORDER])
	}
	mu.draw_rect(ctx, rect, ctx.style.colors[colorid])
}
