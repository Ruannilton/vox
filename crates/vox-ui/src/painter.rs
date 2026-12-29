use crate::types::{
    FLAG_BORDER, FLAG_GRADIENT_H, FLAG_GRADIENT_V, FLAG_ICON_ARRAY, FLAG_SOFT_SHADOW,
    FLAG_TEXT_ATLAS, FLAG_UI_ATLAS, UiElement,
};

pub fn apply_opacity(color: u32, opacity: f32) -> u32 {
    let alpha = ((color >> 24) & 0xFF) as f32;
    let scaled = (alpha * opacity.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u32;
    (color & 0x00FF_FFFF) | (scaled << 24)
}

pub fn intersect_clip(parent: [f32; 4], child: [f32; 4]) -> [f32; 4] {
    [
        parent[0].max(child[0]),
        parent[1].max(child[1]),
        parent[2].min(child[2]),
        parent[3].min(child[3]),
    ]
}

pub fn make_shadow_rect(
    rect: [f32; 4],
    color: u32,
    corner_radius: f32,
    blur: f32,
    offset: [f32; 2],
    clip_rect: [f32; 4],
) -> UiElement {
    let blur_fixed = (blur.max(0.0) * 16.0).round().clamp(0.0, 65535.0) as u32;
    UiElement {
        pos_size: [
            rect[0] - blur + offset[0],
            rect[1] - blur + offset[1],
            rect[2] + blur * 2.0,
            rect[3] + blur * 2.0,
        ],
        uv_rect: [0.0; 4],
        clip_rect,
        color,
        corner_radius,
        flags: FLAG_SOFT_SHADOW,
        reserved: blur_fixed,
    }
}

pub fn make_gradient_rect(
    rect: [f32; 4],
    start_color: u32,
    end_color: u32,
    horizontal: bool,
    corner_radius: f32,
    clip_rect: [f32; 4],
) -> UiElement {
    UiElement {
        pos_size: rect,
        uv_rect: [0.0; 4],
        clip_rect,
        color: start_color,
        corner_radius,
        flags: if horizontal {
            FLAG_GRADIENT_H
        } else {
            FLAG_GRADIENT_V
        },
        reserved: end_color,
    }
}

pub fn make_border_rect(
    rect: [f32; 4],
    color: u32,
    corner_radius: f32,
    border_width: f32,
    clip_rect: [f32; 4],
) -> UiElement {
    let width_fixed = (border_width.max(0.0) * 16.0).round().clamp(0.0, 65535.0) as u32;
    UiElement {
        pos_size: rect,
        uv_rect: [0.0; 4],
        clip_rect,
        color,
        corner_radius,
        flags: FLAG_BORDER,
        reserved: width_fixed,
    }
}

pub fn make_ui_atlas_rect(
    rect: [f32; 4],
    uv_rect: [f32; 4],
    tint: u32,
    corner_radius: f32,
    clip_rect: [f32; 4],
) -> UiElement {
    UiElement {
        pos_size: rect,
        uv_rect,
        clip_rect,
        color: tint,
        corner_radius,
        flags: FLAG_UI_ATLAS,
        reserved: 0,
    }
}

pub fn make_text_glyph_rect(
    rect: [f32; 4],
    uv_rect: [f32; 4],
    color: u32,
    clip_rect: [f32; 4],
) -> UiElement {
    UiElement {
        pos_size: rect,
        uv_rect,
        clip_rect,
        color,
        corner_radius: 0.0,
        flags: FLAG_TEXT_ATLAS,
        reserved: 0,
    }
}

pub fn make_icon_tinted_rect(
    rect: [f32; 4],
    layer: u32,
    tint: u32,
    clip_rect: [f32; 4],
) -> UiElement {
    UiElement {
        pos_size: rect,
        uv_rect: [0.0, 1.0, 1.0, 0.0],
        clip_rect,
        color: tint,
        corner_radius: 0.0,
        flags: FLAG_ICON_ARRAY,
        reserved: layer,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn emit_nine_slice(
    out: &mut Vec<UiElement>,
    rect: [f32; 4],
    uv_rect: [f32; 4],
    tex_size: [f32; 2],
    insets: [f32; 4],
    tint: u32,
    clip_rect: [f32; 4],
) {
    let [x, y, width, height] = rect;
    let [left, top, right, bottom] = insets;
    let clamped_left = left.min(width * 0.5).max(0.0);
    let clamped_right = right.min(width * 0.5).max(0.0);
    let clamped_top = top.min(height * 0.5).max(0.0);
    let clamped_bottom = bottom.min(height * 0.5).max(0.0);

    let xs = [x, x + clamped_left, x + width - clamped_right, x + width];
    let ys = [y, y + clamped_top, y + height - clamped_bottom, y + height];

    let tex_w = tex_size[0].max(1.0);
    let tex_h = tex_size[1].max(1.0);
    let u_span = uv_rect[2] - uv_rect[0];
    let v_span = uv_rect[3] - uv_rect[1];
    let us = [
        uv_rect[0],
        uv_rect[0] + u_span * (left / tex_w).clamp(0.0, 0.5),
        uv_rect[2] - u_span * (right / tex_w).clamp(0.0, 0.5),
        uv_rect[2],
    ];
    let vs = [
        uv_rect[1],
        uv_rect[1] + v_span * (top / tex_h).clamp(0.0, 0.5),
        uv_rect[3] - v_span * (bottom / tex_h).clamp(0.0, 0.5),
        uv_rect[3],
    ];

    for row in 0..3 {
        for col in 0..3 {
            let cell_w = xs[col + 1] - xs[col];
            let cell_h = ys[row + 1] - ys[row];
            if cell_w <= 0.0 || cell_h <= 0.0 {
                continue;
            }
            out.push(make_ui_atlas_rect(
                [xs[col], ys[row], cell_w, cell_h],
                [us[col], vs[row], us[col + 1], vs[row + 1]],
                tint,
                0.0,
                clip_rect,
            ));
        }
    }
}
