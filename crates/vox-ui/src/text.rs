use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Wrap,
};

use crate::atlas::ShelfAtlasPacker;
use crate::types::{AtlasTarget, AtlasUploadRegion};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CachedGlyph {
    pub uv_rect: [f32; 4],
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub uv_rect: [f32; 4],
}

pub struct UiTextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
    glyph_packer: ShelfAtlasPacker,
    glyph_cache: HashMap<CacheKey, Option<CachedGlyph>>,
    pending_uploads: Vec<AtlasUploadRegion>,
    default_family_name: Option<String>,
    layout_cache: HashMap<u64, Vec<PositionedGlyph>>,
}

impl UiTextEngine {
    pub fn new(atlas_width: u32, atlas_height: u32) -> Self {
        let mut font_system = FontSystem::new();
        let mut default_family_name = None;

        let egui_fonts = egui::FontDefinitions::default();
        for font_data in egui_fonts.font_data.values() {
            let bytes = font_data.font.to_vec();
            let ids = font_system.db_mut().load_font_source(cosmic_text::fontdb::Source::Binary(
                std::sync::Arc::new(bytes),
            ));
            if default_family_name.is_none()
                && let Some(face_id) = ids.first()
                && let Some(face) = font_system.db().face(*face_id)
                && let Some((family, _)) = face.families.first()
            {
                default_family_name = Some(family.clone());
            }
        }

        Self {
            font_system,
            swash_cache: SwashCache::new(),
            glyph_packer: ShelfAtlasPacker::new(atlas_width, atlas_height, 1),
            glyph_cache: HashMap::new(),
            pending_uploads: Vec::new(),
            default_family_name,
            layout_cache: HashMap::new(),
        }
    }

    pub fn load_font_bytes(&mut self, bytes: Vec<u8>) {
        self.font_system
            .db_mut()
            .load_font_source(cosmic_text::fontdb::Source::Binary(std::sync::Arc::new(
                bytes,
            )));
        self.layout_cache.clear();
    }

    pub fn measure_text(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        wrap: bool,
    ) -> [f32; 2] {
        if text.is_empty() {
            return [0.0, font_size * 1.25];
        }
        let line_height = (font_size * 1.25).max(1.0);
        let metrics = Metrics::new(font_size.max(1.0), line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_wrap(if wrap { Wrap::WordOrGlyph } else { Wrap::None });
        buffer.set_size(max_width, None);
        let attrs = default_attrs_for(self.default_family_name.as_deref());
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut width = 0.0f32;
        let mut height = 0.0f32;
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
        }
        [width.ceil(), height.max(line_height).ceil()]
    }

    pub fn layout_glyphs(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: f32,
        wrap: bool,
    ) -> Vec<PositionedGlyph> {
        if text.is_empty() {
            return Vec::new();
        }
        let cache_key = layout_hash(text, font_size, max_width, wrap);
        if let Some(cached) = self.layout_cache.get(&cache_key) {
            return cached.clone();
        }

        let line_height = (font_size * 1.25).max(1.0);
        let metrics = Metrics::new(font_size.max(1.0), line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_wrap(if wrap { Wrap::WordOrGlyph } else { Wrap::None });
        buffer.set_size(Some(max_width.max(1.0)), None);
        let attrs = default_attrs_for(self.default_family_name.as_deref());
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut positioned = Vec::new();
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let physical = glyph.physical((0.0, run.line_y), 1.0);
                let Some(cached_glyph) = self.ensure_glyph(physical.cache_key) else {
                    continue;
                };
                positioned.push(PositionedGlyph {
                    x: (physical.x + cached_glyph.left) as f32,
                    y: (physical.y - cached_glyph.top) as f32,
                    width: cached_glyph.width as f32,
                    height: cached_glyph.height as f32,
                    uv_rect: cached_glyph.uv_rect,
                });
            }
        }

        if self.layout_cache.len() > 2048 {
            self.layout_cache.clear();
        }
        self.layout_cache.insert(cache_key, positioned.clone());
        positioned
    }

    pub fn take_pending_uploads(&mut self) -> Vec<AtlasUploadRegion> {
        std::mem::take(&mut self.pending_uploads)
    }

    fn ensure_glyph(&mut self, cache_key: CacheKey) -> Option<CachedGlyph> {
        if let Some(existing) = self.glyph_cache.get(&cache_key) {
            return *existing;
        }
        let image = self
            .swash_cache
            .get_image_uncached(&mut self.font_system, cache_key)?;
        let width = image.placement.width;
        let height = image.placement.height;
        if width == 0 || height == 0 {
            self.glyph_cache.insert(cache_key, None);
            return None;
        }
        let alpha_pixels: Vec<u8> = match image.content {
            SwashContent::Mask => image.data,
            SwashContent::Color | SwashContent::SubpixelMask => image
                .data
                .chunks_exact(4)
                .map(|pixel| pixel[3])
                .collect(),
        };
        let rect = self.glyph_packer.allocate(width, height)?;
        let cached = CachedGlyph {
            uv_rect: rect.uv_rect,
            width,
            height,
            left: image.placement.left,
            top: image.placement.top,
        };
        self.pending_uploads.push(AtlasUploadRegion {
            target: AtlasTarget::TextR8,
            x: rect.x,
            y: rect.y,
            width,
            height,
            pixels: alpha_pixels,
        });
        self.glyph_cache.insert(cache_key, Some(cached));
        Some(cached)
    }
}

fn default_attrs_for(family_name: Option<&str>) -> Attrs<'_> {
    match family_name {
        Some(family) => Attrs::new().family(Family::Name(family)),
        None => Attrs::new(),
    }
}

fn layout_hash(text: &str, font_size: f32, max_width: f32, wrap: bool) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    font_size.to_bits().hash(&mut hasher);
    max_width.to_bits().hash(&mut hasher);
    wrap.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_engine_measures_utf8_and_rasterizes_glyphs() {
        let mut engine = UiTextEngine::new(512, 512);
        let size = engine.measure_text("Olá Mundo!", 16.0, None, false);
        assert!(size[0] > 0.0 && size[1] > 0.0);
        let glyphs = engine.layout_glyphs("Olá", 16.0, 200.0, false);
        assert!(!glyphs.is_empty());
        let uploads = engine.take_pending_uploads();
        assert!(!uploads.is_empty());
    }
}
