use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{
    SearchableVec, Select, SelectItem, SelectState,
};
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::IndexPath;
use gpui_kit::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchableOption {
    pub value: String,
    pub label: SharedString,
}

impl SearchableOption {
    pub fn new(value: impl Into<String>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

impl SelectItem for SearchableOption {
    type Value = String;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NumericSliderConfig {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub is_integer: bool,
}

pub struct NumericSliderField {
    pub slider: Entity<SliderState>,
    pub input: Entity<InputState>,
    pub min_input: Entity<InputState>,
    pub max_input: Entity<InputState>,
    pub step_input: Entity<InputState>,
    pub config_open: bool,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub is_integer: bool,
    pub value: f32,
}

impl NumericSliderField {
    pub fn new<V: 'static>(
        initial_value: f32,
        config: NumericSliderConfig,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let safe_min = config.min;
        let safe_max = if config.max > safe_min {
            config.max
        } else {
            safe_min + 1.0
        };
        let safe_step = if config.step > 0.0 {
            config.step
        } else if config.is_integer {
            1.0
        } else {
            0.01
        };
        let clamped_value = initial_value.clamp(safe_min, safe_max);
        let slider = cx.new(|_| {
            SliderState::new()
                .min(safe_min)
                .max(safe_max)
                .step(safe_step)
                .default_value(clamped_value)
        });
        let value_text = format_numeric_value(clamped_value, config.is_integer);
        let min_text = format_numeric_value(safe_min, config.is_integer);
        let max_text = format_numeric_value(safe_max, config.is_integer);
        let step_text = format_numeric_value(safe_step, config.is_integer);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value_text));
        let min_input = cx.new(|cx| InputState::new(window, cx).default_value(min_text));
        let max_input = cx.new(|cx| InputState::new(window, cx).default_value(max_text));
        let step_input = cx.new(|cx| InputState::new(window, cx).default_value(step_text));
        Self {
            slider,
            input,
            min_input,
            max_input,
            step_input,
            config_open: false,
            min: safe_min,
            max: safe_max,
            step: safe_step,
            is_integer: config.is_integer,
            value: clamped_value,
        }
    }

    pub fn sync_value<V: 'static>(
        &mut self,
        value: f32,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        self.value = value;
        let slider_val = value.clamp(self.min, self.max);
        self.slider.update(cx, |state, cx| {
            state.set_value(slider_val, window, cx);
        });
        let text = format_numeric_value(value, self.is_integer);
        self.input.update(cx, |state, cx| {
            state.set_value(text, window, cx);
        });
    }

    pub fn sync_range_inputs<V: 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        let min_text = format_numeric_value(self.min, self.is_integer);
        let max_text = format_numeric_value(self.max, self.is_integer);
        let step_text = format_numeric_value(self.step, self.is_integer);
        self.min_input.update(cx, |state, cx| {
            state.set_value(min_text, window, cx);
        });
        self.max_input.update(cx, |state, cx| {
            state.set_value(max_text, window, cx);
        });
        self.step_input.update(cx, |state, cx| {
            state.set_value(step_text, window, cx);
        });
    }

    pub fn rebuild_slider<V: 'static>(
        &mut self,
        min: f32,
        max: f32,
        step: f32,
        cx: &mut Context<V>,
    ) -> Entity<SliderState> {
        let safe_min = min;
        let safe_max = if max > safe_min { max } else { safe_min + 1.0 };
        let safe_step = if step > 0.0 {
            step
        } else if self.is_integer {
            1.0
        } else {
            0.01
        };
        self.min = safe_min;
        self.max = safe_max;
        self.step = safe_step;
        let clamped_value = self.value.clamp(safe_min, safe_max);
        let new_slider = cx.new(|_| {
            SliderState::new()
                .min(safe_min)
                .max(safe_max)
                .step(safe_step)
                .default_value(clamped_value)
        });
        self.slider = new_slider.clone();
        new_slider
    }
}

pub fn create_searchable_select<V: 'static>(
    options: Vec<SearchableOption>,
    selected_value: Option<&str>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<SelectState<SearchableVec<SearchableOption>>> {
    let selected_index = selected_value.and_then(|target| {
        options
            .iter()
            .position(|option| option.value == target)
            .map(IndexPath::new)
    });
    cx.new(|cx| {
        SelectState::new(SearchableVec::new(options), selected_index, window, cx).searchable(true)
    })
}

pub fn sync_searchable_select<V: 'static>(
    select: &Entity<SelectState<SearchableVec<SearchableOption>>>,
    options: Option<Vec<SearchableOption>>,
    selected_value: Option<&str>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    select.update(cx, |state, cx| {
        if let Some(items) = options {
            state.set_items(SearchableVec::new(items), window, cx);
        }
        if let Some(value) = selected_value {
            let owned = value.to_string();
            state.set_selected_value(&owned, window, cx);
        } else {
            state.set_selected_index(None, window, cx);
        }
    });
}

pub fn render_searchable_select(
    select: &Entity<SelectState<SearchableVec<SearchableOption>>>,
    placeholder: &str,
) -> impl IntoElement {
    div().w_full().flex_shrink_0().child(
        Select::new(select)
            .placeholder(placeholder.to_string())
            .search_placeholder("Pesquisar..."),
    )
}

pub fn render_numeric_slider<V: 'static>(
    id_prefix: &str,
    label: &str,
    field: &NumericSliderField,
    on_toggle_config: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let cfg_button_id = format!("{}-cfg-btn", id_prefix);
    let mut container = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new(SharedString::from(cfg_button_id))
                                .label("Cfg")
                                .ghost()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_toggle_config(this, window, cx);
                                })),
                        )
                        .child(div().w(px(80.0)).child(Input::new(&field.input))),
                ),
        )
        .child(Slider::new(&field.slider));

    if field.config_open {
        container = container.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .p_1()
                .rounded_sm()
                .bg(rgb(0x161a22))
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .child(div().text_xs().text_color(rgb(0x9ca3af)).child("Min"))
                        .child(Input::new(&field.min_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .child(div().text_xs().text_color(rgb(0x9ca3af)).child("Max"))
                        .child(Input::new(&field.max_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .child(div().text_xs().text_color(rgb(0x9ca3af)).child("Step"))
                        .child(Input::new(&field.step_input)),
                ),
        );
    }

    container
}

fn format_numeric_value(value: f32, is_integer: bool) -> String {
    if is_integer {
        format!("{}", value.round() as i32)
    } else if value.abs() < 0.01 && value != 0.0 {
        format!("{:.4}", value)
    } else {
        format!("{:.3}", value)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}
