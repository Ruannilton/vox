use ash::vk;
use bytemuck::{Pod, Zeroable};
use thiserror::Error;

pub const DEFAULT_MAX_ELEMENTS: u32 = 16384;
// bit 0 = atlas R8 legado | bit 1 = triangulo arbitrario | bit 2 = icone RGBA8 Texture2DArray | bit 3 = atlas RGBA8 UI | bit 4 = atlas R8 texto | bit 5 = borda SDF | bit 6 = gradiente vertical | bit 7 = gradiente horizontal | bit 8 = sombra suave SDF
pub const FLAG_TEXTURED: u32 = 1 << 0;
pub const FLAG_TRIANGLE: u32 = 1 << 1;
pub const FLAG_ICON_ARRAY: u32 = 1 << 2;
pub const FLAG_UI_ATLAS: u32 = 1 << 3;
pub const FLAG_TEXT_ATLAS: u32 = 1 << 4;
pub const FLAG_BORDER: u32 = 1 << 5;
pub const FLAG_GRADIENT_V: u32 = 1 << 6;
pub const FLAG_GRADIENT_H: u32 = 1 << 7;
pub const FLAG_SOFT_SHADOW: u32 = 1 << 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtlasTarget {
    UiRgba8,
    TextR8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasUploadRegion {
    pub target: AtlasTarget,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub type VramAllocCallback = fn(usize, usize);
pub type VramFreeCallback = fn(usize);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct UiElement {
    pub pos_size: [f32; 4],
    pub uv_rect: [f32; 4],
    pub clip_rect: [f32; 4],
    pub color: u32,
    pub corner_radius: f32,
    pub flags: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct UiPushConstants {
    pub screen_size: [f32; 2],
    pub element_count: u32,
    pub target_srgb: u32,
}

pub enum UiGeometry {
    MeshShader {
        loader: ash::ext::mesh_shader::Device,
        spirv: Vec<u8>,
    },
    VertexShader {
        spirv: Vec<u8>,
    },
}

pub struct UiSetup {
    pub instance: ash::Instance,
    pub device: ash::Device,
    pub physical_device: vk::PhysicalDevice,
    pub geometry: UiGeometry,
    pub queue: vk::Queue,
    pub queue_family: u32,
    pub color_format: vk::Format,
    pub frames_in_flight: u32,
    pub max_elements: u32,
    pub spirv: Vec<u8>,
    pub icon_array_view: vk::ImageView,
    pub on_vram_alloc: Option<VramAllocCallback>,
    pub on_vram_free: Option<VramFreeCallback>,
}

#[derive(Clone, Copy, Debug)]
pub struct UiRenderInfo {
    pub frame_index: usize,
    pub extent: vk::Extent2D,
    pub target_srgb: bool,
}

#[derive(Debug, Error)]
pub enum UiError {
    #[error("Erro Vulkan no backend UI: {0}")]
    Vk(#[from] vk::Result),
    #[error("SPIR-V de UI invalido ou vazio")]
    InvalidSpirv,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn ui_element_and_push_constants_layouts_match_shader() {
        assert_eq!(size_of::<UiElement>(), 64);
        assert_eq!(size_of::<UiPushConstants>(), 16);
    }
}
