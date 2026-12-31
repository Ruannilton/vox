use std::collections::BTreeMap;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::*;

use crate::mob_spawn_model::{
    MobSpawnDocument, MobSpawnRuleFields, SPAWN_BIOMES_FIELD, SPAWN_RANGE_FIELDS, SPAWN_SOIL_FIELD,
    edit_spawn_rules, read_spawn_document,
};
use crate::ui::app_shell::VoxModStudioApp;
use crate::ui::controls::{
    NumericSliderConfig, NumericSliderField, SearchableOption, create_searchable_select,
    sync_searchable_select,
};
use crate::ui::mobs_tab::sorted_mob_keys;

const DECIMAL_PRECISION: f64 = 10_000.0;
const TAG_PREFIX: &str = "#";
const LARGEST_WEIGHT: f32 = 1_000_000.0;
const LARGEST_AREA_RADIUS: f32 = 4096.0;

type OptionSelect = Entity<SelectState<SearchableVec<SearchableOption>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MobSpawnNumber {
    TimeFrom,
    TimeTo,
    GroupMinimum,
    GroupMaximum,
    Weight,
    MaxPerArea,
    AreaRadius,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MobSpawnInput {
    RangeSide(usize, usize),
    ExternalName(MobSpawnList),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MobSpawnList {
    Biomes,
    Soil,
}

pub(crate) struct MobSpawnEditorState {
    pub(crate) selected_rule: usize,
    mob_name: String,
    inputs: BTreeMap<MobSpawnInput, Entity<InputState>>,
    numbers: BTreeMap<MobSpawnNumber, NumericSliderField>,
    selects: BTreeMap<MobSpawnList, OptionSelect>,
    slider_subscriptions: BTreeMap<MobSpawnNumber, Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl MobSpawnNumber {
    const ALL: [Self; 7] = [
        Self::TimeFrom,
        Self::TimeTo,
        Self::GroupMinimum,
        Self::GroupMaximum,
        Self::Weight,
        Self::MaxPerArea,
        Self::AreaRadius,
    ];

    fn config(self) -> NumericSliderConfig {
        let (min, max, step, is_integer) = match self {
            Self::TimeFrom | Self::TimeTo => (0.0, 1.0, 0.01, false),
            Self::GroupMinimum | Self::GroupMaximum => (1.0, 32.0, 1.0, true),
            Self::Weight => (0.5, 100.0, 0.5, false),
            Self::MaxPerArea => (1.0, 256.0, 1.0, true),
            Self::AreaRadius => (8.0, 256.0, 1.0, false),
        };
        NumericSliderConfig {
            min,
            max,
            step,
            is_integer,
        }
    }

    fn limits(self) -> [f32; 2] {
        match self {
            Self::Weight => [0.001, LARGEST_WEIGHT],
            Self::AreaRadius => [1.0, LARGEST_AREA_RADIUS],
            _ => {
                let config = self.config();
                [config.min, config.max]
            }
        }
    }

    fn read(self, rule: &MobSpawnRuleFields) -> f64 {
        match self {
            Self::TimeFrom => rule.time_of_day().map_or(0.0, |limits| limits[0]),
            Self::TimeTo => rule.time_of_day().map_or(1.0, |limits| limits[1]),
            Self::GroupMinimum => rule.group()[0],
            Self::GroupMaximum => rule.group()[1],
            Self::Weight => rule.weight(),
            Self::MaxPerArea => rule.max_per_area(),
            Self::AreaRadius => rule.area_radius(),
        }
    }

    fn write(self, rule: &mut MobSpawnRuleFields, value: f64) {
        let value = (value * DECIMAL_PRECISION).round() / DECIMAL_PRECISION;
        if (self.read(rule) - value).abs() < 1e-9 {
            return;
        }
        match self {
            Self::TimeFrom => rule.set_time_side(0, value),
            Self::TimeTo => rule.set_time_side(1, value),
            Self::GroupMinimum => rule.set_group_side(0, value),
            Self::GroupMaximum => rule.set_group_side(1, value),
            Self::Weight => rule.set_weight(value),
            Self::MaxPerArea => rule.set_max_per_area(value),
            Self::AreaRadius => rule.set_area_radius(value),
        }
    }
}

impl MobSpawnInput {
    fn all() -> Vec<Self> {
        let mut inputs = vec![
            Self::ExternalName(MobSpawnList::Biomes),
            Self::ExternalName(MobSpawnList::Soil),
        ];
        for field in 0..SPAWN_RANGE_FIELDS.len() {
            inputs.extend([Self::RangeSide(field, 0), Self::RangeSide(field, 1)]);
        }
        inputs
    }

    fn placeholder(self) -> &'static str {
        match self {
            Self::RangeSide(_, 0) => "sem mínimo",
            Self::RangeSide(..) => "sem máximo",
            Self::ExternalName(MobSpawnList::Biomes) => "De outro mod: core:planicies e Enter",
            Self::ExternalName(MobSpawnList::Soil) => "De outro mod: core:grama e Enter",
        }
    }
}

impl MobSpawnList {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Biomes => SPAWN_BIOMES_FIELD,
            Self::Soil => SPAWN_SOIL_FIELD,
        }
    }
}

impl MobSpawnEditorState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<VoxModStudioApp>) -> Self {
        let mut subscriptions = Vec::new();
        let mut inputs = BTreeMap::new();
        for field in MobSpawnInput::all() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(field.placeholder()));
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, state, event: &InputEvent, window, cx| {
                    let text = state.read(cx).value().to_string();
                    this.handle_mob_spawn_input(field, &text, event, window, cx);
                },
            ));
            inputs.insert(field, input);
        }

        let mut numbers = BTreeMap::new();
        let mut slider_subscriptions = BTreeMap::new();
        for number in MobSpawnNumber::ALL {
            let config = number.config();
            let field = NumericSliderField::new(config.min, config, window, cx);
            subscriptions.push(cx.subscribe_in(
                &field.input,
                window,
                move |this, state, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Some(value) = parse_decimal(&state.read(cx).value())
                    {
                        this.type_mob_spawn_number(number, value as f32, window, cx);
                    }
                },
            ));
            for limit_input in [&field.min_input, &field.max_input, &field.step_input] {
                subscriptions.push(cx.subscribe_in(
                    limit_input,
                    window,
                    move |this, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            this.rebuild_mob_spawn_slider(number, window, cx);
                        }
                    },
                ));
            }
            slider_subscriptions.insert(number, subscribe_slider(&field.slider, number, window, cx));
            numbers.insert(number, field);
        }

        let mut selects = BTreeMap::new();
        for list in [MobSpawnList::Biomes, MobSpawnList::Soil] {
            let select = create_searchable_select(Vec::new(), None, window, cx);
            subscriptions.push(cx.subscribe_in(
                &select,
                window,
                move |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, window, cx| {
                    if let SelectEvent::Confirm(Some(name)) = event {
                        this.edit_selected_spawn_rule(cx, |rule| rule.add_text(list.key(), name));
                        this.sync_mob_spawn_selects(window, cx);
                    }
                },
            ));
            selects.insert(list, select);
        }

        Self {
            selected_rule: 0,
            mob_name: String::new(),
            inputs,
            numbers,
            selects,
            slider_subscriptions,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn input(&self, field: MobSpawnInput) -> &Entity<InputState> {
        &self.inputs[&field]
    }

    pub(crate) fn number(&self, number: MobSpawnNumber) -> &NumericSliderField {
        &self.numbers[&number]
    }

    pub(crate) fn number_mut(&mut self, number: MobSpawnNumber) -> &mut NumericSliderField {
        self.numbers.get_mut(&number).expect("campo numérico do nascimento de mobs")
    }

    pub(crate) fn select(&self, list: MobSpawnList) -> &OptionSelect {
        &self.selects[&list]
    }
}

impl VoxModStudioApp {
    pub(crate) fn select_spawn_rule(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mob_spawn_editor.selected_rule = index;
        self.sync_mob_spawn_controls(window, cx);
        cx.notify();
    }

    pub(crate) fn add_spawn_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut added_index = 0;
        self.edit_spawn_rules_of_selected_mob(cx, |rules| {
            added_index = rules.len();
            rules.push(MobSpawnRuleFields::default());
        });
        self.select_spawn_rule(added_index, window, cx);
    }

    pub(crate) fn remove_spawn_rule(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_spawn_rules_of_selected_mob(cx, |rules| {
            if index < rules.len() {
                rules.remove(index);
            }
        });
        let selected = self.mob_spawn_editor.selected_rule;
        self.select_spawn_rule(
            if index < selected { selected - 1 } else { selected },
            window,
            cx,
        );
    }

    pub(crate) fn edit_selected_spawn_rule(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut MobSpawnRuleFields),
    ) {
        let index = self.mob_spawn_editor.selected_rule;
        self.edit_spawn_rules_of_selected_mob(cx, |rules| {
            if let Some(rule) = rules.get_mut(index) {
                change(rule);
            }
        });
    }

    pub(crate) fn toggle_spawn_time_of_day(
        &mut self,
        is_limited: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_selected_spawn_rule(cx, |rule| rule.toggle_time_of_day(is_limited));
        self.sync_mob_spawn_controls(window, cx);
    }

    pub(crate) fn apply_mob_spawn_number(
        &mut self,
        number: MobSpawnNumber,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [minimum, maximum] = number.limits();
        let mut value = value.clamp(minimum, maximum);
        if number.config().is_integer {
            value = value.round();
        }
        self.mob_spawn_editor.number_mut(number).sync_value(value, window, cx);
        self.edit_selected_spawn_rule(cx, |rule| number.write(rule, f64::from(value)));
    }

    pub(crate) fn sync_mob_spawn_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mob_name = self.selected_mob_name().unwrap_or_default();
        let rules = self.selected_spawn_document().map_or_else(Vec::new, |document| document.rules);
        let editor = &mut self.mob_spawn_editor;
        if editor.mob_name != mob_name {
            editor.mob_name = mob_name;
            editor.selected_rule = 0;
        }
        editor.selected_rule = editor.selected_rule.min(rules.len().saturating_sub(1));
        let rule = rules.get(editor.selected_rule);
        for (&field, input) in &editor.inputs {
            let text = match field {
                MobSpawnInput::ExternalName(_) => String::new(),
                MobSpawnInput::RangeSide(index, side) => rule
                    .and_then(|rule| rule.range(SPAWN_RANGE_FIELDS[index].key)[side])
                    .map(|limit| limit.to_string())
                    .unwrap_or_default(),
            };
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
        if let Some(rule) = rule {
            for (number, field) in &mut editor.numbers {
                field.sync_value(number.read(rule) as f32, window, cx);
            }
        }
        self.sync_mob_spawn_selects(window, cx);
    }

    pub(crate) fn selected_mob_name(&self) -> Option<String> {
        let mut names = sorted_mob_keys(&self.project);
        let index = self.selected_mob_index.min(names.len().checked_sub(1)?);
        Some(names.swap_remove(index))
    }

    fn selected_spawn_document(&self) -> Option<MobSpawnDocument> {
        let mob_json = self.project.mob_definitions.get(&self.selected_mob_name()?)?;
        read_spawn_document(mob_json).ok()
    }

    fn edit_spawn_rules_of_selected_mob(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vec<MobSpawnRuleFields>),
    ) {
        let edited = self.selected_mob_name().and_then(|name| {
            let content = edit_spawn_rules(self.project.mob_definitions.get(&name)?, change)?;
            Some((name, content))
        });
        if let Some((name, content)) = edited {
            self.project.mob_definitions.insert(name, content);
            self.mark_project_dirty();
        }
        cx.notify();
    }

    fn sync_mob_spawn_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let biomes: Vec<String> =
            self.project.biomes.iter().map(|biome| biome.name.clone()).collect();
        let mut soils: Vec<String> = self
            .project
            .blocks
            .iter()
            .flat_map(|block| &block.tags)
            .map(|tag| format!("{TAG_PREFIX}{tag}"))
            .collect();
        soils.sort_unstable();
        soils.dedup();
        soils.extend(self.project.blocks.iter().map(|block| block.name.clone()));
        for (list, names) in [(MobSpawnList::Biomes, biomes), (MobSpawnList::Soil, soils)] {
            let options =
                names.into_iter().map(|name| SearchableOption::new(name.clone(), name)).collect();
            sync_searchable_select(
                self.mob_spawn_editor.select(list),
                Some(options),
                None,
                window,
                cx,
            );
        }
    }

    fn handle_mob_spawn_input(
        &mut self,
        field: MobSpawnInput,
        text: &str,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (field, event) {
            (MobSpawnInput::ExternalName(list), InputEvent::PressEnter { .. }) => {
                self.edit_selected_spawn_rule(cx, |rule| rule.add_text(list.key(), text.trim()));
                self.sync_mob_spawn_controls(window, cx);
            }
            (MobSpawnInput::RangeSide(index, side), InputEvent::Change) => {
                let limit = if text.trim().is_empty() {
                    None
                } else if let Some(limit) = parse_decimal(text) {
                    Some(limit)
                } else {
                    return;
                };
                self.edit_selected_spawn_rule(cx, |rule| {
                    rule.set_range_side(SPAWN_RANGE_FIELDS[index], side, limit);
                });
            }
            _ => {}
        }
    }

    fn type_mob_spawn_number(
        &mut self,
        number: MobSpawnNumber,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [minimum, maximum] = number.limits();
        let mut value = value.clamp(minimum, maximum);
        if number.config().is_integer {
            value = value.round();
        }
        let field = self.mob_spawn_editor.number_mut(number);
        field.value = value;
        let slider_value = value.clamp(field.min, field.max);
        field
            .slider
            .update(cx, |slider, cx| slider.set_value(slider_value, window, cx));
        self.edit_selected_spawn_rule(cx, |rule| number.write(rule, f64::from(value)));
    }

    fn rebuild_mob_spawn_slider(
        &mut self,
        number: MobSpawnNumber,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.mob_spawn_editor.number(number);
        let read = |input: &Entity<InputState>, fallback: f32| {
            parse_decimal(&input.read(cx).value()).map_or(fallback, |value| value as f32)
        };
        let [minimum, maximum, step] = [
            read(&field.min_input, field.min),
            read(&field.max_input, field.max),
            read(&field.step_input, field.step),
        ];
        let field = self.mob_spawn_editor.number_mut(number);
        let slider = field.rebuild_slider(minimum, maximum, step, cx);
        field.sync_range_inputs(window, cx);
        let subscription = subscribe_slider(&slider, number, window, cx);
        self.mob_spawn_editor
            .slider_subscriptions
            .insert(number, subscription);
        cx.notify();
    }
}

fn subscribe_slider(
    slider: &Entity<SliderState>,
    number: MobSpawnNumber,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> Subscription {
    cx.subscribe_in(slider, window, move |this, _, event: &SliderEvent, window, cx| {
        let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
        this.apply_mob_spawn_number(number, value.start(), window, cx);
    })
}

fn parse_decimal(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse().ok().filter(|value: &f64| value.is_finite())
}
