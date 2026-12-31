use std::collections::HashMap;
use std::sync::Arc;

use bevy_ecs::prelude::{Entity, World};
use glam::Vec3;
use serde::Serialize;
use vox_audio::{
    AcousticEnvironment, FULL_BANDWIDTH_HZ, Listener, MixerHandle, MixerVolumes, OutputDevice,
    VoiceId, VoiceParameters, VoiceRequest, open_output,
};
use vox_vpack::audio::{
    AUDIO_ANY_TARGET, AudioCatalog, AudioCategory, AudioEventKind, LayerSelection, SoundEvent,
    SoundSource,
};

use crate::audio_acoustics::{AcousticTracker, ListenerAcoustics, SourceAcoustics};
use crate::audio_ambience::{AmbienceProbe, AmbienceSamplers, AudioRandom, EmitterKey};
use crate::audio_events::{AudioRequest, AudioRequestQueue, AudioTrigger};
use crate::audio_loader::{SoundBank, SourceRequest};
use crate::audio_zones::{
    AudioTriggerVolume, DynamicTrigger, StructureVolume, ZoneSurroundings, ZoneTracker,
    ZoneTransition, ZoneVolume,
};
use crate::biome_lookup::BiomeLookup;
use crate::config::{AcousticQuality, AudioConfig};
use crate::ecs::{FluidHandle, InterpolatedRenderPose, Transform};
use crate::job_system::JobSystem;
use crate::stateful_voxel::VoxelPosition;
use crate::tick_schedule::SimulationClock;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_fluid::FluidSample;
use crate::wasm_ecs_runtime::{DynamicMessageBus, MirrorHandle, StructureProtectionHandle};
use crate::wind::WindState;
use crate::world_clock::WorldClock;

const COALESCENCE_CELL_BLOCKS: f32 = 4.0;
const COALESCED_GAIN_MAXIMUM: f32 = 2.0;
const VOICES_PER_SOUND_FRAME: usize = 8;
const VOICES_PER_FRAME: usize = 24;
const ACOUSTIC_SECONDS: f32 = 0.05;
const ACOUSTIC_RESPONSE: f32 = 12.0;
const ENVIRONMENT_RESPONSE: f32 = 3.0;
const LOOP_FADE_SECONDS: f32 = 0.6;
const LOOP_RETRY_SECONDS: f32 = 0.5;
const SILENT_LEVEL: f32 = 1.0e-3;
const INTERVAL_MINIMUM_LEVEL: f32 = 0.2;
const ZONE_WIND_REFERENCE: f32 = 10.0;
const NEAR_REVERB_SEND: f32 = 0.25;
const AMBIENT_REVERB_SEND: f32 = 0.1;
const RECONNECT_SECONDS: [f32; 2] = [2.0, 30.0];
const STATUS_ZONE_LIMIT: usize = 8;
const ZONE_VOICE_PRIORITY: u8 = 200;
const AMBIENCE_VOICE_PRIORITY: u8 = 80;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AudioStatus {
    pub device: Option<String>,
    pub sample_rate: u32,
    pub active_voices: u32,
    pub stolen_voices: u64,
    pub rejected_voices: u64,
    pub dropped_requests: u64,
    pub peak: f32,
    pub load: f32,
    pub streams: usize,
    pub sounds: Vec<AudibleSource>,
    pub zones: Vec<ActiveZone>,
    pub is_underground: bool,
    pub acoustic_pages: usize,
    pub sky_fraction: Option<f32>,
    pub room_size: f32,
    pub reverb_seconds: f32,
    pub reverb_level: f32,
    pub is_underwater: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudibleSource {
    pub name: String,
    pub position: Option<[f32; 3]>,
    pub occlusion_gain: f32,
    pub lowpass_hz: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ActiveZone {
    pub name: String,
    pub level: f32,
}

pub struct AudioFrame<'a> {
    pub world: &'a mut World,
    pub player: Option<Entity>,
    pub config: &'a AudioConfig,
    pub delta_seconds: f32,
}

struct AudioLink {
    mixer: MixerHandle,
    device: Option<OutputDevice>,
    volumes: Option<AudioConfig>,
}

struct ActiveSound {
    voice: VoiceId,
    sound: u32,
    position: Option<Vec3>,
    gain: f32,
    acoustics: SourceAcoustics,
}

struct ActiveLoop {
    voice: Option<VoiceId>,
    retry_seconds: f32,
    is_wanted: bool,
    sound: Option<(u32, Vec3)>,
    acoustics: SourceAcoustics,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LoopKey {
    Zone { zone: u32, layer: u32 },
    Ambient(EmitterKey),
}

#[derive(Default)]
struct SoundGroup {
    count: u32,
    position_sum: Vec3,
    is_positional: bool,
    intensity: f32,
}

struct PendingVoice {
    sound: u32,
    cell: Option<[i32; 3]>,
    position: Option<Vec3>,
    gain: f32,
}

#[derive(Clone, Copy)]
struct VoiceTraits {
    looping: bool,
    pitch: f32,
    category: AudioCategory,
    priority: u8,
    positional: bool,
    fade_in_seconds: f32,
}

struct Surroundings {
    listener: Listener,
    position: Vec3,
    wind_speed: f32,
    gust: f32,
    zones: ZoneSurroundings,
}

pub struct GameAudio {
    catalog: Arc<AudioCatalog>,
    foliage_blocks: Arc<[bool]>,
    audible_structures: Vec<bool>,
    bank: SoundBank,
    link: Option<AudioLink>,
    wants_device: bool,
    reconnect_seconds: f32,
    reconnect_delay: f32,
    zones: ZoneTracker,
    acoustics: AcousticTracker,
    acoustic_seconds: f32,
    listener_acoustics: Option<ListenerAcoustics>,
    environment: AcousticEnvironment,
    ambience: AmbienceProbe,
    sounds: Vec<ActiveSound>,
    loops: HashMap<LoopKey, ActiveLoop>,
    interval_seconds: HashMap<LoopKey, f32>,
    cooldowns: HashMap<(u32, Option<[i32; 3]>), f32>,
    sequence_positions: HashMap<u32, usize>,
    structures: Vec<StructureVolume>,
    random: AudioRandom,
    dropped_requests: u64,
    is_underwater: bool,
}

impl GameAudio {
    pub fn new(
        assets: &VoxelAssets,
        job_system: Option<Arc<JobSystem>>,
        wants_device: bool,
    ) -> Self {
        let _zone = vox_tracy::zone_span("audio_startup");
        let catalog = Arc::clone(&assets.audio_catalog);
        let foliage_blocks = assets.wind_permeable_blocks();
        let mut acoustics = AcousticTracker::new(Arc::clone(&catalog), Arc::clone(&foliage_blocks));
        if let Some(job_system) = job_system.as_ref() {
            acoustics.configure_job_system(Arc::clone(job_system));
        }
        let audible_structures = (0u32..assets.structure_names.len() as u32)
            .map(|structure| {
                catalog.trigger_boxes.contains_key(&structure)
                    || catalog
                        .zones
                        .iter()
                        .any(|zone| zone.structures.contains(&structure))
            })
            .collect();
        let sound_assets: &[_] = if wants_device {
            &assets.sound_assets
        } else {
            &[]
        };
        let mut audio = Self {
            foliage_blocks,
            audible_structures,
            bank: SoundBank::new(sound_assets, catalog.patches.clone(), job_system),
            link: None,
            wants_device,
            reconnect_seconds: 0.0,
            reconnect_delay: RECONNECT_SECONDS[0],
            zones: ZoneTracker::default(),
            acoustics,
            acoustic_seconds: 0.0,
            listener_acoustics: None,
            environment: AcousticEnvironment::default(),
            ambience: AmbienceProbe::default(),
            sounds: Vec::new(),
            loops: HashMap::new(),
            interval_seconds: HashMap::new(),
            cooldowns: HashMap::new(),
            sequence_positions: HashMap::new(),
            structures: Vec::new(),
            random: AudioRandom::default(),
            dropped_requests: 0,
            is_underwater: false,
            catalog,
        };
        if wants_device {
            audio.connect();
        }
        audio
    }

    pub fn update(&mut self, mut frame: AudioFrame<'_>) {
        let _zone = vox_tracy::zone_span("audio_update");
        self.maintain_device(frame.delta_seconds);
        let requests = self.take_requests(frame.world);
        let Some(surroundings) = self.observe(&mut frame) else {
            return;
        };
        self.is_underwater = surroundings.zones.is_underwater;
        let transitions =
            self.zones
                .update(&self.catalog, &surroundings.zones, frame.delta_seconds);
        publish_transitions(frame.world, &transitions, surroundings.position);
        if self.link.is_none() {
            return;
        }
        self.apply_volumes(frame.config);
        self.update_acoustics(&frame, &surroundings);
        self.play_requests(requests, &transitions, &surroundings, frame.config.quality);
        self.advance_ambience(&frame, &surroundings);
        self.advance_zone_layers(&surroundings, frame.delta_seconds);
        self.refresh_loops(frame.delta_seconds);
        self.refresh_sounds(&surroundings, frame.delta_seconds);
        self.bank.pump_streams();
        self.publish_plots();
    }

    pub fn shutdown(&mut self) {
        self.acoustics.stop_jobs();
        self.bank.cancel_and_wait();
        self.wants_device = false;
        self.link = None;
    }

    pub fn status(&self) -> AudioStatus {
        let mixer = self.link.as_ref().map(|link| link.mixer.stats());
        let mixer = mixer.unwrap_or_default();
        AudioStatus {
            device: self
                .link
                .as_ref()
                .and_then(|link| link.device.as_ref())
                .map(|device| device.name().to_owned()),
            sample_rate: self
                .link
                .as_ref()
                .map_or(0, |link| link.mixer.sample_rate()),
            active_voices: mixer.active_voices,
            stolen_voices: mixer.stolen_voices,
            rejected_voices: mixer.rejected_voices,
            dropped_requests: self.dropped_requests,
            peak: mixer.peak,
            load: mixer.load,
            streams: self.bank.stream_count(),
            sounds: self
                .sounds
                .iter()
                .map(|active| AudibleSource {
                    name: self.catalog.events[active.sound as usize].name.clone(),
                    position: active.position.map(|position| position.to_array()),
                    occlusion_gain: active.acoustics.gain,
                    lowpass_hz: active.acoustics.lowpass_hz,
                })
                .collect(),
            zones: self
                .zones
                .active_zones()
                .into_iter()
                .take(STATUS_ZONE_LIMIT)
                .map(|zone| ActiveZone {
                    name: self.catalog.zones[zone as usize].name.clone(),
                    level: self.zones.levels()[zone as usize],
                })
                .collect(),
            is_underground: self.zones.is_underground(),
            acoustic_pages: self.acoustics.page_count(),
            sky_fraction: self
                .listener_acoustics
                .map(|acoustics| acoustics.sky_fraction),
            room_size: self.environment.room_size,
            reverb_seconds: self.environment.reverb_seconds,
            reverb_level: self.environment.reverb_level,
            is_underwater: self.is_underwater,
        }
    }

    fn connect(&mut self) {
        let _zone = vox_tracy::zone_span("audio_connect");
        match open_output() {
            Ok((device, mixer)) => {
                tracing::info!(
                    "Audio: '{}' a {} Hz, {} canais",
                    device.name(),
                    mixer.sample_rate(),
                    device.channels()
                );
                self.reconnect_delay = RECONNECT_SECONDS[0];
                self.attach(mixer, Some(device));
            }
            Err(error) => {
                if self.reconnect_delay <= RECONNECT_SECONDS[0] {
                    tracing::warn!("Audio sem saida, o jogo segue em silencio: {}", error);
                }
                self.reconnect_seconds = self.reconnect_delay;
                self.reconnect_delay = (self.reconnect_delay * 2.0).min(RECONNECT_SECONDS[1]);
            }
        }
    }

    fn attach(&mut self, mixer: MixerHandle, device: Option<OutputDevice>) {
        self.sounds.clear();
        self.loops.clear();
        self.link = Some(AudioLink {
            mixer,
            device,
            volumes: None,
        });
    }

    fn maintain_device(&mut self, delta_seconds: f32) {
        let is_lost = self
            .link
            .as_ref()
            .and_then(|link| link.device.as_ref())
            .is_some_and(OutputDevice::is_lost);
        if is_lost {
            tracing::warn!("Audio: dispositivo de saida perdido, tentando de novo");
            self.link = None;
            self.sounds.clear();
            self.loops.clear();
            self.reconnect_seconds = 0.0;
        }
        if self.link.is_none() && self.wants_device {
            self.reconnect_seconds -= delta_seconds;
            if self.reconnect_seconds <= 0.0 {
                self.connect();
            }
        }
    }

    fn take_requests(&mut self, world: &mut World) -> Vec<AudioRequest> {
        let Some(mut queue) = world.get_resource_mut::<AudioRequestQueue>() else {
            return Vec::new();
        };
        self.dropped_requests = queue.dropped();
        queue.take()
    }

    fn observe(&mut self, frame: &mut AudioFrame<'_>) -> Option<Surroundings> {
        frame.player?;
        let world = &mut *frame.world;
        let pose = *world.get_resource::<InterpolatedRenderPose>()?;
        let position = pose.position;
        let voxel = position.floor().as_ivec3().to_array();
        let tick = world.get_resource::<SimulationClock>()?.tick;
        let day_fraction = world.get_resource::<WorldClock>()?.day_fraction(tick);
        let is_underwater = world
            .get_resource::<FluidHandle>()
            .is_some_and(|fluid| fluid.0.sample_at(voxel).fluid_id != 0);
        let (wind_speed, gust) = world
            .get_resource::<WindState>()
            .map_or((0.0, 1.0), |wind| {
                let sampler = wind.sampler();
                (
                    sampler.wind_at(position).velocity.length(),
                    sampler.gust_at(position),
                )
            });
        let column = world
            .get_resource_mut::<BiomeLookup>()
            .and_then(|mut biomes| {
                let column = biomes.column_info(voxel[0], voxel[2])?;
                Some((column, biomes.cave_biome_at_column(column, voxel)))
            });
        if self.audible_structures.iter().any(|audible| *audible)
            && let Some(handle) = world.get_resource::<StructureProtectionHandle>()
            && let Some(multiblock) = handle.0.multiblock.try_lock()
        {
            let audible = &self.audible_structures;
            self.structures = multiblock.structure_volumes_near(voxel, |structure| {
                audible
                    .get(structure as usize)
                    .is_some_and(|wanted| *wanted)
            });
        }
        Some(Surroundings {
            listener: Listener::from_direction(position.to_array(), pose.direction.to_array()),
            position,
            wind_speed,
            gust,
            zones: ZoneSurroundings {
                position,
                surface_biome: column.map(|(column, _)| column.biome_index),
                cave_biome: column.and_then(|(_, cave)| cave),
                depth: column.map_or(0.0, |(column, _)| column.height as f32 - position.y),
                sky_fraction: self
                    .listener_acoustics
                    .map(|acoustics| acoustics.sky_fraction),
                is_underwater,
                day_fraction,
                structures: self.structures.clone(),
                triggers: collect_triggers(world),
            },
        })
    }

    fn apply_volumes(&mut self, config: &AudioConfig) {
        let Some(link) = self.link.as_mut() else {
            return;
        };
        if link.volumes == Some(*config) {
            return;
        }
        let share = |percent: u32| {
            let linear = percent as f32 / 100.0;
            linear * linear
        };
        let volumes = MixerVolumes {
            master: share(config.master),
            categories: AudioCategory::ALL.map(|category| {
                share(match category {
                    AudioCategory::Ambience => config.ambience,
                    AudioCategory::Effects => config.effects,
                    AudioCategory::Mobs => config.mobs,
                    AudioCategory::Music => config.music,
                    AudioCategory::Ui => config.ui,
                })
            }),
        };
        if link.mixer.set_volumes(volumes) {
            link.volumes = Some(*config);
        }
    }

    fn update_acoustics(&mut self, frame: &AudioFrame<'_>, surroundings: &Surroundings) {
        if let Some(solution) = self.acoustics.take_solution() {
            self.listener_acoustics = solution.listener;
            let response = (ACOUSTIC_RESPONSE * ACOUSTIC_SECONDS).min(1.0);
            let blend = |acoustics: &mut SourceAcoustics, voice: VoiceId| {
                if let Some(target) = solution.sources.get(&voice.0) {
                    acoustics.gain += (target.gain - acoustics.gain) * response;
                    acoustics.lowpass_hz *=
                        (target.lowpass_hz / acoustics.lowpass_hz).powf(response);
                }
            };
            for active in &mut self.sounds {
                blend(&mut active.acoustics, active.voice);
            }
            for active in self.loops.values_mut() {
                if let Some(voice) = active.voice {
                    blend(&mut active.acoustics, voice);
                }
            }
        }
        self.acoustic_seconds -= frame.delta_seconds;
        if self.acoustic_seconds <= 0.0 {
            self.acoustic_seconds = ACOUSTIC_SECONDS;
            let sources = self.positional_voices(surroundings.position);
            if let Some(mirror) = frame.world.get_resource::<MirrorHandle>() {
                self.acoustics.update(
                    &mirror.0,
                    surroundings.position,
                    sources,
                    frame.config.quality,
                );
            }
        }
        self.advance_environment(frame);
    }

    fn advance_environment(&mut self, frame: &AudioFrame<'_>) {
        let uses_reverb = frame.config.quality == AcousticQuality::Full;
        let target = self
            .listener_acoustics
            .filter(|_| uses_reverb)
            .map(|acoustics| AcousticEnvironment {
                room_size: acoustics.room_size,
                reverb_seconds: acoustics.reverb_seconds,
                damping: (0.2 + acoustics.absorption).clamp(0.2, 0.9),
                reverb_level: acoustics.reverb_level,
                underwater: 0.0,
            })
            .unwrap_or_default();
        let response = (ENVIRONMENT_RESPONSE * frame.delta_seconds).min(1.0);
        let blend = |current: &mut f32, target: f32| *current += (target - *current) * response;
        let environment = &mut self.environment;
        blend(&mut environment.room_size, target.room_size);
        blend(&mut environment.reverb_seconds, target.reverb_seconds);
        blend(&mut environment.damping, target.damping);
        blend(&mut environment.reverb_level, target.reverb_level);
        environment.underwater = f32::from(u8::from(self.is_underwater));
        if let Some(link) = self.link.as_mut() {
            link.mixer.set_environment(self.environment);
        }
    }

    fn positional_voices(&self, listener: Vec3) -> Vec<(u64, Vec3)> {
        let mut sources: Vec<(u64, Vec3)> = self
            .sounds
            .iter()
            .filter_map(|active| Some((active.voice.0, active.position?)))
            .chain(self.loops.values().filter_map(|active| {
                let (_, position) = active.sound?;
                Some((active.voice?.0, position))
            }))
            .collect();
        sources.sort_by(|left, right| {
            left.1
                .distance_squared(listener)
                .total_cmp(&right.1.distance_squared(listener))
        });
        sources
    }

    fn play_requests(
        &mut self,
        mut requests: Vec<AudioRequest>,
        transitions: &[ZoneTransition],
        surroundings: &Surroundings,
        quality: AcousticQuality,
    ) {
        for transition in transitions {
            requests.push(AudioRequest {
                trigger: transition.sound.map_or_else(
                    || AudioTrigger::Event {
                        event: if transition.has_entered {
                            AudioEventKind::ZoneEnter.id()
                        } else {
                            AudioEventKind::ZoneExit.id()
                        },
                        target: AUDIO_ANY_TARGET,
                    },
                    AudioTrigger::Sound,
                ),
                position: None,
                intensity: 1.0,
            });
        }
        if !surroundings.zones.is_underwater
            && !self.zones.is_underground()
            && let Some(intensity) = self
                .ambience
                .poll_gust(surroundings.gust, surroundings.wind_speed)
        {
            requests.push(AudioRequest {
                trigger: AudioTrigger::Event {
                    event: AudioEventKind::WindGust.id(),
                    target: AUDIO_ANY_TARGET,
                },
                position: None,
                intensity,
            });
        }
        let pending = coalesce_requests(&self.catalog, &requests, surroundings.position);
        if pending.is_empty() {
            return;
        }
        let _zone = vox_tracy::zone_span("audio_play");
        let occluder = self.acoustics.occluder(surroundings.position, quality);
        for voice in pending {
            let sound = &self.catalog.events[voice.sound as usize];
            let key = (voice.sound, voice.cell);
            if self.cooldowns.contains_key(&key) {
                continue;
            }
            if sound.cooldown_seconds > 0.0 {
                self.cooldowns.insert(key, sound.cooldown_seconds);
            }
            let acoustics = voice
                .position
                .map(|position| occluder.occlude(position))
                .unwrap_or_default();
            self.start_sound(&voice, acoustics, &surroundings.listener);
        }
    }

    fn start_sound(
        &mut self,
        pending: &PendingVoice,
        acoustics: SourceAcoustics,
        listener: &Listener,
    ) {
        let catalog = Arc::clone(&self.catalog);
        let sound = &catalog.events[pending.sound as usize];
        for layer_index in self.choose_layers(pending.sound, sound) {
            let layer = &sound.layers[layer_index];
            let gain = pending.gain
                * sound.gain
                * layer.gain
                * self.random.jitter(sound.gain_jitter).max(0.0);
            let parameters =
                source_parameters(listener, pending.position, sound.radius, gain, acoustics);
            let pitch = sound.pitch * layer.pitch * self.random.jitter(sound.pitch_jitter);
            let voice = self.start_voice(
                layer.source,
                VoiceTraits {
                    looping: false,
                    pitch,
                    category: sound.category,
                    priority: sound.priority,
                    positional: pending.position.is_some(),
                    fade_in_seconds: 0.0,
                },
                parameters,
            );
            if let Some(voice) = voice {
                self.sounds.push(ActiveSound {
                    voice,
                    sound: pending.sound,
                    position: pending.position,
                    gain,
                    acoustics,
                });
            }
        }
    }

    fn choose_layers(&mut self, sound_index: u32, sound: &SoundEvent) -> Vec<usize> {
        let count = sound.layers.len();
        if count == 0 {
            return Vec::new();
        }
        match sound.selection {
            LayerSelection::All => (0..count).collect(),
            LayerSelection::Sequence => {
                let position = self.sequence_positions.entry(sound_index).or_default();
                let chosen = *position % count;
                *position = chosen + 1;
                vec![chosen]
            }
            LayerSelection::Random => {
                let previous = self.sequence_positions.get(&sound_index).copied();
                let mut chosen = self.random.next_bits() as usize % count;
                if count > 1 && previous == Some(chosen) {
                    chosen = (chosen + 1) % count;
                }
                self.sequence_positions.insert(sound_index, chosen);
                vec![chosen]
            }
        }
    }

    fn start_voice(
        &mut self,
        source: SoundSource,
        traits: VoiceTraits,
        parameters: VoiceParameters,
    ) -> Option<VoiceId> {
        let link = self.link.as_mut()?;
        let source = self.bank.open(&SourceRequest {
            source,
            looping: traits.looping,
            pitch: traits.pitch,
            seed: self.random.next_bits(),
            sample_rate: link.mixer.sample_rate(),
        })?;
        link.mixer.start(VoiceRequest {
            source,
            category: traits.category,
            priority: traits.priority,
            pitch: traits.pitch,
            positional: traits.positional,
            fade_in_seconds: traits.fade_in_seconds,
            parameters,
        })
    }

    fn advance_ambience(&mut self, frame: &AudioFrame<'_>, surroundings: &Surroundings) {
        let world = &*frame.world;
        let Some(mirror) = world.get_resource::<MirrorHandle>() else {
            return;
        };
        let has_ambience = [
            AudioEventKind::FluidFlow,
            AudioEventKind::WindFoliageRustle,
            AudioEventKind::WindApertureWhistle,
        ]
        .into_iter()
        .any(|kind| self.catalog.has_event(kind.id()));
        if has_ambience && self.ambience.is_due(frame.delta_seconds) {
            self.probe_ambience(world, mirror, surroundings.position);
        }
        let emitters: Vec<_> = self.ambience.active().collect();
        for emitter in emitters {
            let Some(sound_index) = self.catalog.resolve(emitter.key.kind.id(), emitter.target)
            else {
                continue;
            };
            self.want_ambient_loop(
                LoopKey::Ambient(emitter.key),
                sound_index,
                emitter.position,
                emitter.level,
                &surroundings.listener,
            );
        }
    }

    fn probe_ambience(&mut self, world: &World, mirror: &MirrorHandle, listener: Vec3) {
        let mirror = mirror.0.read();
        let fluid = world
            .get_resource::<FluidHandle>()
            .map(|handle| handle.0.snapshot());
        let wind = world.get_resource::<WindState>().map(WindState::sampler);
        let foliage = &self.foliage_blocks;
        self.ambience.advance(
            listener,
            &AmbienceSamplers {
                block: &|voxel| mirror.voxel_get(voxel),
                fluid: &|voxel| {
                    fluid
                        .as_ref()
                        .map_or_else(FluidSample::default, |snapshot| {
                            snapshot.fluid_sample_at(voxel)
                        })
                },
                wind_speed: &|position| {
                    wind.map_or(0.0, |wind| wind.wind_at(position).velocity.length())
                },
                is_foliage: &|block| foliage.get(usize::from(block)).is_some_and(|moves| *moves),
            },
        );
    }

    fn want_ambient_loop(
        &mut self,
        key: LoopKey,
        sound_index: u32,
        position: Vec3,
        level: f32,
        listener: &Listener,
    ) {
        let catalog = Arc::clone(&self.catalog);
        let sound = &catalog.events[sound_index as usize];
        let Some(layer) = sound.layers.first() else {
            return;
        };
        let acoustics = self
            .loops
            .get(&key)
            .map_or_else(SourceAcoustics::default, |active| active.acoustics);
        let parameters = source_parameters(
            listener,
            Some(position),
            sound.radius,
            level * sound.gain * layer.gain,
            acoustics,
        );
        let traits = VoiceTraits {
            looping: true,
            pitch: sound.pitch * layer.pitch,
            category: sound.category,
            priority: sound.priority.min(AMBIENCE_VOICE_PRIORITY),
            positional: true,
            fade_in_seconds: LOOP_FADE_SECONDS,
        };
        self.want_loop(
            key,
            layer.source,
            traits,
            parameters,
            Some((sound_index, position)),
        );
    }

    fn want_loop(
        &mut self,
        key: LoopKey,
        source: SoundSource,
        traits: VoiceTraits,
        parameters: VoiceParameters,
        sound: Option<(u32, Vec3)>,
    ) {
        let (known_voice, retry_seconds, acoustics) = self
            .loops
            .get(&key)
            .map_or((None, 0.0, SourceAcoustics::default()), |active| {
                (active.voice, active.retry_seconds, active.acoustics)
            });
        let live_voice = known_voice.filter(|voice| {
            self.link
                .as_ref()
                .is_some_and(|link| link.mixer.is_live(*voice))
        });
        let (voice, retry_seconds) = match live_voice {
            Some(voice) => {
                if let Some(link) = self.link.as_mut() {
                    link.mixer.update(voice, parameters);
                }
                (Some(voice), 0.0)
            }
            None if retry_seconds > 0.0 => (None, retry_seconds),
            None => (
                self.start_voice(source, traits, parameters),
                LOOP_RETRY_SECONDS,
            ),
        };
        self.loops.insert(
            key,
            ActiveLoop {
                voice,
                retry_seconds,
                is_wanted: true,
                sound,
                acoustics,
            },
        );
    }

    fn advance_zone_layers(&mut self, surroundings: &Surroundings, delta_seconds: f32) {
        let catalog = Arc::clone(&self.catalog);
        let wind_share = (surroundings.wind_speed / ZONE_WIND_REFERENCE).clamp(0.0, 1.5);
        for (zone_index, zone) in (0u32..).zip(&catalog.zones) {
            let level = self
                .zones
                .levels()
                .get(zone_index as usize)
                .copied()
                .unwrap_or(0.0);
            if level <= SILENT_LEVEL {
                continue;
            }
            for (layer_index, layer) in (0u32..).zip(&zone.layers) {
                let is_in_time = layer
                    .time_of_day
                    .is_none_or(|range| range.contains(surroundings.zones.day_fraction));
                let gain = level * layer.gain * (1.0 + layer.wind * (wind_share - 1.0)).max(0.0);
                if !is_in_time || gain <= SILENT_LEVEL {
                    continue;
                }
                let key = LoopKey::Zone {
                    zone: zone_index,
                    layer: layer_index,
                };
                let parameters = VoiceParameters {
                    gain,
                    pan: 0.0,
                    lowpass_hz: FULL_BANDWIDTH_HZ,
                    reverb_send: AMBIENT_REVERB_SEND,
                };
                let traits = VoiceTraits {
                    looping: layer.interval_seconds.is_none(),
                    pitch: layer.pitch,
                    category: zone.category,
                    priority: ZONE_VOICE_PRIORITY,
                    positional: false,
                    fade_in_seconds: LOOP_FADE_SECONDS,
                };
                let Some([minimum, maximum]) = layer.interval_seconds else {
                    self.want_loop(key, layer.source, traits, parameters, None);
                    continue;
                };
                let next = self.random.between(minimum, maximum);
                let first = next * self.random.next_share();
                let remaining = self.interval_seconds.entry(key).or_insert(first);
                *remaining -= delta_seconds;
                if *remaining > 0.0 || level < INTERVAL_MINIMUM_LEVEL {
                    continue;
                }
                *remaining = next;
                let pitch = layer.pitch * self.random.jitter(layer.pitch_jitter);
                let voice =
                    self.start_voice(layer.source, VoiceTraits { pitch, ..traits }, parameters);
                if voice.is_none()
                    && let Some(remaining) = self.interval_seconds.get_mut(&key)
                {
                    *remaining = LOOP_RETRY_SECONDS;
                }
            }
        }
    }

    fn refresh_loops(&mut self, delta_seconds: f32) {
        let Some(link) = self.link.as_mut() else {
            return;
        };
        self.loops.retain(|_, active| {
            active.retry_seconds = (active.retry_seconds - delta_seconds).max(0.0);
            let is_wanted = std::mem::take(&mut active.is_wanted);
            if !is_wanted && let Some(voice) = active.voice {
                link.mixer.stop(voice, LOOP_FADE_SECONDS);
            }
            is_wanted
        });
    }

    fn refresh_sounds(&mut self, surroundings: &Surroundings, delta_seconds: f32) {
        self.cooldowns.retain(|_, remaining| {
            *remaining -= delta_seconds;
            *remaining > 0.0
        });
        let Some(link) = self.link.as_mut() else {
            return;
        };
        link.mixer.collect_finished();
        self.sounds
            .retain(|active| link.mixer.is_live(active.voice));
        for active in &self.sounds {
            if active.position.is_some() {
                let radius = self.catalog.events[active.sound as usize].radius;
                link.mixer.update(
                    active.voice,
                    source_parameters(
                        &surroundings.listener,
                        active.position,
                        radius,
                        active.gain,
                        active.acoustics,
                    ),
                );
            }
        }
    }

    fn publish_plots(&self) {
        if let Some(link) = self.link.as_ref() {
            let stats = link.mixer.stats();
            vox_tracy::plot_f64("audio_voices", f64::from(stats.active_voices));
            vox_tracy::plot_f64("audio_callback_load", f64::from(stats.load));
        }
    }
}

fn source_parameters(
    listener: &Listener,
    position: Option<Vec3>,
    radius: f32,
    gain: f32,
    acoustics: SourceAcoustics,
) -> VoiceParameters {
    let Some(position) = position else {
        return VoiceParameters {
            gain,
            ..VoiceParameters::default()
        };
    };
    let spatial = listener.locate(position.to_array(), radius);
    let distance_share = (spatial.distance / radius.max(1.0)).clamp(0.0, 1.0);
    VoiceParameters {
        gain: gain * spatial.gain * acoustics.gain,
        pan: spatial.pan,
        lowpass_hz: acoustics.lowpass_hz,
        reverb_send: NEAR_REVERB_SEND + (1.0 - NEAR_REVERB_SEND) * distance_share,
    }
}

fn coalesce_requests(
    catalog: &AudioCatalog,
    requests: &[AudioRequest],
    listener: Vec3,
) -> Vec<PendingVoice> {
    let mut groups: HashMap<(u32, Option<[i32; 3]>), SoundGroup> = HashMap::new();
    for request in requests {
        let sound = match request.trigger {
            AudioTrigger::Event { event, target } => catalog.resolve(event, target),
            AudioTrigger::Sound(index) => Some(index),
        };
        let Some((index, sound)) =
            sound.and_then(|index| Some((index, catalog.events.get(index as usize)?)))
        else {
            continue;
        };
        let position = request.position.map(Vec3::from_array);
        if position.is_some_and(|position| {
            !position.is_finite() || position.distance(listener) >= sound.radius
        }) {
            continue;
        }
        let cell = position.map(|position| {
            (position / COALESCENCE_CELL_BLOCKS)
                .floor()
                .as_ivec3()
                .to_array()
        });
        let group = groups.entry((index, cell)).or_default();
        group.count += 1;
        group.intensity = group.intensity.max(request.intensity.clamp(0.0, 2.0));
        if let Some(position) = position {
            group.position_sum += position;
            group.is_positional = true;
        }
    }
    let mut pending: Vec<PendingVoice> = groups
        .into_iter()
        .filter(|(_, group)| group.intensity > 0.0)
        .map(|((sound, cell), group)| PendingVoice {
            sound,
            cell,
            position: group
                .is_positional
                .then(|| group.position_sum / group.count as f32),
            gain: group.intensity * (group.count as f32).sqrt().min(COALESCED_GAIN_MAXIMUM),
        })
        .collect();
    pending.sort_by(|left, right| {
        let distance = |voice: &PendingVoice| {
            voice
                .position
                .map_or(0.0, |position| position.distance_squared(listener))
        };
        distance(left)
            .total_cmp(&distance(right))
            .then(left.sound.cmp(&right.sound))
            .then(left.cell.cmp(&right.cell))
    });
    let mut voices_by_sound: HashMap<u32, usize> = HashMap::new();
    pending.retain(|voice| {
        let count = voices_by_sound.entry(voice.sound).or_default();
        *count += 1;
        *count <= VOICES_PER_SOUND_FRAME
    });
    pending.truncate(VOICES_PER_FRAME);
    pending
}

fn collect_triggers(world: &mut World) -> Vec<DynamicTrigger> {
    let known = |identifier: u32| identifier.checked_sub(1);
    let mut query = world.query::<(
        Entity,
        &AudioTriggerVolume,
        Option<&Transform>,
        Option<&VoxelPosition>,
    )>();
    query
        .iter(world)
        .filter_map(|(entity, volume, transform, voxel)| {
            let origin = transform
                .map(|transform| transform.position)
                .or_else(|| voxel.map(|voxel| glam::IVec3::from_array(voxel.0).as_vec3()))?;
            let [first, second] =
                [volume.minimum, volume.maximum].map(|corner| origin + Vec3::from_array(corner));
            Some(DynamicTrigger {
                entity_bits: entity.to_bits(),
                volume: ZoneVolume {
                    min: first.min(second),
                    max: first.max(second),
                },
                zone: known(volume.zone_id),
                on_enter: known(volume.enter_sound_id),
                on_exit: known(volume.exit_sound_id),
                priority: volume.priority,
                fade_blocks: volume.fade_blocks.clamp(0.0, 64.0),
            })
        })
        .collect()
}

fn publish_transitions(world: &mut World, transitions: &[ZoneTransition], position: Vec3) {
    if transitions.is_empty() {
        return;
    }
    let Some(mut bus) = world.get_resource_mut::<DynamicMessageBus>() else {
        return;
    };
    for transition in transitions {
        let name = if transition.has_entered {
            vox_mod_abi::MESSAGE_AUDIO_ZONE_ENTERED
        } else {
            vox_mod_abi::MESSAGE_AUDIO_ZONE_EXITED
        };
        let payload = vox_mod_abi::AudioZoneMessage {
            trigger_entity_bits: transition.entity_bits,
            position: position.to_array(),
            zone_id: transition.zone.map_or(0, |zone| zone + 1),
            priority: transition.priority,
            reserved: 0,
        };
        if let Some(handle) = bus.handle_by_name(name) {
            bus.push_current(handle, bytemuck::bytes_of(&payload));
        }
    }
}

#[cfg(test)]
mod tests {
    use vox_audio::mixer_channel;
    use vox_vpack::audio::{AudioNames, AudioSources};

    use super::*;
    use crate::audio_events::{block_edit_request, push_audio_request};
    use crate::ecs::EcsWorld;

    const SAMPLE_RATE: u32 = 48_000;
    const FRAME_SECONDS: f32 = 1.0 / 60.0;
    const BLOCK_BREAK: &str = r#"{"event":"block.break","layers":[{"patch":"t:toc"}]}"#;
    const EVERYWHERE: &str = r#"{"layers":[{"patch":"t:vento"}]}"#;

    fn entry(name: &str, source: &str) -> (String, String) {
        (name.to_owned(), source.to_owned())
    }

    fn catalog(events: &[(String, String)], zones: &[(String, String)]) -> AudioCatalog {
        AudioCatalog::compile(
            &AudioSources {
                events,
                materials: &[],
                patches: &[
                    entry(
                        "t:toc",
                        r#"{"kind":"modal","modes":[{"frequency":200,"decay_seconds":0.1,"gain":1}]}"#,
                    ),
                    entry("t:vento", r#"{"kind":"noise","lowpass_hz":500}"#),
                ],
                zones,
                asset_names: &[],
                structure_properties: &[],
            },
            &AudioNames {
                blocks: &["t:ar".to_owned(), "t:pedra".to_owned()],
                block_tags: &[],
                mobs: &[],
                fluids: &[],
                biomes: &[],
                structures: &[],
            },
        )
        .expect("catalogo valido")
    }

    fn silent_audio(catalog: AudioCatalog) -> GameAudio {
        let assets = VoxelAssets {
            audio_catalog: Arc::new(catalog),
            ..VoxelAssets::default()
        };
        GameAudio::new(&assets, None, false)
    }

    fn world_with_player() -> (World, Option<Entity>) {
        let mut world = EcsWorld::new().world;
        let player = world.spawn_empty().id();
        (world, Some(player))
    }

    fn advance(audio: &mut GameAudio, world: &mut World, player: Option<Entity>) {
        audio.update(AudioFrame {
            world,
            player,
            config: &AudioConfig::default(),
            delta_seconds: FRAME_SECONDS,
        });
    }

    fn broken_block(voxel: [i32; 3]) -> AudioRequest {
        block_edit_request(voxel, 1, 0, vox_mod_abi::EDIT_CAUSE_PLAYER).expect("bloco audivel")
    }

    #[test]
    fn audio_runtime_merges_requests_of_the_same_cell() {
        let catalog = catalog(&[entry("t:quebra", BLOCK_BREAK)], &[]);
        let single = coalesce_requests(&catalog, &[broken_block([0, 0, 0])], Vec3::ZERO);
        let burst: Vec<_> = (0..200)
            .map(|index| broken_block([index % 4, 0, index / 4 % 4]))
            .collect();
        let merged = coalesce_requests(&catalog, &burst, Vec3::ZERO);
        assert_eq!([single.len(), merged.len()], [1, 1]);
        assert!(merged[0].gain > single[0].gain);
        assert!(merged[0].gain <= COALESCED_GAIN_MAXIMUM);
        let distant = [broken_block([10_000, 0, 0])];
        assert!(coalesce_requests(&catalog, &distant, Vec3::ZERO).is_empty());
    }

    #[test]
    fn audio_runtime_limits_voices_of_a_spread_burst() {
        let catalog = catalog(&[entry("t:quebra", BLOCK_BREAK)], &[]);
        let burst: Vec<_> = (0..64)
            .map(|index| broken_block([index % 8 * 2 - 8, 0, index / 8 * 2 - 8]))
            .collect();
        let pending = coalesce_requests(&catalog, &burst, Vec3::ZERO);
        assert_eq!(pending.len(), VOICES_PER_SOUND_FRAME);
    }

    #[test]
    fn audio_runtime_broken_block_reaches_the_output() {
        let mut audio = silent_audio(catalog(&[entry("t:quebra", BLOCK_BREAK)], &[]));
        let (handle, mut mixer) = mixer_channel(SAMPLE_RATE);
        audio.attach(handle, None);
        let (mut world, player) = world_with_player();
        let mut output = vec![0.0f32; 4096];
        advance(&mut audio, &mut world, player);
        mixer.render(&mut output, 2);
        assert!(output.iter().all(|sample| *sample == 0.0));

        push_audio_request(&mut world, broken_block([2, 0, 0]));
        advance(&mut audio, &mut world, player);
        mixer.render(&mut output, 2);
        assert!(output.iter().any(|sample| sample.abs() > 1.0e-3));
        assert_eq!(audio.status().sounds[0].name, "t:quebra");
        audio.shutdown();
        assert_eq!(audio.status().active_voices, 0);
    }

    #[test]
    fn audio_runtime_restarts_zone_loops_on_a_new_device() {
        let mut audio = silent_audio(catalog(&[], &[entry("t:mundo", EVERYWHERE)]));
        let (mut world, player) = world_with_player();
        for _ in 0..2 {
            let (handle, mut mixer) = mixer_channel(SAMPLE_RATE);
            audio.attach(handle, None);
            let mut output = vec![0.0f32; 1600];
            let mut peak = 0.0f32;
            for _ in 0..120 {
                advance(&mut audio, &mut world, player);
                mixer.render(&mut output, 2);
                peak = output
                    .iter()
                    .fold(peak, |peak, sample| peak.max(sample.abs()));
            }
            assert!(peak > 1.0e-3);
            assert_eq!(audio.status().active_voices, 1);
            assert_eq!(audio.status().zones[0].name, "t:mundo");
        }
    }

    #[test]
    fn audio_runtime_without_output_still_publishes_zones() {
        let mut audio = silent_audio(catalog(&[], &[entry("t:mundo", EVERYWHERE)]));
        let (mut world, player) = world_with_player();
        push_audio_request(&mut world, broken_block([0, 0, 0]));
        advance(&mut audio, &mut world, player);
        assert!(audio.status().device.is_none());
        assert_eq!(audio.status().zones.len(), 1);
        assert!(world.resource_mut::<AudioRequestQueue>().take().is_empty());
    }
}
