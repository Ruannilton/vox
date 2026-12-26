use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::*;

use crate::io::save_single_vegetation_file;
use crate::model::{ModProject, strip_mod_prefix};
use crate::presets::{VegetationPresetKind, build_vegetation_preset, next_unique_name};
use crate::ui::app_shell::VoxModStudioApp;
use crate::ui::controls::{
    NumericSliderConfig, NumericSliderField, SearchableOption, create_searchable_select,
    sync_searchable_select,
};
use crate::ui::viewport_image::ViewportImageCache;
use crate::vegetation_model::{
    AVOID_FIELD, NEAR_FIELD, VEGETATION_RANGE_FIELDS, VegetationAsset, VegetationGroup,
    VegetationRelation, VegetationRelationTarget, VegetationTargetKind, duplicate_vegetation,
    rename_vegetation, vegetation_tags,
};
use crate::vegetation_preview::{
    VEGETATION_MAP_PIXELS, VEGETATION_MAP_SIDES, VegetationMap, VegetationMapParams,
    VegetationMapPlace, VegetationMapSource, VegetationTerrainCache,
};
use crate::vegetation_rules::canonical_name;

pub(crate) const RELATION_FIELDS: [&str; 2] = [AVOID_FIELD, NEAR_FIELD];

const DEFAULT_RELATION_RADIUS: u32 = 5;
const DEFAULT_DENSITY: f64 = 0.1;
const DECIMAL_PRECISION: f64 = 10_000.0;
const TAG_PREFIX: &str = "#";
const PLACE_SPECIES: &str = "@especie";
const PLACE_ORIGIN: &str = "@origem";

type OptionSelect = Entity<SelectState<SearchableVec<SearchableOption>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum VegetationInput {
    Filter,
    Name,
    NewTag,
    RangeSide(usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum VegetationNumber {
    Density,
    Spacing,
    GroupRadius,
    GroupDistance,
    GroupOutside,
    Priority,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum VegetationSelect {
    Target,
    NewBiome,
    NewSoil,
    NewRelation(usize),
    MapPlace,
}

pub(crate) struct VegetationEditorState {
    pub(crate) selected: usize,
    pub(crate) saved: Vec<VegetationAsset>,
    pub(crate) name_error: Option<String>,
    pub(crate) problems: Vec<String>,
    pub(crate) map: VegetationMapState,
    saved_paths: BTreeMap<String, String>,
    inputs: BTreeMap<VegetationInput, Entity<InputState>>,
    numbers: BTreeMap<VegetationNumber, NumericSliderField>,
    selects: BTreeMap<VegetationSelect, OptionSelect>,
    slider_subscriptions: BTreeMap<VegetationNumber, Subscription>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) struct VegetationMapState {
    pub(crate) side_index: usize,
    pub(crate) dims_rejected_ground: bool,
    pub(crate) result: Option<Arc<VegetationMap>>,
    pub(crate) image: ViewportImageCache,
    pub(crate) is_running: bool,
    pub(crate) hover: Option<[i32; 2]>,
    pub(crate) drag: Option<VegetationMapDrag>,
    pub(crate) bounds: Bounds<Pixels>,
    place: VegetationMapPlace,
    offset: [i32; 2],
    pending_pixels: Option<Vec<u8>>,
    needs_update: bool,
    terrain: Option<VegetationTerrainCache>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct VegetationMapDrag {
    pub(crate) start: Point<Pixels>,
    pub(crate) current: Point<Pixels>,
}

impl VegetationNumber {
    const ALL: [Self; 6] = [
        Self::Density,
        Self::Spacing,
        Self::GroupRadius,
        Self::GroupDistance,
        Self::GroupOutside,
        Self::Priority,
    ];

    fn config(self) -> NumericSliderConfig {
        let (min, max, step, is_integer) = match self {
            Self::Density | Self::GroupOutside => (0.0, 1.0, 0.01, false),
            Self::Spacing => (1.0, 32.0, 1.0, true),
            Self::GroupRadius => (1.0, 128.0, 1.0, true),
            Self::GroupDistance => (1.0, 512.0, 1.0, true),
            Self::Priority => (0.0, 300.0, 1.0, true),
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
            Self::Priority => [-1_000_000.0, 1_000_000.0],
            _ => {
                let config = self.config();
                let maximum = if self == Self::GroupRadius { 512.0 } else { config.max };
                [config.min, maximum]
            }
        }
    }

    fn read(self, species: &VegetationAsset) -> f64 {
        let group = species.group().unwrap_or_default();
        match self {
            Self::Density => species.number("density").unwrap_or(DEFAULT_DENSITY),
            Self::Spacing => species.number("spacing").unwrap_or(1.0),
            Self::GroupRadius => f64::from(group.radius),
            Self::GroupDistance => f64::from(group.distance),
            Self::GroupOutside => group.outside,
            Self::Priority => species.priority() as f64,
        }
    }

    fn write(self, species: &mut VegetationAsset, value: f64) {
        let value = (value * DECIMAL_PRECISION).round() / DECIMAL_PRECISION;
        if (self.read(species) - value).abs() < 1e-9 {
            return;
        }
        let mut group = species.group().unwrap_or_default();
        match self {
            Self::Density => return species.set_number("density", value, false),
            Self::Spacing => return species.set_number("spacing", value, true),
            Self::Priority => return species.set_number("priority", value, true),
            Self::GroupRadius => group.radius = value as u32,
            Self::GroupDistance => group.distance = value as u32,
            Self::GroupOutside => group.outside = value,
        }
        species.set_group(Some(group));
    }
}

impl VegetationInput {
    fn all() -> Vec<Self> {
        let mut inputs = vec![Self::Filter, Self::Name, Self::NewTag];
        for field in 0..VEGETATION_RANGE_FIELDS.len() {
            inputs.extend([Self::RangeSide(field, 0), Self::RangeSide(field, 1)]);
        }
        inputs
    }

    fn placeholder(self) -> &'static str {
        match self {
            Self::Filter => "Filtrar espécies...",
            Self::Name => "Nome da espécie",
            Self::NewTag => "Nova tag e Enter",
            Self::RangeSide(_, 0) => "sem mínimo",
            Self::RangeSide(..) => "sem máximo",
        }
    }
}

impl VegetationMapState {
    pub(crate) fn invalidate(&mut self) {
        self.needs_update = true;
    }

    pub(crate) fn is_outdated(&self) -> bool {
        self.is_running || self.needs_update
    }

    pub(crate) fn side(&self) -> i32 {
        VEGETATION_MAP_SIDES[self.side_index]
    }

    pub(crate) fn drawn_side(&self) -> f32 {
        f32::from(self.bounds.size.width.min(self.bounds.size.height)).max(1.0)
    }

    pub(crate) fn drawn_origin(&self) -> Point<Pixels> {
        let side = px(self.drawn_side());
        point(
            (self.bounds.size.width - side) * 0.5,
            (self.bounds.size.height - side) * 0.5,
        )
    }

    pub(crate) fn block_under(&self, position: Point<Pixels>) -> Option<[i32; 2]> {
        let map = self.result.as_ref()?;
        let local = position - self.bounds.origin - self.drawn_origin();
        let scale = map.side as f32 / self.drawn_side();
        let block =
            [f32::from(local.x), f32::from(local.y)].map(|pixel| (pixel * scale).floor() as i32);
        block
            .iter()
            .all(|coordinate| (0..map.side).contains(coordinate))
            .then_some(block)
    }

    fn move_to(&mut self, place: VegetationMapPlace) {
        self.place = place;
        self.offset = [0, 0];
        self.invalidate();
    }
}

impl VegetationEditorState {
    pub(crate) fn new(
        project: &ModProject,
        window: &mut Window,
        cx: &mut Context<VoxModStudioApp>,
    ) -> Self {
        let mut subscriptions = Vec::new();
        let mut inputs = BTreeMap::new();
        for field in VegetationInput::all() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(field.placeholder()));
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, state, event: &InputEvent, window, cx| {
                    let text = state.read(cx).value().to_string();
                    this.handle_vegetation_input(field, &text, event, window, cx);
                },
            ));
            inputs.insert(field, input);
        }

        let mut numbers = BTreeMap::new();
        let mut slider_subscriptions = BTreeMap::new();
        for number in VegetationNumber::ALL {
            let config = number.config();
            let field = NumericSliderField::new(config.min, config, window, cx);
            subscriptions.push(cx.subscribe_in(
                &field.input,
                window,
                move |this, state, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(value) = parse_decimal(&state.read(cx).value())
                    {
                        this.type_vegetation_number(number, value, window, cx);
                    }
                },
            ));
            for limit_input in [&field.min_input, &field.max_input, &field.step_input] {
                subscriptions.push(cx.subscribe_in(
                    limit_input,
                    window,
                    move |this, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            this.rebuild_vegetation_slider(number, window, cx);
                        }
                    },
                ));
            }
            slider_subscriptions.insert(number, subscribe_slider(&field.slider, number, window, cx));
            numbers.insert(number, field);
        }

        let mut selects = BTreeMap::new();
        for kind in [
            VegetationSelect::Target,
            VegetationSelect::NewBiome,
            VegetationSelect::NewSoil,
            VegetationSelect::NewRelation(0),
            VegetationSelect::NewRelation(1),
            VegetationSelect::MapPlace,
        ] {
            let select = create_searchable_select(Vec::new(), None, window, cx);
            subscriptions.push(cx.subscribe_in(
                &select,
                window,
                move |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, window, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        this.choose_vegetation_option(kind, value.clone(), window, cx);
                    }
                },
            ));
            selects.insert(kind, select);
        }

        Self {
            selected: 0,
            saved: project.vegetation.clone(),
            name_error: None,
            problems: Vec::new(),
            map: VegetationMapState {
                side_index: 1,
                dims_rejected_ground: true,
                result: None,
                image: ViewportImageCache::default(),
                is_running: false,
                hover: None,
                drag: None,
                bounds: Bounds::default(),
                place: VegetationMapPlace::SpeciesBiome,
                offset: [0, 0],
                pending_pixels: None,
                needs_update: true,
                terrain: Some(VegetationTerrainCache::default()),
            },
            saved_paths: BTreeMap::new(),
            inputs,
            numbers,
            selects,
            slider_subscriptions,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn reset(&mut self, project: &ModProject) {
        let selected_name = self.saved.get(self.selected).map(|species| species.name().to_string());
        self.saved = project.vegetation.clone();
        self.saved_paths.clear();
        self.selected = selected_name
            .and_then(|name| self.saved.iter().position(|species| species.name() == name))
            .unwrap_or(0);
        self.map.result = None;
        self.map.move_to(VegetationMapPlace::SpeciesBiome);
    }

    pub(crate) fn input(&self, field: VegetationInput) -> &Entity<InputState> {
        &self.inputs[&field]
    }

    pub(crate) fn number(&self, number: VegetationNumber) -> &NumericSliderField {
        &self.numbers[&number]
    }

    pub(crate) fn number_mut(&mut self, number: VegetationNumber) -> &mut NumericSliderField {
        self.numbers.get_mut(&number).expect("campo numérico da vegetação")
    }

    pub(crate) fn select(&self, select: VegetationSelect) -> &OptionSelect {
        &self.selects[&select]
    }

    fn saved_counterpart(&self, species: &VegetationAsset) -> Option<usize> {
        let path = self
            .saved_paths
            .get(species.relative_path())
            .map_or(species.relative_path(), String::as_str);
        self.saved.iter().position(|saved| saved.relative_path() == path)
    }
}

impl VoxModStudioApp {
    pub(crate) fn selected_vegetation(&self) -> Option<&VegetationAsset> {
        self.project.vegetation.get(self.vegetation_editor.selected)
    }

    pub(crate) fn select_vegetation(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = &mut self.vegetation_editor;
        if index != editor.selected && editor.map.place == VegetationMapPlace::SpeciesBiome {
            editor.map.offset = [0, 0];
        }
        editor.selected = index;
        editor.map.invalidate();
        self.sync_vegetation_controls(window, cx);
        cx.notify();
    }

    pub(crate) fn focus_vegetation_filter(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.vegetation_editor
            .input(VegetationInput::Filter)
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
    }

    pub(crate) fn add_vegetation_from_preset(
        &mut self,
        kind: VegetationPresetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let species = build_vegetation_preset(&self.project, kind, self.selected_biome_index);
        self.status_message = format!("Espécie '{}' criada a partir de preset", species.name());
        self.project.vegetation.push(species);
        self.mark_project_dirty();
        self.select_vegetation(self.project.vegetation.len() - 1, window, cx);
        self.vegetation_editor
            .input(VegetationInput::Name)
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
    }

    pub(crate) fn edit_selected_vegetation(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut VegetationAsset),
    ) {
        let index = self.vegetation_editor.selected;
        let Some(species) = self.project.vegetation.get_mut(index) else {
            return;
        };
        let previous = species.content().to_string();
        change(species);
        if species.content() != previous {
            self.mark_project_dirty();
        }
        cx.notify();
    }

    pub(crate) fn set_vegetation_target_kind(
        &mut self,
        kind: VegetationTargetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .selected_vegetation()
            .and_then(VegetationAsset::target)
            .is_some_and(|(current, _)| current == kind)
        {
            return;
        }
        let first = self.vegetation_target_names(kind).into_iter().next().unwrap_or_default();
        self.edit_selected_vegetation(cx, |species| species.set_target(kind, &first));
        self.sync_vegetation_controls(window, cx);
    }

    pub(crate) fn toggle_vegetation_group(
        &mut self,
        has_group: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_selected_vegetation(cx, |species| {
            species.set_group(has_group.then(VegetationGroup::default));
        });
        self.sync_vegetation_controls(window, cx);
    }

    pub(crate) fn toggle_vegetation_underwater(
        &mut self,
        is_underwater: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_selected_vegetation(cx, |species| species.set_grows_underwater(is_underwater));
        self.sync_vegetation_controls(window, cx);
    }

    pub(crate) fn remove_vegetation_text(
        &mut self,
        key: &'static str,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        self.edit_selected_vegetation(cx, |species| {
            let kept: Vec<String> = species
                .texts(key)
                .into_iter()
                .filter(|item| *item != text)
                .map(str::to_string)
                .collect();
            species.set_texts(key, &kept);
        });
    }

    pub(crate) fn edit_vegetation_relations(
        &mut self,
        key: &'static str,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vec<VegetationRelation>),
    ) {
        self.edit_selected_vegetation(cx, |species| {
            let mut relations = species.relations(key);
            change(&mut relations);
            species.set_relations(key, &relations);
        });
    }

    pub(crate) fn apply_vegetation_number(
        &mut self,
        number: VegetationNumber,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [minimum, maximum] = number.limits();
        let mut value = value.clamp(minimum, maximum);
        if number.config().is_integer {
            value = value.round();
        }
        self.vegetation_editor.number_mut(number).sync_value(value, window, cx);
        self.edit_selected_vegetation(cx, |species| number.write(species, f64::from(value)));
    }

    pub(crate) fn vegetation_map_params(&self) -> VegetationMapParams {
        let map = &self.vegetation_editor.map;
        VegetationMapParams {
            place: map.place.clone(),
            offset: map.offset,
            side: map.side(),
            seed: self.noise_params.seed,
            selected_asset: self
                .selected_vegetation()
                .is_some()
                .then_some(self.vegetation_editor.selected),
            dims_rejected_ground: map.dims_rejected_ground,
        }
    }

    pub(crate) fn finish_vegetation_map_drag(&mut self, cx: &mut Context<Self>) {
        let map = &mut self.vegetation_editor.map;
        let Some(drag) = map.drag.take() else {
            return;
        };
        let scale = map.side() as f32 / map.drawn_side();
        let moved = drag.current - drag.start;
        let blocks =
            [f32::from(moved.x), f32::from(moved.y)].map(|pixels| (pixels * scale).round() as i32);
        if blocks != [0, 0] {
            map.offset = [map.offset[0] - blocks[0], map.offset[1] - blocks[1]];
            map.invalidate();
        }
        cx.notify();
    }

    pub(crate) fn recenter_vegetation_map(&mut self, cx: &mut Context<Self>) {
        self.vegetation_editor.map.offset = [0, 0];
        self.vegetation_editor.map.invalidate();
        cx.notify();
    }

    pub(crate) fn refresh_vegetation_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let map = &mut self.vegetation_editor.map;
        if let Some(pixels) = map.pending_pixels.take() {
            map.image
                .update_bgra(window, VEGETATION_MAP_PIXELS, VEGETATION_MAP_PIXELS, pixels);
        }
        if map.is_running || !map.needs_update {
            return;
        }
        let Some(mut terrain) = map.terrain.take() else {
            return;
        };
        map.needs_update = false;
        map.is_running = true;
        let source = VegetationMapSource::collect(&self.project, self.vegetation_map_params());
        self.vegetation_editor.problems = source.problems_of_selected();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let (mut result, terrain) = background
                .spawn(async move {
                    let result = source.generate(&mut terrain);
                    (result, terrain)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let map = &mut this.vegetation_editor.map;
                map.is_running = false;
                map.terrain = Some(terrain);
                map.pending_pixels = Some(std::mem::take(&mut result.bgra));
                map.hover = None;
                map.result = Some(Arc::new(result));
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn sync_vegetation_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = &mut self.vegetation_editor;
        editor.selected = editor
            .selected
            .min(self.project.vegetation.len().saturating_sub(1));
        editor.name_error = None;
        let species = self.project.vegetation.get(editor.selected);
        for (&field, input) in &editor.inputs {
            let text = match field {
                VegetationInput::Filter => continue,
                VegetationInput::Name => {
                    species.map(|species| species.name().to_string()).unwrap_or_default()
                }
                VegetationInput::NewTag => String::new(),
                VegetationInput::RangeSide(index, side) => species
                    .and_then(|species| species.range(VEGETATION_RANGE_FIELDS[index].key)[side])
                    .map(|limit| limit.to_string())
                    .unwrap_or_default(),
            };
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
        if let Some(species) = species {
            for (number, field) in &mut editor.numbers {
                field.sync_value(number.read(species) as f32, window, cx);
            }
        }
        self.sync_vegetation_selects(window, cx);
    }

    pub(crate) fn save_vegetation_item(
        &mut self,
        index: usize,
        root: Option<&Path>,
    ) -> Option<Result<String, String>> {
        let species = self.project.vegetation.get(index)?.clone();
        if let Some(root) = root
            && let Err(error) = save_single_vegetation_file(root, &species)
        {
            return Some(Err(error.to_string()));
        }
        let editor = &mut self.vegetation_editor;
        match editor.saved_counterpart(&species) {
            Some(position) => {
                let previous = std::mem::replace(&mut editor.saved[position], species.clone());
                if previous.relative_path() != species.relative_path()
                    && let Some(root) = root
                {
                    remove_unchanged_species(root, &previous);
                }
            }
            None => editor.saved.push(species.clone()),
        }
        editor.saved_paths.remove(species.relative_path());
        Some(Ok(format!("Espécie '{}' salva", species.name())))
    }

    pub(crate) fn remove_replaced_vegetation(&mut self, root: &Path) {
        for saved in &self.vegetation_editor.saved {
            let is_kept = self
                .project
                .vegetation
                .iter()
                .any(|species| species.relative_path() == saved.relative_path());
            if !is_kept {
                remove_unchanged_species(root, saved);
            }
        }
        self.vegetation_editor.saved_paths.clear();
    }

    pub(crate) fn revert_vegetation_item(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(species) = self.project.vegetation.get(index) else {
            return;
        };
        let name = species.name().to_string();
        let saved = self
            .vegetation_editor
            .saved_counterpart(species)
            .map(|position| self.vegetation_editor.saved[position].clone());
        self.vegetation_editor.saved_paths.remove(species.relative_path());
        match saved {
            Some(saved) => {
                let _ = rename_vegetation(&mut self.project, index, saved.name());
                self.project.vegetation[index] = saved;
                self.status_message = format!("Alterações da espécie '{name}' desfeitas");
            }
            None => {
                self.project.vegetation.remove(index);
                self.status_message = format!("Espécie não salva '{name}' removida");
            }
        }
        self.sync_vegetation_controls(window, cx);
    }

    pub(crate) fn discard_vegetation_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project.vegetation = self.vegetation_editor.saved.clone();
        self.vegetation_editor.saved_paths.clear();
        self.revalidate();
        self.sync_vegetation_controls(window, cx);
        self.status_message = "Edições de vegetação descartadas".to_string();
        cx.notify();
    }

    pub(crate) fn duplicate_vegetation_item(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(species) = self.project.vegetation.get(index) else {
            return;
        };
        let is_taken =
            |name: &str| self.project.vegetation.iter().any(|species| species.name() == name);
        let mut name = format!("{}_copia", species.name());
        if is_taken(&name) {
            name = next_unique_name(&name, is_taken);
        }
        let copy = duplicate_vegetation(species, &name);
        self.project.vegetation.push(copy);
        self.mark_project_dirty();
        self.select_vegetation(self.project.vegetation.len() - 1, window, cx);
    }

    pub(crate) fn delete_vegetation_item(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.project.vegetation.len() {
            return;
        }
        let removed = self.project.vegetation.remove(index);
        self.vegetation_editor.saved_paths.remove(removed.relative_path());
        if index < self.vegetation_editor.selected {
            self.vegetation_editor.selected -= 1;
        }
        self.mark_project_dirty();
        self.sync_vegetation_controls(window, cx);
        cx.notify();
    }

    fn sync_vegetation_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.selected_vegetation().and_then(VegetationAsset::target);
        let target_kind = target.map_or(VegetationTargetKind::Block, |(kind, _)| kind);
        let target_name = target.map(|(_, name)| self.local_vegetation_name(name));
        let biomes: Vec<String> =
            self.project.biomes.iter().map(|biome| biome.name.clone()).collect();
        let blocks: Vec<String> =
            self.project.blocks.iter().map(|block| block.name.clone()).collect();
        let mut block_tags: Vec<String> = self
            .project
            .blocks
            .iter()
            .flat_map(|block| &block.tags)
            .map(|tag| format!("{TAG_PREFIX}{tag}"))
            .collect();
        block_tags.sort_unstable();
        block_tags.dedup();
        let mut targets = self.vegetation_target_names(target_kind);
        if let Some(name) = target_name.as_ref().filter(|name| !targets.contains(name)) {
            targets.insert(0, name.clone());
        }
        let relations: Vec<String> = vegetation_tags(&self.project)
            .into_iter()
            .map(|tag| format!("{TAG_PREFIX}{tag}"))
            .chain(self.project.vegetation.iter().map(|species| species.name().to_string()))
            .collect();
        let mut places = vec![
            SearchableOption::new(PLACE_SPECIES, "Bioma da espécie"),
            SearchableOption::new(PLACE_ORIGIN, "Origem do mundo"),
        ];
        places.extend(biomes.iter().map(|biome| {
            SearchableOption::new(canonical_name(&self.project.manifest.id, biome), biome.clone())
        }));
        let place = match &self.vegetation_editor.map.place {
            VegetationMapPlace::SpeciesBiome => PLACE_SPECIES,
            VegetationMapPlace::WorldOrigin => PLACE_ORIGIN,
            VegetationMapPlace::Biome(name) => name,
        };

        let plain = |names: Vec<String>| -> Vec<SearchableOption> {
            names.into_iter().map(|name| SearchableOption::new(name.clone(), name)).collect()
        };
        let options = [
            (VegetationSelect::Target, plain(targets), target_name.as_deref()),
            (VegetationSelect::NewBiome, plain(biomes), None),
            (
                VegetationSelect::NewSoil,
                plain(block_tags.into_iter().chain(blocks).collect()),
                None,
            ),
            (VegetationSelect::NewRelation(0), plain(relations.clone()), None),
            (VegetationSelect::NewRelation(1), plain(relations), None),
            (VegetationSelect::MapPlace, places, Some(place)),
        ];
        for (kind, items, selected) in options {
            sync_searchable_select(
                self.vegetation_editor.select(kind),
                Some(items),
                selected,
                window,
                cx,
            );
        }
    }

    fn vegetation_target_names(&self, kind: VegetationTargetKind) -> Vec<String> {
        match kind {
            VegetationTargetKind::Block => {
                self.project.blocks.iter().map(|block| block.name.clone()).collect()
            }
            VegetationTargetKind::Structure => self
                .project
                .static_structures
                .iter()
                .map(|structure| structure.name.clone())
                .chain(
                    self.project
                        .procedural_structures
                        .iter()
                        .map(|structure| structure.name.clone()),
                )
                .collect(),
        }
    }

    fn local_vegetation_name(&self, name: &str) -> String {
        strip_mod_prefix(name, &self.project.manifest.id).to_string()
    }

    fn handle_vegetation_input(
        &mut self,
        field: VegetationInput,
        text: &str,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_changed = matches!(event, InputEvent::Change);
        let is_confirmed = matches!(event, InputEvent::PressEnter { .. });
        match field {
            VegetationInput::Filter => cx.notify(),
            VegetationInput::Name if is_confirmed || matches!(event, InputEvent::Blur) => {
                self.rename_selected_vegetation(text, window, cx);
            }
            VegetationInput::Name if is_changed => {
                self.vegetation_editor.name_error = None;
                cx.notify();
            }
            VegetationInput::NewTag if is_confirmed => {
                let tag = text.trim().trim_start_matches(TAG_PREFIX).to_string();
                if !tag.is_empty() {
                    self.add_vegetation_text("tags", tag, cx);
                }
                self.sync_vegetation_controls(window, cx);
            }
            VegetationInput::RangeSide(index, side) if is_changed => {
                let limit = if text.trim().is_empty() {
                    None
                } else if let Ok(limit) = text.trim().replace(',', ".").parse::<f64>() {
                    Some(limit)
                } else {
                    return;
                };
                self.edit_selected_vegetation(cx, |species| {
                    let range_field = &VEGETATION_RANGE_FIELDS[index];
                    if species.range(range_field.key)[side] != limit {
                        species.set_range_side(range_field, side, limit);
                    }
                });
            }
            _ => {}
        }
    }

    fn rename_selected_vegetation(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.vegetation_editor.selected;
        let Some(species) = self.project.vegetation.get(index) else {
            return;
        };
        if species.name() == text.trim() {
            return;
        }
        let previous_path = species.relative_path().to_string();
        match rename_vegetation(&mut self.project, index, text) {
            Ok(name) => {
                let path = self.project.vegetation[index].relative_path().to_string();
                let saved_paths = &mut self.vegetation_editor.saved_paths;
                let saved_path = saved_paths.remove(&previous_path).unwrap_or(previous_path);
                if saved_path != path {
                    saved_paths.insert(path, saved_path);
                }
                self.mark_project_dirty();
                self.sync_vegetation_controls(window, cx);
                self.status_message = format!("Espécie renomeada para '{name}'");
            }
            Err(message) => {
                self.vegetation_editor.name_error = Some(message);
            }
        }
        cx.notify();
    }

    fn add_vegetation_text(&mut self, key: &'static str, text: String, cx: &mut Context<Self>) {
        self.edit_selected_vegetation(cx, |species| {
            let mut texts: Vec<String> =
                species.texts(key).into_iter().map(str::to_string).collect();
            if !texts.contains(&text) {
                texts.push(text);
                species.set_texts(key, &texts);
            }
        });
    }

    fn type_vegetation_number(
        &mut self,
        number: VegetationNumber,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [minimum, maximum] = number.limits();
        let value = value.clamp(minimum, maximum);
        let field = self.vegetation_editor.number_mut(number);
        field.value = value;
        let slider_value = value.clamp(field.min, field.max);
        field
            .slider
            .update(cx, |slider, cx| slider.set_value(slider_value, window, cx));
        self.edit_selected_vegetation(cx, |species| number.write(species, f64::from(value)));
    }

    fn rebuild_vegetation_slider(
        &mut self,
        number: VegetationNumber,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.vegetation_editor.number(number);
        let read = |input: &Entity<InputState>, fallback: f32| {
            parse_decimal(&input.read(cx).value()).unwrap_or(fallback)
        };
        let [minimum, maximum, step] = [
            read(&field.min_input, field.min),
            read(&field.max_input, field.max),
            read(&field.step_input, field.step),
        ];
        let field = self.vegetation_editor.number_mut(number);
        let slider = field.rebuild_slider(minimum, maximum, step, cx);
        field.sync_range_inputs(window, cx);
        let subscription = subscribe_slider(&slider, number, window, cx);
        self.vegetation_editor
            .slider_subscriptions
            .insert(number, subscription);
        cx.notify();
    }

    fn choose_vegetation_option(
        &mut self,
        select: VegetationSelect,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match select {
            VegetationSelect::Target => {
                let kind = self
                    .selected_vegetation()
                    .and_then(VegetationAsset::target)
                    .map_or(VegetationTargetKind::Block, |(kind, _)| kind);
                self.edit_selected_vegetation(cx, |species| species.set_target(kind, &value));
            }
            VegetationSelect::NewBiome => self.add_vegetation_text("biomes", value, cx),
            VegetationSelect::NewSoil => self.add_vegetation_text("soil", value, cx),
            VegetationSelect::NewRelation(index) => {
                let target = match value.strip_prefix(TAG_PREFIX) {
                    Some(tag) => VegetationRelationTarget::Tag(tag.to_string()),
                    None => VegetationRelationTarget::Species(value),
                };
                self.edit_vegetation_relations(RELATION_FIELDS[index], cx, |relations| {
                    if !relations.iter().any(|relation| relation.target == target) {
                        relations.push(VegetationRelation {
                            target,
                            radius: DEFAULT_RELATION_RADIUS,
                        });
                    }
                });
            }
            VegetationSelect::MapPlace => {
                self.vegetation_editor.map.move_to(match value.as_str() {
                    PLACE_SPECIES => VegetationMapPlace::SpeciesBiome,
                    PLACE_ORIGIN => VegetationMapPlace::WorldOrigin,
                    _ => VegetationMapPlace::Biome(value),
                });
            }
        }
        self.sync_vegetation_selects(window, cx);
        cx.notify();
    }
}

fn subscribe_slider(
    slider: &Entity<SliderState>,
    number: VegetationNumber,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> Subscription {
    cx.subscribe_in(slider, window, move |this, _, event: &SliderEvent, window, cx| {
        let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
        this.apply_vegetation_number(number, value.start(), window, cx);
    })
}

fn remove_unchanged_species(root: &Path, saved: &VegetationAsset) {
    let path = root.join(saved.relative_path());
    if std::fs::read_to_string(&path).is_ok_and(|content| content == saved.content()) {
        let _ = std::fs::remove_file(path);
    }
}

fn parse_decimal(text: &str) -> Result<f32, std::num::ParseFloatError> {
    text.trim().replace(',', ".").parse()
}
