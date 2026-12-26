use gpui_kit::*;

use crate::theme::{SPACE_1, SPACE_2, studio_control_border, studio_muted, studio_text};

const METER_SEGMENTS: usize = 3;
const SEGMENT_WIDTH: f32 = 16.0;
const SEGMENT_HEIGHT: f32 = 8.0;
const SEGMENT_RADIUS: f32 = 2.0;
const BAR_HEIGHT: f32 = 8.0;
const BAR_RADIUS: f32 = 4.0;
const MARKER_WIDTH: f32 = 2.0;
const LABEL_SIZE: f32 = 12.0;

pub fn render_consumption_meter(
    filled_segments: usize,
    color: Hsla,
    label: SharedString,
) -> impl IntoElement {
    let mut segments = div().flex().flex_row().items_center().gap(px(SPACE_1));
    for segment in 0..METER_SEGMENTS {
        let fill = if segment < filled_segments {
            color
        } else {
            studio_control_border()
        };
        segments = segments.child(
            div()
                .w(px(SEGMENT_WIDTH))
                .h(px(SEGMENT_HEIGHT))
                .rounded(px(SEGMENT_RADIUS))
                .bg(fill),
        );
    }

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_2))
        .child(segments)
        .child(
            div()
                .text_size(px(LABEL_SIZE))
                .text_color(studio_muted())
                .child(label),
        )
}

pub fn render_consumption_bar(
    label: SharedString,
    value_text: SharedString,
    current_ratio: f32,
    saved_ratio: Option<f32>,
    color: Hsla,
) -> impl IntoElement {
    let current = current_ratio.clamp(0.0, 1.0);
    let saved = saved_ratio
        .map(|ratio| ratio.clamp(0.0, 1.0))
        .filter(|ratio| (ratio - current).abs() > f32::EPSILON);

    let mut track = div()
        .relative()
        .w_full()
        .h(px(BAR_HEIGHT))
        .rounded(px(BAR_RADIUS))
        .bg(studio_control_border())
        .child(
            div()
                .h_full()
                .w(relative(current))
                .rounded(px(BAR_RADIUS))
                .bg(color),
        );
    if let Some(position) = saved {
        track = track.child(
            div()
                .absolute()
                .top_0()
                .left(relative(position))
                .ml(px(-MARKER_WIDTH * position))
                .w(px(MARKER_WIDTH))
                .h_full()
                .bg(studio_text()),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(SPACE_1))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(SPACE_2))
                .text_size(px(LABEL_SIZE))
                .child(div().text_color(studio_text()).child(label))
                .child(div().text_color(studio_muted()).child(value_text)),
        )
        .child(track)
}
