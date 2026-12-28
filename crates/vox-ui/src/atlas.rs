use std::collections::HashMap;

use crate::types::{AtlasTarget, AtlasUploadRegion};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtlasRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub uv_rect: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct ShelfAtlasPacker {
    atlas_width: u32,
    atlas_height: u32,
    padding: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
}

impl ShelfAtlasPacker {
    pub fn new(atlas_width: u32, atlas_height: u32, padding: u32) -> Self {
        Self {
            atlas_width: atlas_width.max(1),
            atlas_height: atlas_height.max(1),
            padding,
            cursor_x: padding,
            cursor_y: padding,
            row_height: 0,
        }
    }

    pub fn allocate(&mut self, width: u32, height: u32) -> Option<AtlasRect> {
        if width == 0 || height == 0 {
            return None;
        }
        if width + self.padding * 2 > self.atlas_width
            || height + self.padding * 2 > self.atlas_height
        {
            return None;
        }
        if self.cursor_x + width + self.padding > self.atlas_width {
            self.cursor_x = self.padding;
            self.cursor_y += self.row_height + self.padding;
            self.row_height = 0;
        }
        if self.cursor_y + height + self.padding > self.atlas_height {
            return None;
        }
        let x = self.cursor_x;
        let y = self.cursor_y;
        self.cursor_x += width + self.padding;
        self.row_height = self.row_height.max(height);
        let inv_w = 1.0 / (self.atlas_width as f32);
        let inv_h = 1.0 / (self.atlas_height as f32);
        Some(AtlasRect {
            x,
            y,
            width,
            height,
            uv_rect: [
                x as f32 * inv_w,
                y as f32 * inv_h,
                (x + width) as f32 * inv_w,
                (y + height) as f32 * inv_h,
            ],
        })
    }

    pub fn reset(&mut self) {
        self.cursor_x = self.padding;
        self.cursor_y = self.padding;
        self.row_height = 0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiTextureEntry {
    pub uv_rect: [f32; 4],
    pub width: u32,
    pub height: u32,
}

pub struct UiTextureAtlas {
    packer: ShelfAtlasPacker,
    entries: HashMap<String, UiTextureEntry>,
    pending_uploads: Vec<AtlasUploadRegion>,
}

impl UiTextureAtlas {
    pub fn new(atlas_width: u32, atlas_height: u32) -> Self {
        Self {
            packer: ShelfAtlasPacker::new(atlas_width, atlas_height, 1),
            entries: HashMap::new(),
            pending_uploads: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.packer.reset();
        self.entries.clear();
        self.pending_uploads.clear();
    }

    pub fn insert_rgba8(&mut self, name: impl Into<String>, width: u32, height: u32, pixels: Vec<u8>) -> Option<UiTextureEntry> {
        let expected = (width as usize) * (height as usize) * 4;
        if pixels.len() != expected {
            return None;
        }
        let rect = self.packer.allocate(width, height)?;
        let entry = UiTextureEntry {
            uv_rect: rect.uv_rect,
            width,
            height,
        };
        self.entries.insert(name.into(), entry);
        self.pending_uploads.push(AtlasUploadRegion {
            target: AtlasTarget::UiRgba8,
            x: rect.x,
            y: rect.y,
            width,
            height,
            pixels,
        });
        Some(entry)
    }

    pub fn insert_png(&mut self, name: impl Into<String>, png_bytes: &[u8]) -> Option<UiTextureEntry> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().ok()?;
        let buffer_size = reader.output_buffer_size()?;
        let mut decoded = vec![0u8; buffer_size];
        let info = reader.next_frame(&mut decoded).ok()?;
        let raw = &decoded[..info.buffer_size()];
        let rgba = match info.color_type {
            png::ColorType::Rgba => raw.to_vec(),
            png::ColorType::Rgb => {
                let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
                for chunk in raw.chunks_exact(3) {
                    out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
                }
                out
            }
            png::ColorType::GrayscaleAlpha => {
                let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
                for chunk in raw.chunks_exact(2) {
                    out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
                }
                out
            }
            png::ColorType::Grayscale => {
                let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
                for &gray in raw {
                    out.extend_from_slice(&[gray, gray, gray, 255]);
                }
                out
            }
            png::ColorType::Indexed => return None,
        };
        self.insert_rgba8(name, info.width, info.height, rgba)
    }

    pub fn get(&self, name: &str) -> Option<&UiTextureEntry> {
        self.entries.get(name)
    }

    pub fn take_pending_uploads(&mut self) -> Vec<AtlasUploadRegion> {
        std::mem::take(&mut self.pending_uploads)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_packer_allocates_non_overlapping_rects() {
        let mut packer = ShelfAtlasPacker::new(64, 64, 1);
        let first = packer.allocate(20, 16).unwrap();
        let second = packer.allocate(20, 16).unwrap();
        assert!(first.x + first.width < second.x || first.y + first.height < second.y);
        assert!(packer.allocate(100, 10).is_none());
    }
}
