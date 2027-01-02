use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::*;
use vox_vpack::texture_animation::{
    TEXTURE_ANIMATION_FRAME_LIMIT, TEXTURE_ANIMATION_MAX_FRAME_MS, TEXTURE_ANIMATION_TIME_UNIT_MS,
    TextureAnimation, TextureReference,
};

use crate::texture_frames::{guess_sheet_animation, with_explicit_grid};
use crate::ui::app_shell::{StudioTab, VoxModStudioApp};
use crate::ui::controls::{NumericSliderConfig, NumericSliderField};

const PREVIEW_INTERVAL: Duration = Duration::from_millis(40);
const LARGEST_GRID_SIDE: f32 = 256.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextureAnimationNumber {
    Columns,
    Rows,
    Frames,
    FrameMilliseconds,
}

pub(crate) struct TextureAnimationEditorState {
    numbers: BTreeMap<TextureAnimationNumber, NumericSliderField>,
    slider_subscriptions: BTreeMap<TextureAnimationNumber, Subscription>,
    preview_started: Instant,
    is_preview_running: bool,
    _subscriptions: Vec<Subscription>,
}

impl TextureAnimationNumber {
    const ALL: [Self; 4] = [
        Self::Columns,
        Self::Rows,
        Self::Frames,
        Self::FrameMilliseconds,
    ];

    fn config(self) -> NumericSliderConfig {
        let (min, max, step) = match self {
            Self::Columns | Self::Rows => (1.0, 16.0, 1.0),
            Self::Frames => (2.0, TEXTURE_ANIMATION_FRAME_LIMIT as f32, 1.0),
            Self::FrameMilliseconds => (TEXTURE_ANIMATION_TIME_UNIT_MS as f32, 1000.0, 10.0),
        };
        NumericSliderConfig {
            min,
            max,
            step,
            is_integer: true,
        }
    }

    fn limits(self) -> [f32; 2] {
        match self {
            Self::Columns | Self::Rows => [1.0, LARGEST_GRID_SIDE],
            Self::Frames => [2.0, TEXTURE_ANIMATION_FRAME_LIMIT as f32],
            Self::FrameMilliseconds => [
                TEXTURE_ANIMATION_TIME_UNIT_MS as f32,
                TEXTURE_ANIMATION_MAX_FRAME_MS as f32,
            ],
        }
    }

    fn read(self, animation: &TextureAnimation) -> u32 {
        let [columns, rows] = [animation.columns, animation.rows].map(|side| side.unwrap_or(1));
        match self {
            Self::Columns => columns,
            Self::Rows => rows,
            Self::Frames => animation.frames.unwrap_or(columns * rows),
            Self::FrameMilliseconds => animation.frame_ms,
        }
    }

    fn write(self, animation: &mut TextureAnimation, value: u32) {
        match self {
            Self::Columns => {
                animation.columns = Some(value);
                animation.frames = None;
            }
            Self::Rows => {
                animation.rows = Some(value);
                animation.frames = None;
            }
            Self::Frames => {
                let whole_sheet = Self::Columns.read(animation) * Self::Rows.read(animation);
                animation.frames = (value != whole_sheet).then_some(value);
            }
            Self::FrameMilliseconds => animation.frame_ms = value,
        }
    }
}

impl TextureAnimationEditorState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<VoxModStudioApp>) -> Self {
        let mut subscriptions = Vec::new();
        let mut numbers = BTreeMap::new();
        let mut slider_subscriptions = BTreeMap::new();
        for number in TextureAnimationNumber::ALL {
            let config = number.config();
            let field = NumericSliderField::new(config.min, config, window, cx);
            subscriptions.push(cx.subscribe_in(
                &field.input,
                window,
                move |this, state, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(value) = state.read(cx).value().trim().parse::<f32>()
                    {
                        this.type_texture_animation_number(number, value, window, cx);
                    }
                },
            ));
            for limit_input in [&field.min_input, &field.max_input, &field.step_input] {
                subscriptions.push(cx.subscribe_in(
                    limit_input,
                    window,
                    move |this, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            this.rebuild_texture_animation_slider(number, window, cx);
                        }
                    },
                ));
            }
            slider_subscriptions
                .insert(number, subscribe_slider(&field.slider, number, window, cx));
            numbers.insert(number, field);
        }
        Self {
            numbers,
            slider_subscriptions,
            preview_started: Instant::now(),
            is_preview_running: false,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn number(&self, number: TextureAnimationNumber) -> &NumericSliderField {
        &self.numbers[&number]
    }

    pub(crate) fn number_mut(&mut self, number: TextureAnimationNumber) -> &mut NumericSliderField {
        self.numbers
            .get_mut(&number)
            .expect("campo numérico da textura animada")
    }

    pub(crate) fn preview_seconds(&self) -> f64 {
        self.preview_started.elapsed().as_secs_f64()
    }
}

impl VoxModStudioApp {
    pub(crate) fn selected_texture_reference(&self) -> Option<&TextureReference> {
        let slots = self
            .project
            .blocks
            .get(self.selected_block_index)?
            .texture
            .slots();
        slots
            .get(self.active_texture_slot.min(slots.len() - 1))
            .copied()
    }

    pub(crate) fn toggle_texture_animation(
        &mut self,
        is_animated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let guessed = self
            .selected_texture_reference()
            .and_then(|reference| self.project.find_texture(&reference.name))
            .map(|sheet| guess_sheet_animation(sheet.width, sheet.height))
            .unwrap_or_default();
        self.edit_texture_reference(cx, |reference| {
            reference.animation = is_animated.then_some(guessed);
        });
        self.sync_texture_animation_controls(window, cx);
    }

    pub(crate) fn edit_texture_animation(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut TextureAnimation),
    ) {
        self.edit_texture_reference(cx, |reference| {
            if let Some(animation) = &mut reference.animation {
                change(animation);
            }
        });
    }

    pub(crate) fn apply_texture_animation_number(
        &mut self,
        number: TextureAnimationNumber,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [minimum, maximum] = number.limits();
        let value = value.clamp(minimum, maximum).round();
        self.texture_animation_editor
            .number_mut(number)
            .sync_value(value, window, cx);
        self.write_texture_animation_number(number, value as u32, window, cx);
    }

    pub(crate) fn sync_texture_animation_controls(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(animation) = self.explicit_texture_animation() else {
            return;
        };
        for (number, field) in &mut self.texture_animation_editor.numbers {
            field.sync_value(number.read(&animation) as f32, window, cx);
        }
    }

    pub(crate) fn keep_texture_animation_preview_running(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.texture_animation_editor.is_preview_running || !self.shows_animated_block() {
            return;
        }
        self.texture_animation_editor.is_preview_running = true;
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                background.timer(PREVIEW_INTERVAL).await;
                let keep_going = this
                    .update_in(cx, |this, _, cx| {
                        let is_visible = this.shows_animated_block();
                        this.texture_animation_editor.is_preview_running = is_visible;
                        if is_visible {
                            this.block_preview_dirty = true;
                            cx.notify();
                        }
                        is_visible
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn explicit_texture_animation(&self) -> Option<TextureAnimation> {
        let reference = self.selected_texture_reference()?;
        let animation = reference.animation.as_ref()?;
        Some(match self.project.find_texture(&reference.name) {
            Some(sheet) => with_explicit_grid(animation, sheet.width, sheet.height),
            None => animation.clone(),
        })
    }

    fn shows_animated_block(&self) -> bool {
        self.active_tab == StudioTab::Blocks
            && self
                .project
                .blocks
                .get(self.selected_block_index)
                .is_some_and(|block| block.texture.is_animated())
    }

    fn edit_texture_reference(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut TextureReference),
    ) {
        let slot = self.active_texture_slot;
        let Some(block) = self.project.blocks.get_mut(self.selected_block_index) else {
            return;
        };
        let reference = block.texture.slot_mut(slot);
        let before = reference.clone();
        change(reference);
        if *reference == before {
            return;
        }
        self.mark_project_dirty();
        self.block_preview_dirty = true;
        self.thumbnails_dirty = true;
        cx.notify();
    }

    fn write_texture_animation_number(
        &mut self,
        number: TextureAnimationNumber,
        value: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut edited) = self.explicit_texture_animation() else {
            return;
        };
        if number.read(&edited) == value {
            return;
        }
        number.write(&mut edited, value);
        let frames = TextureAnimationNumber::Frames.read(&edited);
        self.edit_texture_animation(cx, |animation| *animation = edited);
        if number != TextureAnimationNumber::Frames {
            self.texture_animation_editor
                .number_mut(TextureAnimationNumber::Frames)
                .sync_value(frames as f32, window, cx);
        }
    }

    fn type_texture_animation_number(
        &mut self,
        number: TextureAnimationNumber,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [minimum, maximum] = number.limits();
        if !(minimum..=maximum).contains(&value) {
            return;
        }
        let value = value.round();
        let field = self.texture_animation_editor.number_mut(number);
        field.value = value;
        let slider_value = value.clamp(field.min, field.max);
        field
            .slider
            .update(cx, |slider, cx| slider.set_value(slider_value, window, cx));
        self.write_texture_animation_number(number, value as u32, window, cx);
    }

    fn rebuild_texture_animation_slider(
        &mut self,
        number: TextureAnimationNumber,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.texture_animation_editor.number(number);
        let read = |input: &Entity<InputState>, fallback: f32| {
            input.read(cx).value().trim().parse().unwrap_or(fallback)
        };
        let [minimum, maximum, step] = [
            read(&field.min_input, field.min),
            read(&field.max_input, field.max),
            read(&field.step_input, field.step),
        ];
        let field = self.texture_animation_editor.number_mut(number);
        let slider = field.rebuild_slider(minimum, maximum, step, cx);
        field.sync_range_inputs(window, cx);
        let subscription = subscribe_slider(&slider, number, window, cx);
        self.texture_animation_editor
            .slider_subscriptions
            .insert(number, subscription);
        cx.notify();
    }
}

fn subscribe_slider(
    slider: &Entity<SliderState>,
    number: TextureAnimationNumber,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> Subscription {
    cx.subscribe_in(slider, window, move |this, _, event: &SliderEvent, window, cx| {
        let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
        this.apply_texture_animation_number(number, value.start(), window, cx);
    })
}

#[cfg(test)]
mod tests {
    use super::{TextureAnimation, TextureAnimationNumber};

    #[test]
    fn changing_the_grid_uses_every_frame_again() {
        let mut animation = TextureAnimation {
            columns: Some(4),
            rows: Some(2),
            ..TextureAnimation::default()
        };
        TextureAnimationNumber::Frames.write(&mut animation, 7);
        assert_eq!(animation.frames, Some(7));
        TextureAnimationNumber::Rows.write(&mut animation, 3);
        assert_eq!(animation.frames, None);
        assert_eq!(TextureAnimationNumber::Frames.read(&animation), 12);
        TextureAnimationNumber::Frames.write(&mut animation, 12);
        assert_eq!(animation.frames, None);
    }
}
