pub mod atlas;
pub mod backend;
pub mod data_store;
pub mod expr;
pub mod input;
pub mod painter;
pub mod patch;
pub mod runtime;
pub mod schema;
pub mod style;
pub mod text;
pub mod translator;
pub mod types;

use std::collections::{HashMap, HashSet};

use ash::vk;
use winit::event::WindowEvent;
use winit::window::Window;

pub use backend::{TEXT_ATLAS_SIZE, UI_ATLAS_SIZE, UiBackend};
pub use data_store::{UiDataStore, UiRow, UiValue};
pub use patch::{ComposedUiBundle, UiPatchDef, UiPatchFileDef, UiPatchOp, UiSchemaError, compose_ui_bundle};
pub use runtime::UiRuntime;
pub use schema::{
    FillDirection, ScrollAxis, TextAlign, UiAction, UiActionDef, UiBundle, UiLayer, UiNodeDef,
    UiNodeKind, UiScreenDef,
};
pub use translator::{
    icon_array_texture_id, make_icon_rect, make_solid_rect, translate_egui_meshes,
};
pub use types::{
    AtlasTarget, AtlasUploadRegion, DEFAULT_MAX_ELEMENTS, FLAG_BORDER, FLAG_GRADIENT_H,
    FLAG_GRADIENT_V, FLAG_ICON_ARRAY, FLAG_SOFT_SHADOW, FLAG_TEXT_ATLAS, FLAG_TEXTURED,
    FLAG_TRIANGLE, FLAG_UI_ATLAS, UiElement, UiError, UiGeometry, UiPushConstants, UiRenderInfo, UiSetup,
    VramAllocCallback, VramFreeCallback,
};

pub struct UiSystem {
    egui_context: egui::Context,
    egui_state: egui_winit::State,
    backend: UiBackend,
    runtime: UiRuntime,
    elements: Vec<UiElement>,
    max_elements: usize,
    atlas_pixels: Vec<u8>,
    atlas_size: [usize; 2],
    last_overflowed: bool,
    last_scale_factor: f32,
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
        let scale_factor = window.scale_factor() as f32;
        let egui_context = egui::Context::default();
        let viewport_id = egui_context.viewport_id();
        let egui_state = egui_winit::State::new(
            egui_context.clone(),
            viewport_id,
            window,
            Some(scale_factor),
            None,
            None,
        );
        let backend = UiBackend::create(setup, allocator)?;
        let runtime = UiRuntime::new(UI_ATLAS_SIZE, TEXT_ATLAS_SIZE);
        Ok(Self {
            egui_context,
            egui_state,
            backend,
            runtime,
            elements: Vec::with_capacity(max_elements.min(4096)),
            max_elements,
            atlas_pixels: vec![255u8],
            atlas_size: [1, 1],
            last_overflowed: false,
            last_scale_factor: scale_factor.max(0.5),
        })
    }

    pub fn load_ui_bundle(&mut self, bundle: &UiBundle) -> Result<Vec<String>, UiSchemaError> {
        let warnings = self.runtime.load_bundle(bundle)?;
        for region in self.runtime.take_pending_uploads() {
            self.backend.enqueue_atlas_upload(region);
        }
        Ok(warnings)
    }

    pub fn data_store_mut(&mut self) -> &mut UiDataStore {
        self.runtime.data_store_mut()
    }

    pub fn active_data_paths(&self) -> &HashSet<String> {
        self.runtime.active_data_paths()
    }

    pub fn context_entities(&self) -> HashMap<String, u64> {
        self.runtime.context_entities()
    }

    pub fn set_screen_open(&mut self, screen_id: &str, open: bool) {
        self.runtime.set_screen_open(screen_id, open);
    }

    pub fn is_screen_open(&self, screen_id: &str) -> bool {
        self.runtime.is_screen_open(screen_id)
    }

    pub fn set_screen_context_entity(&mut self, screen_id: &str, entity_bits: Option<u64>) {
        self.runtime
            .set_screen_context_entity(screen_id, entity_bits);
    }

    pub fn take_actions(&mut self) -> Vec<UiAction> {
        self.runtime.take_actions()
    }

    pub fn runtime_blocks_input(&self) -> bool {
        self.runtime.blocks_gameplay_input()
    }

    pub fn node_rect_by_id(&self, node_id: &str) -> Option<[f32; 4]> {
        self.runtime.node_rect_by_id(node_id)
    }

    pub fn node_id_at_point(&self, logical_point: [f32; 2], id_prefix: &str) -> Option<String> {
        self.runtime.node_id_at_point(logical_point, id_prefix)
    }

    pub fn update_runtime(
        &mut self,
        viewport_physical: [u32; 2],
        scale_factor: f32,
        delta_seconds: f32,
    ) {
        self.last_scale_factor = scale_factor.max(0.5);
        self.runtime
            .update(viewport_physical, self.last_scale_factor, delta_seconds);
        for region in self.runtime.take_pending_uploads() {
            self.backend.enqueue_atlas_upload(region);
        }
    }

    pub fn record_uploads(&mut self, command_buffer: vk::CommandBuffer, frame_index: usize) {
        self.backend.record_uploads(command_buffer, frame_index);
    }

    pub fn on_window_event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        self.last_scale_factor = (window.scale_factor() as f32).max(0.5);
        if self.runtime.on_window_event(event, self.last_scale_factor) {
            return true;
        }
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
        let mut egui_elements = Vec::new();
        let egui_overflow = translate_egui_meshes(
            &primitives,
            pixels_per_point,
            self.max_elements,
            &mut egui_elements,
        );

        self.elements.clear();
        self.last_overflowed = egui_overflow;
        let hud_elements = self.runtime.hud_elements();
        let remaining_hud = self.max_elements.saturating_sub(self.elements.len());
        if hud_elements.len() > remaining_hud {
            self.last_overflowed = true;
        }
        let copy_hud = hud_elements.len().min(remaining_hud);
        if copy_hud > 0 {
            self.elements.extend_from_slice(&hud_elements[..copy_hud]);
        }
        self.push_elements_bounded(&egui_elements);
        let overlay_elements = self.runtime.overlay_elements();
        let remaining_overlay = self.max_elements.saturating_sub(self.elements.len());
        if overlay_elements.len() > remaining_overlay {
            self.last_overflowed = true;
        }
        let copy_overlay = overlay_elements.len().min(remaining_overlay);
        if copy_overlay > 0 {
            self.elements
                .extend_from_slice(&overlay_elements[..copy_overlay]);
        }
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
        self.push_elements_bounded(extra_elements);
    }

    pub fn element_count(&self) -> usize {
        self.elements.len()
    }

    pub fn destroy(&mut self, allocator: &vk_mem::Allocator) {
        self.backend.destroy(allocator);
    }

    fn push_elements_bounded(&mut self, slice: &[UiElement]) {
        let remaining = self.max_elements.saturating_sub(self.elements.len());
        if slice.len() > remaining {
            self.last_overflowed = true;
        }
        let copy_count = slice.len().min(remaining);
        if copy_count > 0 {
            self.elements.extend_from_slice(&slice[..copy_count]);
        }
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
