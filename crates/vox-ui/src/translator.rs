use egui::epaint::Primitive;

use crate::types::{FLAG_TEXTURED, UiElement};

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
            while index_cursor + 6 <= mesh.indices.len() {
                if out_elements.len() >= max_elements {
                    overflowed = true;
                    break;
                }
                let tri_indices = &mesh.indices[index_cursor..index_cursor + 6];
                let mut min_x = f32::INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                let mut min_u = f32::INFINITY;
                let mut min_v = f32::INFINITY;
                let mut max_u = f32::NEG_INFINITY;
                let mut max_v = f32::NEG_INFINITY;
                let first_vertex = mesh.vertices[tri_indices[0] as usize];

                for &vertex_index in tri_indices {
                    let vertex = mesh.vertices[vertex_index as usize];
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
                if width > 0.0 && height > 0.0 {
                    let rgba = first_vertex.color.to_array();
                    let packed_color = (rgba[0] as u32)
                        | ((rgba[1] as u32) << 8)
                        | ((rgba[2] as u32) << 16)
                        | ((rgba[3] as u32) << 24);
                    let is_textured = (max_u - min_u).abs() > 1e-6 || (max_v - min_v).abs() > 1e-6;
                    out_elements.push(UiElement {
                        pos_size: [min_x, min_y, width, height],
                        uv_rect: [min_u, min_v, max_u, max_v],
                        clip_rect,
                        color: packed_color,
                        corner_radius: 0.0,
                        flags: if is_textured { FLAG_TEXTURED } else { 0 },
                        reserved: 0,
                    });
                }
                index_cursor += 6;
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
}
