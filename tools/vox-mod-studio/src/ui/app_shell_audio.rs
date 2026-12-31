use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::*;
use serde_json::{Map, Value, json};
use vox_vpack::audio::{
    AcousticMaterial, AudioCategory, AudioEventKind, AudioTargetDomain, is_ogg_vorbis,
};
use vox_vpack::bbmodel::MobAnimAudioMarker;

use crate::audio_fields::{
    AUDIO_NUMBERS, AudioNumberScope, AudioNumberSpec, audio_category_label, audio_event_label,
};
use crate::audio_model::{
    AudioAsset, AudioAssetKind, SoundSampleAsset, TRIGGER_BOXES_FIELD, add_trigger_box,
    assign_event, assign_material, assignable_events, audio_asset_names, block_tag_names,
    bound_event, default_layer, duplicate_audio_asset, ensure_sound_source, find_audio_asset,
    fluid_names, new_audio_document, qualified_name, remove_trigger_box, rename_audio_asset,
    rounded_number, sample_path, set_clip_markers, set_trigger_box_value, trigger_box_value,
    trigger_boxes, unique_audio_name,
};
use crate::audio_preview::{
    AudioPreviewPlayer, ClipCache, PreviewAcoustics, PreviewLayer, PreviewSource, PreviewSpace,
    PreviewWaveform, prepare_layers, preview_layers, preview_wall, render_waveform, single_layer,
};
use crate::disk_index::{DiskCategory, save_single_item};
use crate::item_folders::FolderCollection;
use crate::model::ModProject;
use crate::presets::next_unique_name;
use crate::ui::app_shell::{ActivePopover, SelectedStructureKind, StudioTab, VoxModStudioApp};
use crate::ui::controls::{NumericSliderConfig, NumericSliderField};
use crate::ui::mobs_tab::{parse_mob_rig_for_key, sorted_mob_keys};

const SAMPLE_CHOICE_PREFIX: &str = "asset:";
const PATCH_CHOICE_PREFIX: &str = "patch:";
const VALUE_TOLERANCE: f64 = 1e-5;
const LONGEST_SECONDS: f32 = 600.0;
const COMFORTABLE_SECONDS: f32 = 30.0;
const DISPLAY_TOLERANCE: f32 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AudioChoiceTarget {
    EventKind,
    EventTarget,
    Category,
    MaterialBlock,
    NewLayer,
    LayerSource(usize),
    ZoneBiome,
    ZoneStructure,
    ZoneSound(&'static str),
    BlockEvent(AudioEventKind),
    BlockMaterial,
    MobEvent(AudioEventKind),
    BiomeZone,
    StructureZone,
    TriggerZone,
    TriggerSound(&'static str),
    MarkerSound,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AudioChoice {
    Clear,
    Create,
    Use(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AudioContext {
    tab: StudioTab,
    asset: Option<usize>,
    layer: usize,
    mode: usize,
    structure: SelectedStructureKind,
    trigger_box: usize,
    mob: usize,
    clip: Option<usize>,
    marker: usize,
}

pub(crate) struct AudioEditorState {
    pub(crate) kind: AudioAssetKind,
    pub(crate) selected: usize,
    pub(crate) selected_layer: usize,
    pub(crate) selected_mode: usize,
    pub(crate) selected_trigger_box: usize,
    pub(crate) selected_marker: usize,
    pub(crate) name_error: Option<String>,
    pub(crate) filter_input: Entity<InputState>,
    pub(crate) name_input: Entity<InputState>,
    pub(crate) choice_input: Entity<InputState>,
    pub(crate) space_index: usize,
    pub(crate) is_behind_wall: bool,
    pub(crate) waveform: Arc<PreviewWaveform>,
    pub(crate) preview_error: Option<String>,
    pub(crate) timeline_bounds: Bounds<Pixels>,
    saved: Vec<AudioAsset>,
    saved_samples: Vec<SoundSampleAsset>,
    saved_paths: BTreeMap<String, String>,
    numbers: Vec<NumericSliderField>,
    slider_subscriptions: Vec<Subscription>,
    name_before_edit: String,
    synced_context: Option<AudioContext>,
    player: AudioPreviewPlayer,
    cache: ClipCache,
    variation: u32,
    preview_generation: u64,
    is_waveform_outdated: bool,
    is_waveform_running: bool,
    _subscriptions: Vec<Subscription>,
}

impl AudioEditorState {
    pub(crate) fn new(
        project: &ModProject,
        window: &mut Window,
        cx: &mut Context<VoxModStudioApp>,
    ) -> Self {
        let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar sons..."));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("pasta/nome"));
        let choice_input = cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar…"));
        let mut subscriptions = vec![cx.subscribe_in(
            &name_input,
            window,
            |this, input, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    this.rename_selected_audio(&text, cx);
                }
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.remember_audio_name(),
                _ => {}
            },
        )];
        for input in [&filter_input, &choice_input] {
            subscriptions.push(cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        let mut numbers = Vec::with_capacity(AUDIO_NUMBERS.len());
        let mut slider_subscriptions = Vec::with_capacity(AUDIO_NUMBERS.len());
        for (number, spec) in AUDIO_NUMBERS.iter().enumerate() {
            let field = NumericSliderField::new(
                spec.default,
                NumericSliderConfig {
                    min: spec.min,
                    max: comfortable_maximum(spec),
                    step: spec.step,
                    is_integer: spec.is_integer,
                },
                window,
                cx,
            );
            subscriptions.push(cx.subscribe_in(
                &field.input,
                window,
                move |this, input, event: &InputEvent, window, cx| {
                    let parsed = input
                        .read(cx)
                        .value()
                        .trim()
                        .replace(',', ".")
                        .parse::<f32>();
                    if matches!(event, InputEvent::Change)
                        && let Ok(value) = parsed
                    {
                        this.type_audio_number(number, value, window, cx);
                    }
                },
            ));
            for limit_input in [&field.min_input, &field.max_input, &field.step_input] {
                subscriptions.push(cx.subscribe_in(
                    limit_input,
                    window,
                    move |this, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            this.rebuild_audio_slider(number, window, cx);
                        }
                    },
                ));
            }
            slider_subscriptions.push(subscribe_slider(&field.slider, number, window, cx));
            numbers.push(field);
        }
        Self {
            kind: AudioAssetKind::Event,
            selected: first_of_kind(project, AudioAssetKind::Event),
            selected_layer: 0,
            selected_mode: 0,
            selected_trigger_box: 0,
            selected_marker: 0,
            name_error: None,
            filter_input,
            name_input,
            choice_input,
            space_index: 0,
            is_behind_wall: false,
            waveform: Arc::default(),
            preview_error: None,
            timeline_bounds: Bounds::default(),
            saved: project.sounds.clone(),
            saved_samples: project.sound_samples.clone(),
            saved_paths: BTreeMap::new(),
            numbers,
            slider_subscriptions,
            name_before_edit: String::new(),
            synced_context: None,
            player: AudioPreviewPlayer::default(),
            cache: ClipCache::default(),
            variation: 0,
            preview_generation: 0,
            is_waveform_outdated: true,
            is_waveform_running: false,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn reset(&mut self, project: &ModProject) {
        self.mark_saved(project);
        self.player.stop();
        self.cache = ClipCache::default();
        self.selected = first_of_kind(project, self.kind);
        self.selected_layer = 0;
        self.selected_mode = 0;
        self.selected_trigger_box = 0;
        self.selected_marker = 0;
        self.name_error = None;
        self.request_sync();
    }

    pub(crate) fn mark_saved(&mut self, project: &ModProject) {
        self.saved = project.sounds.clone();
        self.saved_samples = project.sound_samples.clone();
        self.saved_paths.clear();
    }

    pub(crate) fn is_dirty(&self, project: &ModProject) -> bool {
        project.sounds != self.saved || project.sound_samples != self.saved_samples
    }

    pub(crate) fn number(&self, number: usize) -> &NumericSliderField {
        &self.numbers[number]
    }

    pub(crate) fn number_mut(&mut self, number: usize) -> &mut NumericSliderField {
        &mut self.numbers[number]
    }

    pub(crate) fn request_sync(&mut self) {
        self.synced_context = None;
        self.is_waveform_outdated = true;
    }

    fn acoustics(&self, wall: AcousticMaterial) -> PreviewAcoustics {
        PreviewAcoustics {
            space: PreviewSpace::ALL[self.space_index.min(PreviewSpace::ALL.len() - 1)],
            wall: self.is_behind_wall.then_some(wall),
        }
    }

    fn saved_counterpart(&self, relative_path: &str) -> Option<usize> {
        let path = self
            .saved_paths
            .get(relative_path)
            .map_or(relative_path, String::as_str);
        self.saved
            .iter()
            .position(|asset| asset.relative_path() == path)
    }
}

impl VoxModStudioApp {
    pub(crate) fn selected_audio(&self) -> Option<&AudioAsset> {
        self.project
            .sounds
            .get(self.audio_editor.selected)
            .filter(|asset| asset.kind() == self.audio_editor.kind)
    }

    pub(crate) fn select_audio(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(asset) = self.project.sounds.get(index) else {
            return;
        };
        self.audio_editor.kind = asset.kind();
        self.audio_editor.selected = index;
        self.audio_editor.selected_layer = 0;
        self.audio_editor.selected_mode = 0;
        self.audio_editor.variation = 0;
        self.audio_editor.name_error = None;
        self.audio_editor.preview_error = None;
        self.item_rename_origin = None;
        self.audio_editor.request_sync();
        cx.notify();
    }

    pub(crate) fn select_audio_kind(&mut self, kind: AudioAssetKind, cx: &mut Context<Self>) {
        if self.audio_editor.kind == kind {
            return;
        }
        self.stop_audio_preview(cx);
        self.audio_editor.kind = kind;
        self.audio_editor.selected = first_of_kind(&self.project, kind);
        if self.selected_audio().is_some() {
            self.select_audio(self.audio_editor.selected, cx);
        }
        self.audio_editor.request_sync();
        cx.notify();
    }

    pub(crate) fn open_audio_asset(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.audio_editor
            .filter_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.stop_audio_preview(cx);
        self.active_tab = StudioTab::Audio;
        self.active_popover = None;
        self.select_audio(index, cx);
    }

    pub(crate) fn focus_audio_filter(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.audio_editor
            .filter_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
    }

    pub(crate) fn add_audio_asset(&mut self, cx: &mut Context<Self>) {
        let kind = self.audio_editor.kind;
        if matches!(kind, AudioAssetKind::Event | AudioAssetKind::Zone) {
            ensure_sound_source(&mut self.project);
        }
        let base = match kind {
            AudioAssetKind::Event => "novo_som",
            AudioAssetKind::Material => "novo_material",
            AudioAssetKind::Zone => "nova_zona",
            AudioAssetKind::Patch => "novo_som_gerado",
        };
        let document = new_audio_document(&self.project, kind);
        let index = self.push_audio_asset(kind, base, document);
        self.select_audio(index, cx);
    }

    pub(crate) fn edit_selected_audio(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut AudioAsset),
    ) {
        if self.selected_audio().is_none() {
            return;
        }
        let asset = &mut self.project.sounds[self.audio_editor.selected];
        let previous = asset.content().to_string();
        change(asset);
        if asset.content() != previous {
            self.audio_editor.is_waveform_outdated = true;
            self.mark_project_dirty();
        }
        cx.notify();
    }

    pub(crate) fn restructure_selected_audio(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut AudioAsset),
    ) {
        self.edit_selected_audio(cx, change);
        self.audio_editor.request_sync();
    }

    pub(crate) fn remove_audio_entry(&mut self, pointer: &str, cx: &mut Context<Self>) {
        self.edit_selected_audio(cx, |asset| asset.remove(pointer));
        self.audio_editor.selected_layer = 0;
        self.audio_editor.selected_mode = 0;
        self.audio_editor.request_sync();
    }

    pub(crate) fn apply_audio_number(
        &mut self,
        number: usize,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(spec) = AUDIO_NUMBERS.get(number) else {
            return;
        };
        let mut value = value.clamp(spec.min, spec.max);
        if spec.is_integer {
            value = value.round();
        }
        self.audio_editor
            .number_mut(number)
            .sync_value(value, window, cx);
        self.write_audio_number(spec, value, cx);
    }

    pub(crate) fn schedule_audio_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = &self.audio_editor;
        let context = AudioContext {
            tab: self.active_tab,
            asset: self.selected_audio().map(|_| editor.selected),
            layer: editor.selected_layer,
            mode: editor.selected_mode,
            structure: self.selected_structure,
            trigger_box: editor.selected_trigger_box,
            mob: self.selected_mob_index,
            clip: self.selected_mob_anim_index,
            marker: editor.selected_marker,
        };
        let uses_audio_controls = matches!(
            context.tab,
            StudioTab::Audio | StudioTab::Structures | StudioTab::Mobs
        );
        if uses_audio_controls && editor.synced_context.as_ref() != Some(&context) {
            self.audio_editor.synced_context = Some(context);
            cx.defer_in(window, |this, window, cx| {
                this.sync_audio_controls(window, cx)
            });
        }
        if self.active_tab == StudioTab::Audio {
            self.refresh_audio_waveform(cx);
        }
    }

    pub(crate) fn play_selected_audio(&mut self, cx: &mut Context<Self>) {
        self.play_audio_asset(self.audio_editor.selected, cx);
    }

    pub(crate) fn play_audio_asset(&mut self, index: usize, cx: &mut Context<Self>) {
        let layers = preview_layers(&self.project, index, self.audio_editor.variation);
        self.audio_editor.variation = self.audio_editor.variation.wrapping_add(1);
        let wall = preview_wall(&self.project, index);
        self.start_audio_preview(layers, wall, false, cx);
    }

    pub(crate) fn play_sound_sample(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(sample) = self.project.sound_samples.get(index) else {
            return;
        };
        let layers = vec![single_layer(PreviewSource::Sample(Arc::clone(
            &sample.data,
        )))];
        self.start_audio_preview(Ok(layers), AcousticMaterial::default(), false, cx);
    }

    pub(crate) fn stop_audio_preview(&mut self, cx: &mut Context<Self>) {
        self.audio_editor.preview_generation += 1;
        self.audio_editor.player.stop();
        cx.notify();
    }

    pub(crate) fn play_crossed_markers(
        &mut self,
        mob: &str,
        markers: &[MobAnimAudioMarker],
        [start, end]: [f32; 2],
        cx: &mut Context<Self>,
    ) {
        for marker in crossed_markers(markers, start, end) {
            let Some(index) = self.marker_sound(mob, &marker.event) else {
                continue;
            };
            let layers = preview_layers(&self.project, index, self.audio_editor.variation).map(
                |mut layers| {
                    for layer in &mut layers {
                        layer.gain *= marker.intensity;
                    }
                    layers
                },
            );
            self.audio_editor.variation = self.audio_editor.variation.wrapping_add(1);
            self.start_audio_preview(layers, AcousticMaterial::default(), true, cx);
        }
    }

    pub(crate) fn import_sound_samples(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let Some(handles) = rfd::AsyncFileDialog::new()
                .add_filter("Ogg Vorbis", &["ogg"])
                .pick_files()
                .await
            else {
                return;
            };
            let paths: Vec<_> = handles
                .iter()
                .map(|handle| handle.path().to_path_buf())
                .collect();
            let _ = this.update(cx, |this, cx| {
                let mut imported = 0;
                for path in &paths {
                    match import_sample(&mut this.project, path) {
                        Ok(()) => imported += 1,
                        Err(message) => {
                            this.audio_editor.preview_error = Some(message);
                        }
                    }
                }
                if imported > 0 {
                    this.mark_project_dirty();
                    this.audio_editor.request_sync();
                    this.status_message = format!("Amostras importadas: {imported}");
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn delete_sound_sample(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.project.sound_samples.len() {
            return;
        }
        let name = self.project.sound_samples[index].name().to_string();
        let users = sample_users(&self.project, &name);
        if !users.is_empty() {
            self.audio_editor.preview_error = Some(format!(
                "A amostra '{name}' é usada em {}. Troque a camada antes de excluir",
                users.join(", ")
            ));
            cx.notify();
            return;
        }
        self.project.sound_samples.remove(index);
        self.audio_editor.preview_error = None;
        self.status_message = format!("Amostra '{name}' excluída");
        self.mark_project_dirty();
        cx.notify();
    }

    pub(crate) fn open_audio_choice(
        &mut self,
        target: AudioChoiceTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list_context_menu = None;
        self.audio_editor.choice_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        self.active_popover = Some(ActivePopover::AudioChoice {
            target,
            pos: window.mouse_position(),
        });
        cx.notify();
    }

    pub(crate) fn audio_choices(&self, target: AudioChoiceTarget) -> Vec<(AudioChoice, String)> {
        let named = |names: Vec<String>| -> Vec<(AudioChoice, String)> {
            names
                .into_iter()
                .map(|name| (AudioChoice::Use(name.clone()), name))
                .collect()
        };
        let optional = |clear_label: &str, names: Vec<String>| {
            let mut choices = vec![(AudioChoice::Clear, clear_label.to_string())];
            choices.extend(named(names));
            choices
        };
        let creatable = |clear_label: &str, create_label: &str, names: Vec<String>| {
            let mut choices = optional(clear_label, names);
            choices.insert(1, (AudioChoice::Create, create_label.to_string()));
            choices
        };
        let sounds = || audio_asset_names(&self.project, AudioAssetKind::Event);
        let zones = || audio_asset_names(&self.project, AudioAssetKind::Zone);
        let blocks = || {
            let mut names = block_tag_names(&self.project);
            names.extend(self.project.blocks.iter().map(|block| block.name.clone()));
            names
        };
        match target {
            AudioChoiceTarget::EventKind => AudioEventKind::ALL
                .into_iter()
                .map(|kind| {
                    (
                        AudioChoice::Use(kind.name().to_string()),
                        format!("{} · {}", audio_event_label(kind), kind.name()),
                    )
                })
                .collect(),
            AudioChoiceTarget::Category => AudioCategory::ALL
                .into_iter()
                .map(|category| {
                    (
                        AudioChoice::Use(category.name().to_string()),
                        audio_category_label(category).to_string(),
                    )
                })
                .collect(),
            AudioChoiceTarget::EventTarget => match self.selected_event_domain() {
                AudioTargetDomain::Block => named(blocks()),
                AudioTargetDomain::Mob => named(sorted_mob_keys(&self.project)),
                AudioTargetDomain::Fluid => named(fluid_names(&self.project)),
                AudioTargetDomain::None => Vec::new(),
            },
            AudioChoiceTarget::MaterialBlock => named(blocks()),
            AudioChoiceTarget::NewLayer | AudioChoiceTarget::LayerSource(_) => {
                let samples = self.project.sound_samples.iter().map(|sample| {
                    let name = sample.name();
                    (
                        AudioChoice::Use(format!("{SAMPLE_CHOICE_PREFIX}{name}")),
                        format!("Amostra · {name}"),
                    )
                });
                let patches = audio_asset_names(&self.project, AudioAssetKind::Patch)
                    .into_iter()
                    .map(|name| {
                        (
                            AudioChoice::Use(format!("{PATCH_CHOICE_PREFIX}{name}")),
                            format!("Gerado · {name}"),
                        )
                    });
                samples.chain(patches).collect()
            }
            AudioChoiceTarget::ZoneBiome => named(
                self.project
                    .biomes
                    .iter()
                    .map(|biome| biome.name.clone())
                    .collect(),
            ),
            AudioChoiceTarget::ZoneStructure => named(self.project.all_structure_names()),
            AudioChoiceTarget::ZoneSound(_) | AudioChoiceTarget::TriggerSound(_) => {
                optional("Nenhum som", sounds())
            }
            AudioChoiceTarget::TriggerZone => optional("Nenhuma zona", zones()),
            AudioChoiceTarget::MarkerSound => named(sounds()),
            AudioChoiceTarget::BlockEvent(kind) | AudioChoiceTarget::MobEvent(kind) => creatable(
                "Herdar (tag ou padrão)",
                "Criar um som só para este item",
                assignable_events(&self.project, kind),
            ),
            AudioChoiceTarget::BlockMaterial => creatable(
                "Herdar (tag ou padrão)",
                "Criar um material só para este bloco",
                audio_asset_names(&self.project, AudioAssetKind::Material),
            ),
            AudioChoiceTarget::BiomeZone | AudioChoiceTarget::StructureZone => {
                let mut choices = vec![(AudioChoice::Create, "Criar uma zona nova".to_string())];
                choices.extend(named(zones()));
                choices
            }
        }
    }

    pub(crate) fn choose_audio_option(
        &mut self,
        target: AudioChoiceTarget,
        choice: AudioChoice,
        cx: &mut Context<Self>,
    ) {
        self.active_popover = None;
        let name = match &choice {
            AudioChoice::Use(name) => Some(name.as_str()),
            AudioChoice::Clear | AudioChoice::Create => None,
        };
        match target {
            AudioChoiceTarget::EventKind => {
                let previous_domain = self.selected_event_domain();
                if let Some(name) = name {
                    self.edit_selected_audio(cx, |asset| asset.set("/event", json!(name)));
                }
                if self.selected_event_domain() != previous_domain {
                    self.edit_selected_audio(cx, |asset| asset.set("/targets", json!([])));
                }
            }
            AudioChoiceTarget::Category => {
                if let Some(name) = name {
                    self.edit_selected_audio(cx, |asset| asset.set("/category", json!(name)));
                }
            }
            AudioChoiceTarget::EventTarget => self.add_audio_text("/targets", name, cx),
            AudioChoiceTarget::MaterialBlock => self.add_audio_text("/blocks", name, cx),
            AudioChoiceTarget::ZoneBiome => self.add_audio_text("/match/biomes", name, cx),
            AudioChoiceTarget::ZoneStructure => self.add_audio_text("/match/structures", name, cx),
            AudioChoiceTarget::NewLayer => {
                if let Some(source) = name.and_then(layer_fields) {
                    self.edit_selected_audio(cx, |asset| asset.push("/layers", source));
                    let count = self
                        .selected_audio()
                        .map_or(0, |asset| asset.item_count("/layers"));
                    self.audio_editor.selected_layer = count.saturating_sub(1);
                }
            }
            AudioChoiceTarget::LayerSource(layer) => {
                if let Some(source) = name.and_then(layer_fields) {
                    self.edit_selected_audio(cx, |asset| {
                        asset.remove(&format!("/layers/{layer}/asset"));
                        asset.remove(&format!("/layers/{layer}/patch"));
                        for (key, value) in source.as_object().into_iter().flatten() {
                            asset.set(&format!("/layers/{layer}/{key}"), value.clone());
                        }
                    });
                }
            }
            AudioChoiceTarget::ZoneSound(pointer) => {
                self.edit_selected_audio(cx, |asset| match name {
                    Some(name) => asset.set(pointer, json!(name)),
                    None => asset.remove(pointer),
                });
            }
            AudioChoiceTarget::BlockEvent(kind) => {
                if let Some(block) = self.selected_block_name() {
                    self.bind_audio_event(kind, "blocos", &block, &choice);
                }
            }
            AudioChoiceTarget::MobEvent(kind) => {
                if let Some(mob) = self.selected_mob_name() {
                    self.bind_audio_event(kind, "mobs", &mob, &choice);
                }
            }
            AudioChoiceTarget::BlockMaterial => {
                if let Some(block) = self.selected_block_name() {
                    self.bind_block_material(&block, &choice);
                }
            }
            AudioChoiceTarget::BiomeZone => {
                let biome = self
                    .project
                    .biomes
                    .get(self.selected_biome_index)
                    .map(|biome| biome.name.clone());
                if let Some(biome) = biome {
                    self.bind_zone("biomas", "biomes", &biome, name);
                }
            }
            AudioChoiceTarget::StructureZone => {
                if let Some(structure) = self.selected_structure_name() {
                    self.bind_zone("estruturas", "structures", &structure, name);
                }
            }
            AudioChoiceTarget::TriggerZone => {
                self.edit_trigger_box("/zone", name.map(|name| json!(name)));
            }
            AudioChoiceTarget::TriggerSound(pointer) => {
                self.edit_trigger_box(pointer, name.map(|name| json!(name)));
            }
            AudioChoiceTarget::MarkerSound => {
                if let Some(name) = name {
                    let event = qualified_name(&self.project, name);
                    self.edit_selected_marker(|marker| marker.event = event);
                }
            }
        }
        self.audio_editor.request_sync();
        cx.notify();
    }

    pub(crate) fn selected_structure_fields(&self) -> Option<&Map<String, Value>> {
        match self.selected_structure {
            SelectedStructureKind::Static(index) => self
                .project
                .static_structures
                .get(index)
                .map(|structure| &structure.other_fields),
            SelectedStructureKind::Procedural(index) => self
                .project
                .procedural_structures
                .get(index)
                .map(|structure| &structure.other_fields),
            SelectedStructureKind::Wfc(index) => self
                .project
                .wfc_structures
                .get(index)
                .map(|area| &area.other_fields),
        }
    }

    pub(crate) fn selected_structure_name(&self) -> Option<String> {
        match self.selected_structure {
            SelectedStructureKind::Static(index) => self
                .project
                .static_structures
                .get(index)
                .map(|structure| structure.name.clone()),
            SelectedStructureKind::Procedural(index) => self
                .project
                .procedural_structures
                .get(index)
                .map(|structure| structure.name.clone()),
            SelectedStructureKind::Wfc(index) => self
                .project
                .wfc_structures
                .get(index)
                .map(|area| area.name.clone()),
        }
    }

    pub(crate) fn trigger_box_outlines(&self) -> Vec<([i32; 3], [i32; 3], bool)> {
        self.selected_structure_fields()
            .filter(|fields| fields.contains_key(TRIGGER_BOXES_FIELD))
            .map(trigger_boxes)
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(index, trigger_box)| {
                let is_selected = index == self.audio_editor.selected_trigger_box;
                (trigger_box.min, trigger_box.max, is_selected)
            })
            .collect()
    }

    pub(crate) fn select_trigger_box(&mut self, index: usize, cx: &mut Context<Self>) {
        self.audio_editor.selected_trigger_box = index;
        self.structure_preview_dirty = true;
        cx.notify();
    }

    pub(crate) fn add_trigger_box_to_structure(&mut self, cx: &mut Context<Self>) {
        let size = self.selected_structure_size();
        let added = self
            .selected_structure_fields_mut()
            .and_then(|fields| add_trigger_box(fields, size));
        match added {
            Some(index) => {
                self.mark_project_dirty();
                self.audio_editor.request_sync();
                self.select_trigger_box(index, cx);
            }
            None => {
                self.status_message =
                    "Limite de caixas de som desta estrutura atingido".to_string();
                cx.notify();
            }
        }
    }

    pub(crate) fn remove_trigger_box_from_structure(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(fields) = self.selected_structure_fields_mut() {
            remove_trigger_box(fields, index);
            self.mark_project_dirty();
            self.audio_editor.request_sync();
            self.select_trigger_box(index.saturating_sub(1), cx);
        }
    }

    pub(crate) fn selected_clip_markers(&self) -> Vec<MobAnimAudioMarker> {
        let Some(clip) = self.selected_mob_anim_index else {
            return Vec::new();
        };
        self.selected_mob_name()
            .and_then(|mob| parse_mob_rig_for_key(&self.project, &mob).0)
            .and_then(|mut rig| {
                (clip < rig.animations.len()).then(|| rig.animations.swap_remove(clip))
            })
            .map(|clip| clip.audio_markers)
            .unwrap_or_default()
    }

    pub(crate) fn select_marker(&mut self, index: usize, cx: &mut Context<Self>) {
        self.audio_editor.selected_marker = index;
        cx.notify();
    }

    pub(crate) fn seek_mob_animation(
        &mut self,
        position: Point<Pixels>,
        duration: f32,
        cx: &mut Context<Self>,
    ) {
        let bounds = self.audio_editor.timeline_bounds;
        let width = f32::from(bounds.size.width).max(1.0);
        let fraction = (f32::from(position.x - bounds.origin.x) / width).clamp(0.0, 1.0);
        self.mob_anim_time = fraction * duration;
        self.mob_preview_dirty = true;
        cx.notify();
    }

    pub(crate) fn add_marker(&mut self, cx: &mut Context<Self>) {
        let names = audio_asset_names(&self.project, AudioAssetKind::Event);
        let Some(name) = names.first() else {
            self.status_message = "Crie um som na aba Áudio antes de marcar a animação".to_string();
            cx.notify();
            return;
        };
        let previous_event = self
            .selected_clip_markers()
            .get(self.audio_editor.selected_marker)
            .map(|marker| marker.event.clone());
        let marker = MobAnimAudioMarker {
            time_seconds: (self.mob_anim_time * 100.0).round() / 100.0,
            event: previous_event.unwrap_or_else(|| qualified_name(&self.project, name)),
            intensity: 1.0,
        };
        let mut markers = self.selected_clip_markers();
        markers.push(marker.clone());
        self.write_markers(markers, Some(&marker));
        self.audio_editor.request_sync();
        cx.notify();
    }

    pub(crate) fn remove_marker(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut markers = self.selected_clip_markers();
        if index < markers.len() {
            markers.remove(index);
            self.write_markers(markers, None);
            self.audio_editor.selected_marker = 0;
            self.audio_editor.request_sync();
        }
        cx.notify();
    }

    pub(crate) fn marker_sound(&self, mob: &str, event: &str) -> Option<usize> {
        find_audio_asset(&self.project, AudioAssetKind::Event, event).or_else(|| {
            let kind =
                AudioEventKind::from_name(event).unwrap_or(AudioEventKind::MobAnimationMarker);
            bound_event(&self.project, kind, mob, &[]).map(|binding| binding.asset_index)
        })
    }

    pub(crate) fn save_audio_item(
        &mut self,
        index: usize,
        root: Option<&Path>,
    ) -> Option<Result<String, String>> {
        let asset = self.project.sounds.get(index)?.clone();
        if let Some(root) = root
            && let Err(error) = save_single_item(
                &mut self.project,
                root,
                DiskCategory::Sound,
                asset.item_name(),
            )
        {
            return Some(Err(error.to_string()));
        }
        let editor = &mut self.audio_editor;
        match editor.saved_counterpart(asset.relative_path()) {
            Some(position) => editor.saved[position] = asset.clone(),
            None => editor.saved.push(asset.clone()),
        }
        editor.saved_paths.remove(asset.relative_path());
        Some(Ok(format!(
            "{} '{}' salvo",
            asset.kind().singular(),
            asset.name()
        )))
    }

    pub(crate) fn revert_audio_item(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(asset) = self.project.sounds.get(index) else {
            return;
        };
        let (path, item_name) = (
            asset.relative_path().to_string(),
            asset.item_name().to_string(),
        );
        let saved = self
            .audio_editor
            .saved_counterpart(&path)
            .map(|position| self.audio_editor.saved[position].clone());
        self.audio_editor.saved_paths.remove(&path);
        match saved {
            Some(saved) => {
                let saved_name = saved.item_name().to_string();
                self.project.sounds[index] = saved;
                if saved_name != item_name {
                    self.follow_item_rename(
                        FolderCollection::Sounds,
                        index,
                        &item_name,
                        &saved_name,
                    );
                }
                self.status_message = format!("Alterações de '{item_name}' desfeitas");
            }
            None => {
                self.project.sounds.remove(index);
                self.status_message = format!("Item não salvo '{item_name}' removido");
            }
        }
        self.repair_audio_selection();
        cx.notify();
    }

    pub(crate) fn discard_audio_edits(&mut self, cx: &mut Context<Self>) {
        self.stop_audio_preview(cx);
        self.project.sounds = self.audio_editor.saved.clone();
        self.project.sound_samples = self.audio_editor.saved_samples.clone();
        self.audio_editor.saved_paths.clear();
        self.repair_audio_selection();
        self.revalidate();
        self.status_message = "Edições de áudio descartadas".to_string();
        cx.notify();
    }

    pub(crate) fn duplicate_audio_item(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(copy) = duplicate_audio_asset(&mut self.project, index) {
            self.mark_project_dirty();
            self.select_audio(copy, cx);
        }
    }

    pub(crate) fn delete_audio_item(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.project.sounds.len() {
            return;
        }
        let removed = self.project.sounds.remove(index);
        self.audio_editor
            .saved_paths
            .remove(removed.relative_path());
        if index < self.audio_editor.selected {
            self.audio_editor.selected -= 1;
        }
        self.stop_audio_preview(cx);
        self.repair_audio_selection();
        self.mark_project_dirty();
        cx.notify();
    }

    fn push_audio_asset(&mut self, kind: AudioAssetKind, base: &str, document: Value) -> usize {
        let name = unique_audio_name(&self.project, kind, base);
        self.project
            .sounds
            .push(AudioAsset::from_document(kind, &name, document));
        self.mark_project_dirty();
        self.project.sounds.len() - 1
    }

    fn repair_audio_selection(&mut self) {
        if self.selected_audio().is_none() {
            self.audio_editor.selected = first_of_kind(&self.project, self.audio_editor.kind);
        }
        self.audio_editor.selected_layer = 0;
        self.audio_editor.selected_mode = 0;
        self.audio_editor.request_sync();
    }

    fn selected_block_name(&self) -> Option<String> {
        self.project
            .blocks
            .get(self.selected_block_index)
            .map(|block| block.name.clone())
    }

    fn selected_event_domain(&self) -> AudioTargetDomain {
        self.selected_audio()
            .and_then(|asset| asset.text("/event"))
            .and_then(AudioEventKind::from_name)
            .map_or(AudioTargetDomain::None, AudioEventKind::target_domain)
    }

    fn add_audio_text(&mut self, pointer: &str, text: Option<&str>, cx: &mut Context<Self>) {
        if let Some(text) = text {
            self.edit_selected_audio(cx, |asset| asset.add_text(pointer, text));
        }
    }

    fn bind_audio_event(
        &mut self,
        kind: AudioEventKind,
        folder: &str,
        target: &str,
        choice: &AudioChoice,
    ) {
        let outcome = match choice {
            AudioChoice::Clear => assign_event(&mut self.project, kind, target, None),
            AudioChoice::Use(name) => assign_event(&mut self.project, kind, target, Some(name)),
            AudioChoice::Create => {
                ensure_sound_source(&mut self.project);
                let suffix = kind.name().rsplit('.').next().unwrap_or_default();
                let short_target = target.rsplit(':').next().unwrap_or(target);
                let mut document = new_audio_document(&self.project, AudioAssetKind::Event);
                document["event"] = json!(kind.name());
                document["targets"] = json!([target]);
                if kind.target_domain() == AudioTargetDomain::Mob {
                    document["category"] = json!("mobs");
                }
                let base = format!("{folder}/{short_target}_{suffix}");
                let index = self.push_audio_asset(AudioAssetKind::Event, &base, document);
                let name = self.project.sounds[index].name().to_string();
                assign_event(&mut self.project, kind, target, Some(&name))
            }
        };
        self.finish_binding(outcome);
    }

    fn bind_block_material(&mut self, block: &str, choice: &AudioChoice) {
        let outcome = match choice {
            AudioChoice::Clear => assign_material(&mut self.project, block, None),
            AudioChoice::Use(name) => assign_material(&mut self.project, block, Some(name)),
            AudioChoice::Create => assign_material(&mut self.project, block, None).map(|()| {
                let mut document = new_audio_document(&self.project, AudioAssetKind::Material);
                document["blocks"] = json!([block]);
                let short_block = block.rsplit(':').next().unwrap_or(block);
                self.push_audio_asset(AudioAssetKind::Material, short_block, document);
            }),
        };
        self.finish_binding(outcome);
    }

    fn bind_zone(&mut self, folder: &str, key: &str, target: &str, zone: Option<&str>) {
        let existing =
            zone.and_then(|name| find_audio_asset(&self.project, AudioAssetKind::Zone, name));
        if let Some(index) = existing {
            self.project.sounds[index].add_text(&format!("/match/{key}"), target);
        } else {
            ensure_sound_source(&mut self.project);
            let document = json!({
                "match": { key: [target] },
                "priority": 5,
                "fade_seconds": 3,
                "fade_blocks": 2,
                "layers": [default_layer(&self.project)]
            });
            let short_target = target.rsplit(':').next().unwrap_or(target);
            self.push_audio_asset(
                AudioAssetKind::Zone,
                &format!("{folder}/{short_target}"),
                document,
            );
        }
        self.finish_binding(Ok(()));
    }

    fn finish_binding(&mut self, outcome: Result<(), String>) {
        match outcome {
            Ok(()) => {
                self.status_message = "Som atualizado. Ajuste os detalhes na aba Áudio".to_string();
                self.mark_project_dirty();
            }
            Err(message) => self.status_message = message,
        }
    }

    fn selected_structure_fields_mut(&mut self) -> Option<&mut Map<String, Value>> {
        match self.selected_structure {
            SelectedStructureKind::Static(index) => self
                .project
                .static_structures
                .get_mut(index)
                .map(|structure| &mut structure.other_fields),
            SelectedStructureKind::Procedural(index) => self
                .project
                .procedural_structures
                .get_mut(index)
                .map(|structure| &mut structure.other_fields),
            SelectedStructureKind::Wfc(index) => self
                .project
                .wfc_structures
                .get_mut(index)
                .map(|area| &mut area.other_fields),
        }
    }

    fn selected_structure_size(&self) -> [u32; 3] {
        let size = match self.selected_structure {
            SelectedStructureKind::Static(index) => self
                .project
                .static_structures
                .get(index)
                .map(|structure| structure.size),
            SelectedStructureKind::Procedural(index) => self
                .project
                .procedural_structures
                .get(index)
                .map(|structure| structure.max_extents),
            SelectedStructureKind::Wfc(index) => self
                .project
                .wfc_structures
                .get(index)
                .map(|area| area.rules.extents()),
        };
        size.unwrap_or([1; 3])
    }

    fn edit_trigger_box(&mut self, pointer: &str, value: Option<Value>) {
        let index = self.audio_editor.selected_trigger_box;
        if let Some(fields) = self.selected_structure_fields_mut() {
            set_trigger_box_value(fields, index, pointer, value);
            self.structure_preview_dirty = true;
            self.mark_project_dirty();
        }
    }

    fn edit_selected_marker(&mut self, change: impl FnOnce(&mut MobAnimAudioMarker)) {
        let mut markers = self.selected_clip_markers();
        if let Some(marker) = markers.get_mut(self.audio_editor.selected_marker) {
            change(marker);
            let edited = marker.clone();
            self.write_markers(markers, Some(&edited));
        }
    }

    fn write_markers(
        &mut self,
        markers: Vec<MobAnimAudioMarker>,
        selected: Option<&MobAnimAudioMarker>,
    ) {
        let (Some(mob), Some(clip)) = (self.selected_mob_name(), self.selected_mob_anim_index)
        else {
            return;
        };
        let (_, _, rig) = parse_mob_rig_for_key(&self.project, &mob);
        if !set_clip_markers(&mut self.project, &rig, clip, &markers) {
            self.status_message = "Este mob não tem um rig editável neste mod".to_string();
            return;
        }
        if let Some(selected) = selected {
            let position = self.selected_clip_markers().iter().position(|marker| {
                marker.event == selected.event
                    && (marker.time_seconds - selected.time_seconds).abs() < 1e-3
            });
            self.audio_editor.selected_marker = position.unwrap_or(0);
        }
        self.mark_project_dirty();
    }

    fn remember_audio_name(&mut self) {
        self.audio_editor.name_before_edit = self
            .selected_audio()
            .map(|asset| asset.name().to_string())
            .unwrap_or_default();
    }

    fn rename_selected_audio(&mut self, text: &str, cx: &mut Context<Self>) {
        let index = self.audio_editor.selected;
        let Some(asset) = self.selected_audio() else {
            return;
        };
        if asset.name() == text.trim() {
            self.audio_editor.name_error = None;
            cx.notify();
            return;
        }
        match self.move_audio_asset(index, text) {
            Ok(()) => self.audio_editor.name_error = None,
            Err(message) => {
                let original_name = self.audio_editor.name_before_edit.clone();
                let is_half_typed = self.project.sounds[index].name() != original_name;
                if is_half_typed && !original_name.is_empty() {
                    let _ = self.move_audio_asset(index, &original_name);
                }
                self.audio_editor.name_error = Some(message);
            }
        }
        cx.notify();
    }

    fn move_audio_asset(&mut self, index: usize, text: &str) -> Result<(), String> {
        let asset = &self.project.sounds[index];
        let previous_path = asset.relative_path().to_string();
        let previous_item = asset.item_name().to_string();
        let item = rename_audio_asset(&mut self.project, index, text)?;
        let path = self.project.sounds[index].relative_path().to_string();
        let saved_paths = &mut self.audio_editor.saved_paths;
        let saved_path = saved_paths.remove(&previous_path).unwrap_or(previous_path);
        if saved_path != path {
            saved_paths.insert(path, saved_path);
        }
        self.follow_item_rename(FolderCollection::Sounds, index, &previous_item, &item);
        self.mark_project_dirty();
        Ok(())
    }

    fn sync_audio_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_audio_tab = self.active_tab == StudioTab::Audio;
        if is_audio_tab {
            let name = self
                .selected_audio()
                .map(|asset| asset.name().to_string())
                .unwrap_or_default();
            self.audio_editor
                .name_input
                .update(cx, |input, cx| input.set_value(name, window, cx));
            self.remember_audio_name();
        }
        let markers = if self.active_tab == StudioTab::Mobs {
            self.selected_clip_markers()
        } else {
            Vec::new()
        };
        for (number, spec) in AUDIO_NUMBERS.iter().enumerate() {
            let is_visible = match spec.scope {
                AudioNumberScope::TriggerBox => self.active_tab == StudioTab::Structures,
                AudioNumberScope::Marker => self.active_tab == StudioTab::Mobs,
                _ => is_audio_tab,
            };
            if is_visible {
                let value = self
                    .read_audio_number(spec, &markers)
                    .map_or(spec.default, |value| value as f32);
                self.fit_audio_slider(number, spec, value, window, cx);
                self.audio_editor
                    .number_mut(number)
                    .sync_value(value, window, cx);
            }
        }
        cx.notify();
    }

    fn fit_audio_slider(
        &mut self,
        number: usize,
        spec: &AudioNumberSpec,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let content_range = match (spec.scope, spec.pointer.rsplit_once('/')) {
            (AudioNumberScope::TriggerBox, Some(("/min" | "/max", axis))) => {
                let size = self.selected_structure_size();
                axis.parse::<usize>()
                    .ok()
                    .and_then(|axis| size.get(axis))
                    .map(|&length| [0.0, length.saturating_sub(1).max(1) as f32])
            }
            (AudioNumberScope::Marker, _) if spec.pointer == "/time" => self
                .selected_clip_duration()
                .map(|duration| [0.0, duration.max(spec.step)]),
            _ => None,
        };
        let field = self.audio_editor.number(number);
        let [minimum, maximum] = content_range.unwrap_or([field.min, field.max]);
        let range = [minimum.min(value), maximum.max(value)];
        if range == [field.min, field.max] {
            return;
        }
        let step = field.step;
        let field = self.audio_editor.number_mut(number);
        let slider = field.rebuild_slider(range[0], range[1], step, cx);
        self.audio_editor.slider_subscriptions[number] =
            subscribe_slider(&slider, number, window, cx);
    }

    fn selected_clip_duration(&self) -> Option<f32> {
        let clip = self.selected_mob_anim_index?;
        let rig = parse_mob_rig_for_key(&self.project, &self.selected_mob_name()?).0?;
        rig.animations.get(clip).map(|clip| clip.duration)
    }

    fn audio_number_pointer(&self, spec: &AudioNumberSpec) -> String {
        let layer = self.audio_editor.selected_layer;
        let base = match spec.scope {
            AudioNumberScope::EventLayer | AudioNumberScope::ZoneLayer => {
                format!("/layers/{layer}")
            }
            AudioNumberScope::ZoneLayerInterval => format!("/layers/{layer}/interval_seconds"),
            AudioNumberScope::ZoneLayerTime => format!("/layers/{layer}/time_of_day"),
            AudioNumberScope::ZoneTime => "/match/time_of_day".to_string(),
            AudioNumberScope::ModalMode => format!("/modes/{}", self.audio_editor.selected_mode),
            _ => String::new(),
        };
        format!("{base}{}", spec.pointer)
    }

    fn read_audio_number(
        &self,
        spec: &AudioNumberSpec,
        markers: &[MobAnimAudioMarker],
    ) -> Option<f64> {
        match spec.scope {
            AudioNumberScope::TriggerBox => trigger_box_value(
                self.selected_structure_fields()?,
                self.audio_editor.selected_trigger_box,
                spec.pointer,
            )?
            .as_f64(),
            AudioNumberScope::Marker => {
                let marker = markers.get(self.audio_editor.selected_marker)?;
                Some(f64::from(if spec.pointer == "/time" {
                    marker.time_seconds
                } else {
                    marker.intensity
                }))
            }
            _ => self
                .selected_audio()?
                .number(&self.audio_number_pointer(spec)),
        }
    }

    fn write_audio_number(&mut self, spec: &AudioNumberSpec, value: f32, cx: &mut Context<Self>) {
        let markers = if spec.scope == AudioNumberScope::Marker {
            self.selected_clip_markers()
        } else {
            Vec::new()
        };
        let current = self
            .read_audio_number(spec, &markers)
            .unwrap_or(f64::from(spec.default));
        if (current - f64::from(value)).abs() < VALUE_TOLERANCE {
            return;
        }
        let number = rounded_number(f64::from(value), spec.is_integer);
        match spec.scope {
            AudioNumberScope::TriggerBox => self.edit_trigger_box(spec.pointer, Some(number)),
            AudioNumberScope::Marker => self.edit_selected_marker(|marker| {
                if spec.pointer == "/time" {
                    marker.time_seconds = value;
                } else {
                    marker.intensity = value;
                }
            }),
            _ => {
                let pointer = self.audio_number_pointer(spec);
                self.edit_selected_audio(cx, |asset| asset.set(&pointer, number));
            }
        }
        cx.notify();
    }

    fn type_audio_number(
        &mut self,
        number: usize,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(spec) = AUDIO_NUMBERS.get(number) else {
            return;
        };
        let field = self.audio_editor.number_mut(number);
        let shown_value = displayed_value(field.value, spec.is_integer);
        if (shown_value - value).abs() < DISPLAY_TOLERANCE {
            return;
        }
        let value = value.clamp(spec.min, spec.max);
        field.value = value;
        let slider_value = value.clamp(field.min, field.max);
        field
            .slider
            .update(cx, |slider, cx| slider.set_value(slider_value, window, cx));
        self.write_audio_number(spec, value, cx);
    }

    fn rebuild_audio_slider(&mut self, number: usize, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.audio_editor.number(number);
        let read = |input: &Entity<InputState>, fallback: f32| {
            input
                .read(cx)
                .value()
                .trim()
                .replace(',', ".")
                .parse()
                .unwrap_or(fallback)
        };
        let [minimum, maximum, step] = [
            read(&field.min_input, field.min),
            read(&field.max_input, field.max),
            read(&field.step_input, field.step),
        ];
        let field = self.audio_editor.number_mut(number);
        let slider = field.rebuild_slider(minimum, maximum, step, cx);
        field.sync_range_inputs(window, cx);
        self.audio_editor.slider_subscriptions[number] =
            subscribe_slider(&slider, number, window, cx);
        cx.notify();
    }

    fn start_audio_preview(
        &mut self,
        layers: Result<Vec<PreviewLayer>, String>,
        wall: AcousticMaterial,
        is_overlay: bool,
        cx: &mut Context<Self>,
    ) {
        let layers = match layers {
            Ok(layers) => layers,
            Err(message) => {
                self.audio_editor.preview_error = Some(message);
                cx.notify();
                return;
            }
        };
        if !is_overlay {
            self.audio_editor.preview_generation += 1;
        }
        self.audio_editor.preview_error = None;
        let generation = self.audio_editor.preview_generation;
        let acoustics = self.audio_editor.acoustics(wall);
        let cache = self.audio_editor.cache.clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let prepared = background
                .spawn(async move { prepare_layers(layers, &cache) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let editor = &mut this.audio_editor;
                if editor.preview_generation != generation {
                    return;
                }
                let outcome = prepared.and_then(|layers| {
                    if is_overlay {
                        editor.player.layer(&layers, &acoustics)
                    } else {
                        editor.player.play(&layers, &acoustics)
                    }
                });
                if let Err(message) = outcome {
                    this.status_message = message.clone();
                    this.audio_editor.preview_error = Some(message);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_audio_waveform(&mut self, cx: &mut Context<Self>) {
        if self.audio_editor.is_waveform_running || !self.audio_editor.is_waveform_outdated {
            return;
        }
        self.audio_editor.is_waveform_outdated = false;
        let index = self.audio_editor.selected;
        let layers = self
            .selected_audio()
            .and_then(|_| preview_layers(&self.project, index, 0).ok())
            .unwrap_or_default();
        let acoustics = self
            .audio_editor
            .acoustics(preview_wall(&self.project, index));
        self.audio_editor.is_waveform_running = true;
        let cache = self.audio_editor.cache.clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let waveform = background
                .spawn(async move {
                    prepare_layers(layers, &cache)
                        .map(|layers| render_waveform(&layers, &acoustics))
                        .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.audio_editor.is_waveform_running = false;
                this.audio_editor.waveform = Arc::new(waveform);
                cx.notify();
            });
        })
        .detach();
    }
}

fn comfortable_maximum(spec: &AudioNumberSpec) -> f32 {
    let limit = if spec.max >= LONGEST_SECONDS && !spec.is_integer {
        COMFORTABLE_SECONDS
    } else {
        spec.max
    };
    limit.max(spec.default)
}

fn first_of_kind(project: &ModProject, kind: AudioAssetKind) -> usize {
    project
        .sounds
        .iter()
        .position(|asset| asset.kind() == kind)
        .unwrap_or(0)
}

fn displayed_value(value: f32, is_integer: bool) -> f32 {
    let precision = if is_integer {
        1.0
    } else if value.abs() < 0.01 {
        10_000.0
    } else {
        1_000.0
    };
    (value * precision).round() / precision
}

fn layer_fields(choice: &str) -> Option<Value> {
    if let Some(name) = choice.strip_prefix(SAMPLE_CHOICE_PREFIX) {
        return Some(json!({ "asset": name }));
    }
    choice
        .strip_prefix(PATCH_CHOICE_PREFIX)
        .map(|name| json!({ "patch": name }))
}

fn crossed_markers(
    markers: &[MobAnimAudioMarker],
    start: f32,
    end: f32,
) -> Vec<MobAnimAudioMarker> {
    markers
        .iter()
        .filter(|marker| {
            let time = marker.time_seconds;
            if start <= end {
                (start..end).contains(&time)
            } else {
                time >= start || time < end
            }
        })
        .cloned()
        .collect()
}

fn sample_users(project: &ModProject, name: &str) -> Vec<String> {
    let qualified = qualified_name(project, name);
    project
        .sounds
        .iter()
        .filter(|asset| {
            (0..asset.item_count("/layers")).any(|layer| {
                asset
                    .text(&format!("/layers/{layer}/asset"))
                    .is_some_and(|reference| reference == name || reference == qualified)
            })
        })
        .map(|asset| format!("'{}'", asset.name()))
        .collect()
}

fn import_sample(project: &mut ModProject, path: &Path) -> Result<(), String> {
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let data =
        std::fs::read(path).map_err(|error| format!("Não foi possível ler '{file}': {error}"))?;
    if !is_ogg_vorbis(&data) {
        return Err(format!(
            "'{file}' não é Ogg Vorbis. Converta o arquivo antes de importar"
        ));
    }
    let base: String = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || character == '-' {
                character
            } else {
                '_'
            }
        })
        .collect();
    let is_taken = |name: &str| {
        project
            .sound_samples
            .iter()
            .any(|sample| sample.name() == name)
    };
    let name = if is_taken(&base) {
        next_unique_name(&base, is_taken)
    } else {
        base
    };
    project
        .sound_samples
        .push(SoundSampleAsset::new(sample_path(&name), data));
    Ok(())
}

fn subscribe_slider(
    slider: &Entity<SliderState>,
    number: usize,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> Subscription {
    cx.subscribe_in(
        slider,
        window,
        move |this, _, event: &SliderEvent, window, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            this.apply_audio_number(number, value.start(), window, cx);
        },
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use vox_vpack::bbmodel::MobAnimAudioMarker;

    use super::{crossed_markers, layer_fields};

    #[test]
    fn markers_play_once_when_the_animation_wraps() {
        let marker = |time_seconds: f32| MobAnimAudioMarker {
            time_seconds,
            event: "m:passo".to_string(),
            intensity: 1.0,
        };
        let markers = [marker(0.0), marker(0.5), marker(0.95)];
        let times = |start, end| {
            crossed_markers(&markers, start, end)
                .iter()
                .map(|marker| marker.time_seconds)
                .collect::<Vec<_>>()
        };
        assert_eq!(times(0.4, 0.6), [0.5]);
        assert_eq!(times(0.6, 0.8), Vec::<f32>::new());
        assert_eq!(times(0.9, 0.1), [0.0, 0.95]);
    }

    #[test]
    fn layer_choice_keeps_the_kind_of_source() {
        assert_eq!(
            layer_fields("asset:passos/a"),
            Some(json!({ "asset": "passos/a" }))
        );
        assert_eq!(
            layer_fields("patch:vento"),
            Some(json!({ "patch": "vento" }))
        );
        assert_eq!(layer_fields("vento"), None);
    }
}
