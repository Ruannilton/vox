use std::collections::{HashMap, HashSet};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::format::VpackBlockTag;
use crate::particles::DayRange;
use crate::vmod::VmodEntryKind;

pub const AUDIO_CATEGORY_COUNT: usize = 5;
pub const AUDIO_LAYERS_PER_RESOURCE: usize = 16;
pub const AUDIO_TARGETS_PER_EVENT: usize = 256;
pub const AUDIO_RADIUS_LIMIT: f32 = 160.0;
pub const AUDIO_GAIN_LIMIT: f32 = 4.0;
pub const AUDIO_PITCH_MINIMUM: f32 = 0.25;
pub const AUDIO_PITCH_MAXIMUM: f32 = 4.0;
pub const AUDIO_ANY_TARGET: u32 = u32::MAX;
pub const ACOUSTIC_MATERIAL_LIMIT: usize = 255;
pub const MODAL_MODE_LIMIT: usize = 8;
pub const GRANULAR_GRAIN_LIMIT: usize = 16;
pub const TRIGGER_BOXES_PER_STRUCTURE: usize = 64;
const AUDIO_FREQUENCY_MINIMUM: f32 = 20.0;
const AUDIO_FREQUENCY_MAXIMUM: f32 = 20_000.0;
const AUDIO_SECONDS_LIMIT: f32 = 600.0;
const TRIGGER_COORDINATE_LIMIT: i32 = 4096;
const OGG_MAGIC: &[u8] = b"OggS";
const VORBIS_IDENTIFICATION: &[u8] = b"\x01vorbis";
const OGG_FIRST_PAGE_BYTES: usize = 64;
const DEFAULT_RANK: u8 = 0;
const TAG_RANK: u8 = 1;
const DIRECT_RANK: u8 = 2;

#[derive(Debug, Error, PartialEq)]
pub enum AudioError {
    #[error("{owner}: JSON de audio invalido: {message}")]
    Json { owner: String, message: String },
    #[error("{owner}: campo '{field}' deve ficar entre {minimum} e {maximum}")]
    OutOfRange {
        owner: String,
        field: &'static str,
        minimum: f32,
        maximum: f32,
    },
    #[error("{owner}: '{field}' deve ter o menor valor primeiro")]
    InvertedRange { owner: String, field: &'static str },
    #[error("{owner}: {what} '{name}' nao existe")]
    UnknownReference {
        owner: String,
        what: &'static str,
        name: String,
    },
    #[error("{owner}: cada camada precisa de 'asset' ou 'patch', e so de um deles")]
    AmbiguousSource { owner: String },
    #[error("{owner}: a amostra nao e um arquivo Ogg Vorbis")]
    InvalidSample { owner: String },
    #[error("{owner}: '{field}' nao pode ficar vazio")]
    Empty { owner: String, field: &'static str },
    #[error("{owner}: o evento '{event}' nao aceita alvos")]
    UnexpectedTarget { owner: String, event: String },
    #[error("{owner}: limite de {limit} {what} excedido")]
    TooMany {
        owner: String,
        what: &'static str,
        limit: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AudioEventKind {
    BlockStep,
    BlockBreak,
    BlockPlace,
    BlockHit,
    BlockCollapse,
    BlockInteract,
    MobIdle,
    MobWalk,
    MobGraze,
    MobFlee,
    MobChase,
    MobAttack,
    MobDrink,
    MobSleep,
    MobHurt,
    MobDeath,
    MobAmbient,
    MobAnimationStart,
    MobAnimationMarker,
    FluidEnter,
    FluidExit,
    FluidSubmerge,
    FluidEmerge,
    FluidFlow,
    WindGust,
    WindFoliageRustle,
    WindApertureWhistle,
    ZoneEnter,
    ZoneExit,
    UiAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioTargetDomain {
    Block,
    Mob,
    Fluid,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AudioEventId(pub u32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum AudioCategory {
    Ambience,
    #[default]
    Effects,
    Mobs,
    Music,
    Ui,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerSelection {
    #[default]
    Random,
    Sequence,
    All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseColor {
    White,
    #[default]
    Pink,
    Brown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneBlend {
    #[default]
    Replace,
    Add,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundLayerDocument {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    #[serde(default = "default_unit")]
    pub gain: f32,
    #[serde(default = "default_unit")]
    pub pitch: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundEventDocument {
    pub event: String,
    #[serde(default)]
    pub targets: Vec<String>,
    pub layers: Vec<SoundLayerDocument>,
    #[serde(default)]
    pub selection: LayerSelection,
    #[serde(default)]
    pub category: AudioCategory,
    #[serde(default = "default_unit")]
    pub gain: f32,
    #[serde(default)]
    pub gain_jitter: f32,
    #[serde(default = "default_unit")]
    pub pitch: f32,
    #[serde(default)]
    pub pitch_jitter: f32,
    #[serde(default)]
    pub cooldown_ms: u32,
    #[serde(default = "default_priority")]
    pub priority: u8,
    #[serde(default = "default_radius")]
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcousticMaterialDocument {
    pub blocks: Vec<String>,
    pub absorption: f32,
    pub transmission: f32,
    pub lowpass_hz: f32,
    pub reflectivity: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SoundPatch {
    Modal(ModalPatch),
    Noise(NoisePatch),
    Granular(GranularPatch),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModalMode {
    pub frequency: f32,
    pub decay_seconds: f32,
    pub gain: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModalPatch {
    pub modes: Vec<ModalMode>,
    #[serde(default)]
    pub transient_gain: f32,
    #[serde(default = "default_transient_seconds")]
    pub transient_seconds: f32,
    #[serde(default = "default_transient_lowpass")]
    pub transient_lowpass_hz: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoisePatch {
    #[serde(default)]
    pub color: NoiseColor,
    pub lowpass_hz: f32,
    #[serde(default = "default_highpass")]
    pub highpass_hz: f32,
    #[serde(default)]
    pub modulation_hz: f32,
    #[serde(default)]
    pub modulation_depth: f32,
    #[serde(default)]
    pub attack_seconds: f32,
    #[serde(default)]
    pub duration_seconds: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GranularPatch {
    pub grains_per_second: f32,
    pub grain_seconds: [f32; 2],
    pub frequency_hz: [f32; 2],
    #[serde(default)]
    pub noise: f32,
    #[serde(default)]
    pub glide: f32,
    #[serde(default)]
    pub duration_seconds: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ZoneMatchDocument {
    pub biomes: Vec<String>,
    pub structures: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underground: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underwater: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_of_day: Option<DayRange>,
    pub trigger_only: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneLayerDocument {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    #[serde(default = "default_unit")]
    pub gain: f32,
    #[serde(default = "default_unit")]
    pub pitch: f32,
    #[serde(default)]
    pub pitch_jitter: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_seconds: Option<[f32; 2]>,
    #[serde(default)]
    pub wind: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_of_day: Option<DayRange>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioZoneDocument {
    #[serde(default, rename = "match")]
    pub condition: ZoneMatchDocument,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub blend: ZoneBlend,
    #[serde(default = "default_zone_category")]
    pub category: AudioCategory,
    #[serde(default = "default_fade_seconds")]
    pub fade_seconds: f32,
    #[serde(default = "default_fade_blocks")]
    pub fade_blocks: f32,
    #[serde(default)]
    pub layers: Vec<ZoneLayerDocument>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_enter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_exit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerBoxDocument {
    pub min: [i32; 3],
    pub max: [i32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_enter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_exit: Option<String>,
    #[serde(default)]
    pub priority: i32,
    #[serde(default = "default_fade_blocks")]
    pub fade_blocks: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundSource {
    Asset(u32),
    Patch(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundLayer {
    pub source: SoundSource,
    pub gain: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundEvent {
    pub name: String,
    pub layers: Vec<SoundLayer>,
    pub selection: LayerSelection,
    pub category: AudioCategory,
    pub gain: f32,
    pub gain_jitter: f32,
    pub pitch: f32,
    pub pitch_jitter: f32,
    pub cooldown_seconds: f32,
    pub priority: u8,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AcousticMaterial {
    pub absorption: f32,
    pub transmission: f32,
    pub lowpass_hz: f32,
    pub reflectivity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoneLayer {
    pub source: SoundSource,
    pub gain: f32,
    pub pitch: f32,
    pub pitch_jitter: f32,
    pub interval_seconds: Option<[f32; 2]>,
    pub wind: f32,
    pub time_of_day: Option<DayRange>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioZone {
    pub name: String,
    pub biomes: Vec<u32>,
    pub structures: Vec<u32>,
    pub underground: Option<bool>,
    pub underwater: Option<bool>,
    pub time_of_day: Option<DayRange>,
    pub trigger_only: bool,
    pub priority: i32,
    pub blend: ZoneBlend,
    pub category: AudioCategory,
    pub fade_seconds: f32,
    pub fade_blocks: f32,
    pub layers: Vec<ZoneLayer>,
    pub on_enter: Option<u32>,
    pub on_exit: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioTriggerBox {
    pub min: [i32; 3],
    pub max: [i32; 3],
    pub zone: Option<u32>,
    pub on_enter: Option<u32>,
    pub on_exit: Option<u32>,
    pub priority: i32,
    pub fade_blocks: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VpackAudio {
    pub events: Vec<(String, String)>,
    pub materials: Vec<(String, String)>,
    pub patches: Vec<(String, String)>,
    pub zones: Vec<(String, String)>,
    pub assets: Vec<(String, Vec<u8>)>,
}

#[derive(Clone, Copy, Debug)]
pub struct AudioSources<'a> {
    pub events: &'a [(String, String)],
    pub materials: &'a [(String, String)],
    pub patches: &'a [(String, String)],
    pub zones: &'a [(String, String)],
    pub asset_names: &'a [String],
    pub structure_properties: &'a [(String, String)],
}

#[derive(Clone, Copy, Debug)]
pub struct AudioNames<'a> {
    pub blocks: &'a [String],
    pub block_tags: &'a [VpackBlockTag],
    pub mobs: &'a [String],
    pub fluids: &'a [String],
    pub biomes: &'a [String],
    pub structures: &'a [String],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioCatalog {
    pub events: Vec<SoundEvent>,
    pub patches: Vec<SoundPatch>,
    pub materials: Vec<AcousticMaterial>,
    pub material_by_block: Vec<u8>,
    pub zones: Vec<AudioZone>,
    pub trigger_boxes: HashMap<u32, Vec<AudioTriggerBox>>,
    custom_events: HashMap<String, AudioEventId>,
    event_by_name: HashMap<String, u32>,
    event_by_key: HashMap<(AudioEventId, u32), (u32, u8)>,
    zone_by_name: HashMap<String, u32>,
}

#[derive(Deserialize)]
struct TriggerBoxOwner {
    #[serde(default)]
    trigger_boxes: Vec<TriggerBoxDocument>,
}

struct SourceNames<'a> {
    assets: HashMap<&'a str, u32>,
    patches: HashMap<&'a str, u32>,
}

impl AudioEventKind {
    pub const ALL: [Self; 30] = [
        Self::BlockStep,
        Self::BlockBreak,
        Self::BlockPlace,
        Self::BlockHit,
        Self::BlockCollapse,
        Self::BlockInteract,
        Self::MobIdle,
        Self::MobWalk,
        Self::MobGraze,
        Self::MobFlee,
        Self::MobChase,
        Self::MobAttack,
        Self::MobDrink,
        Self::MobSleep,
        Self::MobHurt,
        Self::MobDeath,
        Self::MobAmbient,
        Self::MobAnimationStart,
        Self::MobAnimationMarker,
        Self::FluidEnter,
        Self::FluidExit,
        Self::FluidSubmerge,
        Self::FluidEmerge,
        Self::FluidFlow,
        Self::WindGust,
        Self::WindFoliageRustle,
        Self::WindApertureWhistle,
        Self::ZoneEnter,
        Self::ZoneExit,
        Self::UiAction,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::BlockStep => "block.step",
            Self::BlockBreak => "block.break",
            Self::BlockPlace => "block.place",
            Self::BlockHit => "block.hit",
            Self::BlockCollapse => "block.collapse",
            Self::BlockInteract => "block.interact",
            Self::MobIdle => "mob.action.idle",
            Self::MobWalk => "mob.action.walk",
            Self::MobGraze => "mob.action.graze",
            Self::MobFlee => "mob.action.flee",
            Self::MobChase => "mob.action.chase",
            Self::MobAttack => "mob.action.attack",
            Self::MobDrink => "mob.action.drink",
            Self::MobSleep => "mob.action.sleep",
            Self::MobHurt => "mob.action.hurt",
            Self::MobDeath => "mob.action.death",
            Self::MobAmbient => "mob.action.ambient",
            Self::MobAnimationStart => "mob.anim.start",
            Self::MobAnimationMarker => "mob.anim.marker",
            Self::FluidEnter => "fluid.enter",
            Self::FluidExit => "fluid.exit",
            Self::FluidSubmerge => "fluid.submerge",
            Self::FluidEmerge => "fluid.emerge",
            Self::FluidFlow => "fluid.flow",
            Self::WindGust => "wind.gust",
            Self::WindFoliageRustle => "wind.foliage_rustle",
            Self::WindApertureWhistle => "wind.aperture_whistle",
            Self::ZoneEnter => "zone.enter",
            Self::ZoneExit => "zone.exit",
            Self::UiAction => "ui.action",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    pub const fn id(self) -> AudioEventId {
        AudioEventId(self as u32)
    }

    pub const fn target_domain(self) -> AudioTargetDomain {
        match self {
            Self::BlockStep
            | Self::BlockBreak
            | Self::BlockPlace
            | Self::BlockHit
            | Self::BlockCollapse
            | Self::BlockInteract
            | Self::WindFoliageRustle
            | Self::WindApertureWhistle => AudioTargetDomain::Block,
            Self::MobIdle
            | Self::MobWalk
            | Self::MobGraze
            | Self::MobFlee
            | Self::MobChase
            | Self::MobAttack
            | Self::MobDrink
            | Self::MobSleep
            | Self::MobHurt
            | Self::MobDeath
            | Self::MobAmbient
            | Self::MobAnimationStart
            | Self::MobAnimationMarker => AudioTargetDomain::Mob,
            Self::FluidEnter
            | Self::FluidExit
            | Self::FluidSubmerge
            | Self::FluidEmerge
            | Self::FluidFlow => AudioTargetDomain::Fluid,
            Self::WindGust | Self::ZoneEnter | Self::ZoneExit | Self::UiAction => {
                AudioTargetDomain::None
            }
        }
    }
}

impl AudioCategory {
    pub const ALL: [Self; AUDIO_CATEGORY_COUNT] = [
        Self::Ambience,
        Self::Effects,
        Self::Mobs,
        Self::Music,
        Self::Ui,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Ambience => "ambience",
            Self::Effects => "effects",
            Self::Mobs => "mobs",
            Self::Music => "music",
            Self::Ui => "ui",
        }
    }
}

impl Default for AcousticMaterial {
    fn default() -> Self {
        Self {
            absorption: 0.2,
            transmission: 0.15,
            lowpass_hz: 900.0,
            reflectivity: 0.8,
        }
    }
}

impl AudioCatalog {
    pub fn compile(sources: &AudioSources<'_>, names: &AudioNames<'_>) -> Result<Self, AudioError> {
        let mut catalog = Self {
            materials: vec![AcousticMaterial::default()],
            material_by_block: vec![0; names.blocks.len()],
            ..Self::default()
        };
        let source_names = catalog.compile_patches(sources)?;
        catalog.compile_events(sources.events, &source_names, names)?;
        catalog.compile_materials(sources.materials, names)?;
        catalog.compile_zones(sources.zones, &source_names, names)?;
        catalog.compile_trigger_boxes(sources.structure_properties, names)?;
        Ok(catalog)
    }

    pub fn event_id(&self, name: &str) -> Option<AudioEventId> {
        AudioEventKind::from_name(name)
            .map(AudioEventKind::id)
            .or_else(|| self.custom_events.get(name).copied())
    }

    pub fn resolve(&self, event: AudioEventId, target: u32) -> Option<u32> {
        self.event_by_key
            .get(&(event, target))
            .or_else(|| self.event_by_key.get(&(event, AUDIO_ANY_TARGET)))
            .map(|&(index, _)| index)
    }

    pub fn has_event(&self, event: AudioEventId) -> bool {
        self.event_by_key.keys().any(|&(key, _)| key == event)
    }

    pub fn sound_index(&self, name: &str) -> Option<u32> {
        self.event_by_name.get(name).copied()
    }

    pub fn zone_index(&self, name: &str) -> Option<u32> {
        self.zone_by_name.get(name).copied()
    }

    pub fn material_of(&self, block_id: u32) -> AcousticMaterial {
        let index = self
            .material_by_block
            .get(block_id as usize)
            .copied()
            .unwrap_or(0);
        self.materials
            .get(index as usize)
            .copied()
            .unwrap_or_default()
    }

    fn compile_patches<'a>(
        &mut self,
        sources: &AudioSources<'a>,
    ) -> Result<SourceNames<'a>, AudioError> {
        let mut patches = HashMap::with_capacity(sources.patches.len());
        for (name, json_source) in sources.patches {
            let patch = parse_sound_patch(name, json_source)?;
            patches.insert(name.as_str(), self.patches.len() as u32);
            self.patches.push(patch);
        }
        let assets = sources
            .asset_names
            .iter()
            .enumerate()
            .map(|(index, name)| (name.as_str(), index as u32))
            .collect();
        Ok(SourceNames { assets, patches })
    }

    fn compile_events(
        &mut self,
        events: &[(String, String)],
        source_names: &SourceNames<'_>,
        names: &AudioNames<'_>,
    ) -> Result<(), AudioError> {
        for (name, json_source) in events {
            let document = parse_sound_event(name, json_source)?;
            let index = self.events.len() as u32;
            let layers = document
                .layers
                .iter()
                .map(|layer| {
                    Ok(SoundLayer {
                        source: source_names.resolve(
                            name,
                            layer.asset.as_deref(),
                            layer.patch.as_deref(),
                        )?,
                        gain: layer.gain,
                        pitch: layer.pitch,
                    })
                })
                .collect::<Result<Vec<_>, AudioError>>()?;
            self.events.push(SoundEvent {
                name: name.clone(),
                layers,
                selection: document.selection,
                category: document.category,
                gain: document.gain,
                gain_jitter: document.gain_jitter,
                pitch: document.pitch,
                pitch_jitter: document.pitch_jitter,
                cooldown_seconds: document.cooldown_ms as f32 / 1000.0,
                priority: document.priority,
                radius: document.radius,
            });
            self.event_by_name.insert(name.clone(), index);
            self.bind_targets(name, &document, index, names)?;
        }
        Ok(())
    }

    fn bind_targets(
        &mut self,
        owner: &str,
        document: &SoundEventDocument,
        index: u32,
        names: &AudioNames<'_>,
    ) -> Result<(), AudioError> {
        let kind = AudioEventKind::from_name(&document.event);
        let event = self.intern_event(&document.event);
        if document.targets.is_empty() {
            self.bind((event, AUDIO_ANY_TARGET), index, DEFAULT_RANK);
            return Ok(());
        }
        let domain = kind.map_or(AudioTargetDomain::None, AudioEventKind::target_domain);
        for target in &document.targets {
            match domain {
                AudioTargetDomain::Block => {
                    let rank = if target.starts_with('#') {
                        TAG_RANK
                    } else {
                        DIRECT_RANK
                    };
                    for block in resolve_blocks(owner, target, names)? {
                        self.bind((event, block), index, rank);
                    }
                }
                AudioTargetDomain::Mob => {
                    let mob = position_of(owner, "mob", target, names.mobs)?;
                    self.bind((event, mob), index, DIRECT_RANK);
                }
                AudioTargetDomain::Fluid => {
                    let fluid = position_of(owner, "fluido", target, names.fluids)?;
                    self.bind((event, fluid), index, DIRECT_RANK);
                }
                AudioTargetDomain::None => {
                    return Err(AudioError::UnexpectedTarget {
                        owner: owner.to_owned(),
                        event: document.event.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    fn bind(&mut self, key: (AudioEventId, u32), index: u32, rank: u8) {
        let entry = self.event_by_key.entry(key).or_insert((index, rank));
        if rank >= entry.1 {
            *entry = (index, rank);
        }
    }

    fn intern_event(&mut self, name: &str) -> AudioEventId {
        if let Some(kind) = AudioEventKind::from_name(name) {
            return kind.id();
        }
        let next = AudioEventId((AudioEventKind::ALL.len() + self.custom_events.len()) as u32);
        *self.custom_events.entry(name.to_owned()).or_insert(next)
    }

    fn compile_materials(
        &mut self,
        materials: &[(String, String)],
        names: &AudioNames<'_>,
    ) -> Result<(), AudioError> {
        if materials.len() >= ACOUSTIC_MATERIAL_LIMIT {
            return Err(AudioError::TooMany {
                owner: "sounds/materials".to_owned(),
                what: "materiais acusticos",
                limit: ACOUSTIC_MATERIAL_LIMIT - 1,
            });
        }
        let mut ranks = vec![DEFAULT_RANK; names.blocks.len()];
        for (name, json_source) in materials {
            let document = parse_acoustic_material(name, json_source)?;
            let index = self.materials.len() as u8;
            self.materials.push(AcousticMaterial {
                absorption: document.absorption,
                transmission: document.transmission,
                lowpass_hz: document.lowpass_hz,
                reflectivity: document.reflectivity,
            });
            for target in &document.blocks {
                let rank = if target.starts_with('#') {
                    TAG_RANK
                } else {
                    DIRECT_RANK
                };
                for block in resolve_blocks(name, target, names)? {
                    if rank >= ranks[block as usize] {
                        ranks[block as usize] = rank;
                        self.material_by_block[block as usize] = index;
                    }
                }
            }
        }
        Ok(())
    }

    fn compile_zones(
        &mut self,
        zones: &[(String, String)],
        source_names: &SourceNames<'_>,
        names: &AudioNames<'_>,
    ) -> Result<(), AudioError> {
        for (name, json_source) in zones {
            let document = parse_audio_zone(name, json_source)?;
            let layers = document
                .layers
                .iter()
                .map(|layer| {
                    Ok(ZoneLayer {
                        source: source_names.resolve(
                            name,
                            layer.asset.as_deref(),
                            layer.patch.as_deref(),
                        )?,
                        gain: layer.gain,
                        pitch: layer.pitch,
                        pitch_jitter: layer.pitch_jitter,
                        interval_seconds: layer.interval_seconds,
                        wind: layer.wind,
                        time_of_day: layer.time_of_day,
                    })
                })
                .collect::<Result<Vec<_>, AudioError>>()?;
            let zone = AudioZone {
                name: name.clone(),
                biomes: resolve_names(name, "bioma", &document.condition.biomes, names.biomes)?,
                structures: resolve_names(
                    name,
                    "estrutura",
                    &document.condition.structures,
                    names.structures,
                )?,
                underground: document.condition.underground,
                underwater: document.condition.underwater,
                time_of_day: document.condition.time_of_day,
                trigger_only: document.condition.trigger_only,
                priority: document.priority,
                blend: document.blend,
                category: document.category,
                fade_seconds: document.fade_seconds,
                fade_blocks: document.fade_blocks,
                layers,
                on_enter: self.resolve_sound(name, document.on_enter.as_deref())?,
                on_exit: self.resolve_sound(name, document.on_exit.as_deref())?,
            };
            self.zone_by_name
                .insert(name.clone(), self.zones.len() as u32);
            self.zones.push(zone);
        }
        Ok(())
    }

    fn compile_trigger_boxes(
        &mut self,
        structure_properties: &[(String, String)],
        names: &AudioNames<'_>,
    ) -> Result<(), AudioError> {
        for (name, json_source) in structure_properties {
            let documents = parse_trigger_boxes(name, json_source)?;
            if documents.is_empty() {
                continue;
            }
            let structure = position_of(name, "estrutura", name, names.structures)?;
            let boxes = documents
                .iter()
                .map(|document| {
                    let zone = document
                        .zone
                        .as_deref()
                        .map(|zone_name| {
                            self.zone_index(zone_name)
                                .ok_or_else(|| unknown(name, "zona de audio", zone_name))
                        })
                        .transpose()?;
                    Ok(AudioTriggerBox {
                        min: document.min,
                        max: document.max,
                        zone,
                        on_enter: self.resolve_sound(name, document.on_enter.as_deref())?,
                        on_exit: self.resolve_sound(name, document.on_exit.as_deref())?,
                        priority: document.priority,
                        fade_blocks: document.fade_blocks,
                    })
                })
                .collect::<Result<Vec<_>, AudioError>>()?;
            self.trigger_boxes.insert(structure, boxes);
        }
        Ok(())
    }

    fn resolve_sound(&self, owner: &str, name: Option<&str>) -> Result<Option<u32>, AudioError> {
        name.map(|sound| {
            self.sound_index(sound)
                .ok_or_else(|| unknown(owner, "som", sound))
        })
        .transpose()
    }
}

impl SourceNames<'_> {
    fn resolve(
        &self,
        owner: &str,
        asset: Option<&str>,
        patch: Option<&str>,
    ) -> Result<SoundSource, AudioError> {
        match (asset, patch) {
            (Some(name), None) => self
                .assets
                .get(name)
                .map(|&index| SoundSource::Asset(index))
                .ok_or_else(|| unknown(owner, "amostra", name)),
            (None, Some(name)) => self
                .patches
                .get(name)
                .map(|&index| SoundSource::Patch(index))
                .ok_or_else(|| unknown(owner, "patch", name)),
            _ => Err(AudioError::AmbiguousSource {
                owner: owner.to_owned(),
            }),
        }
    }
}

pub fn audio_entry_kind(logical_path: &str) -> Option<VmodEntryKind> {
    let relative = logical_path.strip_prefix("sounds/")?;
    if relative.starts_with("assets/") {
        return relative
            .ends_with(".ogg")
            .then_some(VmodEntryKind::SoundAssetOgg);
    }
    if !relative.ends_with(".json") {
        return None;
    }
    Some(match relative.split_once('/').map(|(folder, _)| folder) {
        Some("materials") => VmodEntryKind::AcousticMaterialJson,
        Some("patches") => VmodEntryKind::SoundPatchJson,
        Some("zones") => VmodEntryKind::AudioZoneJson,
        _ => VmodEntryKind::SoundJson,
    })
}

pub fn audio_entry_name(kind: VmodEntryKind, logical_path: &str) -> &str {
    let (prefix, suffix) = match kind {
        VmodEntryKind::AcousticMaterialJson => ("sounds/materials/", ".json"),
        VmodEntryKind::SoundPatchJson => ("sounds/patches/", ".json"),
        VmodEntryKind::AudioZoneJson => ("sounds/zones/", ".json"),
        VmodEntryKind::SoundAssetOgg => ("sounds/assets/", ".ogg"),
        _ => ("sounds/", ".json"),
    };
    let relative = logical_path.strip_prefix(prefix).unwrap_or(logical_path);
    relative.strip_suffix(suffix).unwrap_or(relative)
}

pub fn validate_audio_entry(
    kind: VmodEntryKind,
    logical_path: &str,
    data: &[u8],
) -> Result<(), AudioError> {
    if kind == VmodEntryKind::SoundAssetOgg {
        return if is_ogg_vorbis(data) {
            Ok(())
        } else {
            Err(AudioError::InvalidSample {
                owner: logical_path.to_owned(),
            })
        };
    }
    let json_source = std::str::from_utf8(data).map_err(|error| AudioError::Json {
        owner: logical_path.to_owned(),
        message: error.to_string(),
    })?;
    match kind {
        VmodEntryKind::SoundJson => parse_sound_event(logical_path, json_source).map(|_| ()),
        VmodEntryKind::AcousticMaterialJson => {
            parse_acoustic_material(logical_path, json_source).map(|_| ())
        }
        VmodEntryKind::SoundPatchJson => parse_sound_patch(logical_path, json_source).map(|_| ()),
        VmodEntryKind::AudioZoneJson => parse_audio_zone(logical_path, json_source).map(|_| ()),
        _ => Ok(()),
    }
}

pub fn is_ogg_vorbis(data: &[u8]) -> bool {
    data.starts_with(OGG_MAGIC)
        && data[..data.len().min(OGG_FIRST_PAGE_BYTES)]
            .windows(VORBIS_IDENTIFICATION.len())
            .any(|window| window == VORBIS_IDENTIFICATION)
}

pub fn parse_sound_event(owner: &str, json_source: &str) -> Result<SoundEventDocument, AudioError> {
    let document: SoundEventDocument = parse_json(owner, json_source)?;
    if document.event.is_empty() {
        return Err(empty(owner, "event"));
    }
    if AudioEventKind::from_name(&document.event).is_none() && !document.event.contains(':') {
        return Err(unknown(owner, "evento", &document.event));
    }
    check_layer_count(owner, document.layers.len(), true)?;
    if document.targets.len() > AUDIO_TARGETS_PER_EVENT {
        return Err(AudioError::TooMany {
            owner: owner.to_owned(),
            what: "alvos",
            limit: AUDIO_TARGETS_PER_EVENT,
        });
    }
    for layer in &document.layers {
        check_source(owner, layer.asset.as_deref(), layer.patch.as_deref())?;
        check_gain_and_pitch(owner, layer.gain, layer.pitch)?;
    }
    check_gain_and_pitch(owner, document.gain, document.pitch)?;
    check_range(owner, "gain_jitter", &[document.gain_jitter], 0.0, 1.0)?;
    check_range(owner, "pitch_jitter", &[document.pitch_jitter], 0.0, 1.0)?;
    check_range(owner, "radius", &[document.radius], 1.0, AUDIO_RADIUS_LIMIT)?;
    Ok(document)
}

pub fn parse_acoustic_material(
    owner: &str,
    json_source: &str,
) -> Result<AcousticMaterialDocument, AudioError> {
    let document: AcousticMaterialDocument = parse_json(owner, json_source)?;
    if document.blocks.is_empty() {
        return Err(empty(owner, "blocks"));
    }
    check_range(owner, "absorption", &[document.absorption], 0.0, 1.0)?;
    check_range(owner, "transmission", &[document.transmission], 0.0, 1.0)?;
    check_range(owner, "reflectivity", &[document.reflectivity], 0.0, 1.0)?;
    check_frequency(owner, "lowpass_hz", &[document.lowpass_hz])?;
    Ok(document)
}

pub fn parse_sound_patch(owner: &str, json_source: &str) -> Result<SoundPatch, AudioError> {
    let patch: SoundPatch = parse_json(owner, json_source)?;
    match &patch {
        SoundPatch::Modal(modal) => validate_modal(owner, modal)?,
        SoundPatch::Noise(noise) => validate_noise(owner, noise)?,
        SoundPatch::Granular(granular) => validate_granular(owner, granular)?,
    }
    Ok(patch)
}

pub fn parse_audio_zone(owner: &str, json_source: &str) -> Result<AudioZoneDocument, AudioError> {
    let document: AudioZoneDocument = parse_json(owner, json_source)?;
    check_layer_count(owner, document.layers.len(), false)?;
    for layer in &document.layers {
        check_source(owner, layer.asset.as_deref(), layer.patch.as_deref())?;
        check_gain_and_pitch(owner, layer.gain, layer.pitch)?;
        check_range(owner, "pitch_jitter", &[layer.pitch_jitter], 0.0, 1.0)?;
        check_range(owner, "wind", &[layer.wind], 0.0, 1.0)?;
        if let Some(interval) = layer.interval_seconds {
            check_ordered(owner, "interval_seconds", interval)?;
            check_range(
                owner,
                "interval_seconds",
                &interval,
                0.5,
                AUDIO_SECONDS_LIMIT,
            )?;
        }
        check_day_range(owner, layer.time_of_day)?;
    }
    check_day_range(owner, document.condition.time_of_day)?;
    check_range(owner, "fade_seconds", &[document.fade_seconds], 0.0, 60.0)?;
    check_range(owner, "fade_blocks", &[document.fade_blocks], 0.0, 32.0)?;
    Ok(document)
}

pub fn parse_trigger_boxes(
    owner: &str,
    json_source: &str,
) -> Result<Vec<TriggerBoxDocument>, AudioError> {
    if !json_source.contains("\"trigger_boxes\"") {
        return Ok(Vec::new());
    }
    let parsed: TriggerBoxOwner = parse_json(owner, json_source)?;
    if parsed.trigger_boxes.len() > TRIGGER_BOXES_PER_STRUCTURE {
        return Err(AudioError::TooMany {
            owner: owner.to_owned(),
            what: "caixas de trigger",
            limit: TRIGGER_BOXES_PER_STRUCTURE,
        });
    }
    let limit = TRIGGER_COORDINATE_LIMIT as f32;
    for trigger_box in &parsed.trigger_boxes {
        check_range(
            owner,
            "trigger_boxes",
            &trigger_box.min.map(|axis| axis as f32),
            -limit,
            limit,
        )?;
        check_range(
            owner,
            "trigger_boxes",
            &trigger_box.max.map(|axis| axis as f32),
            -limit,
            limit,
        )?;
        if (0..3).any(|axis| trigger_box.min[axis] > trigger_box.max[axis]) {
            return Err(AudioError::InvertedRange {
                owner: owner.to_owned(),
                field: "trigger_boxes",
            });
        }
        check_range(owner, "fade_blocks", &[trigger_box.fade_blocks], 0.0, 32.0)?;
    }
    Ok(parsed.trigger_boxes)
}

fn parse_json<Document: DeserializeOwned>(
    owner: &str,
    json_source: &str,
) -> Result<Document, AudioError> {
    serde_json::from_str(json_source).map_err(|error| AudioError::Json {
        owner: owner.to_owned(),
        message: error.to_string(),
    })
}

fn validate_modal(owner: &str, patch: &ModalPatch) -> Result<(), AudioError> {
    if patch.modes.is_empty() && patch.transient_gain <= 0.0 {
        return Err(empty(owner, "modes"));
    }
    if patch.modes.len() > MODAL_MODE_LIMIT {
        return Err(AudioError::TooMany {
            owner: owner.to_owned(),
            what: "modos",
            limit: MODAL_MODE_LIMIT,
        });
    }
    for mode in &patch.modes {
        check_frequency(owner, "frequency", &[mode.frequency])?;
        check_range(owner, "decay_seconds", &[mode.decay_seconds], 0.001, 10.0)?;
        check_range(owner, "gain", &[mode.gain], 0.0, AUDIO_GAIN_LIMIT)?;
    }
    check_range(
        owner,
        "transient_gain",
        &[patch.transient_gain],
        0.0,
        AUDIO_GAIN_LIMIT,
    )?;
    check_range(
        owner,
        "transient_seconds",
        &[patch.transient_seconds],
        0.001,
        2.0,
    )?;
    check_frequency(owner, "transient_lowpass_hz", &[patch.transient_lowpass_hz])
}

fn validate_noise(owner: &str, patch: &NoisePatch) -> Result<(), AudioError> {
    check_frequency(owner, "lowpass_hz", &[patch.lowpass_hz])?;
    check_frequency(owner, "highpass_hz", &[patch.highpass_hz])?;
    check_range(owner, "modulation_hz", &[patch.modulation_hz], 0.0, 40.0)?;
    check_range(
        owner,
        "modulation_depth",
        &[patch.modulation_depth],
        0.0,
        1.0,
    )?;
    check_range(owner, "attack_seconds", &[patch.attack_seconds], 0.0, 10.0)?;
    check_range(
        owner,
        "duration_seconds",
        &[patch.duration_seconds],
        0.0,
        AUDIO_SECONDS_LIMIT,
    )
}

fn validate_granular(owner: &str, patch: &GranularPatch) -> Result<(), AudioError> {
    check_range(
        owner,
        "grains_per_second",
        &[patch.grains_per_second],
        0.1,
        400.0,
    )?;
    check_ordered(owner, "grain_seconds", patch.grain_seconds)?;
    check_range(owner, "grain_seconds", &patch.grain_seconds, 0.001, 1.0)?;
    check_ordered(owner, "frequency_hz", patch.frequency_hz)?;
    check_frequency(owner, "frequency_hz", &patch.frequency_hz)?;
    check_range(owner, "noise", &[patch.noise], 0.0, 1.0)?;
    check_range(owner, "glide", &[patch.glide], -2.0, 2.0)?;
    check_range(
        owner,
        "duration_seconds",
        &[patch.duration_seconds],
        0.0,
        AUDIO_SECONDS_LIMIT,
    )
}

fn check_layer_count(owner: &str, count: usize, required: bool) -> Result<(), AudioError> {
    if required && count == 0 {
        return Err(empty(owner, "layers"));
    }
    if count > AUDIO_LAYERS_PER_RESOURCE {
        return Err(AudioError::TooMany {
            owner: owner.to_owned(),
            what: "camadas",
            limit: AUDIO_LAYERS_PER_RESOURCE,
        });
    }
    Ok(())
}

fn check_source(owner: &str, asset: Option<&str>, patch: Option<&str>) -> Result<(), AudioError> {
    if asset.is_some() == patch.is_some() {
        return Err(AudioError::AmbiguousSource {
            owner: owner.to_owned(),
        });
    }
    Ok(())
}

fn check_gain_and_pitch(owner: &str, gain: f32, pitch: f32) -> Result<(), AudioError> {
    check_range(owner, "gain", &[gain], 0.0, AUDIO_GAIN_LIMIT)?;
    check_range(
        owner,
        "pitch",
        &[pitch],
        AUDIO_PITCH_MINIMUM,
        AUDIO_PITCH_MAXIMUM,
    )
}

fn check_frequency(owner: &str, field: &'static str, values: &[f32]) -> Result<(), AudioError> {
    check_range(
        owner,
        field,
        values,
        AUDIO_FREQUENCY_MINIMUM,
        AUDIO_FREQUENCY_MAXIMUM,
    )
}

fn check_day_range(owner: &str, range: Option<DayRange>) -> Result<(), AudioError> {
    range.map_or(Ok(()), |range| {
        check_range(owner, "time_of_day", &[range.from, range.to], 0.0, 1.0)
    })
}

fn check_ordered(owner: &str, field: &'static str, range: [f32; 2]) -> Result<(), AudioError> {
    if range[0] > range[1] {
        return Err(AudioError::InvertedRange {
            owner: owner.to_owned(),
            field,
        });
    }
    Ok(())
}

fn check_range(
    owner: &str,
    field: &'static str,
    values: &[f32],
    minimum: f32,
    maximum: f32,
) -> Result<(), AudioError> {
    if values
        .iter()
        .all(|value| value.is_finite() && (minimum..=maximum).contains(value))
    {
        Ok(())
    } else {
        Err(AudioError::OutOfRange {
            owner: owner.to_owned(),
            field,
            minimum,
            maximum,
        })
    }
}

fn resolve_blocks(
    owner: &str,
    target: &str,
    names: &AudioNames<'_>,
) -> Result<Vec<u32>, AudioError> {
    let Some(tag) = target.strip_prefix('#') else {
        return position_of(owner, "bloco", target, names.blocks).map(|index| vec![index]);
    };
    let tagged: HashSet<&str> = names
        .block_tags
        .iter()
        .filter(|entry| entry.tag_name == tag)
        .map(|entry| entry.block_name.as_str())
        .collect();
    if tagged.is_empty() {
        return Err(unknown(owner, "tag de bloco", target));
    }
    Ok(names
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| tagged.contains(block.as_str()))
        .map(|(index, _)| index as u32)
        .collect())
}

fn resolve_names(
    owner: &str,
    what: &'static str,
    requested: &[String],
    available: &[String],
) -> Result<Vec<u32>, AudioError> {
    requested
        .iter()
        .map(|name| position_of(owner, what, name, available))
        .collect()
}

fn position_of(
    owner: &str,
    what: &'static str,
    name: &str,
    available: &[String],
) -> Result<u32, AudioError> {
    available
        .iter()
        .position(|candidate| candidate == name)
        .map(|index| index as u32)
        .ok_or_else(|| unknown(owner, what, name))
}

fn unknown(owner: &str, what: &'static str, name: &str) -> AudioError {
    AudioError::UnknownReference {
        owner: owner.to_owned(),
        what,
        name: name.to_owned(),
    }
}

fn empty(owner: &str, field: &'static str) -> AudioError {
    AudioError::Empty {
        owner: owner.to_owned(),
        field,
    }
}

const fn default_unit() -> f32 {
    1.0
}

const fn default_priority() -> u8 {
    50
}

const fn default_radius() -> f32 {
    24.0
}

const fn default_transient_seconds() -> f32 {
    0.02
}

const fn default_transient_lowpass() -> f32 {
    6000.0
}

const fn default_highpass() -> f32 {
    20.0
}

const fn default_fade_seconds() -> f32 {
    3.0
}

const fn default_fade_blocks() -> f32 {
    2.0
}

const fn default_zone_category() -> AudioCategory {
    AudioCategory::Ambience
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, json_source: &str) -> (String, String) {
        (name.to_owned(), json_source.to_owned())
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn tag(tag_name: &str, block_name: &str) -> VpackBlockTag {
        VpackBlockTag {
            tag_name: tag_name.to_owned(),
            block_name: block_name.to_owned(),
        }
    }

    fn compile(
        events: &[(String, String)],
        materials: &[(String, String)],
        zones: &[(String, String)],
        structure_properties: &[(String, String)],
    ) -> Result<AudioCatalog, AudioError> {
        AudioCatalog::compile(
            &AudioSources {
                events,
                materials,
                patches: &[entry(
                    "core:toc",
                    r#"{"kind":"modal","modes":[{"frequency":200,"decay_seconds":0.1,"gain":1}]}"#,
                )],
                zones,
                asset_names: &strings(&["core:passo"]),
                structure_properties,
            },
            &AudioNames {
                blocks: &strings(&["core:air", "core:stone", "core:grass", "core:glass"]),
                block_tags: &[
                    tag("core:solid", "core:stone"),
                    tag("core:solid", "core:glass"),
                ],
                mobs: &strings(&["core:deer"]),
                fluids: &strings(&["core:empty", "core:water"]),
                biomes: &strings(&["core:forest", "core:cave"]),
                structures: &strings(&["core:ruin"]),
            },
        )
    }

    #[test]
    fn sounds_format_resolves_target_then_tag_then_default() {
        let events = [
            entry(
                "core:vidro",
                r##"{"event":"block.break","targets":["core:glass"],"layers":[{"asset":"core:passo"}]}"##,
            ),
            entry(
                "core:solido",
                r##"{"event":"block.break","targets":["#core:solid"],"layers":[{"patch":"core:toc"}]}"##,
            ),
            entry(
                "core:padrao",
                r##"{"event":"block.break","layers":[{"patch":"core:toc"}]}"##,
            ),
        ];
        let catalog = compile(&events, &[], &[], &[]).expect("catalogo valido");
        let event = AudioEventKind::BlockBreak.id();
        assert_eq!(catalog.resolve(event, 3), Some(0));
        assert_eq!(catalog.resolve(event, 1), Some(1));
        assert_eq!(catalog.resolve(event, 2), Some(2));
        assert_eq!(catalog.resolve(AudioEventKind::BlockStep.id(), 1), None);
    }

    #[test]
    fn sounds_format_interns_custom_events_and_rejects_their_targets() {
        let catalog = compile(
            &[entry(
                "mod:sino",
                r#"{"event":"mod:sino_tocou","layers":[{"patch":"core:toc"}]}"#,
            )],
            &[],
            &[],
            &[],
        )
        .expect("evento de mod valido");
        let event = catalog
            .event_id("mod:sino_tocou")
            .expect("evento conhecido");
        assert!(event.0 >= AudioEventKind::ALL.len() as u32);
        assert_eq!(catalog.resolve(event, AUDIO_ANY_TARGET), Some(0));
        let error = compile(
            &[entry(
                "mod:sino",
                r#"{"event":"mod:sino_tocou","targets":["core:stone"],"layers":[{"patch":"core:toc"}]}"#,
            )],
            &[],
            &[],
            &[],
        );
        assert!(matches!(error, Err(AudioError::UnexpectedTarget { .. })));
    }

    #[test]
    fn sounds_format_material_override_beats_tag() {
        let catalog = compile(
            &[],
            &[
                entry(
                    "core:vidro",
                    r##"{"blocks":["core:glass"],"absorption":0.05,"transmission":0.5,"lowpass_hz":4000,"reflectivity":0.95}"##,
                ),
                entry(
                    "core:pedra",
                    r##"{"blocks":["#core:solid"],"absorption":0.02,"transmission":0.05,"lowpass_hz":400,"reflectivity":0.9}"##,
                ),
            ],
            &[],
            &[],
        )
        .expect("materiais validos");
        assert_eq!(catalog.material_of(3).lowpass_hz, 4000.0);
        assert_eq!(catalog.material_of(1).lowpass_hz, 400.0);
        assert_eq!(catalog.material_of(2), AcousticMaterial::default());
    }

    #[test]
    fn sounds_format_links_zones_and_trigger_boxes() {
        let catalog = compile(
            &[entry(
                "core:chegada",
                r#"{"event":"zone.enter","layers":[{"patch":"core:toc"}]}"#,
            )],
            &[],
            &[entry(
                "core:caverna",
                r#"{"match":{"underground":true,"biomes":["core:cave"]},"priority":10,"layers":[{"asset":"core:passo","interval_seconds":[5,10]}],"on_enter":"core:chegada"}"#,
            )],
            &[entry(
                "core:ruin",
                r#"{"name":"core:ruin","trigger_boxes":[{"min":[0,0,0],"max":[3,4,5],"zone":"core:caverna","priority":2}]}"#,
            )],
        )
        .expect("zonas validas");
        assert_eq!(catalog.zones[0].biomes, vec![1]);
        assert_eq!(catalog.zones[0].on_enter, Some(0));
        assert_eq!(catalog.trigger_boxes[&0][0].zone, Some(0));
    }

    #[test]
    fn sounds_format_maps_paths_to_entry_kinds_and_names() {
        for (path, kind, name) in [
            (
                "sounds/passos/grama.json",
                VmodEntryKind::SoundJson,
                "passos/grama",
            ),
            (
                "sounds/materials/pedra.json",
                VmodEntryKind::AcousticMaterialJson,
                "pedra",
            ),
            (
                "sounds/patches/toc.json",
                VmodEntryKind::SoundPatchJson,
                "toc",
            ),
            (
                "sounds/zones/gruta.json",
                VmodEntryKind::AudioZoneJson,
                "gruta",
            ),
            (
                "sounds/assets/aves/sabia.ogg",
                VmodEntryKind::SoundAssetOgg,
                "aves/sabia",
            ),
        ] {
            assert_eq!(audio_entry_kind(path), Some(kind));
            assert_eq!(audio_entry_name(kind, path), name);
        }
        assert_eq!(audio_entry_kind("sounds/CREDITOS.md"), None);
        assert_eq!(audio_entry_kind("sounds/assets/ruido.wav"), None);
        assert_eq!(audio_entry_kind("blocks/pedra.json"), None);
        assert!(!is_ogg_vorbis(b"OggS"));
    }

    #[test]
    fn sounds_format_rejects_invalid_documents() {
        assert!(matches!(
            parse_sound_event("x", r#"{"event":"block.stepp","layers":[{"patch":"a"}]}"#),
            Err(AudioError::UnknownReference { .. })
        ));
        assert!(matches!(
            parse_sound_event("x", r#"{"event":"block.step","layers":[{}]}"#),
            Err(AudioError::AmbiguousSource { .. })
        ));
        assert!(matches!(
            parse_sound_event("x", r#"{"event":"block.step","layers":[]}"#),
            Err(AudioError::Empty { .. })
        ));
        assert!(matches!(
            parse_sound_patch(
                "x",
                r#"{"kind":"granular","grains_per_second":10,"grain_seconds":[0.2,0.1],"frequency_hz":[100,200]}"#
            ),
            Err(AudioError::InvertedRange { .. })
        ));
        assert!(matches!(
            parse_sound_patch("x", r#"{"kind":"noise","lowpass_hz":500,"extra":1}"#),
            Err(AudioError::Json { .. })
        ));
        assert!(matches!(
            parse_trigger_boxes("x", r#"{"trigger_boxes":[{"min":[2,0,0],"max":[1,0,0]}]}"#),
            Err(AudioError::InvertedRange { .. })
        ));
    }
}
