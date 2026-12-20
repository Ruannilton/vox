use ash::vk;
use bytemuck::{Pod, Zeroable};
use thiserror::Error;

pub const DEFAULT_MAX_ELEMENTS: u32 = 16384;
// bit 0 = amostra atlas R8 | bit 1 = triangulo arbitrario (pos_size=xy0/xy1, uv_rect.xy=xy2, reserved=a0|a1<<8|a2<<16) | bit 2 = icone RGBA8 Texture2DArray (reserved=layer)
pub const FLAG_TEXTURED: u32 = 1 << 0;
pub const FLAG_TRIANGLE: u32 = 1 << 1;
pub const FLAG_ICON_ARRAY: u32 = 1 << 2;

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

pub struct UiSetup {
    pub instance: ash::Instance,
    pub device: ash::Device,
    pub physical_device: vk::PhysicalDevice,
    pub mesh_shader_loader: ash::ext::mesh_shader::Device,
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
