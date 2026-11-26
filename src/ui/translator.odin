package ui

import mu "vendor:microui"

UNCLIPPED :: [4]f32{0, 0, 16777216, 16777216}

ATLAS_WIDTH :: f32(mu.DEFAULT_ATLAS_WIDTH)
ATLAS_HEIGHT :: f32(mu.DEFAULT_ATLAS_HEIGHT)

@(private)
translate :: proc(ui: ^UI) {
	clear(&ui.elements)
	ui.overflowed = false

	clip := UNCLIPPED
	command: ^mu.Command
	for variant in mu.next_command_iterator(ui.ctx, &command) {
		switch current in variant {
		case ^mu.Command_Jump:
		case ^mu.Command_Clip:
			clip = {
				f32(current.rect.x),
				f32(current.rect.y),
				f32(current.rect.x + current.rect.w),
				f32(current.rect.y + current.rect.h),
			}
		case ^mu.Command_Rect:
			push_element(
				ui,
				UI_Element {
					pos_size = {
						f32(current.rect.x),
						f32(current.rect.y),
						f32(current.rect.w),
						f32(current.rect.h),
					},
					clip_rect = UNCLIPPED,
					color = transmute(u32)current.color,
					corner_radius = ui.corner_radius,
				},
			)
		case ^mu.Command_Text:
			cursor_x := current.pos.x
			for byte_index in 0 ..< len(current.str) {
				character := current.str[byte_index]
				if character & 0xc0 == 0x80 do continue
				source := mu.default_atlas[mu.DEFAULT_ATLAS_FONT + min(int(character), 127)]
				if character != ' ' {
					push_glyph(ui, source, {cursor_x, current.pos.y}, current.color, clip)
				}
				cursor_x += source.w
			}
		case ^mu.Command_Icon:
			source := mu.default_atlas[int(current.id)]
			position := mu.Vec2 {
				current.rect.x + (current.rect.w - source.w) / 2,
				current.rect.y + (current.rect.h - source.h) / 2,
			}
			push_glyph(ui, source, position, current.color, clip)
		}
	}
}

@(private)
push_glyph :: proc(ui: ^UI, source: mu.Rect, position: mu.Vec2, color: mu.Color, clip: [4]f32) {
	push_element(
		ui,
		UI_Element {
			pos_size = {f32(position.x), f32(position.y), f32(source.w), f32(source.h)},
			uv_rect = {
				f32(source.x) / ATLAS_WIDTH,
				f32(source.y) / ATLAS_HEIGHT,
				f32(source.x + source.w) / ATLAS_WIDTH,
				f32(source.y + source.h) / ATLAS_HEIGHT,
			},
			clip_rect = clip,
			color = transmute(u32)color,
			flags = FLAG_TEXTURED,
		},
	)
}

@(private)
push_element :: proc(ui: ^UI, element: UI_Element) {
	if len(ui.elements) >= int(ui.setup.max_elements) {
		ui.overflowed = true
		return
	}
	append(&ui.elements, element)
}
