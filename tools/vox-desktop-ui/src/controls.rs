use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{SearchableVec, Select, SelectItem, SelectState};
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::{Icon, IndexPath};
use gpui_kit::*;

use crate::theme::{
    CONTROL_HEIGHT, DENSE_CONTROL_HEIGHT, ICON_SIZE, LIST_ROW_HEIGHT, LIST_THUMB_SIZE,
    RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, TOOLBAR_HEIGHT, studio_accent, studio_border,
    studio_control_border, studio_danger, studio_field, studio_muted, studio_on_accent,
    studio_raised, studio_raised_hover, studio_selection_bg, studio_surface, studio_swatch_border,
    studio_text,
};

const NUMBER_LABEL_SIZE: f32 = 12.0;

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

#[derive(Clone)]
pub struct ListPanelRow {
    pub index: usize,
    pub label: String,
    pub badge: Option<String>,
    pub thumbnail: Option<Arc<RenderImage>>,
    pub swatch: Option<Hsla>,
    pub selected: bool,
}

#[derive(Clone)]
pub struct ListPanelFolder {
    pub name: String,
    pub item_count: usize,
    pub collapsed: bool,
    pub contains_selection: bool,
}

#[derive(Clone)]
pub enum ListPanelEntry {
    Folder(ListPanelFolder),
    Item {
        row: ListPanelRow,
        folder: Option<String>,
    },
}

type PanelAction<V> = Rc<dyn Fn(&mut V, &mut Window, &mut Context<V>)>;
type FolderAction<V> = Rc<dyn Fn(&mut V, &str, &mut Window, &mut Context<V>)>;
type FolderMenuAction<V> = Rc<dyn Fn(&mut V, &str, Point<Pixels>, &mut Window, &mut Context<V>)>;
type FolderMoveAction<V> =
    Rc<dyn Fn(&mut V, usize, Option<&str>, &mut Window, &mut Context<V>)>;

pub struct ListPanelFolderActions<V: 'static> {
    pub on_create: PanelAction<V>,
    pub on_toggle: FolderAction<V>,
    pub on_context_menu: FolderMenuAction<V>,
    pub on_move: FolderMoveAction<V>,
}

#[derive(Clone)]
struct ListPanelDrag {
    list_id: SharedString,
    index: usize,
    label: SharedString,
}

impl Render for ListPanelDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(LIST_ROW_HEIGHT))
            .px(px(SPACE_2))
            .flex()
            .items_center()
            .rounded(px(RADIUS_CONTROL))
            .bg(studio_raised())
            .border_1()
            .border_color(studio_accent())
            .text_sm()
            .text_color(studio_text())
            .child(self.label.clone())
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
            .search_placeholder("Pesquisar…"),
    )
}

pub fn render_segmented<V: 'static>(
    id_prefix: &str,
    options: &[(&str, &str)],
    active_index: usize,
    on_select: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    render_segmented_with_disabled(id_prefix, options, active_index, &[], on_select, cx)
}

pub fn render_segmented_with_disabled<V: 'static>(
    id_prefix: &str,
    options: &[(&str, &str)],
    active_index: usize,
    disabled_indices: &[usize],
    on_select: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let mut group = div()
        .id(SharedString::from(format!("{}-segmented", id_prefix)))
        .flex()
        .flex_row()
        .items_center()
        .h(px(CONTROL_HEIGHT))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(studio_control_border())
        .overflow_hidden()
        .flex_shrink_0();

    for (idx, (suffix, label)) in options.iter().enumerate() {
        let is_active = idx == active_index;
        let is_disabled = disabled_indices.contains(&idx);
        let handler = on_select.clone();
        let item_id = format!("{}-seg-{}", id_prefix, suffix);
        let mut item = div()
            .id(SharedString::from(item_id))
            .flex()
            .items_center()
            .justify_center()
            .h_full()
            .px(px(10.0))
            .text_sm()
            .whitespace_nowrap()
            .child(label.to_string());

        if !is_disabled {
            item = item
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    handler(this, idx, window, cx);
                }));
        }
        if idx > 0 {
            item = item.border_l_1().border_color(studio_control_border());
        }
        if is_active {
            item = item
                .bg(studio_accent())
                .text_color(studio_on_accent())
                .font_weight(FontWeight::SEMIBOLD);
        } else if is_disabled {
            item = item.bg(studio_raised()).text_color(studio_muted());
        } else {
            item = item
                .bg(studio_raised())
                .text_color(studio_text())
                .hover(|s| s.bg(studio_raised_hover()));
        }
        group = group.child(item);
    }

    group
}

pub fn render_number_field<V: 'static>(
    id_prefix: &str,
    label: &str,
    field: &NumericSliderField,
    on_start_scrub: impl Fn(&mut V, f32, &mut Window, &mut Context<V>) + 'static,
    on_open_config: impl Fn(&mut V, Point<Pixels>, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let mono_font = cx.theme().mono_font_family.clone();
    let label_id = format!("{}-scrub-label", id_prefix);
    let container_id = format!("{}-number-field", id_prefix);

    div()
        .id(SharedString::from(container_id))
        .flex()
        .flex_col()
        .gap(px(SPACE_1))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_open_config(this, event.position, window, cx);
            }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(SPACE_2))
                .child(
                    div()
                        .id(SharedString::from(label_id))
                        .flex_1()
                        .text_size(px(NUMBER_LABEL_SIZE))
                        .text_color(studio_text())
                        .cursor_ew_resize()
                        .child(label.to_string())
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                on_start_scrub(this, f32::from(event.position.x), window, cx);
                            }),
                        ),
                )
                .child(
                    div()
                        .w(px(72.0))
                        .h(px(CONTROL_HEIGHT))
                        .font_family(mono_font)
                        .child(Input::new(&field.input)),
                ),
        )
        .child(div().h(px(14.0)).child(Slider::new(&field.slider)))
}

pub fn render_list_panel<V: 'static>(
    id_prefix: &str,
    title: &str,
    count: usize,
    add_tooltip: &str,
    filter_input: &Entity<InputState>,
    empty_message: &str,
    rows: Vec<ListPanelRow>,
    has_filter: bool,
    on_add: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_select: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Clone + 'static,
    on_context_menu: impl Fn(&mut V, usize, Point<Pixels>, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    render_list_panel_entries(
        id_prefix,
        title,
        count,
        add_tooltip,
        filter_input,
        empty_message,
        rows.into_iter()
            .map(|row| ListPanelEntry::Item { row, folder: None })
            .collect(),
        has_filter,
        on_add,
        on_select,
        on_context_menu,
        None,
        cx,
    )
}

pub fn render_foldered_list_panel<V: 'static>(
    id_prefix: &str,
    title: &str,
    count: usize,
    add_tooltip: &str,
    filter_input: &Entity<InputState>,
    empty_message: &str,
    entries: Vec<ListPanelEntry>,
    has_filter: bool,
    on_add: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_select: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Clone + 'static,
    on_context_menu: impl Fn(&mut V, usize, Point<Pixels>, &mut Window, &mut Context<V>) + Clone + 'static,
    folder_actions: ListPanelFolderActions<V>,
    cx: &mut Context<V>,
) -> impl IntoElement {
    render_list_panel_entries(
        id_prefix,
        title,
        count,
        add_tooltip,
        filter_input,
        empty_message,
        entries,
        has_filter,
        on_add,
        on_select,
        on_context_menu,
        Some(folder_actions),
        cx,
    )
}

pub fn render_inspector_section<V: 'static>(
    section_id: &str,
    title: &str,
    collapsed: bool,
    on_toggle: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    content: impl IntoElement,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let header_id = SharedString::from(format!("section-header-{}", section_id));
    let arrow = if collapsed { "▸" } else { "▾" };

    let mut section = div()
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(studio_border())
        .p(px(SPACE_3))
        .gap(px(SPACE_2))
        .child(
            div()
                .id(header_id)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(SPACE_1))
                .cursor_pointer()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(studio_text())
                .child(format!("{} {}", arrow, title))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_toggle(this, window, cx);
                })),
        );

    if !collapsed {
        section = section.child(content);
    }

    section
}

pub fn render_color_field(
    label: &str,
    swatch: Hsla,
    rgb_text: &str,
    picker: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(SPACE_2))
        .child(
            div()
                .text_xs()
                .text_color(studio_text())
                .child(label.to_string()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(SPACE_2))
                .child(
                    div()
                        .w(px(28.0))
                        .h(px(20.0))
                        .rounded(px(2.0))
                        .bg(swatch)
                        .border_1()
                        .border_color(studio_swatch_border()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child(rgb_text.to_string()),
                )
                .child(picker),
        )
}

pub fn render_icon_button<V: 'static>(
    id: &str,
    icon_name: IconName,
    tooltip: &str,
    active: bool,
    dense: bool,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let size_px = if dense {
        DENSE_CONTROL_HEIGHT
    } else {
        CONTROL_HEIGHT
    };
    let mut btn = Button::new(SharedString::from(id.to_string()))
        .icon(Icon::new(icon_name).size(px(ICON_SIZE)))
        .tooltip(tooltip.to_string())
        .w(px(size_px))
        .h(px(size_px))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
        }));

    if active {
        btn = btn.bg(studio_accent()).text_color(studio_on_accent());
    }
    btn
}

pub fn render_workspace_toolbar(content: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .h(px(TOOLBAR_HEIGHT))
        .flex_none()
        .px(px(SPACE_2))
        .gap(px(SPACE_2))
        .bg(studio_surface())
        .border_b_1()
        .border_color(studio_border())
        .overflow_hidden()
        .child(content)
}

pub fn render_bottom_dock<V: 'static>(
    id_prefix: &str,
    title: &str,
    height_px: f32,
    collapsed: bool,
    header_controls: impl IntoElement,
    body: impl IntoElement,
    on_start_resize: impl Fn(&mut V, f32, &mut Window, &mut Context<V>) + 'static,
    on_toggle_collapse: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let resize_id = SharedString::from(format!("{}-dock-resize", id_prefix));
    let toggle_id = SharedString::from(format!("{}-dock-toggle", id_prefix));
    let toggle_tooltip = if collapsed {
        "Expandir painel inferior"
    } else {
        "Recolher painel inferior"
    };

    let mut dock = div()
        .flex()
        .flex_col()
        .flex_none()
        .bg(studio_surface())
        .border_t_1()
        .border_color(studio_border());

    if !collapsed {
        dock = dock.h(px(height_px)).child(
            div()
                .id(resize_id)
                .h(px(4.0))
                .w_full()
                .cursor_row_resize()
                .hover(|s| s.bg(studio_accent()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        on_start_resize(this, f32::from(event.position.y), window, cx);
                    }),
                ),
        );
    }

    dock = dock.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(TOOLBAR_HEIGHT))
            .flex_none()
            .px(px(SPACE_3))
            .gap(px(SPACE_2))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(studio_text())
                    .child(title.to_string()),
            )
            .child(div().flex().flex_row().items_center().flex_1().gap(px(SPACE_2)).child(header_controls))
            .child(
                Button::new(toggle_id)
                    .ghost()
                    .icon(Icon::new(IconName::PanelBottom).size(px(ICON_SIZE)))
                    .tooltip(toggle_tooltip)
                    .w(px(CONTROL_HEIGHT))
                    .h(px(CONTROL_HEIGHT))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        on_toggle_collapse(this, window, cx);
                    })),
            ),
    );

    if !collapsed {
        dock = dock.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .px(px(SPACE_3))
                .pb(px(SPACE_3))
                .gap(px(SPACE_2))
                .overflow_hidden()
                .child(body),
        );
    }

    dock
}

pub fn render_vertical_resize_handle<V: 'static>(
    id: &str,
    on_start_resize: impl Fn(&mut V, f32, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id.to_string()))
        .w(px(4.0))
        .h_full()
        .flex_none()
        .bg(studio_border())
        .cursor_col_resize()
        .hover(|s| s.bg(studio_accent()))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_start_resize(this, f32::from(event.position.x), window, cx);
            }),
        )
}

pub fn render_error_text(message: &str) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(studio_danger())
        .child(message.to_string())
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

fn render_list_panel_entries<V: 'static>(
    id_prefix: &str,
    title: &str,
    count: usize,
    add_tooltip: &str,
    filter_input: &Entity<InputState>,
    empty_message: &str,
    entries: Vec<ListPanelEntry>,
    has_filter: bool,
    on_add: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    on_select: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Clone + 'static,
    on_context_menu: impl Fn(&mut V, usize, Point<Pixels>, &mut Window, &mut Context<V>) + Clone + 'static,
    folder_actions: Option<ListPanelFolderActions<V>>,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let filter_for_clear = filter_input.clone();
    let list_id = SharedString::from(format!("{}-uniform-list", id_prefix));
    let area_list_id = list_id.clone();
    let add_btn_id = SharedString::from(format!("{}-add-btn", id_prefix));
    let create_folder_btn_id = SharedString::from(format!("{}-create-folder-btn", id_prefix));
    let create_folder = folder_actions.as_ref().map(|actions| actions.on_create.clone());
    let clear_btn_id = SharedString::from(format!("{}-clear-filter", id_prefix));

    let body: AnyElement = if entries.is_empty() {
        let mut empty_box = div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .p(px(SPACE_3))
            .gap(px(SPACE_2))
            .child(
                div()
                    .text_xs()
                    .text_color(studio_muted())
                    .child(empty_message.to_string()),
            );
        if has_filter {
            empty_box = empty_box.child(
                Button::new(clear_btn_id)
                    .ghost()
                    .label("Limpar filtro")
                    .on_click(cx.listener(move |_, _, window, cx| {
                        filter_for_clear.update(cx, |state, cx| {
                            state.set_value(String::new(), window, cx);
                        });
                        cx.notify();
                    })),
            );
        }
        empty_box.into_any_element()
    } else {
        let select_cb = on_select;
        let context_cb = on_context_menu;
        let id_prefix_owned = id_prefix.to_string();
        let move_callback = folder_actions.as_ref().map(|actions| actions.on_move.clone());
        let folder_callbacks = folder_actions
            .as_ref()
            .map(|actions| (actions.on_toggle.clone(), actions.on_context_menu.clone()));
        let drag_list_id = list_id.clone();
        uniform_list(
            list_id,
            entries.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
            let mut items = Vec::with_capacity(range.len());
            for row_idx in range {
                let (row, folder) = match &entries[row_idx] {
                    ListPanelEntry::Item { row, folder } => (row, folder.clone()),
                    ListPanelEntry::Folder(folder) => {
                        if let (Some((on_toggle, on_menu)), Some(on_move)) =
                            (&folder_callbacks, &move_callback)
                        {
                            items.push(render_folder_row(
                                &drag_list_id,
                                row_idx,
                                folder,
                                on_toggle.clone(),
                                on_menu.clone(),
                                on_move.clone(),
                                cx,
                            ));
                        }
                        continue;
                    }
                };
                let item_index = row.index;
                let on_sel = select_cb.clone();
                let on_ctx = context_cb.clone();
                let row_id = SharedString::from(format!("{}-row-{}", id_prefix_owned, item_index));

                let mut line = div()
                    .id(row_id)
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(LIST_ROW_HEIGHT))
                    .px(px(SPACE_2))
                    .gap(px(SPACE_2))
                    .rounded(px(RADIUS_CONTROL))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        on_sel(this, item_index, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            on_ctx(this, item_index, event.position, window, cx);
                        }),
                    );

                if row.selected {
                    line = line
                        .bg(studio_selection_bg())
                        .border_1()
                        .border_color(studio_accent())
                        .text_color(studio_text());
                } else {
                    line = line
                        .text_color(studio_text())
                        .hover(|s| s.bg(studio_raised()));
                }

                if let Some(thumb) = &row.thumbnail {
                    line = line.child(
                        img(thumb.clone())
                            .w(px(LIST_THUMB_SIZE))
                            .h(px(LIST_THUMB_SIZE))
                            .rounded(px(2.0))
                            .flex_shrink_0(),
                    );
                } else if let Some(swatch) = row.swatch {
                    line = line.child(
                        div()
                            .w(px(LIST_THUMB_SIZE))
                            .h(px(LIST_THUMB_SIZE))
                            .rounded(px(2.0))
                            .bg(swatch)
                            .border_1()
                            .border_color(studio_swatch_border())
                            .flex_shrink_0(),
                    );
                }

                if let Some(badge) = &row.badge {
                    line = line.child(
                        div()
                            .text_xs()
                            .text_color(studio_muted())
                            .flex_shrink_0()
                            .child(badge.clone()),
                    );
                }

                line = line.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .truncate()
                        .child(row.label.clone()),
                );

                if let Some(on_move) = &move_callback {
                    if folder.is_some() {
                        line = line.pl(px(SPACE_3 + ICON_SIZE));
                    }
                    let drag = ListPanelDrag {
                        list_id: drag_list_id.clone(),
                        index: item_index,
                        label: row.label.clone().into(),
                    };
                    line = accept_dropped_items(
                        line.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone())),
                        &drag_list_id,
                        folder,
                        on_move.clone(),
                        cx,
                    );
                }

                items.push(line);
            }
            items
        }))
        .flex_1()
        .size_full()
        .into_any_element()
    };

    let mut list_area = div()
        .id(SharedString::from(format!("{}-list-area", id_prefix)))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(body);
    if let Some(actions) = &folder_actions {
        list_area =
            accept_dropped_items(list_area, &area_list_id, None, actions.on_move.clone(), cx);
    }

    div()
        .flex()
        .flex_col()
        .size_full()
        .p(px(SPACE_2))
        .gap(px(SPACE_1))
        .bg(studio_surface())
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(CONTROL_HEIGHT))
                .gap(px(SPACE_2))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SPACE_2))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(studio_text())
                                .child(title.to_string()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(studio_muted())
                                .child(format!("{}", count)),
                        ),
                )
                .child(div().flex_1())
                .children(create_folder.map(|on_create| {
                    Button::new(create_folder_btn_id)
                        .icon(Icon::new(IconName::FolderPlus).size(px(ICON_SIZE)))
                        .tooltip("Nova pasta")
                        .h(px(CONTROL_HEIGHT))
                        .w(px(CONTROL_HEIGHT))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_create(this, window, cx);
                        }))
                }))
                .child(
                    Button::new(add_btn_id)
                        .icon(Icon::new(IconName::Plus).size(px(ICON_SIZE)))
                        .tooltip(add_tooltip.to_string())
                        .h(px(CONTROL_HEIGHT))
                        .w(px(CONTROL_HEIGHT))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_add(this, window, cx);
                        })),
                ),
        )
        .child(
            div()
                .h(px(CONTROL_HEIGHT))
                .my(px(SPACE_1))
                .bg(studio_field())
                .rounded(px(RADIUS_CONTROL))
                .child(Input::new(filter_input)),
        )
        .child(list_area)
}

fn accept_dropped_items<V: 'static>(
    element: Stateful<Div>,
    list_id: &SharedString,
    folder: Option<String>,
    on_move: FolderMoveAction<V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let accepted_list = list_id.clone();
    let element = if folder.is_some() {
        element.drag_over::<ListPanelDrag>(|style, _, _, _| style.bg(studio_raised_hover()))
    } else {
        element
    };
    element
        .can_drop(move |value, _, _| {
            value
                .downcast_ref::<ListPanelDrag>()
                .is_some_and(|drag| drag.list_id == accepted_list)
        })
        .on_drop(cx.listener(move |this, drag: &ListPanelDrag, window, cx| {
            on_move(this, drag.index, folder.as_deref(), window, cx);
        }))
}

fn render_folder_row<V: 'static>(
    list_id: &SharedString,
    position: usize,
    folder: &ListPanelFolder,
    on_toggle: FolderAction<V>,
    on_context_menu: FolderMenuAction<V>,
    on_move: FolderMoveAction<V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let toggled_folder = folder.name.clone();
    let menu_folder = folder.name.clone();
    let (chevron, icon) = if folder.collapsed {
        (IconName::ChevronRight, IconName::FolderClosed)
    } else {
        (IconName::ChevronDown, IconName::FolderOpen)
    };
    let label_color = if folder.collapsed && folder.contains_selection {
        studio_accent()
    } else {
        studio_text()
    };
    let row = div()
        .id(SharedString::from(format!("{list_id}-folder-{position}")))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .h(px(LIST_ROW_HEIGHT))
        .px(px(SPACE_1))
        .gap(px(SPACE_1))
        .rounded(px(RADIUS_CONTROL))
        .cursor_pointer()
        .text_color(label_color)
        .hover(|style| style.bg(studio_raised()))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_toggle(this, &toggled_folder, window, cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_context_menu(this, &menu_folder, event.position, window, cx);
            }),
        )
        .child(Icon::new(chevron).size(px(ICON_SIZE)))
        .child(Icon::new(icon).size(px(ICON_SIZE)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(folder.name.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(studio_muted())
                .child(folder.item_count.to_string()),
        );
    accept_dropped_items(row, list_id, Some(folder.name.clone()), on_move, cx)
}
