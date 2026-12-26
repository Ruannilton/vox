use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::RenderImage;
use image::{Frame, ImageFormat};
use vox_launcher_core::{ModInspection, inspect_mod};
use vox_vpack::vmod::VmodEntryKind;

const MAXIMUM_THUMBNAIL_SIDE: u32 = 64;

pub(crate) struct ModContent {
    pub(crate) inspection: ModInspection,
    pub(crate) thumbnails: BTreeMap<String, Arc<RenderImage>>,
}

pub(crate) fn load_mod_content(path: &Path) -> Result<ModContent, String> {
    let mut inspection = inspect_mod(path).map_err(|error| error.to_string())?;
    let mut thumbnails = BTreeMap::new();
    for group in &mut inspection.groups {
        if group.kind != VmodEntryKind::TexturePng {
            continue;
        }
        for entry in &mut group.entries {
            if let Some(image) = entry.data.take().and_then(|data| thumbnail(&data)) {
                thumbnails.insert(entry.path.clone(), image);
            }
        }
    }
    Ok(ModContent {
        inspection,
        thumbnails,
    })
}

fn thumbnail(data: &[u8]) -> Option<Arc<RenderImage>> {
    let mut decoded = image::load_from_memory_with_format(data, ImageFormat::Png).ok()?;
    if decoded.width() > MAXIMUM_THUMBNAIL_SIDE || decoded.height() > MAXIMUM_THUMBNAIL_SIDE {
        decoded = decoded.thumbnail(MAXIMUM_THUMBNAIL_SIDE, MAXIMUM_THUMBNAIL_SIDE);
    }
    let mut pixels = decoded.to_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}
