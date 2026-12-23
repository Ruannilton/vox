pub mod backend;
pub mod translator;
pub mod types;

use ash::vk;
use winit::event::WindowEvent;
use winit::window::Window;

pub use backend::UiBackend;
pub use translator::{
    icon_array_texture_id, make_icon_rect, make_solid_rect, translate_egui_meshes,
};
pub use types::{
    DEFAULT_MAX_ELEMENTS, FLAG_ICON_ARRAY, FLAG_TEXTURED, FLAG_TRIANGLE, UiElement, UiError,
    UiPushConstants, UiRenderInfo, UiSetup, VramAllocCallback, VramFreeCallback,
};

pub struct UiSystem {
    egui_context: egui::Context,
    egui_state: egui_winit::State,
    backend: UiBackend,
    elements: Vec<UiElement>,
    max_elements: usize,
    atlas_pixels: Vec<u8>,
    atlas_size: [usize; 2],
    last_overflowed: bool,
}

impl UiSystem {
    pub fn new(
        window: &Window,
        setup: UiSetup,
        allocator: &vk_mem::Allocator,
    ) -> Result<Self, UiError> {
        let max_elements = if setup.max_elements == 0 {
            DEFAULT_MAX_ELEMENTS as usize
        } else {
            setup.max_elements as usize
        };
        let egui_context = egui::Context::default();
        let viewport_id = egui_context.viewport_id();
        let egui_state = egui_winit::State::new(
            egui_context.clone(),
            viewport_id,
            window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        let backend = UiBackend::create(setup, allocator)?;
        Ok(Self {
            egui_context,
            egui_state,
            backend,
            elements: Vec::with_capacity(max_elements.min(4096)),
            max_elements,
            atlas_pixels: vec![255u8],
            atlas_size: [1, 1],
            last_overflowed: false,
        })
    }

    pub fn on_window_event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        self.egui_state.on_window_event(window, event).consumed
    }

    pub fn begin_and_build(
        &mut self,
        window: &Window,
        allocator: &vk_mem::Allocator,
        cursor_captured: bool,
        build_ui: impl FnMut(&egui::Context),
    ) -> Result<(), UiError> {
        let raw_input = self.egui_state.take_egui_input(window);
        let full_output = self.egui_context.run(raw_input, build_ui);
        let mut platform_output = full_output.platform_output;
        if cursor_captured {
            platform_output.cursor_icon = egui::CursorIcon::None;
        }
        self.egui_state
            .handle_platform_output(window, platform_output);

        for (texture_id, delta) in &full_output.textures_delta.set {
            if *texture_id == egui::TextureId::Managed(0) {
                self.apply_font_atlas_delta(allocator, delta)?;
            }
        }

        let pixels_per_point = full_output.pixels_per_point;
        let primitives = self
            .egui_context
            .tessellate(full_output.shapes, pixels_per_point);
        self.last_overflowed = translate_egui_meshes(
            &primitives,
            pixels_per_point,
            self.max_elements,
            &mut self.elements,
        );
        Ok(())
    }

    pub fn overflowed(&self) -> bool {
        self.last_overflowed
    }

    pub fn record_draw(&self, command_buffer: vk::CommandBuffer, render_info: UiRenderInfo) {
        self.backend
            .record_draw(command_buffer, render_info, &self.elements);
    }

    pub fn append_elements(&mut self, extra_elements: &[UiElement]) {
        let remaining = self.max_elements.saturating_sub(self.elements.len());
        if extra_elements.len() > remaining {
            self.last_overflowed = true;
        }
        let copy_count = extra_elements.len().min(remaining);
        if copy_count > 0 {
            self.elements
                .extend_from_slice(&extra_elements[..copy_count]);
        }
    }

    pub fn element_count(&self) -> usize {
        self.elements.len()
    }

    pub fn destroy(&mut self, allocator: &vk_mem::Allocator) {
        self.backend.destroy(allocator);
    }

    fn apply_font_atlas_delta(
        &mut self,
        allocator: &vk_mem::Allocator,
        delta: &egui::epaint::ImageDelta,
    ) -> Result<(), UiError> {
        let (delta_width, delta_height, alpha_bytes): (usize, usize, Vec<u8>) = match &delta.image {
            egui::ImageData::Color(color_image) => (
                color_image.size[0],
                color_image.size[1],
                color_image.pixels.iter().map(|pixel| pixel.a()).collect(),
            ),
            egui::ImageData::Font(font_image) => (
                font_image.size[0],
                font_image.size[1],
                font_image
                    .srgba_pixels(None)
                    .map(|pixel| pixel.a())
                    .collect(),
            ),
        };

        if let Some(pos) = delta.pos {
            let atlas_width = self.atlas_size[0];
            for row in 0..delta_height {
                let dst_y = pos[1] + row;
                if dst_y >= self.atlas_size[1] {
                    break;
                }
                let src_start = row * delta_width;
                let dst_start = dst_y * atlas_width + pos[0];
                let copy_len = delta_width.min(atlas_width.saturating_sub(pos[0]));
                self.atlas_pixels[dst_start..dst_start + copy_len]
                    .copy_from_slice(&alpha_bytes[src_start..src_start + copy_len]);
            }
        } else {
            self.atlas_size = [delta_width.max(1), delta_height.max(1)];
            self.atlas_pixels = alpha_bytes;
        }

        self.backend.upload_atlas(
            allocator,
            self.atlas_size[0] as u32,
            self.atlas_size[1] as u32,
            &self.atlas_pixels,
        )
    }
}
