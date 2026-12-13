use std::sync::Arc;

use gpui_kit::{RenderImage, Window};
use image::{Frame, ImageBuffer, Rgba};
use smallvec::SmallVec;

#[derive(Default)]
pub struct ViewportImageCache {
    current: Option<Arc<RenderImage>>,
}

impl ViewportImageCache {
    pub fn update_bgra(
        &mut self,
        window: &mut Window,
        width: u32,
        height: u32,
        bgra_pixels: Vec<u8>,
    ) {
        if let Some(previous) = self.current.take() {
            let _ = window.drop_image(previous);
        }
        self.current = bgra_to_render_image(width, height, bgra_pixels);
    }

    pub fn image(&self) -> Option<Arc<RenderImage>> {
        self.current.clone()
    }
}

pub fn bgra_to_render_image(
    width: u32,
    height: u32,
    bgra_pixels: Vec<u8>,
) -> Option<Arc<RenderImage>> {
    let buffer = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, bgra_pixels)?;
    let frame = Frame::new(buffer);
    Some(Arc::new(RenderImage::new(SmallVec::from_elem(frame, 1))))
}

pub fn rgba_to_render_image(
    width: u32,
    height: u32,
    rgba_pixels: &[u8],
) -> Option<Arc<RenderImage>> {
    let mut bgra = rgba_pixels.to_vec();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    bgra_to_render_image(width, height, bgra)
}
