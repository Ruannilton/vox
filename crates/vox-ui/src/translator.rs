use egui::epaint::Primitive;

use crate::types::{FLAG_ICON_ARRAY, FLAG_TEXTURED, FLAG_TRIANGLE, UiElement};

pub fn translate_egui_meshes(
    primitives: &[egui::ClippedPrimitive],
    pixels_per_point: f32,
    max_elements: usize,
    out_elements: &mut Vec<UiElement>,
) -> bool {
    out_elements.clear();
    let mut overflowed = false;

    for clipped in primitives {
        let clip_rect = [
            clipped.clip_rect.min.x * pixels_per_point,
            clipped.clip_rect.min.y * pixels_per_point,
            clipped.clip_rect.max.x * pixels_per_point,
            clipped.clip_rect.max.y * pixels_per_point,
        ];
        if let Primitive::Mesh(mesh) = &clipped.primitive {
            let mut index_cursor = 0usize;
            while index_cursor + 3 <= mesh.indices.len() {
                if out_elements.len() >= max_elements {
                    overflowed = true;
                    break;
                }
                if index_cursor + 6 <= mesh.indices.len()
                    && let Some(quad_element) = try_extract_aligned_quad(
                        &mesh.vertices,
                        &mesh.indices[index_cursor..index_cursor + 6],
                        mesh.texture_id,
                        pixels_per_point,
                        clip_rect,
                    )
                {
                    out_elements.push(quad_element);
                    index_cursor += 6;
                    continue;
                }
                if let Some(triangle_element) = build_triangle_element(
                    &mesh.vertices,
                    &mesh.indices[index_cursor..index_cursor + 3],
                    pixels_per_point,
                    clip_rect,
                ) {
                    out_elements.push(triangle_element);
                }
                index_cursor += 3;
            }
        }
    }

    overflowed
}

pub fn make_solid_rect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    color: u32,
    corner_radius: f32,
    clip_rect: [f32; 4],
) -> UiElement {
    UiElement {
        pos_size: [x, y, width, height],
        uv_rect: [0.0, 0.0, 0.0, 0.0],
        clip_rect,
        color,
        corner_radius,
        flags: 0,
        reserved: 0,
    }
}

pub fn icon_array_texture_id(layer: u32) -> egui::TextureId {
    egui::TextureId::User(layer as u64)
}

pub fn make_icon_rect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    layer: u32,
    clip_rect: [f32; 4],
) -> UiElement {
    UiElement {
        pos_size: [x, y, width, height],
        uv_rect: [0.0, 1.0, 1.0, 0.0],
        clip_rect,
        color: 0xFFFF_FFFF,
        corner_radius: 0.0,
        flags: FLAG_ICON_ARRAY,
        reserved: layer,
    }
}

fn try_extract_aligned_quad(
    vertices: &[egui::epaint::Vertex],
    indices_6: &[u32],
    texture_id: egui::TextureId,
    pixels_per_point: f32,
    clip_rect: [f32; 4],
) -> Option<UiElement> {
    if indices_6[0] == indices_6[1]
        || indices_6[1] == indices_6[2]
        || indices_6[0] == indices_6[2]
        || indices_6[3] == indices_6[4]
        || indices_6[4] == indices_6[5]
        || indices_6[3] == indices_6[5]
    {
        return None;
    }

    let mut unique_indices = [0u32; 4];
    let mut unique_count = 0usize;
    for &vertex_index in indices_6 {
        let mut seen = false;
        for existing in &unique_indices[..unique_count] {
            if *existing == vertex_index {
                seen = true;
                break;
            }
        }
        if !seen {
            if unique_count == 4 {
                return None;
            }
            unique_indices[unique_count] = vertex_index;
            unique_count += 1;
        }
    }
    if unique_count != 4 {
        return None;
    }

    let first_vertex = vertices.get(unique_indices[0] as usize)?;
    let reference_color = first_vertex.color;

    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut min_u = f32::INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    let mut max_v = f32::NEG_INFINITY;

    for &vertex_index in &unique_indices {
        let vertex = vertices.get(vertex_index as usize)?;
        if vertex.color != reference_color {
            return None;
        }
        let px = vertex.pos.x * pixels_per_point;
        let py = vertex.pos.y * pixels_per_point;
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
        min_u = min_u.min(vertex.uv.x);
        min_v = min_v.min(vertex.uv.y);
        max_u = max_u.max(vertex.uv.x);
        max_v = max_v.max(vertex.uv.y);
    }

    let width = max_x - min_x;
    let height = max_y - min_y;
    if width <= 1e-4 || height <= 1e-4 {
        return None;
    }

    let is_textured = (max_u - min_u).abs() > 1e-6 || (max_v - min_v).abs() > 1e-6;
    let mut corner_mask = 0u32;
    for &vertex_index in &unique_indices {
        let vertex = vertices[vertex_index as usize];
        let px = vertex.pos.x * pixels_per_point;
        let py = vertex.pos.y * pixels_per_point;
        let is_left = (px - min_x).abs() <= 1e-2;
        let is_right = (px - max_x).abs() <= 1e-2;
        let is_top = (py - min_y).abs() <= 1e-2;
        let is_bottom = (py - max_y).abs() <= 1e-2;
        let corner_bit = if is_left && is_top {
            1u32 << 0
        } else if is_right && is_top {
            1u32 << 1
        } else if is_left && is_bottom {
            1u32 << 2
        } else if is_right && is_bottom {
            1u32 << 3
        } else {
            return None;
        };
        if is_textured {
            let expected_u = if is_left { min_u } else { max_u };
            let expected_v = if is_top { min_v } else { max_v };
            if (vertex.uv.x - expected_u).abs() > 1e-4 || (vertex.uv.y - expected_v).abs() > 1e-4 {
                return None;
            }
        }
        corner_mask |= corner_bit;
    }
    if corner_mask != 0b1111 {
        return None;
    }

    let rgba = reference_color.to_array();
    let packed_color = (rgba[0] as u32)
        | ((rgba[1] as u32) << 8)
        | ((rgba[2] as u32) << 16)
        | ((rgba[3] as u32) << 24);
    let (uv_rect, flags, reserved) = match texture_id {
        egui::TextureId::User(layer) => (
            [min_u, 1.0 - min_v, max_u, 1.0 - max_v],
            FLAG_ICON_ARRAY,
            layer as u32,
        ),
        egui::TextureId::Managed(_) => (
            [min_u, min_v, max_u, max_v],
            if is_textured { FLAG_TEXTURED } else { 0 },
            0,
        ),
    };
    Some(UiElement {
        pos_size: [min_x, min_y, width, height],
        uv_rect,
        clip_rect,
        color: packed_color,
        corner_radius: 0.0,
        flags,
        reserved,
    })
}

fn build_triangle_element(
    vertices: &[egui::epaint::Vertex],
    indices_3: &[u32],
    pixels_per_point: f32,
    clip_rect: [f32; 4],
) -> Option<UiElement> {
    let vertex_0 = *vertices.get(indices_3[0] as usize)?;
    let vertex_1 = *vertices.get(indices_3[1] as usize)?;
    let vertex_2 = *vertices.get(indices_3[2] as usize)?;

    let x0 = vertex_0.pos.x * pixels_per_point;
    let y0 = vertex_0.pos.y * pixels_per_point;
    let x1 = vertex_1.pos.x * pixels_per_point;
    let y1 = vertex_1.pos.y * pixels_per_point;
    let x2 = vertex_2.pos.x * pixels_per_point;
    let y2 = vertex_2.pos.y * pixels_per_point;

    let twice_area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
    if twice_area.abs() <= 1e-5 {
        return None;
    }

    let rgba_0 = vertex_0.color.to_array();
    let rgba_1 = vertex_1.color.to_array();
    let rgba_2 = vertex_2.color.to_array();
    let alpha_0 = rgba_0[3] as u32;
    let alpha_1 = rgba_1[3] as u32;
    let alpha_2 = rgba_2[3] as u32;
    if alpha_0 == 0 && alpha_1 == 0 && alpha_2 == 0 {
        return None;
    }

    let best_rgba = if alpha_0 >= alpha_1 && alpha_0 >= alpha_2 {
        rgba_0
    } else if alpha_1 >= alpha_2 {
        rgba_1
    } else {
        rgba_2
    };
    let packed_color = (best_rgba[0] as u32)
        | ((best_rgba[1] as u32) << 8)
        | ((best_rgba[2] as u32) << 16)
        | (255u32 << 24);
    // bits 0..8 = alpha_0 | bits 8..16 = alpha_1 | bits 16..24 = alpha_2
    let packed_alphas = alpha_0 | (alpha_1 << 8) | (alpha_2 << 16);

    Some(UiElement {
        pos_size: [x0, y0, x1, y1],
        uv_rect: [x2, y2, 0.0, 0.0],
        clip_rect,
        color: packed_color,
        corner_radius: 0.0,
        flags: FLAG_TRIANGLE,
        reserved: packed_alphas,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn egui_window_translates_to_non_empty_ui_elements() {
        let context = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let _ = context.run(raw_input.clone(), |ctx| {
            egui::Window::new("HUD").show(ctx, |ui| {
                ui.label("Vox Engine 0.1.61");
            });
        });
        let output = context.run(raw_input, |ctx| {
            egui::Window::new("HUD").show(ctx, |ui| {
                ui.label("Vox Engine 0.1.61");
            });
        });
        let primitives = context.tessellate(output.shapes, 1.0);
        let mut elements = Vec::new();
        let overflowed = translate_egui_meshes(&primitives, 1.0, 16384, &mut elements);
        assert!(!overflowed);
        assert!(!elements.is_empty());
    }

    #[test]
    fn graphics_panel_widgets_keep_glyph_uvs_aligned() {
        let context = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let mut checked = true;
        let mut selected = 0u32;
        let build = |ctx: &egui::Context, flag: &mut bool, mode: &mut u32| {
            egui::Window::new("Graficos")
                .collapsible(true)
                .show(ctx, |ui| {
                    egui::ComboBox::from_label("Preset")
                        .selected_text("Ultra")
                        .show_ui(ui, |ui| {
                            ui.selectable_value(mode, 0, "Ultra");
                            ui.selectable_value(mode, 1, "Baixo");
                        });
                    ui.checkbox(flag, "Iluminacao ativa");
                    let _ = ui.button("Salvar no vox.ini");
                });
        };
        let _ = context.run(raw_input.clone(), |ctx| build(ctx, &mut checked, &mut selected));
        let output = context.run(raw_input, |ctx| build(ctx, &mut checked, &mut selected));
        let primitives = context.tessellate(output.shapes, 1.0);
        let mut elements = Vec::new();
        let overflowed = translate_egui_meshes(&primitives, 1.0, 16384, &mut elements);
        assert!(!overflowed);
        assert!(elements.iter().any(|element| (element.flags & FLAG_TEXTURED) != 0));
        assert!(elements.iter().any(|element| (element.flags & FLAG_TRIANGLE) != 0));
        for element in &elements {
            if (element.flags & FLAG_TEXTURED) != 0 {
                let span_u = element.uv_rect[2] - element.uv_rect[0];
                let span_v = element.uv_rect[3] - element.uv_rect[1];
                assert!(span_u < 0.25 && span_v < 0.25);
            }
        }
    }

    #[test]
    fn user_texture_id_translates_to_icon_array_element() {
        let context = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let build = |ctx: &egui::Context| {
            egui::Area::new(egui::Id::new("icon_test")).show(ctx, |ui| {
                let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(52.0, 52.0));
                ui.painter().image(
                    icon_array_texture_id(42),
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            });
        };
        let _ = context.run(raw_input.clone(), build);
        let output = context.run(raw_input, build);
        let primitives = context.tessellate(output.shapes, 1.0);
        let mut elements = Vec::new();
        let overflowed = translate_egui_meshes(&primitives, 1.0, 16384, &mut elements);
        assert!(!overflowed);
        let icon = elements
            .iter()
            .find(|element| (element.flags & FLAG_ICON_ARRAY) != 0)
            .expect("expected FLAG_ICON_ARRAY element");
        assert_eq!(icon.flags, FLAG_ICON_ARRAY);
        assert_eq!(icon.reserved, 42);
        assert_eq!(icon.uv_rect, [0.0, 1.0, 1.0, 0.0]);
    }
}
