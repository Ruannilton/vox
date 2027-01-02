use std::borrow::Cow;

use vox_vpack::texture_animation::{TextureAnimation, TextureReference};

use crate::model::{ModProject, TextureAsset};

const LIKELY_FRAME_SIDE: u32 = 16;

pub(crate) fn texture_frame_at<'project>(
    project: &'project ModProject,
    reference: &TextureReference,
    time_seconds: f64,
) -> Option<Cow<'project, TextureAsset>> {
    let sheet = project.find_texture(&reference.name)?;
    let Some((animation, layout)) = reference.animation.as_ref().and_then(|animation| {
        animation
            .layout(sheet.width, sheet.height)
            .ok()
            .map(|layout| (animation, layout))
    }) else {
        return Some(Cow::Borrowed(sheet));
    };
    let sample = animation.sample(layout.frames, time_seconds);
    let mut rgba_pixels = layout.frame_pixels(&sheet.rgba_pixels, sample.frame);
    if sample.blend > 0.0 {
        let next_pixels = layout.frame_pixels(&sheet.rgba_pixels, sample.next_frame);
        for (value, next) in rgba_pixels.iter_mut().zip(next_pixels) {
            let mixed = f32::from(*value) + (f32::from(next) - f32::from(*value)) * sample.blend;
            *value = mixed.round() as u8;
        }
    }
    Some(Cow::Owned(TextureAsset {
        logical_name: sheet.logical_name.clone(),
        png_bytes: Vec::new(),
        width: layout.frame_width,
        height: layout.frame_height,
        rgba_pixels,
        average_rgba: sheet.average_rgba,
    }))
}

pub(crate) fn guess_sheet_animation(width: u32, height: u32) -> TextureAnimation {
    let is_grid = width == height && width > LIKELY_FRAME_SIDE;
    let side = if is_grid && width.is_multiple_of(LIKELY_FRAME_SIDE) {
        LIKELY_FRAME_SIDE
    } else {
        width.min(height).max(1)
    };
    TextureAnimation {
        columns: Some((width / side).max(1)),
        rows: Some((height / side).max(1)),
        ..TextureAnimation::default()
    }
}

pub(crate) fn with_explicit_grid(
    animation: &TextureAnimation,
    width: u32,
    height: u32,
) -> TextureAnimation {
    let mut explicit = animation.clone();
    if animation.columns.is_none()
        && animation.rows.is_none()
        && let Ok(layout) = animation.layout(width, height)
    {
        explicit.columns = Some(layout.columns);
        explicit.rows = Some(layout.rows);
    }
    explicit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_with_sheet() -> ModProject {
        let mut project = ModProject::new_starter();
        project.textures.insert(
            "fogo".to_string(),
            TextureAsset {
                logical_name: "fogo".to_string(),
                png_bytes: Vec::new(),
                width: 2,
                height: 1,
                rgba_pixels: vec![0, 0, 0, 255, 200, 100, 50, 255],
                average_rgba: [0.0; 4],
            },
        );
        project
    }

    #[test]
    fn preview_shows_the_frame_of_the_moment() {
        let project = project_with_sheet();
        let mut reference = TextureReference {
            name: "fogo".to_string(),
            animation: Some(TextureAnimation::default()),
        };
        let pixels = |reference: &TextureReference, seconds| {
            texture_frame_at(&project, reference, seconds)
                .expect("quadro")
                .rgba_pixels
                .clone()
        };
        assert_eq!(pixels(&reference, 0.05), [0, 0, 0, 255]);
        assert_eq!(pixels(&reference, 0.15), [200, 100, 50, 255]);
        reference.animation.as_mut().expect("animação").blend = true;
        assert_eq!(pixels(&reference, 0.05), [100, 50, 25, 255]);
        reference.animation = None;
        assert_eq!(pixels(&reference, 0.15).len(), 8);
    }

    #[test]
    fn strip_gets_an_explicit_grid_before_editing() {
        let explicit = with_explicit_grid(&TextureAnimation::default(), 16, 128);
        assert_eq!((explicit.columns, explicit.rows), (Some(1), Some(8)));
    }

    #[test]
    fn sheet_grid_is_guessed_from_its_size() {
        let grid = |width, height| {
            let animation = guess_sheet_animation(width, height);
            (animation.columns, animation.rows)
        };
        assert_eq!(grid(16, 128), (Some(1), Some(8)));
        assert_eq!(grid(96, 32), (Some(3), Some(1)));
        assert_eq!(grid(64, 64), (Some(4), Some(4)));
        assert_eq!(grid(16, 16), (Some(1), Some(1)));
    }
}
