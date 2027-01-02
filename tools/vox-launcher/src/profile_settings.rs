use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use gpui_kit::component::Disableable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::slider::SliderEvent;
use gpui_kit::*;
use vox_config::{
    Config, MachineProfile, PerformanceLog, SettingCost, SettingDescriptor, SettingGroup,
    SettingKind, SettingLevel, SettingValue, default_cost_table, dependent_values,
    estimate_resources, preset_label, preset_values, quality_presets, read_setting,
    setting_catalog, setting_cost, update_settings_text, write_settings,
};
use vox_desktop_ui::consumption::{render_consumption_bar, render_consumption_meter};
use vox_desktop_ui::controls::{
    NumericSliderConfig, NumericSliderField, SearchableOption, create_searchable_select,
    render_inspector_section, render_number_field, render_segmented_with_disabled,
    sync_searchable_select,
};
use vox_desktop_ui::theme::{
    CONTROL_HEIGHT, SPACE_2, SPACE_3, SPACE_4, studio_accent, studio_border, studio_danger,
    studio_muted, studio_ok, studio_text,
};

use crate::app::{DragMode, LauncherApp, render_note, render_section_title};
use crate::consumption::{
    RatioClass, cost_label, estimate_origin_text, frame_time_difference, frame_time_ratio,
    frame_time_text, level_class, level_segments, ratio_class, usable_video_memory,
    video_memory_difference, video_memory_ratio, video_memory_text,
};
use crate::geometry_options::{
    disabled_options, geometry_notes, is_geometry_setting, mesh_shader_available,
};

const CUSTOM_PRESET_VALUE: &str = "custom";
pub(crate) const AUTOMATIC_QUALITY_LABEL: &str = "Automática";
const SEGMENTED_MAXIMUM_OPTIONS: usize = 4;
pub(crate) const CONTROL_COLUMN_WIDTH: f32 = 460.0;
const SELECT_WIDTH: f32 = 240.0;
const METER_COLUMN_WIDTH: f32 = 232.0;
const SCRUB_PIXELS_PER_STEP: f32 = 4.0;
const SCRUB_FINE_FACTOR: f32 = 0.1;
pub(crate) const LOCKED_OPACITY: f32 = 0.6;

type SettingKey = (&'static str, &'static str);

type ChoiceSelect = Entity<SelectState<SearchableVec<SearchableOption>>>;

enum SettingWidget {
    Number(NumericSliderField),
    Select(ChoiceSelect),
}

struct LoadedSettings {
    slug: String,
    disk_text: String,
    saved: Config,
    baseline: Config,
    preview: Option<Config>,
    costs: BTreeMap<SettingKey, SettingCost>,
}

pub(crate) struct SettingsState {
    pub(crate) limits_popover: Option<(String, Point<Pixels>)>,
    loaded: Option<LoadedSettings>,
    machine: MachineProfile,
    load_error: Option<String>,
    errors: BTreeMap<SettingKey, String>,
    widgets: BTreeMap<SettingKey, SettingWidget>,
    preset_select: ChoiceSelect,
    advanced_collapsed: bool,
    _subscriptions: Vec<Subscription>,
}

impl SettingsState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<LauncherApp>) -> Self {
        let mut widgets = BTreeMap::new();
        let mut subscriptions = Vec::new();
        for descriptor in setting_catalog() {
            let setting = (descriptor.section, descriptor.key);
            let numeric = match descriptor.kind {
                SettingKind::Integer {
                    minimum,
                    maximum,
                    step,
                } => Some(NumericSliderConfig {
                    min: minimum as f32,
                    max: maximum as f32,
                    step: step as f32,
                    is_integer: true,
                }),
                SettingKind::Decimal {
                    minimum,
                    maximum,
                    step,
                } => Some(NumericSliderConfig {
                    min: minimum,
                    max: maximum,
                    step,
                    is_integer: false,
                }),
                SettingKind::Choice(choices) if choices.len() > SEGMENTED_MAXIMUM_OPTIONS => {
                    let options = choices
                        .iter()
                        .map(|choice| SearchableOption::new(choice.value, choice.label))
                        .collect();
                    let select = create_searchable_select(options, None, window, cx);
                    subscriptions.push(cx.subscribe_in(
                        &select,
                        window,
                        move |this,
                              _,
                              event: &SelectEvent<SearchableVec<SearchableOption>>,
                              window,
                              cx| {
                            let SelectEvent::Confirm(value) = event;
                            if let Some(value) = value.clone() {
                                this.commit_setting(
                                    setting,
                                    SettingValue::Choice(value),
                                    window,
                                    cx,
                                );
                            }
                        },
                    ));
                    widgets.insert(setting, SettingWidget::Select(select));
                    None
                }
                SettingKind::Toggle | SettingKind::Choice(_) => None,
            };
            if let Some(configuration) = numeric {
                let field = NumericSliderField::new(configuration.min, configuration, window, cx);
                subscribe_number(setting, &field, &mut subscriptions, window, cx);
                widgets.insert(setting, SettingWidget::Number(field));
            }
        }
        let preset_select = create_searchable_select(preset_options(), None, window, cx);
        subscriptions.push(cx.subscribe_in(
            &preset_select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, window, cx| {
                let SelectEvent::Confirm(value) = event;
                if let Some(value) = value.clone() {
                    this.apply_preset(&value, window, cx);
                }
            },
        ));
        Self {
            limits_popover: None,
            loaded: None,
            machine: MachineProfile::default(),
            load_error: None,
            errors: BTreeMap::new(),
            widgets,
            preset_select,
            advanced_collapsed: true,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn saved(&self) -> Option<&Config> {
        self.loaded.as_ref().map(|loaded| &loaded.saved)
    }

    fn displayed(&self) -> Option<&Config> {
        self.loaded
            .as_ref()
            .map(|loaded| loaded.preview.as_ref().unwrap_or(&loaded.saved))
    }
}

impl LauncherApp {
    pub(crate) fn load_profile_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slug = self
            .selected_profile
            .clone()
            .filter(|slug| self.store.find(slug).is_some());
        let Some(slug) = slug else {
            self.settings.loaded = None;
            self.settings.load_error = None;
            self.settings.errors.clear();
            return;
        };
        self.load_machine_profile(&slug);
        let mesh_shader = mesh_shader_available(self.geometry_support.as_ref());
        match read_configuration(&self.paths.profile_config(&slug), mesh_shader) {
            Ok((disk_text, saved)) => {
                let unchanged = self.settings.loaded.as_ref().is_some_and(|loaded| {
                    loaded.slug == slug && loaded.disk_text == disk_text && loaded.saved == saved
                });
                if unchanged {
                    self.recompute_costs();
                    return;
                }
                self.settings.load_error = None;
                self.settings.errors.clear();
                self.settings.loaded = Some(LoadedSettings {
                    slug,
                    disk_text,
                    baseline: saved.clone(),
                    saved,
                    preview: None,
                    costs: BTreeMap::new(),
                });
                self.sync_setting_widgets(window, cx);
                self.recompute_costs();
            }
            Err(error) => {
                self.settings.loaded = None;
                self.settings.errors.clear();
                self.settings.load_error = Some(error);
            }
        }
    }

    pub(crate) fn restore_default_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match Config::parse_from_str("", "padrão") {
            Ok(defaults) => {
                let values: Vec<(&str, &str, String)> = setting_catalog()
                    .iter()
                    .map(|descriptor| {
                        (
                            descriptor.section,
                            descriptor.key,
                            read_setting(&defaults, descriptor).to_ini_text(),
                        )
                    })
                    .collect();
                match self.write_profile_values(&values, window, cx) {
                    Ok(()) => self.report_info("Configurações restauradas para o padrão."),
                    Err(error) => self.report_error(error),
                }
            }
            Err(error) => self.report_error(error.to_string()),
        }
        cx.notify();
    }

    pub(crate) fn scrub_setting(
        &mut self,
        setting: SettingKey,
        start_value: f32,
        distance: f32,
        fine: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(SettingWidget::Number(field)) = self.settings.widgets.get_mut(&setting) else {
            return;
        };
        let factor = if fine { SCRUB_FINE_FACTOR } else { 1.0 };
        let raw = start_value + distance / SCRUB_PIXELS_PER_STEP * field.step * factor;
        let snapped = ((raw - field.min) / field.step).round() * field.step + field.min;
        let value = snapped.clamp(field.min, field.max);
        field.sync_value(value, window, cx);
        self.preview_number(setting, value, cx);
    }

    pub(crate) fn commit_number(
        &mut self,
        setting: SettingKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(descriptor) = find_descriptor(setting) else {
            return;
        };
        let Some(SettingWidget::Number(field)) = self.settings.widgets.get(&setting) else {
            return;
        };
        let text = field.input.read(cx).value().to_string();
        match parse_number(descriptor, &text) {
            Ok(value) => self.commit_setting(setting, value, window, cx),
            Err(error) => {
                self.settings.errors.insert(setting, error);
                self.clear_preview();
                cx.notify();
            }
        }
    }

    pub(crate) fn render_profile_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(error) = &self.settings.load_error {
            return render_note(format!("Erro: {error}"), studio_danger());
        }
        let Some(loaded) = &self.settings.loaded else {
            return render_note("Nenhum perfil selecionado.", studio_muted());
        };
        let lock = self.lock_reason(&loaded.slug);
        let locked = lock.is_some();
        let mut content = div().flex().flex_col().gap(px(SPACE_3));
        if let Some(reason) = lock {
            content = content
                .opacity(LOCKED_OPACITY)
                .child(render_note(reason, studio_accent()));
        }
        content = content.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(SPACE_2))
                .max_w(px(CONTROL_COLUMN_WIDTH))
                .child("Qualidade")
                .child(
                    div().w(px(SELECT_WIDTH)).child(
                        Select::new(&self.settings.preset_select)
                            .placeholder(AUTOMATIC_QUALITY_LABEL)
                            .search_placeholder("Pesquisar…")
                            .disabled(locked),
                    ),
                ),
        );
        if !loaded.saved.quality_selected_by_player {
            content = content.child(render_note(
                "Na primeira abertura, o jogo escolhe a qualidade pela sua placa. Escolher uma aqui desativa isso.",
                studio_muted(),
            ));
        }
        content = content.child(self.render_setting_groups(SettingLevel::Basic, locked, cx));

        let advanced = self.render_setting_groups(SettingLevel::Advanced, locked, cx);
        content = content.child(
            render_inspector_section(
                "advanced-settings",
                "Avançado",
                self.settings.advanced_collapsed,
                |this: &mut Self, _, cx| {
                    this.settings.advanced_collapsed = !this.settings.advanced_collapsed;
                    cx.notify();
                },
                advanced,
                cx,
            )
            .into_any_element(),
        );
        content.into_any_element()
    }

    pub(crate) fn render_consumption_totals(&self) -> AnyElement {
        let (Some(loaded), Some(configuration)) =
            (&self.settings.loaded, self.settings.displayed())
        else {
            return div().into_any_element();
        };
        let costs = default_cost_table();
        let machine = &self.settings.machine;
        let calibration = machine.calibrate(configuration, costs);
        let current = estimate_resources(configuration, costs, &calibration);
        let baseline = estimate_resources(
            &loaded.baseline,
            costs,
            &machine.calibrate(&loaded.baseline, costs),
        );
        let budget = costs.reference.frame_budget_milliseconds;
        let memory_ratio = |bytes| {
            self.video_memory
                .and_then(|capacity| video_memory_ratio(bytes, capacity))
        };

        let mut totals = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .pt(px(SPACE_3))
            .border_t_1()
            .border_color(studio_border())
            .child(render_section_title("Consumo estimado"))
            .child(render_total(
                "Memória de vídeo",
                video_memory_text(current.video_memory_bytes, self.video_memory),
                memory_ratio(current.video_memory_bytes),
                memory_ratio(baseline.video_memory_bytes),
                video_memory_difference(current.video_memory_bytes, baseline.video_memory_bytes),
            ));
        let exceeds_memory =
            memory_ratio(current.video_memory_bytes).is_some_and(|ratio| ratio > 1.0);
        if exceeds_memory {
            totals = totals.child(if configuration.auto_fit_memory {
                render_note(
                    "Passa da memória da sua placa: o jogo vai reduzir a distância para caber.",
                    studio_accent(),
                )
            } else {
                render_note(
                    "Passa da memória da sua placa: o jogo não vai abrir assim.",
                    studio_danger(),
                )
            });
        }
        for (label, current_time, baseline_time) in [
            (
                "Placa de vídeo",
                current.graphics_milliseconds,
                baseline.graphics_milliseconds,
            ),
            (
                "Processador",
                current.processor_milliseconds,
                baseline.processor_milliseconds,
            ),
        ] {
            let ratio = |time: Option<f32>| time.and_then(|time| frame_time_ratio(time, budget));
            totals = totals.child(render_total(
                label,
                frame_time_text(current_time, budget),
                ratio(current_time),
                ratio(baseline_time),
                frame_time_difference(current_time, baseline_time),
            ));
        }
        totals
            .child(render_note(
                estimate_origin_text(calibration.origin, &costs.reference, machine.latest()),
                studio_muted(),
            ))
            .into_any_element()
    }

    fn render_setting_groups(
        &self,
        level: SettingLevel,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut groups: Vec<SettingGroup> = Vec::new();
        for descriptor in setting_catalog() {
            if descriptor.level == level && !groups.contains(&descriptor.group) {
                groups.push(descriptor.group);
            }
        }
        let mut content = div().flex().flex_col().gap(px(SPACE_4));
        for group in groups {
            let mut section = div()
                .flex()
                .flex_col()
                .gap(px(SPACE_3))
                .child(render_section_title(group.label()));
            for descriptor in setting_catalog()
                .iter()
                .filter(|descriptor| descriptor.level == level && descriptor.group == group)
            {
                section = section.child(self.render_setting_row(descriptor, locked, cx));
            }
            content = content.child(section);
        }
        content.into_any_element()
    }

    fn render_setting_row(
        &self,
        descriptor: &'static SettingDescriptor,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(configuration) = self.settings.displayed() else {
            return div().into_any_element();
        };
        let setting = (descriptor.section, descriptor.key);
        let identifier = format!("setting-{}-{}", descriptor.section, descriptor.key);
        let value = read_setting(configuration, descriptor);
        let labelled = |control: AnyElement| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(SPACE_2))
                .min_h(px(CONTROL_HEIGHT))
                .child(div().flex_1().min_w_0().child(descriptor.label))
                .child(control)
                .into_any_element()
        };
        let control = match (self.settings.widgets.get(&setting), descriptor.kind) {
            (Some(SettingWidget::Number(field)), _) => {
                let limits = limits_text(descriptor);
                render_number_field(
                    &identifier,
                    descriptor.label,
                    field,
                    move |this: &mut Self, start_x, _, _| {
                        let Some(SettingWidget::Number(field)) =
                            this.settings.widgets.get(&setting)
                        else {
                            return;
                        };
                        this.drag_mode = DragMode::Scrub {
                            section: setting.0,
                            key: setting.1,
                            start_x,
                            start_value: field.value,
                        };
                    },
                    move |this: &mut Self, position, _, cx| {
                        this.settings.limits_popover = Some((limits.clone(), position));
                        cx.notify();
                    },
                    cx,
                )
                .into_any_element()
            }
            (Some(SettingWidget::Select(select)), _) => labelled(
                div()
                    .w(px(SELECT_WIDTH))
                    .child(
                        Select::new(select)
                            .search_placeholder("Pesquisar…")
                            .disabled(locked),
                    )
                    .into_any_element(),
            ),
            (None, SettingKind::Choice(choices)) => {
                let options: Vec<(&str, &str)> = choices
                    .iter()
                    .map(|choice| (choice.value, choice.label))
                    .collect();
                let active = choices
                    .iter()
                    .position(|choice| value == SettingValue::Choice(choice.value.to_string()))
                    .unwrap_or(0);
                let disabled = if is_geometry_setting(setting) {
                    disabled_options(self.geometry_support.as_ref())
                } else {
                    Vec::new()
                };
                labelled(
                    render_segmented_with_disabled(
                        &identifier,
                        &options,
                        active,
                        &disabled,
                        move |this: &mut Self, index, window, cx| {
                            if let Some(choice) = choices.get(index) {
                                this.commit_setting(
                                    setting,
                                    SettingValue::Choice(choice.value.to_string()),
                                    window,
                                    cx,
                                );
                            }
                        },
                        cx,
                    )
                    .into_any_element(),
                )
            }
            _ => labelled(
                Checkbox::new(SharedString::from(identifier.clone()))
                    .checked(value == SettingValue::Toggle(true))
                    .disabled(locked)
                    .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                        this.commit_setting(setting, SettingValue::Toggle(*checked), window, cx);
                    }))
                    .into_any_element(),
            ),
        };

        let mut column = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .max_w(px(CONTROL_COLUMN_WIDTH))
            .child(control);
        if is_geometry_setting(setting) {
            for note in geometry_notes(
                self.geometry_support.as_ref(),
                configuration.geometry_pipeline,
            ) {
                column = column.child(render_note(note, studio_muted()));
            }
        }
        if let Some(error) = self.settings.errors.get(&setting) {
            column = column.child(render_note(error.clone(), studio_danger()));
        }
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(SPACE_4))
            .child(column);
        if let Some(cost) = self
            .settings
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.costs.get(&setting))
        {
            row = row.child(div().w(px(METER_COLUMN_WIDTH)).flex_none().child(
                render_consumption_meter(
                    level_segments(cost.level),
                    class_color(level_class(cost.level)),
                    cost_label(cost).into(),
                ),
            ));
        }
        row.into_any_element()
    }

    fn commit_setting(
        &mut self,
        setting: SettingKey,
        value: SettingValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(descriptor) = find_descriptor(setting) else {
            return;
        };
        let Some(loaded) = &self.settings.loaded else {
            return;
        };
        if read_setting(&loaded.saved, descriptor) == value {
            self.settings.errors.remove(&setting);
            self.clear_preview();
            self.sync_setting_widgets(window, cx);
            cx.notify();
            return;
        }
        let values = dependent_values(&loaded.saved, descriptor, &value);
        let adjusted: Vec<&str> = values
            .iter()
            .filter(|(section, key, _)| (*section, *key) != setting)
            .filter_map(|(section, key, _)| find_descriptor((*section, *key)))
            .map(|descriptor| descriptor.label)
            .collect();
        match self.write_profile_values(&values, window, cx) {
            Ok(()) => {
                self.settings.errors.remove(&setting);
                if !adjusted.is_empty() {
                    self.report_info(format!("Ajustado junto: {}.", adjusted.join(", ")));
                }
            }
            Err(error) => {
                self.settings.errors.insert(setting, error);
            }
        }
        cx.notify();
    }

    fn write_profile_values(
        &mut self,
        values: &[(&str, &str, String)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(slug) = self.selected_profile.clone() else {
            return Err("Erro: selecione um perfil.".to_string());
        };
        if let Some(reason) = self.lock_reason(&slug) {
            self.clear_preview();
            self.sync_setting_widgets(window, cx);
            return Err(format!("Erro: {reason}"));
        }
        let path = self.paths.profile_config(&slug);
        let written = write_settings(&path, values)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                read_configuration(&path, mesh_shader_available(self.geometry_support.as_ref()))
            });
        match written {
            Ok((disk_text, saved)) => {
                self.settings.errors.clear();
                match &mut self.settings.loaded {
                    Some(loaded) if loaded.slug == slug => {
                        loaded.disk_text = disk_text;
                        loaded.saved = saved;
                        loaded.preview = None;
                        self.sync_setting_widgets(window, cx);
                        self.recompute_costs();
                    }
                    _ => self.load_profile_settings(window, cx),
                }
                Ok(())
            }
            Err(error) => {
                self.clear_preview();
                Err(format!("Erro: {error}"))
            }
        }
    }

    fn apply_preset(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let preset = value
            .parse::<usize>()
            .ok()
            .and_then(|index| quality_presets().get(index).copied());
        let values = preset
            .zip(self.settings.saved())
            .map(|(preset, saved)| preset_values(saved, preset));
        match values {
            Some(values) => {
                if let Err(error) = self.write_profile_values(&values, window, cx) {
                    self.report_error(error);
                }
            }
            None => self.sync_setting_widgets(window, cx),
        }
        cx.notify();
    }

    fn preview_number(&mut self, setting: SettingKey, number: f32, cx: &mut Context<Self>) {
        let Some(descriptor) = find_descriptor(setting) else {
            return;
        };
        let locked = self
            .settings
            .loaded
            .as_ref()
            .is_some_and(|loaded| self.is_profile_locked(&loaded.slug));
        let Some(loaded) = &mut self.settings.loaded else {
            return;
        };
        if locked {
            return;
        }
        let value = number_value(descriptor, number);
        let values = dependent_values(&loaded.saved, descriptor, &value);
        let text = update_settings_text(&loaded.disk_text, &values);
        let mesh_shader = mesh_shader_available(self.geometry_support.as_ref());
        let parsed = Config::parse_from_str(&text, "prévia")
            .and_then(|configuration| configuration.with_mesh_shader_available(mesh_shader));
        match parsed {
            Ok(configuration) => {
                loaded.preview = Some(configuration);
                self.settings.errors.remove(&setting);
            }
            Err(error) => {
                loaded.preview = None;
                self.settings
                    .errors
                    .insert(setting, format!("Erro: {error}"));
            }
        }
        self.recompute_costs();
        cx.notify();
    }

    fn clear_preview(&mut self) {
        if let Some(loaded) = &mut self.settings.loaded {
            loaded.preview = None;
        }
        self.recompute_costs();
    }

    fn load_machine_profile(&mut self, slug: &str) {
        let Some(stored) = self.store.find(slug) else {
            return;
        };
        let path = self.paths.measurements_file(stored.profile.launch.build);
        self.settings.machine = MachineProfile::from_log(&PerformanceLog::load(&path));
    }

    fn recompute_costs(&mut self) {
        let capacity = self.video_memory.map(usable_video_memory);
        let Some(loaded) = &mut self.settings.loaded else {
            return;
        };
        let configuration = loaded.preview.as_ref().unwrap_or(&loaded.saved);
        let costs = default_cost_table();
        let calibration = self.settings.machine.calibrate(configuration, costs);
        loaded.costs = setting_catalog()
            .iter()
            .map(|descriptor| {
                (
                    (descriptor.section, descriptor.key),
                    setting_cost(configuration, descriptor, costs, capacity, &calibration),
                )
            })
            .collect();
    }

    fn sync_setting_widgets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(loaded) = &self.settings.loaded else {
            return;
        };
        for descriptor in setting_catalog() {
            let setting = (descriptor.section, descriptor.key);
            let value = read_setting(&loaded.saved, descriptor);
            match (self.settings.widgets.get_mut(&setting), value) {
                (Some(SettingWidget::Number(field)), SettingValue::Integer(number)) => {
                    field.sync_value(number as f32, window, cx);
                }
                (Some(SettingWidget::Number(field)), SettingValue::Decimal(number)) => {
                    field.sync_value(number, window, cx);
                }
                (Some(SettingWidget::Select(select)), SettingValue::Choice(choice)) => {
                    sync_searchable_select(select, None, Some(&choice), window, cx);
                }
                _ => {}
            }
        }
        let selected = loaded
            .saved
            .detect_quality_preset()
            .and_then(|preset| {
                quality_presets()
                    .iter()
                    .position(|candidate| *candidate == preset)
            })
            .map(|index| index.to_string())
            .unwrap_or_else(|| CUSTOM_PRESET_VALUE.to_string());
        sync_searchable_select(
            &self.settings.preset_select,
            None,
            loaded
                .saved
                .quality_selected_by_player
                .then_some(selected.as_str()),
            window,
            cx,
        );
    }
}

fn subscribe_number(
    setting: SettingKey,
    field: &NumericSliderField,
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<LauncherApp>,
) {
    subscriptions.push(cx.subscribe_in(
        &field.slider,
        window,
        move |this, _, event: &SliderEvent, window, cx| match event {
            SliderEvent::Change(value) => {
                let number = value.start();
                if let Some(SettingWidget::Number(field)) = this.settings.widgets.get_mut(&setting)
                {
                    field.sync_value(number, window, cx);
                }
                this.preview_number(setting, number, cx);
            }
            SliderEvent::Release(_) => this.commit_number(setting, window, cx),
        },
    ));
    subscriptions.push(cx.subscribe_in(
        &field.input,
        window,
        move |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.commit_number(setting, window, cx);
            }
        },
    ));
}

fn render_total(
    label: &'static str,
    value_text: String,
    current_ratio: Option<f32>,
    baseline_ratio: Option<f32>,
    difference: Option<String>,
) -> AnyElement {
    let mut total = match current_ratio {
        Some(ratio) => div().flex().flex_col().child(render_consumption_bar(
            label.into(),
            value_text.into(),
            ratio,
            baseline_ratio,
            class_color(ratio_class(ratio)),
        )),
        None => div()
            .flex()
            .flex_col()
            .child(div().text_color(studio_text()).child(label))
            .child(render_note(value_text, studio_muted())),
    };
    if let Some(difference) = difference {
        total = total.child(render_note(
            format!("{difference} em relação ao que estava salvo"),
            studio_muted(),
        ));
    }
    total.into_any_element()
}

fn class_color(class: RatioClass) -> Hsla {
    match class {
        RatioClass::Acceptable => studio_ok(),
        RatioClass::Warning => studio_accent(),
        RatioClass::Critical => studio_danger(),
    }
}

fn preset_options() -> Vec<SearchableOption> {
    let mut options: Vec<SearchableOption> = quality_presets()
        .iter()
        .enumerate()
        .map(|(index, preset)| {
            SearchableOption::new(index.to_string(), preset_label(Some(*preset)))
        })
        .collect();
    options.push(SearchableOption::new(
        CUSTOM_PRESET_VALUE,
        preset_label(None),
    ));
    options
}

fn find_descriptor(setting: (&str, &str)) -> Option<&'static SettingDescriptor> {
    setting_catalog()
        .iter()
        .find(|descriptor| (descriptor.section, descriptor.key) == setting)
}

fn read_configuration(path: &Path, mesh_shader: bool) -> Result<(String, Config), String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("falha ao ler '{}': {error}", path.display())),
    };
    let configuration = Config::parse_from_str(&text, &path.display().to_string())
        .and_then(|configuration| configuration.with_mesh_shader_available(mesh_shader))
        .map_err(|error| error.to_string())?;
    Ok((text, configuration))
}

fn parse_number(descriptor: &SettingDescriptor, text: &str) -> Result<SettingValue, String> {
    let text = text.trim();
    match descriptor.kind {
        SettingKind::Integer {
            minimum, maximum, ..
        } => text
            .parse::<u32>()
            .ok()
            .filter(|number| (minimum..=maximum).contains(number))
            .map(SettingValue::Integer)
            .ok_or_else(|| format!("Erro: use um número inteiro entre {minimum} e {maximum}.")),
        SettingKind::Decimal {
            minimum, maximum, ..
        } => text
            .replace(',', ".")
            .parse::<f32>()
            .ok()
            .filter(|number| (minimum..=maximum).contains(number))
            .map(SettingValue::Decimal)
            .ok_or_else(|| format!("Erro: use um número entre {minimum} e {maximum}.")),
        SettingKind::Toggle | SettingKind::Choice(_) => {
            Err("Erro: esta opção não aceita número.".to_string())
        }
    }
}

fn number_value(descriptor: &SettingDescriptor, number: f32) -> SettingValue {
    match descriptor.kind {
        SettingKind::Decimal { .. } => SettingValue::Decimal(number),
        _ => SettingValue::Integer(number.round().max(0.0) as u32),
    }
}

fn limits_text(descriptor: &SettingDescriptor) -> String {
    match descriptor.kind {
        SettingKind::Integer {
            minimum,
            maximum,
            step,
        } => format!("Mínimo {minimum} · Máximo {maximum} · Passo {step}"),
        SettingKind::Decimal {
            minimum,
            maximum,
            step,
        } => format!("Mínimo {minimum} · Máximo {maximum} · Passo {step}"),
        SettingKind::Toggle | SettingKind::Choice(_) => String::new(),
    }
}
