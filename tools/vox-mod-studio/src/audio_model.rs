use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use vox_vpack::audio::{
    AudioEventKind, AudioTargetDomain, TRIGGER_BOXES_PER_STRUCTURE, TriggerBoxDocument,
    audio_entry_kind, audio_entry_name, parse_trigger_boxes, validate_audio_entry,
};
use vox_vpack::bbmodel::MobAnimAudioMarker;
use vox_vpack::vmod::VmodEntryKind;

use crate::model::{ModProject, ValidationIssue, ValidationSeverity, strip_mod_prefix};
use crate::presets::next_unique_name;

pub(crate) const SOUND_DIRECTORY: &str = "sounds";
pub(crate) const TRIGGER_BOXES_FIELD: &str = "trigger_boxes";
const SOUND_PREFIX: &str = "sounds/";
const SAMPLE_PREFIX: &str = "sounds/assets/";
const JSON_SUFFIX: &str = ".json";
const SAMPLE_SUFFIX: &str = ".ogg";
const TAG_PREFIX: char = '#';
const EFFECTS_ANIMATOR: &str = "effects";
const DECIMAL_PRECISION: f64 = 10_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AudioAssetKind {
    Event,
    Material,
    Zone,
    Patch,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AudioAsset {
    relative_path: String,
    content: String,
    document: Result<Value, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SoundSampleAsset {
    pub(crate) relative_path: String,
    pub(crate) data: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BindingOrigin {
    Direct,
    Tag(String),
    Default,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AudioBinding {
    pub(crate) asset_index: usize,
    pub(crate) origin: BindingOrigin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PatchPresetKind {
    Modal,
    Noise,
    Granular,
}

struct AudioReferences<'a> {
    mod_id: &'a str,
    blocks: BTreeSet<&'a str>,
    block_tags: BTreeSet<&'a str>,
    mobs: BTreeSet<&'a str>,
    fluids: BTreeSet<String>,
    biomes: BTreeSet<&'a str>,
    structures: BTreeSet<String>,
    events: BTreeSet<&'a str>,
    patches: BTreeSet<&'a str>,
    zones: BTreeSet<&'a str>,
    samples: BTreeSet<&'a str>,
}

impl AudioAssetKind {
    pub(crate) const ALL: [Self; 4] = [Self::Event, Self::Material, Self::Zone, Self::Patch];

    pub(crate) fn folder(self) -> &'static str {
        match self {
            Self::Event => "",
            Self::Material => "materials/",
            Self::Zone => "zones/",
            Self::Patch => "patches/",
        }
    }

    pub(crate) fn singular(self) -> &'static str {
        match self {
            Self::Event => "Som",
            Self::Material => "Material acústico",
            Self::Zone => "Zona",
            Self::Patch => "Som gerado",
        }
    }

    fn entry_kind(self) -> VmodEntryKind {
        match self {
            Self::Event => VmodEntryKind::SoundJson,
            Self::Material => VmodEntryKind::AcousticMaterialJson,
            Self::Zone => VmodEntryKind::AudioZoneJson,
            Self::Patch => VmodEntryKind::SoundPatchJson,
        }
    }

    fn from_path(relative_path: &str) -> Self {
        match audio_entry_kind(relative_path) {
            Some(VmodEntryKind::AcousticMaterialJson) => Self::Material,
            Some(VmodEntryKind::AudioZoneJson) => Self::Zone,
            Some(VmodEntryKind::SoundPatchJson) => Self::Patch,
            _ => Self::Event,
        }
    }
}

impl AudioAsset {
    pub(crate) fn parse(relative_path: String, content: String) -> Self {
        let document = serde_json::from_str::<Map<String, Value>>(&content)
            .map(Value::Object)
            .map_err(|error| format!("o arquivo não é um objeto JSON válido ({error})"));
        Self {
            relative_path,
            content,
            document,
        }
    }

    pub(crate) fn from_document(kind: AudioAssetKind, name: &str, document: Value) -> Self {
        Self::parse(asset_path(kind, name), serialize_document(&document))
    }

    pub(crate) fn kind(&self) -> AudioAssetKind {
        AudioAssetKind::from_path(&self.relative_path)
    }

    pub(crate) fn entry_kind(&self) -> VmodEntryKind {
        self.kind().entry_kind()
    }

    pub(crate) fn relative_path(&self) -> &str {
        &self.relative_path
    }

    pub(crate) fn content(&self) -> &str {
        &self.content
    }

    pub(crate) fn item_name(&self) -> &str {
        let relative = self
            .relative_path
            .strip_prefix(SOUND_PREFIX)
            .unwrap_or(&self.relative_path);
        relative.strip_suffix(JSON_SUFFIX).unwrap_or(relative)
    }

    pub(crate) fn name(&self) -> &str {
        audio_entry_name(self.entry_kind(), &self.relative_path)
    }

    pub(crate) fn document(&self) -> Result<&Value, &str> {
        self.document.as_ref().map_err(String::as_str)
    }

    pub(crate) fn value(&self, pointer: &str) -> Option<&Value> {
        self.document.as_ref().ok()?.pointer(pointer)
    }

    pub(crate) fn text(&self, pointer: &str) -> Option<&str> {
        self.value(pointer).and_then(Value::as_str)
    }

    pub(crate) fn number(&self, pointer: &str) -> Option<f64> {
        self.value(pointer).and_then(Value::as_f64)
    }

    pub(crate) fn texts(&self, pointer: &str) -> Vec<&str> {
        self.value(pointer)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }

    pub(crate) fn item_count(&self, pointer: &str) -> usize {
        self.value(pointer)
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
    }

    pub(crate) fn set(&mut self, pointer: &str, value: Value) {
        self.edit(|document| set_pointer(document, pointer, value));
    }

    pub(crate) fn remove(&mut self, pointer: &str) {
        self.edit(|document| remove_pointer(document, pointer));
    }

    pub(crate) fn push(&mut self, pointer: &str, value: Value) {
        self.edit(|document| {
            if let Some(items) = document.pointer_mut(pointer).and_then(Value::as_array_mut) {
                items.push(value);
            } else {
                set_pointer(document, pointer, json!([value]));
            }
        });
    }

    pub(crate) fn add_text(&mut self, pointer: &str, text: &str) {
        if !self.texts(pointer).contains(&text) {
            self.push(pointer, json!(text));
        }
    }

    pub(crate) fn remove_text(&mut self, pointer: &str, text: &str) {
        self.edit(|document| {
            if let Some(items) = document.pointer_mut(pointer).and_then(Value::as_array_mut) {
                items.retain(|item| item.as_str() != Some(text));
            }
        });
    }

    fn rename(&mut self, name: &str) {
        self.relative_path = asset_path(self.kind(), name);
    }

    fn edit(&mut self, update: impl FnOnce(&mut Value)) {
        if let Ok(document) = &mut self.document {
            update(document);
            self.content = serialize_document(document);
        }
    }
}

impl SoundSampleAsset {
    pub(crate) fn new(relative_path: String, data: Vec<u8>) -> Self {
        Self {
            relative_path,
            data: data.into(),
        }
    }

    pub(crate) fn name(&self) -> &str {
        audio_entry_name(VmodEntryKind::SoundAssetOgg, &self.relative_path)
    }
}

impl PatchPresetKind {
    pub(crate) const ALL: [Self; 3] = [Self::Modal, Self::Noise, Self::Granular];

    pub(crate) fn kind_name(self) -> &'static str {
        match self {
            Self::Modal => "modal",
            Self::Noise => "noise",
            Self::Granular => "granular",
        }
    }

    pub(crate) fn document(self) -> Value {
        match self {
            Self::Modal => json!({
                "kind": "modal",
                "modes": [
                    { "frequency": 220, "decay_seconds": 0.12, "gain": 0.6 },
                    { "frequency": 510, "decay_seconds": 0.07, "gain": 0.3 }
                ],
                "transient_gain": 0.3,
                "transient_seconds": 0.02,
                "transient_lowpass_hz": 4000
            }),
            Self::Noise => json!({
                "kind": "noise",
                "color": "pink",
                "lowpass_hz": 1200,
                "highpass_hz": 60,
                "modulation_hz": 0.2,
                "modulation_depth": 0.4,
                "attack_seconds": 0.2,
                "duration_seconds": 0
            }),
            Self::Granular => json!({
                "kind": "granular",
                "grains_per_second": 60,
                "grain_seconds": [0.01, 0.04],
                "frequency_hz": [400, 1800],
                "noise": 0.5,
                "glide": 0,
                "duration_seconds": 0.5
            }),
        }
    }
}

impl<'a> AudioReferences<'a> {
    fn collect(project: &'a ModProject) -> Self {
        let mod_id = project.manifest.id.as_str();
        let short = |name: &'a str| strip_mod_prefix(name, mod_id);
        let names_of = |kind: AudioAssetKind| {
            project
                .sounds
                .iter()
                .filter(|asset| asset.kind() == kind)
                .map(AudioAsset::name)
                .collect()
        };
        Self {
            mod_id,
            blocks: project
                .blocks
                .iter()
                .map(|block| short(&block.name))
                .collect(),
            block_tags: project
                .blocks
                .iter()
                .flat_map(|block| &block.tags)
                .map(String::as_str)
                .collect(),
            mobs: project
                .mob_definitions
                .keys()
                .map(|name| short(name))
                .collect(),
            fluids: fluid_names(project).into_iter().collect(),
            biomes: project
                .biomes
                .iter()
                .map(|biome| short(&biome.name))
                .collect(),
            structures: project.all_structure_names().into_iter().collect(),
            events: names_of(AudioAssetKind::Event),
            patches: names_of(AudioAssetKind::Patch),
            zones: names_of(AudioAssetKind::Zone),
            samples: project
                .sound_samples
                .iter()
                .map(SoundSampleAsset::name)
                .collect(),
        }
    }

    fn is_missing(&self, reference: &str, exists: impl Fn(&str) -> bool) -> bool {
        let is_external = reference
            .split_once(':')
            .is_some_and(|(namespace, _)| namespace != self.mod_id);
        !is_external && !exists(strip_mod_prefix(reference, self.mod_id))
    }

    fn missing_block(&self, reference: &str) -> Option<String> {
        if let Some(tag) = reference.strip_prefix(TAG_PREFIX) {
            let is_missing = self.is_missing(tag, |name| {
                self.block_tags.contains(name) || self.block_tags.contains(tag)
            });
            return is_missing.then(|| format!("nenhum bloco tem a tag '{reference}'"));
        }
        self.is_missing(reference, |name| {
            name == "air" || self.blocks.contains(name)
        })
        .then(|| format!("bloco '{reference}' não encontrado"))
    }

    fn missing_sound(&self, reference: &str) -> Option<String> {
        self.is_missing(reference, |name| self.events.contains(name))
            .then(|| format!("som '{reference}' não encontrado"))
    }

    fn missing_zone(&self, reference: &str) -> Option<String> {
        self.is_missing(reference, |name| self.zones.contains(name))
            .then(|| format!("zona '{reference}' não encontrada"))
    }

    fn missing_layer_source(&self, layer: &Value) -> Option<String> {
        let sample = layer.get("asset").and_then(Value::as_str);
        let patch = layer.get("patch").and_then(Value::as_str);
        if let Some(name) = sample
            && self.is_missing(name, |short| self.samples.contains(short))
        {
            return Some(format!("amostra '{name}' não encontrada"));
        }
        patch
            .filter(|name| self.is_missing(name, |short| self.patches.contains(short)))
            .map(|name| format!("som gerado '{name}' não encontrado"))
    }

    fn missing_event_target(&self, kind: AudioEventKind, target: &str) -> Option<String> {
        match kind.target_domain() {
            AudioTargetDomain::Block => self.missing_block(target),
            AudioTargetDomain::Mob => self
                .is_missing(target, |name| self.mobs.contains(name))
                .then(|| format!("mob '{target}' não encontrado")),
            AudioTargetDomain::Fluid => self
                .is_missing(target, |name| self.fluids.contains(name))
                .then(|| format!("fluido '{target}' não encontrado")),
            AudioTargetDomain::None => Some(format!("o evento '{}' não aceita alvos", kind.name())),
        }
    }

    fn problems_of(&self, asset: &AudioAsset) -> Vec<String> {
        let mut problems = Vec::new();
        for layer in asset
            .value("/layers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            problems.extend(self.missing_layer_source(layer));
        }
        match asset.kind() {
            AudioAssetKind::Event => {
                if let Some(kind) = asset.text("/event").and_then(AudioEventKind::from_name) {
                    let targets = asset.texts("/targets");
                    problems.extend(
                        targets
                            .into_iter()
                            .filter_map(|target| self.missing_event_target(kind, target)),
                    );
                }
            }
            AudioAssetKind::Material => {
                let blocks = asset.texts("/blocks");
                problems.extend(
                    blocks
                        .into_iter()
                        .filter_map(|block| self.missing_block(block)),
                );
            }
            AudioAssetKind::Zone => {
                for biome in asset.texts("/match/biomes") {
                    if self.is_missing(biome, |name| self.biomes.contains(name)) {
                        problems.push(format!("bioma '{biome}' não encontrado"));
                    }
                }
                for structure in asset.texts("/match/structures") {
                    if self.is_missing(structure, |name| self.structures.contains(name)) {
                        problems.push(format!("estrutura '{structure}' não encontrada"));
                    }
                }
                for pointer in ["/on_enter", "/on_exit"] {
                    problems.extend(
                        asset
                            .text(pointer)
                            .and_then(|name| self.missing_sound(name)),
                    );
                }
            }
            AudioAssetKind::Patch => {}
        }
        problems
    }

    fn trigger_problems(&self, owner: &str, fields: &Value) -> Vec<String> {
        match parse_trigger_boxes(owner, &fields.to_string()) {
            Ok(boxes) => boxes
                .iter()
                .flat_map(|trigger_box| {
                    [
                        trigger_box
                            .zone
                            .as_deref()
                            .and_then(|name| self.missing_zone(name)),
                        trigger_box
                            .on_enter
                            .as_deref()
                            .and_then(|name| self.missing_sound(name)),
                        trigger_box
                            .on_exit
                            .as_deref()
                            .and_then(|name| self.missing_sound(name)),
                    ]
                })
                .flatten()
                .collect(),
            Err(error) => vec![error.to_string()],
        }
    }
}

pub(crate) fn asset_path(kind: AudioAssetKind, name: &str) -> String {
    format!("{SOUND_PREFIX}{}{name}{JSON_SUFFIX}", kind.folder())
}

pub(crate) fn sample_path(name: &str) -> String {
    format!("{SAMPLE_PREFIX}{name}{SAMPLE_SUFFIX}")
}

pub(crate) fn qualified_name(project: &ModProject, name: &str) -> String {
    if name.contains(':') {
        name.to_string()
    } else {
        format!("{}:{name}", project.manifest.id)
    }
}

pub(crate) fn rounded_number(value: f64, is_integer: bool) -> Value {
    if is_integer {
        json!(value.round() as i64)
    } else {
        json!((value * DECIMAL_PRECISION).round() / DECIMAL_PRECISION)
    }
}

pub(crate) fn find_audio_asset(
    project: &ModProject,
    kind: AudioAssetKind,
    reference: &str,
) -> Option<usize> {
    let name = strip_mod_prefix(reference, &project.manifest.id);
    project
        .sounds
        .iter()
        .position(|asset| asset.kind() == kind && asset.name() == name)
}

pub(crate) fn find_sound_sample<'a>(
    project: &'a ModProject,
    reference: &str,
) -> Option<&'a SoundSampleAsset> {
    let name = strip_mod_prefix(reference, &project.manifest.id);
    project
        .sound_samples
        .iter()
        .find(|sample| sample.name() == name)
}

pub(crate) fn audio_asset_names(project: &ModProject, kind: AudioAssetKind) -> Vec<String> {
    project
        .sounds
        .iter()
        .filter(|asset| asset.kind() == kind)
        .map(|asset| asset.name().to_string())
        .collect()
}

pub(crate) fn fluid_names(project: &ModProject) -> Vec<String> {
    project
        .raw_fluids
        .iter()
        .filter_map(|file| {
            let document: Value = serde_json::from_str(&file.content).ok()?;
            document.get("name")?.as_str().map(str::to_string)
        })
        .collect()
}

pub(crate) fn block_tag_names(project: &ModProject) -> Vec<String> {
    let tags: BTreeSet<&String> = project
        .blocks
        .iter()
        .flat_map(|block| &block.tags)
        .collect();
    tags.into_iter()
        .map(|tag| format!("{TAG_PREFIX}{tag}"))
        .collect()
}

pub(crate) fn unique_audio_name(project: &ModProject, kind: AudioAssetKind, base: &str) -> String {
    let is_taken = |name: &str| find_audio_asset(project, kind, name).is_some();
    if is_taken(base) {
        next_unique_name(base, is_taken)
    } else {
        base.to_string()
    }
}

pub(crate) fn rename_audio_asset(
    project: &mut ModProject,
    index: usize,
    raw_name: &str,
) -> Result<String, String> {
    let Some(asset) = project.sounds.get(index) else {
        return Err("O som não existe mais".to_string());
    };
    let kind = asset.kind();
    let name = raw_name.trim();
    let is_valid = !name.is_empty()
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
        && !name.contains([':', '\\', '"', '*', '?', '<', '>', '|', TAG_PREFIX]);
    if !is_valid {
        return Err("Use letras, números e '_'. Separe pastas com '/'".to_string());
    }
    if AudioAssetKind::from_path(&asset_path(kind, name)) != kind
        || (kind == AudioAssetKind::Event && name.starts_with("assets/"))
    {
        return Err("As pastas materials, patches, zones e assets têm outro uso".to_string());
    }
    if find_audio_asset(project, kind, name).is_some_and(|other| other != index) {
        return Err(format!("Já existe um item chamado '{name}'"));
    }
    project.sounds[index].rename(name);
    Ok(project.sounds[index].item_name().to_string())
}

pub(crate) fn duplicate_audio_asset(project: &mut ModProject, index: usize) -> Option<usize> {
    let source = project.sounds.get(index)?;
    let document = source.document().ok()?.clone();
    let kind = source.kind();
    let name = unique_audio_name(project, kind, &format!("{}_copia", source.name()));
    project
        .sounds
        .push(AudioAsset::from_document(kind, &name, document));
    Some(project.sounds.len() - 1)
}

pub(crate) fn new_audio_document(project: &ModProject, kind: AudioAssetKind) -> Value {
    match kind {
        AudioAssetKind::Event => json!({
            "event": AudioEventKind::BlockStep.name(),
            "targets": [],
            "layers": [default_layer(project)],
            "selection": "random",
            "category": "effects",
            "gain": 0.8,
            "pitch_jitter": 0.1,
            "radius": 24
        }),
        AudioAssetKind::Material => json!({
            "blocks": project.blocks.first().map(|block| vec![block.name.clone()]).unwrap_or_default(),
            "absorption": 0.2,
            "transmission": 0.15,
            "lowpass_hz": 900,
            "reflectivity": 0.8
        }),
        AudioAssetKind::Zone => json!({
            "match": { "underground": false, "underwater": false },
            "priority": 1,
            "fade_seconds": 3,
            "fade_blocks": 2,
            "layers": [default_layer(project)]
        }),
        AudioAssetKind::Patch => PatchPresetKind::Modal.document(),
    }
}

pub(crate) fn default_layer(project: &ModProject) -> Value {
    let patch = audio_asset_names(project, AudioAssetKind::Patch)
        .into_iter()
        .next();
    let sample = project.sound_samples.first().map(SoundSampleAsset::name);
    match (sample, patch) {
        (Some(sample), _) => json!({ "asset": sample, "gain": 1 }),
        (None, Some(patch)) => json!({ "patch": patch, "gain": 1 }),
        (None, None) => json!({ "patch": "toque", "gain": 1 }),
    }
}

pub(crate) fn ensure_sound_source(project: &mut ModProject) {
    let has_patch = project
        .sounds
        .iter()
        .any(|asset| asset.kind() == AudioAssetKind::Patch);
    if project.sound_samples.is_empty() && !has_patch {
        project.sounds.push(AudioAsset::from_document(
            AudioAssetKind::Patch,
            "toque",
            PatchPresetKind::Modal.document(),
        ));
    }
}

pub(crate) fn bound_event(
    project: &ModProject,
    event: AudioEventKind,
    target: &str,
    tags: &[String],
) -> Option<AudioBinding> {
    let events = project
        .sounds
        .iter()
        .enumerate()
        .filter(|(_, asset)| asset.kind() == AudioAssetKind::Event)
        .filter(|(_, asset)| asset.text("/event") == Some(event.name()))
        .map(|(index, asset)| (index, asset.texts("/targets"), true));
    strongest_binding(events, &project.manifest.id, target, tags)
}

pub(crate) fn bound_material(
    project: &ModProject,
    block: &str,
    tags: &[String],
) -> Option<AudioBinding> {
    let materials = project
        .sounds
        .iter()
        .enumerate()
        .filter(|(_, asset)| asset.kind() == AudioAssetKind::Material)
        .map(|(index, asset)| (index, asset.texts("/blocks"), false));
    strongest_binding(materials, &project.manifest.id, block, tags)
}

pub(crate) fn assignable_events(project: &ModProject, event: AudioEventKind) -> Vec<String> {
    project
        .sounds
        .iter()
        .filter(|asset| asset.kind() == AudioAssetKind::Event)
        .filter(|asset| match asset.text("/event") {
            Some(name) if name == event.name() => asset.item_count("/targets") > 0,
            Some(name) => AudioEventKind::from_name(name).is_none(),
            None => false,
        })
        .map(|asset| asset.name().to_string())
        .collect()
}

pub(crate) fn assign_event(
    project: &mut ModProject,
    event: AudioEventKind,
    target: &str,
    chosen: Option<&str>,
) -> Result<(), String> {
    let mod_id = project.manifest.id.clone();
    let chosen_index = chosen
        .map(|name| {
            find_audio_asset(project, AudioAssetKind::Event, name)
                .ok_or_else(|| format!("O som '{name}' não existe mais"))
        })
        .transpose()?;
    for (index, asset) in project.sounds.iter_mut().enumerate() {
        let is_same_event =
            asset.kind() == AudioAssetKind::Event && asset.text("/event") == Some(event.name());
        if !is_same_event || Some(index) == chosen_index {
            continue;
        }
        let removed = same_name_entries(asset, "/targets", &mod_id, target);
        for entry in &removed {
            asset.remove_text("/targets", entry);
        }
        if !removed.is_empty() && asset.item_count("/targets") == 0 {
            let standalone_event = format!("{mod_id}:{}", asset.name());
            asset.set("/event", json!(standalone_event));
        }
    }
    if let Some(index) = chosen_index {
        let asset = &mut project.sounds[index];
        if asset.text("/event") != Some(event.name()) {
            asset.set("/event", json!(event.name()));
        }
        if same_name_entries(asset, "/targets", &mod_id, target).is_empty() {
            asset.push("/targets", json!(strip_mod_prefix(target, &mod_id)));
        }
    }
    Ok(())
}

pub(crate) fn assign_material(
    project: &mut ModProject,
    block: &str,
    chosen: Option<&str>,
) -> Result<(), String> {
    let mod_id = project.manifest.id.clone();
    let chosen_index = chosen
        .map(|name| {
            find_audio_asset(project, AudioAssetKind::Material, name)
                .ok_or_else(|| format!("O material '{name}' não existe mais"))
        })
        .transpose()?;
    let mut removals = Vec::new();
    for (index, asset) in project.sounds.iter().enumerate() {
        if asset.kind() != AudioAssetKind::Material || Some(index) == chosen_index {
            continue;
        }
        let entries = same_name_entries(asset, "/blocks", &mod_id, block);
        if entries.is_empty() {
            continue;
        }
        if entries.len() == asset.item_count("/blocks") {
            return Err(format!(
                "O material '{}' só tem este bloco. Acrescente outro bloco a ele ou exclua-o na aba Áudio",
                asset.name()
            ));
        }
        removals.push((index, entries));
    }
    for (index, entries) in removals {
        for entry in entries {
            project.sounds[index].remove_text("/blocks", &entry);
        }
    }
    if let Some(index) = chosen_index {
        let asset = &mut project.sounds[index];
        if same_name_entries(asset, "/blocks", &mod_id, block).is_empty() {
            asset.push("/blocks", json!(strip_mod_prefix(block, &mod_id)));
        }
    }
    Ok(())
}

pub(crate) fn zones_of_biome(project: &ModProject, biome: &str) -> Vec<usize> {
    zones_matching(project, "/match/biomes", biome)
}

pub(crate) fn zones_of_structure(project: &ModProject, structure: &str) -> Vec<usize> {
    zones_matching(project, "/match/structures", structure)
}

pub(crate) fn trigger_boxes(fields: &Map<String, Value>) -> Vec<TriggerBoxDocument> {
    trigger_box_values(fields)
        .iter()
        .map(|value| {
            serde_json::from_value(value.clone()).unwrap_or(TriggerBoxDocument {
                min: [0; 3],
                max: [0; 3],
                zone: None,
                on_enter: None,
                on_exit: None,
                priority: 0,
                fade_blocks: 0.0,
            })
        })
        .collect()
}

pub(crate) fn add_trigger_box(fields: &mut Map<String, Value>, size: [u32; 3]) -> Option<usize> {
    let count = trigger_box_values(fields).len();
    if count >= TRIGGER_BOXES_PER_STRUCTURE {
        return None;
    }
    let trigger_box = json!({
        "min": [0, 0, 0],
        "max": size.map(|axis| axis.saturating_sub(1)),
        "priority": 0,
        "fade_blocks": 2
    });
    match fields
        .get_mut(TRIGGER_BOXES_FIELD)
        .and_then(Value::as_array_mut)
    {
        Some(items) => items.push(trigger_box),
        None => {
            fields.insert(TRIGGER_BOXES_FIELD.to_string(), json!([trigger_box]));
        }
    }
    Some(count)
}

pub(crate) fn remove_trigger_box(fields: &mut Map<String, Value>, index: usize) {
    let Some(items) = fields
        .get_mut(TRIGGER_BOXES_FIELD)
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    if index < items.len() {
        items.remove(index);
    }
    if items.is_empty() {
        fields.shift_remove(TRIGGER_BOXES_FIELD);
    }
}

pub(crate) fn trigger_box_value<'a>(
    fields: &'a Map<String, Value>,
    index: usize,
    pointer: &str,
) -> Option<&'a Value> {
    trigger_box_values(fields).get(index)?.pointer(pointer)
}

pub(crate) fn set_trigger_box_value(
    fields: &mut Map<String, Value>,
    index: usize,
    pointer: &str,
    value: Option<Value>,
) {
    let trigger_box = fields
        .get_mut(TRIGGER_BOXES_FIELD)
        .and_then(Value::as_array_mut)
        .and_then(|items| items.get_mut(index));
    if let Some(trigger_box) = trigger_box {
        match value {
            Some(value) => set_pointer(trigger_box, pointer, value),
            None => remove_pointer(trigger_box, pointer),
        }
    }
}

pub(crate) fn set_clip_markers(
    project: &mut ModProject,
    rig_reference: &str,
    clip_index: usize,
    markers: &[MobAnimAudioMarker],
) -> bool {
    let rig = rig_reference.rsplit(':').next().unwrap_or(rig_reference);
    let (source, is_rig) = match (
        project.mob_rigs.get_mut(rig),
        project.blockbench_models.get_mut(rig),
    ) {
        (Some(source), _) => (source, true),
        (None, Some(source)) => (source, false),
        (None, None) => return false,
    };
    let Ok(mut document) = serde_json::from_str::<Value>(source) else {
        return false;
    };
    let Some(clip) = document
        .get_mut("animations")
        .and_then(Value::as_array_mut)
        .and_then(|clips| clips.get_mut(clip_index))
        .and_then(Value::as_object_mut)
    else {
        return false;
    };
    if is_rig {
        write_rig_markers(clip, markers);
    } else {
        write_blockbench_markers(clip, markers);
    }
    let Ok(updated) = serde_json::to_string_pretty(&document) else {
        return false;
    };
    *source = updated;
    true
}

pub(crate) fn validate_sounds(project: &ModProject) -> Vec<ValidationIssue> {
    let references = AudioReferences::collect(project);
    let mut issues = Vec::new();
    let error = |scope: String, message: String| ValidationIssue {
        severity: ValidationSeverity::Error,
        scope,
        message: format!("Erro: {message}"),
    };
    for asset in &project.sounds {
        let scope = format!("{} '{}'", asset.kind().singular(), asset.name());
        if let Err(message) = asset.document() {
            issues.push(error(scope, message.to_string()));
            continue;
        }
        if let Err(problem) = validate_audio_entry(
            asset.entry_kind(),
            asset.relative_path(),
            asset.content().as_bytes(),
        ) {
            issues.push(error(scope.clone(), problem.to_string()));
        }
        issues.extend(
            references
                .problems_of(asset)
                .into_iter()
                .map(|problem| error(scope.clone(), problem)),
        );
    }
    for sample in &project.sound_samples {
        if let Err(problem) = validate_audio_entry(
            VmodEntryKind::SoundAssetOgg,
            &sample.relative_path,
            &sample.data,
        ) {
            issues.push(error(
                format!("Amostra '{}'", sample.name()),
                problem.to_string(),
            ));
        }
    }
    for (name, fields) in structure_fields(project) {
        if fields.contains_key(TRIGGER_BOXES_FIELD) {
            let document = json!({ TRIGGER_BOXES_FIELD: fields[TRIGGER_BOXES_FIELD].clone() });
            issues.extend(
                references
                    .trigger_problems(name, &document)
                    .into_iter()
                    .map(|problem| error(format!("Estrutura '{name}'"), problem)),
            );
        }
    }
    issues.extend(validate_markers(project, &references));
    issues
}

fn validate_markers(
    project: &ModProject,
    references: &AudioReferences<'_>,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    for (name, source) in project.mob_rigs.iter().chain(&project.blockbench_models) {
        if !source.contains("\"sounds\"") && !source.contains("\"sound\"") {
            continue;
        }
        for event in marker_events(source) {
            let is_builtin = AudioEventKind::from_name(&event).is_some();
            if let Some(problem) = references.missing_sound(&event).filter(|_| !is_builtin) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Warning,
                    scope: format!("Animações de '{name}'"),
                    message: format!("Aviso: {problem}"),
                });
            }
        }
    }
    issues
}

fn marker_events(source: &str) -> BTreeSet<String> {
    let Ok(document) = serde_json::from_str::<Value>(source) else {
        return BTreeSet::new();
    };
    let list = |value: Option<&Value>| value.and_then(Value::as_array).cloned().unwrap_or_default();
    let mut events = BTreeSet::new();
    for clip in list(document.get("animations")) {
        for sound in list(clip.get("sounds")) {
            events.extend(
                sound
                    .get("event")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            );
        }
        for keyframe in list(clip.pointer("/animators/effects/keyframes")) {
            if is_sound_keyframe(&keyframe) {
                for point in list(keyframe.get("data_points")) {
                    events.extend(
                        point
                            .get("effect")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    );
                }
            }
        }
    }
    events.retain(|event| !event.trim().is_empty());
    events
}

fn write_rig_markers(clip: &mut Map<String, Value>, markers: &[MobAnimAudioMarker]) {
    if markers.is_empty() {
        clip.shift_remove("sounds");
        return;
    }
    let sounds: Vec<Value> = markers
        .iter()
        .map(|marker| {
            json!({
                "time": rounded_number(f64::from(marker.time_seconds), false),
                "event": marker.event,
                "intensity": rounded_number(f64::from(marker.intensity), false),
            })
        })
        .collect();
    clip.insert("sounds".to_string(), Value::Array(sounds));
}

fn write_blockbench_markers(clip: &mut Map<String, Value>, markers: &[MobAnimAudioMarker]) {
    let has_effects = clip
        .get("animators")
        .and_then(|animators| animators.get(EFFECTS_ANIMATOR))
        .is_some();
    if markers.is_empty() && !has_effects {
        return;
    }
    let Some(animators) = clip
        .entry("animators")
        .or_insert_with(|| json!({}))
        .as_object_mut()
    else {
        return;
    };
    let Some(effects) = animators
        .entry(EFFECTS_ANIMATOR)
        .or_insert_with(|| json!({ "name": "Effects", "type": "effect" }))
        .as_object_mut()
    else {
        return;
    };
    let Some(keyframes) = effects
        .entry("keyframes")
        .or_insert_with(|| json!([]))
        .as_array_mut()
    else {
        return;
    };
    keyframes.retain(|keyframe| !is_sound_keyframe(keyframe));
    keyframes.extend(markers.iter().map(|marker| {
        json!({
            "channel": "sound",
            "data_points": [{ "effect": marker.event }],
            "time": rounded_number(f64::from(marker.time_seconds), false),
        })
    }));
}

fn is_sound_keyframe(keyframe: &Value) -> bool {
    keyframe.get("channel").and_then(Value::as_str) == Some("sound")
}

fn structure_fields(project: &ModProject) -> impl Iterator<Item = (&str, &Map<String, Value>)> {
    project
        .static_structures
        .iter()
        .map(|structure| (structure.name.as_str(), &structure.other_fields))
        .chain(
            project
                .procedural_structures
                .iter()
                .map(|structure| (structure.name.as_str(), &structure.other_fields)),
        )
        .chain(
            project
                .wfc_structures
                .iter()
                .map(|area| (area.name.as_str(), &area.other_fields)),
        )
}

fn trigger_box_values(fields: &Map<String, Value>) -> &[Value] {
    fields
        .get(TRIGGER_BOXES_FIELD)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn zones_matching(project: &ModProject, pointer: &str, name: &str) -> Vec<usize> {
    project
        .sounds
        .iter()
        .enumerate()
        .filter(|(_, asset)| {
            asset.kind() == AudioAssetKind::Zone
                && !same_name_entries(asset, pointer, &project.manifest.id, name).is_empty()
        })
        .map(|(index, _)| index)
        .collect()
}

fn same_name_entries(asset: &AudioAsset, pointer: &str, mod_id: &str, name: &str) -> Vec<String> {
    let name = strip_mod_prefix(name, mod_id);
    asset
        .texts(pointer)
        .into_iter()
        .filter(|entry| strip_mod_prefix(entry, mod_id) == name)
        .map(str::to_string)
        .collect()
}

fn strongest_binding<'a>(
    candidates: impl Iterator<Item = (usize, Vec<&'a str>, bool)>,
    mod_id: &str,
    target: &str,
    tags: &[String],
) -> Option<AudioBinding> {
    let target = strip_mod_prefix(target, mod_id);
    let mut strongest: Option<(u8, AudioBinding)> = None;
    for (asset_index, targets, empty_is_default) in candidates {
        let direct = targets
            .iter()
            .any(|entry| strip_mod_prefix(entry, mod_id) == target);
        let tag = targets
            .iter()
            .filter_map(|entry| entry.strip_prefix(TAG_PREFIX))
            .find(|entry| tags.iter().any(|tag| tag == entry));
        let (rank, origin) = if direct {
            (2, BindingOrigin::Direct)
        } else if let Some(tag) = tag {
            (1, BindingOrigin::Tag(tag.to_string()))
        } else if targets.is_empty() && empty_is_default {
            (0, BindingOrigin::Default)
        } else {
            continue;
        };
        if strongest
            .as_ref()
            .is_none_or(|(current, _)| rank >= *current)
        {
            strongest = Some((
                rank,
                AudioBinding {
                    asset_index,
                    origin,
                },
            ));
        }
    }
    strongest.map(|(_, binding)| binding)
}

fn set_pointer(document: &mut Value, pointer: &str, value: Value) {
    let mut current = document;
    for key in pointer.split('/').skip(1) {
        current = match current {
            Value::Array(items) => {
                let Some(item) = key
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| items.get_mut(index))
                else {
                    return;
                };
                item
            }
            Value::Object(fields) => fields.entry(key.to_string()).or_insert_with(|| json!({})),
            _ => return,
        };
    }
    *current = value;
}

fn remove_pointer(document: &mut Value, pointer: &str) {
    let Some((parent, key)) = pointer.rsplit_once('/') else {
        return;
    };
    match document.pointer_mut(parent) {
        Some(Value::Object(fields)) => {
            fields.shift_remove(key);
        }
        Some(Value::Array(items)) => {
            if let Ok(index) = key.parse::<usize>()
                && index < items.len()
            {
                items.remove(index);
            }
        }
        _ => {}
    }
}

fn serialize_document(document: &Value) -> String {
    let mut text = serde_json::to_string_pretty(document).unwrap_or_else(|_| "{}".to_string());
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use vox_vpack::bbmodel::{parse_bbmodel_json, parse_rig_json};

    use super::*;

    fn project_with(sounds: &[(&str, Value)]) -> ModProject {
        let mut project = ModProject::new_starter();
        project.sounds = sounds
            .iter()
            .map(|(path, document)| {
                AudioAsset::parse(format!("sounds/{path}.json"), document.to_string())
            })
            .collect();
        project
    }

    fn step(targets: &[&str]) -> Value {
        json!({ "event": "block.step", "targets": targets, "layers": [{ "patch": "toque" }] })
    }

    fn marker(time_seconds: f32, event: &str) -> MobAnimAudioMarker {
        MobAnimAudioMarker {
            time_seconds,
            event: event.to_string(),
            intensity: 0.5,
        }
    }

    #[test]
    fn direct_target_wins_over_tag_and_default() {
        let project = project_with(&[
            ("padrao", step(&[])),
            ("direto", step(&["pedra"])),
            ("tag", step(&["#rocha"])),
        ]);
        let tags = ["rocha".to_string()];
        let origin = |block: &str, tags: &[String]| {
            bound_event(&project, AudioEventKind::BlockStep, block, tags)
                .map(|binding| (binding.asset_index, binding.origin))
        };
        assert_eq!(origin("pedra", &tags), Some((1, BindingOrigin::Direct)));
        assert_eq!(
            origin("granito", &tags),
            Some((2, BindingOrigin::Tag("rocha".to_string())))
        );
        assert_eq!(origin("terra", &[]), Some((0, BindingOrigin::Default)));
    }

    #[test]
    fn unassigned_sound_never_becomes_the_default_of_the_event() {
        let mut project = project_with(&[("antigo", step(&["pedra"])), ("novo", step(&["terra"]))]);
        assign_event(
            &mut project,
            AudioEventKind::BlockStep,
            "pedra",
            Some("novo"),
        )
        .expect("trocar som");
        let standalone_event = qualified_name(&project, "antigo");
        assert_eq!(
            project.sounds[0].text("/event"),
            Some(standalone_event.as_str())
        );
        assert_eq!(project.sounds[1].texts("/targets"), ["terra", "pedra"]);
        assert_eq!(
            assignable_events(&project, AudioEventKind::BlockStep),
            ["antigo", "novo"]
        );
        assign_event(&mut project, AudioEventKind::BlockStep, "pedra", None).expect("herdar");
        assert_eq!(
            bound_event(&project, AudioEventKind::BlockStep, "pedra", &[]),
            None
        );
    }

    #[test]
    fn material_keeps_at_least_one_block() {
        let material = |blocks: &[&str]| {
            json!({
                "blocks": blocks, "absorption": 0.1, "transmission": 0.1,
                "lowpass_hz": 500, "reflectivity": 0.5
            })
        };
        let mut project = project_with(&[
            ("materials/a", material(&["pedra"])),
            ("materials/b", material(&["terra"])),
        ]);
        assert!(assign_material(&mut project, "pedra", Some("b")).is_err());
        project.sounds[0].add_text("/blocks", "grama");
        assign_material(&mut project, "pedra", Some("b")).expect("trocar material");
        assert_eq!(project.sounds[0].texts("/blocks"), ["grama"]);
        assert_eq!(project.sounds[1].texts("/blocks"), ["terra", "pedra"]);
    }

    #[test]
    fn editing_one_field_keeps_the_others() {
        let mut asset = AudioAsset::parse(
            "sounds/zones/caverna.json".to_string(),
            r#"{"match":{"underground":true},"layers":[{"patch":"a","wind":0.5}]}"#.to_string(),
        );
        assert_eq!(asset.kind(), AudioAssetKind::Zone);
        assert_eq!(asset.item_name(), "zones/caverna");
        assert_eq!(asset.name(), "caverna");
        asset.set("/match/trigger_only", json!(true));
        asset.set("/layers/0/gain", json!(0.25));
        asset.set("/layers/4/gain", json!(0.25));
        asset.remove("/layers/0/wind");
        let document: Value = serde_json::from_str(asset.content()).expect("reler");
        assert_eq!(
            document,
            json!({
                "match": { "underground": true, "trigger_only": true },
                "layers": [{ "patch": "a", "gain": 0.25 }]
            })
        );
    }

    #[test]
    fn renaming_respects_reserved_folders() {
        let mut project = project_with(&[("passo", step(&[])), ("pulo", step(&[]))]);
        for name in [
            "",
            "a//b",
            "../fora",
            "zones/passo",
            "assets/passo",
            "pulo",
            "x:y",
        ] {
            assert!(rename_audio_asset(&mut project, 0, name).is_err(), "{name}");
        }
        assert_eq!(
            rename_audio_asset(&mut project, 0, "blocos/passo").as_deref(),
            Ok("blocos/passo")
        );
        assert_eq!(
            project.sounds[0].relative_path(),
            "sounds/blocos/passo.json"
        );
        let copy = duplicate_audio_asset(&mut project, 0).expect("duplicar");
        assert_eq!(project.sounds[copy].name(), "blocos/passo_copia");
    }

    #[test]
    fn validation_reports_broken_references() {
        let mut project = project_with(&[
            ("passo", step(&["bloco_ausente", "outro_mod:pedra"])),
            (
                "zones/campo",
                json!({ "match": { "biomes": ["bioma_ausente"] }, "on_enter": "som_ausente" }),
            ),
        ]);
        project.static_structures[0].other_fields.insert(
            TRIGGER_BOXES_FIELD.to_string(),
            json!([{ "min": [0, 0, 0], "max": [1, 1, 1], "zone": "zona_ausente" }]),
        );
        let messages: String = validate_sounds(&project)
            .into_iter()
            .map(|issue| issue.message + "\n")
            .collect();
        for expected in [
            "bloco_ausente",
            "toque",
            "bioma_ausente",
            "som_ausente",
            "zona_ausente",
        ] {
            assert!(messages.contains(expected), "{expected}: {messages}");
        }
        assert!(!messages.contains("outro_mod"));
    }

    #[test]
    fn new_items_are_valid() {
        let mut project = ModProject::new_starter();
        project.sounds.clear();
        ensure_sound_source(&mut project);
        for kind in AudioAssetKind::ALL {
            let document = new_audio_document(&project, kind);
            let asset = AudioAsset::from_document(kind, "novo", document);
            project.sounds.push(asset);
        }
        for preset in PatchPresetKind::ALL {
            project.sounds.push(AudioAsset::from_document(
                AudioAssetKind::Patch,
                preset.kind_name(),
                preset.document(),
            ));
        }
        let issues: Vec<String> = validate_sounds(&project)
            .into_iter()
            .map(|issue| issue.message)
            .collect();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn core_sounds_have_no_problems() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        let project = crate::io::load_mod_directory(&root).expect("abrir o core");
        assert!(!project.sounds.is_empty() && !project.sound_samples.is_empty());
        let issues: Vec<String> = validate_sounds(&project)
            .into_iter()
            .map(|issue| format!("{}: {}", issue.scope, issue.message))
            .collect();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn trigger_boxes_are_edited_in_place() {
        let mut fields = Map::new();
        assert_eq!(add_trigger_box(&mut fields, [4, 3, 5]), Some(0));
        assert_eq!(add_trigger_box(&mut fields, [4, 3, 5]), Some(1));
        set_trigger_box_value(&mut fields, 1, "/min/1", Some(json!(2)));
        set_trigger_box_value(&mut fields, 1, "/zone", Some(json!("cripta")));
        let boxes = trigger_boxes(&fields);
        assert_eq!(boxes[1].min, [0, 2, 0]);
        assert_eq!(boxes[1].max, [3, 2, 4]);
        assert_eq!(boxes[1].zone.as_deref(), Some("cripta"));
        set_trigger_box_value(&mut fields, 1, "/zone", None);
        assert_eq!(trigger_boxes(&fields)[1].zone, None);
        remove_trigger_box(&mut fields, 1);
        remove_trigger_box(&mut fields, 0);
        assert!(!fields.contains_key(TRIGGER_BOXES_FIELD));
    }

    #[test]
    fn markers_are_written_in_both_animation_formats() {
        let mut project = ModProject::new_starter();
        project.mob_rigs.insert(
            "lobo".to_string(),
            json!({ "name": "lobo", "bones": [], "animations": [{ "name": "walk", "duration": 1.0 }] })
                .to_string(),
        );
        project.blockbench_models.insert(
            "gato".to_string(),
            json!({
                "elements": [], "outliner": [],
                "animations": [{
                    "name": "walk", "length": 1.0,
                    "animators": { "effects": { "keyframes": [
                        { "channel": "particle", "time": 0.1, "data_points": [{ "effect": "p" }] },
                        { "channel": "sound", "time": 0.9, "data_points": [{ "effect": "velho" }] }
                    ] } }
                }]
            })
            .to_string(),
        );
        let markers = [marker(0.25, "m:passo"), marker(0.75, "m:passo")];
        assert!(set_clip_markers(&mut project, "m:lobo", 0, &markers));
        assert!(set_clip_markers(&mut project, "gato", 0, &markers));
        assert!(!set_clip_markers(&mut project, "gato", 1, &markers));
        let rig = parse_rig_json(&project.mob_rigs["lobo"]).expect("rig");
        assert_eq!(rig.animations[0].audio_markers, markers);
        let model = parse_bbmodel_json(&project.blockbench_models["gato"]).expect("bbmodel");
        let times: Vec<f32> = model.animations[0]
            .audio_markers
            .iter()
            .map(|marker| marker.time_seconds)
            .collect();
        assert_eq!(times, [0.25, 0.75]);
        assert!(project.blockbench_models["gato"].contains("particle"));
    }
}
