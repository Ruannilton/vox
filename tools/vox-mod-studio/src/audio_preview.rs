use std::sync::{Arc, Mutex, PoisonError};

use vox_audio::{
    AcousticEnvironment, AudioClip, FULL_BANDWIDTH_HZ, MixerHandle, OutputDevice, PatchVoice,
    VoiceParameters, VoiceRequest, VoiceSource, mixer_channel, open_output,
};
use vox_vpack::audio::{
    AcousticMaterial, AudioCategory, LayerSelection, NoiseColor, NoisePatch, SoundPatch,
    ZoneLayerDocument, parse_acoustic_material, parse_audio_zone, parse_sound_event,
    parse_sound_patch,
};

use crate::audio_model::{AudioAssetKind, find_audio_asset, find_sound_sample};
use crate::model::ModProject;

pub(crate) const WAVEFORM_COLUMNS: usize = 320;
const WAVEFORM_SAMPLE_RATE: u32 = 24_000;
const WAVEFORM_CHANNELS: usize = 2;
const WAVEFORM_BLOCK_FRAMES: usize = 480;
const WAVEFORM_SECONDS_LIMIT: f32 = 8.0;
const CLIP_CACHE_LIMIT: usize = 16;
const STOP_FADE_SECONDS: f32 = 0.05;
const PREVIEW_PRIORITY: u8 = 200;
const PREVIEW_REVERB_SEND: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewSpace {
    Open,
    Room,
    Cave,
    Underwater,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PreviewAcoustics {
    pub(crate) space: PreviewSpace,
    pub(crate) wall: Option<AcousticMaterial>,
}

#[derive(Clone, Debug)]
pub(crate) enum PreviewSource {
    Sample(Arc<[u8]>),
    Patch(SoundPatch),
}

#[derive(Clone, Debug)]
pub(crate) struct PreviewLayer {
    pub(crate) source: PreviewSource,
    pub(crate) gain: f32,
    pub(crate) pitch: f32,
    pub(crate) category: AudioCategory,
    pub(crate) is_looping: bool,
}

#[derive(Clone)]
pub(crate) struct ReadyLayer {
    source: ReadySource,
    gain: f32,
    pitch: f32,
    category: AudioCategory,
    is_looping: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PreviewWaveform {
    pub(crate) peaks: Vec<f32>,
    pub(crate) seconds: f32,
}

#[derive(Clone, Default)]
pub(crate) struct ClipCache(Arc<Mutex<Vec<CachedClip>>>);

#[derive(Default)]
pub(crate) struct AudioPreviewPlayer {
    output: Option<(OutputDevice, MixerHandle)>,
    started: u32,
}

#[derive(Clone)]
enum ReadySource {
    Clip(Arc<AudioClip>),
    Patch(SoundPatch),
}

struct CachedClip {
    data: Arc<[u8]>,
    clip: Arc<AudioClip>,
}

impl PreviewSpace {
    pub(crate) const ALL: [Self; 4] = [Self::Open, Self::Room, Self::Cave, Self::Underwater];

    fn environment(self) -> AcousticEnvironment {
        match self {
            Self::Open => AcousticEnvironment::default(),
            Self::Room => AcousticEnvironment {
                room_size: 8.0,
                reverb_seconds: 0.7,
                damping: 0.45,
                reverb_level: 0.45,
                underwater: 0.0,
            },
            Self::Cave => AcousticEnvironment {
                room_size: 45.0,
                reverb_seconds: 3.2,
                damping: 0.25,
                reverb_level: 0.8,
                underwater: 0.0,
            },
            Self::Underwater => AcousticEnvironment {
                room_size: 30.0,
                reverb_seconds: 0.9,
                damping: 0.7,
                reverb_level: 0.35,
                underwater: 1.0,
            },
        }
    }
}

impl PreviewAcoustics {
    fn parameters(&self, gain: f32) -> VoiceParameters {
        VoiceParameters {
            gain: gain * self.wall.map_or(1.0, |wall| wall.transmission),
            pan: 0.0,
            lowpass_hz: self.wall.map_or(FULL_BANDWIDTH_HZ, |wall| wall.lowpass_hz),
            reverb_send: if self.space == PreviewSpace::Open {
                0.0
            } else {
                PREVIEW_REVERB_SEND
            },
        }
    }
}

impl ReadyLayer {
    fn request(&self, acoustics: &PreviewAcoustics, sample_rate: u32, seed: u32) -> VoiceRequest {
        let source = match &self.source {
            ReadySource::Clip(clip) => VoiceSource::Clip {
                clip: Arc::clone(clip),
                looping: self.is_looping,
            },
            ReadySource::Patch(patch) => {
                VoiceSource::Patch(PatchVoice::new(patch, sample_rate, self.pitch, seed.max(1)))
            }
        };
        VoiceRequest {
            source,
            category: self.category,
            priority: PREVIEW_PRIORITY,
            pitch: self.pitch,
            positional: false,
            fade_in_seconds: 0.0,
            parameters: acoustics.parameters(self.gain),
        }
    }

    fn seconds(&self) -> f32 {
        match &self.source {
            ReadySource::Clip(clip) => clip.duration_seconds() / self.pitch.max(0.01),
            ReadySource::Patch(patch) => patch_seconds(patch),
        }
    }
}

impl ClipCache {
    fn decode(&self, data: &Arc<[u8]>) -> Result<Arc<AudioClip>, String> {
        let find = |clips: &Vec<CachedClip>| {
            clips
                .iter()
                .find(|cached| Arc::ptr_eq(&cached.data, data))
                .map(|cached| Arc::clone(&cached.clip))
        };
        if let Some(clip) = find(&self.0.lock().unwrap_or_else(PoisonError::into_inner)) {
            return Ok(clip);
        }
        let clip = AudioClip::decode(data)
            .map(Arc::new)
            .map_err(|error| error.to_string())?;
        let mut clips = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if clips.len() >= CLIP_CACHE_LIMIT {
            clips.remove(0);
        }
        clips.push(CachedClip {
            data: Arc::clone(data),
            clip: Arc::clone(&clip),
        });
        Ok(clip)
    }
}

impl AudioPreviewPlayer {
    pub(crate) fn play(
        &mut self,
        layers: &[ReadyLayer],
        acoustics: &PreviewAcoustics,
    ) -> Result<(), String> {
        self.stop();
        self.layer(layers, acoustics)
    }

    pub(crate) fn layer(
        &mut self,
        layers: &[ReadyLayer],
        acoustics: &PreviewAcoustics,
    ) -> Result<(), String> {
        if self
            .output
            .as_ref()
            .is_some_and(|(device, _)| device.is_lost())
        {
            self.output = None;
        }
        if self.output.is_none() {
            let output = open_output()
                .map_err(|error| format!("Não foi possível abrir a saída de som: {error}"))?;
            self.output = Some(output);
        }
        let Some((_, mixer)) = &mut self.output else {
            return Ok(());
        };
        mixer.set_environment(acoustics.space.environment());
        let sample_rate = mixer.sample_rate();
        for layer in layers {
            self.started = self.started.wrapping_add(1);
            mixer.start(layer.request(acoustics, sample_rate, self.started));
        }
        Ok(())
    }

    pub(crate) fn stop(&mut self) {
        if let Some((_, mixer)) = &mut self.output {
            mixer.stop_all(STOP_FADE_SECONDS);
        }
    }
}

pub(crate) fn preview_layers(
    project: &ModProject,
    index: usize,
    variation: u32,
) -> Result<Vec<PreviewLayer>, String> {
    let asset = project
        .sounds
        .get(index)
        .ok_or_else(|| "Escolha um som na lista".to_string())?;
    let (name, content) = (asset.name(), asset.content());
    match asset.kind() {
        AudioAssetKind::Event => {
            let event = parse_sound_event(name, content).map_err(|error| error.to_string())?;
            let selected = match event.selection {
                LayerSelection::All => 0..event.layers.len(),
                LayerSelection::Random | LayerSelection::Sequence => {
                    let position = variation as usize % event.layers.len().max(1);
                    position..position + 1
                }
            };
            let [gain_shift, pitch_shift] = variation_shifts(variation);
            event.layers[selected]
                .iter()
                .map(|layer| {
                    Ok(PreviewLayer {
                        source: layer_source(
                            project,
                            layer.asset.as_deref(),
                            layer.patch.as_deref(),
                        )?,
                        gain: event.gain * layer.gain * (1.0 - event.gain_jitter * gain_shift),
                        pitch: event.pitch * layer.pitch * (1.0 + event.pitch_jitter * pitch_shift),
                        category: event.category,
                        is_looping: false,
                    })
                })
                .collect()
        }
        AudioAssetKind::Zone => {
            let zone = parse_audio_zone(name, content).map_err(|error| error.to_string())?;
            zone.layers
                .iter()
                .map(|layer| zone_preview_layer(project, layer, zone.category))
                .collect()
        }
        AudioAssetKind::Patch => {
            let patch = parse_sound_patch(name, content).map_err(|error| error.to_string())?;
            Ok(vec![single_layer(PreviewSource::Patch(patch))])
        }
        AudioAssetKind::Material => Ok(vec![single_layer(PreviewSource::Patch(
            material_test_patch(),
        ))]),
    }
}

pub(crate) fn preview_wall(project: &ModProject, index: usize) -> AcousticMaterial {
    project
        .sounds
        .get(index)
        .filter(|asset| asset.kind() == AudioAssetKind::Material)
        .and_then(|asset| parse_acoustic_material(asset.name(), asset.content()).ok())
        .map(|document| AcousticMaterial {
            absorption: document.absorption,
            transmission: document.transmission,
            lowpass_hz: document.lowpass_hz,
            reflectivity: document.reflectivity,
        })
        .unwrap_or_default()
}

pub(crate) fn single_layer(source: PreviewSource) -> PreviewLayer {
    PreviewLayer {
        source,
        gain: 1.0,
        pitch: 1.0,
        category: AudioCategory::Effects,
        is_looping: false,
    }
}

pub(crate) fn prepare_layers(
    layers: Vec<PreviewLayer>,
    cache: &ClipCache,
) -> Result<Vec<ReadyLayer>, String> {
    layers
        .into_iter()
        .map(|layer| {
            Ok(ReadyLayer {
                source: match layer.source {
                    PreviewSource::Sample(data) => ReadySource::Clip(cache.decode(&data)?),
                    PreviewSource::Patch(patch) => ReadySource::Patch(patch),
                },
                gain: layer.gain,
                pitch: layer.pitch,
                category: layer.category,
                is_looping: layer.is_looping,
            })
        })
        .collect()
}

pub(crate) fn render_waveform(
    layers: &[ReadyLayer],
    acoustics: &PreviewAcoustics,
) -> PreviewWaveform {
    if layers.is_empty() {
        return PreviewWaveform::default();
    }
    let environment = acoustics.space.environment();
    let longest = layers.iter().map(ReadyLayer::seconds).fold(0.0, f32::max);
    let seconds = (longest + environment.reverb_seconds).clamp(0.2, WAVEFORM_SECONDS_LIMIT);
    let (mut handle, mut mixer) = mixer_channel(WAVEFORM_SAMPLE_RATE);
    handle.set_environment(environment);
    for (position, layer) in layers.iter().enumerate() {
        handle.start(layer.request(acoustics, WAVEFORM_SAMPLE_RATE, position as u32 + 1));
    }
    let frame_count = (seconds * WAVEFORM_SAMPLE_RATE as f32) as usize;
    let mut peaks = vec![0.0f32; WAVEFORM_COLUMNS];
    let mut block = [0.0f32; WAVEFORM_BLOCK_FRAMES * WAVEFORM_CHANNELS];
    for start in (0..frame_count).step_by(WAVEFORM_BLOCK_FRAMES) {
        mixer.render(&mut block, WAVEFORM_CHANNELS);
        for (offset, frame) in block.chunks_exact(WAVEFORM_CHANNELS).enumerate() {
            let column = (start + offset) * WAVEFORM_COLUMNS / frame_count.max(1);
            if let Some(peak) = peaks.get_mut(column) {
                *peak = frame
                    .iter()
                    .fold(*peak, |peak, sample| peak.max(sample.abs()));
            }
        }
    }
    PreviewWaveform { peaks, seconds }
}

fn zone_preview_layer(
    project: &ModProject,
    layer: &ZoneLayerDocument,
    category: AudioCategory,
) -> Result<PreviewLayer, String> {
    Ok(PreviewLayer {
        source: layer_source(project, layer.asset.as_deref(), layer.patch.as_deref())?,
        gain: layer.gain,
        pitch: layer.pitch,
        category,
        is_looping: layer.interval_seconds.is_none(),
    })
}

fn layer_source(
    project: &ModProject,
    sample: Option<&str>,
    patch: Option<&str>,
) -> Result<PreviewSource, String> {
    if let Some(name) = sample {
        return find_sound_sample(project, name)
            .map(|sample| PreviewSource::Sample(Arc::clone(&sample.data)))
            .ok_or_else(|| format!("A amostra '{name}' não está neste mod"));
    }
    let name = patch.unwrap_or_default();
    let asset = find_audio_asset(project, AudioAssetKind::Patch, name)
        .map(|index| &project.sounds[index])
        .ok_or_else(|| format!("O som gerado '{name}' não está neste mod"))?;
    parse_sound_patch(name, asset.content())
        .map(PreviewSource::Patch)
        .map_err(|error| error.to_string())
}

fn material_test_patch() -> SoundPatch {
    SoundPatch::Noise(NoisePatch {
        color: NoiseColor::Pink,
        lowpass_hz: 9_000.0,
        highpass_hz: 60.0,
        modulation_hz: 3.0,
        modulation_depth: 0.8,
        attack_seconds: 0.05,
        duration_seconds: 1.6,
    })
}

fn patch_seconds(patch: &SoundPatch) -> f32 {
    let limit_if_endless = |seconds: f32| {
        if seconds > 0.0 {
            seconds
        } else {
            WAVEFORM_SECONDS_LIMIT
        }
    };
    match patch {
        SoundPatch::Modal(modal) => modal
            .modes
            .iter()
            .map(|mode| mode.decay_seconds)
            .fold(modal.transient_seconds, f32::max),
        SoundPatch::Noise(noise) => limit_if_endless(noise.duration_seconds),
        SoundPatch::Granular(granular) => limit_if_endless(granular.duration_seconds),
    }
}

fn variation_shifts(variation: u32) -> [f32; 2] {
    let hashed = variation.wrapping_mul(0x9E37_79B9);
    let unit = |bits: u32| (bits & 0xFFFF) as f32 / 65_535.0;
    if variation == 0 {
        [0.0, 0.0]
    } else {
        [unit(hashed), unit(hashed >> 16) * 2.0 - 1.0]
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::audio_model::{AudioAsset, PatchPresetKind};

    fn acoustics(space: PreviewSpace, wall: Option<AcousticMaterial>) -> PreviewAcoustics {
        PreviewAcoustics { space, wall }
    }

    fn sample_project() -> ModProject {
        let mut project = ModProject::new_starter();
        project.sounds = vec![
            AudioAsset::from_document(
                AudioAssetKind::Patch,
                "toque",
                PatchPresetKind::Modal.document(),
            ),
            AudioAsset::from_document(
                AudioAssetKind::Event,
                "passo",
                json!({
                    "event": "block.step",
                    "layers": [{ "patch": "toque", "gain": 0.5 }, { "patch": "ausente" }],
                    "selection": "sequence"
                }),
            ),
            AudioAsset::from_document(
                AudioAssetKind::Zone,
                "campo",
                json!({ "layers": [
                    { "patch": "toque" },
                    { "patch": "toque", "interval_seconds": [2, 4] }
                ] }),
            ),
        ];
        project
    }

    fn energy(layers: &[ReadyLayer], acoustics: PreviewAcoustics) -> f32 {
        render_waveform(layers, &acoustics).peaks.iter().sum()
    }

    #[test]
    fn preview_follows_the_layer_selection() {
        let project = sample_project();
        let first = preview_layers(&project, 1, 0).expect("primeira camada");
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].gain, 0.5);
        assert!(preview_layers(&project, 1, 1).is_err());
        let zone = preview_layers(&project, 2, 0).expect("zona");
        let looping: Vec<bool> = zone.iter().map(|layer| layer.is_looping).collect();
        assert_eq!(looping, [true, false]);
        assert!(preview_layers(&project, 9, 0).is_err());
    }

    #[test]
    fn walls_muffle_and_caves_prolong_the_waveform() {
        let project = sample_project();
        let layers = preview_layers(&project, 0, 0).expect("camadas");
        let ready = prepare_layers(layers, &ClipCache::default()).expect("preparar");
        let open = energy(&ready, acoustics(PreviewSpace::Open, None));
        let blocked = energy(
            &ready,
            acoustics(PreviewSpace::Open, Some(AcousticMaterial::default())),
        );
        assert!(open > 0.0);
        assert!(blocked < open * 0.5, "{blocked} contra {open}");
        let seconds = |space| render_waveform(&ready, &acoustics(space, None)).seconds;
        assert!(seconds(PreviewSpace::Cave) > seconds(PreviewSpace::Open));
        assert_eq!(
            render_waveform(&[], &acoustics(PreviewSpace::Open, None)),
            PreviewWaveform::default()
        );
    }

    #[test]
    fn core_samples_can_be_previewed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        let project = crate::io::load_mod_directory(&root).expect("abrir o core");
        let sample = find_sound_sample(&project, "core:passos/areia_1").expect("amostra");
        let cache = ClipCache::default();
        let layers = vec![single_layer(PreviewSource::Sample(Arc::clone(
            &sample.data,
        )))];
        let ready = prepare_layers(layers.clone(), &cache).expect("decodificar");
        prepare_layers(layers, &cache).expect("reaproveitar");
        assert_eq!(cache.0.lock().expect("cache").len(), 1);
        assert!(energy(&ready, acoustics(PreviewSpace::Open, None)) > 0.0);
    }
}
