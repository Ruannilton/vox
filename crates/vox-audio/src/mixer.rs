use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use rtrb::{Consumer, Producer, RingBuffer};
use vox_vpack::audio::AUDIO_CATEGORY_COUNT;

use crate::reverb::Reverb;
use crate::synth::{OnePole, lowpass_coefficient};
use crate::voice::{FULL_BANDWIDTH_HZ, Voice, VoiceBuses, VoiceId, VoiceParameters, VoiceRequest};

pub const MAXIMUM_VOICES: usize = 64;
const COMMAND_CAPACITY: usize = 2048;
const LIVE_VOICE_LIMIT: usize = 512;
const BLOCK_FRAMES: usize = 256;
const LIMITER_CEILING: f32 = 0.95;
const LIMITER_RELEASE_SECONDS: f32 = 0.25;
const GAIN_SMOOTHING_SECONDS: f32 = 0.05;
const ENVIRONMENT_SMOOTHING_SECONDS: f32 = 0.25;
const RESIDUAL_SECONDS: f32 = 0.004;
const UNDERWATER_LOWPASS_HZ: f32 = 550.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerVolumes {
    pub master: f32,
    pub categories: [f32; AUDIO_CATEGORY_COUNT],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AcousticEnvironment {
    pub room_size: f32,
    pub reverb_seconds: f32,
    pub damping: f32,
    pub reverb_level: f32,
    pub underwater: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MixerStatsSnapshot {
    pub active_voices: u32,
    pub stolen_voices: u64,
    pub rejected_voices: u64,
    pub rendered_frames: u64,
    pub peak: f32,
    pub load: f32,
}

pub struct MixerHandle {
    commands: Producer<MixerCommand>,
    retired: Consumer<Box<Voice>>,
    live: HashSet<VoiceId>,
    stats: Arc<MixerStats>,
    sample_rate: u32,
    next_id: u64,
}

pub struct Mixer {
    sample_rate: f32,
    voices: [Option<Box<Voice>>; MAXIMUM_VOICES],
    commands: Consumer<MixerCommand>,
    retired: Producer<Box<Voice>>,
    volumes: MixerVolumes,
    target_volumes: MixerVolumes,
    environment: AcousticEnvironment,
    target_environment: AcousticEnvironment,
    reverb: Reverb,
    underwater_filters: [OnePole; 2],
    residual: [f32; 2],
    limiter_gain: f32,
    stats: Arc<MixerStats>,
    left: Box<[f32]>,
    right: Box<[f32]>,
    reverb_input: Box<[f32]>,
}

#[derive(Default)]
struct MixerStats {
    active_voices: AtomicU32,
    stolen_voices: AtomicU64,
    rejected_voices: AtomicU64,
    rendered_frames: AtomicU64,
    peak: AtomicU32,
    load: AtomicU32,
}

enum MixerCommand {
    Start(Box<Voice>),
    Update(VoiceId, VoiceParameters),
    Stop(VoiceId, f32),
    StopAll(f32),
    Volumes(MixerVolumes),
    Environment(AcousticEnvironment),
}

impl Default for MixerVolumes {
    fn default() -> Self {
        Self {
            master: 1.0,
            categories: [1.0; AUDIO_CATEGORY_COUNT],
        }
    }
}

impl Default for AcousticEnvironment {
    fn default() -> Self {
        Self {
            room_size: 60.0,
            reverb_seconds: 0.3,
            damping: 0.5,
            reverb_level: 0.0,
            underwater: 0.0,
        }
    }
}

impl MixerHandle {
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn start(&mut self, request: VoiceRequest) -> Option<VoiceId> {
        self.collect_finished();
        if self.live.len() >= LIVE_VOICE_LIMIT {
            return None;
        }
        self.next_id += 1;
        let id = VoiceId(self.next_id);
        let voice = Box::new(Voice::new(id, request, self.sample_rate as f32));
        self.commands.push(MixerCommand::Start(voice)).ok()?;
        self.live.insert(id);
        Some(id)
    }

    pub fn update(&mut self, id: VoiceId, parameters: VoiceParameters) -> bool {
        self.live.contains(&id)
            && self
                .commands
                .push(MixerCommand::Update(id, parameters))
                .is_ok()
    }

    pub fn stop(&mut self, id: VoiceId, fade_seconds: f32) -> bool {
        !self.live.contains(&id)
            || self
                .commands
                .push(MixerCommand::Stop(id, fade_seconds))
                .is_ok()
    }

    pub fn stop_all(&mut self, fade_seconds: f32) -> bool {
        self.commands
            .push(MixerCommand::StopAll(fade_seconds))
            .is_ok()
    }

    pub fn set_volumes(&mut self, volumes: MixerVolumes) -> bool {
        self.commands.push(MixerCommand::Volumes(volumes)).is_ok()
    }

    pub fn set_environment(&mut self, environment: AcousticEnvironment) -> bool {
        self.commands
            .push(MixerCommand::Environment(environment))
            .is_ok()
    }

    pub fn collect_finished(&mut self) {
        while let Ok(voice) = self.retired.pop() {
            self.live.remove(&voice.id);
        }
    }

    pub fn is_live(&self, id: VoiceId) -> bool {
        self.live.contains(&id)
    }

    pub fn stats(&self) -> MixerStatsSnapshot {
        MixerStatsSnapshot {
            active_voices: self.stats.active_voices.load(Ordering::Relaxed),
            stolen_voices: self.stats.stolen_voices.load(Ordering::Relaxed),
            rejected_voices: self.stats.rejected_voices.load(Ordering::Relaxed),
            rendered_frames: self.stats.rendered_frames.load(Ordering::Relaxed),
            peak: f32::from_bits(self.stats.peak.load(Ordering::Relaxed)),
            load: f32::from_bits(self.stats.load.load(Ordering::Relaxed)),
        }
    }
}

impl Mixer {
    pub fn render(&mut self, output: &mut [f32], channels: usize) {
        self.render_with(output, channels, |sample| sample);
    }

    pub(crate) fn render_with<Sample>(
        &mut self,
        output: &mut [Sample],
        channels: usize,
        convert: impl Fn(f32) -> Sample,
    ) {
        let started = Instant::now();
        let channels = channels.max(1);
        let frames = output.len() / channels;
        for block in output.chunks_mut(BLOCK_FRAMES * channels) {
            let block_frames = block.len() / channels;
            self.render_block(block_frames);
            for (index, frame) in block.chunks_exact_mut(channels).enumerate() {
                let stereo = [self.left[index], self.right[index]];
                match frame {
                    [single] => *single = convert((stereo[0] + stereo[1]) * 0.5),
                    [left, right, others @ ..] => {
                        *left = convert(stereo[0]);
                        *right = convert(stereo[1]);
                        for other in others {
                            *other = convert(0.0);
                        }
                    }
                    [] => {}
                }
            }
        }
        if frames > 0 {
            let available = frames as f32 / self.sample_rate;
            let load = started.elapsed().as_secs_f32() / available;
            self.stats.load.store(load.to_bits(), Ordering::Relaxed);
        }
    }

    fn render_block(&mut self, frames: usize) {
        self.receive_commands();
        self.left[..frames].fill(0.0);
        self.right[..frames].fill(0.0);
        self.reverb_input[..frames].fill(0.0);
        self.smooth_controls(frames);
        self.mix_voices(frames);
        self.add_residual(frames);
        self.reverb.configure(&self.environment);
        self.reverb.process(
            &self.reverb_input[..frames],
            &mut self.left[..frames],
            &mut self.right[..frames],
        );
        self.apply_underwater(frames);
        self.apply_master(frames);
        self.stats
            .rendered_frames
            .fetch_add(frames as u64, Ordering::Relaxed);
    }

    fn receive_commands(&mut self) {
        while let Ok(command) = self.commands.pop() {
            match command {
                MixerCommand::Start(voice) => self.insert_voice(voice),
                MixerCommand::Update(id, parameters) => {
                    if let Some(voice) = self.voice_mut(id) {
                        voice.set_parameters(parameters);
                    }
                }
                MixerCommand::Stop(id, fade_seconds) => {
                    let sample_rate = self.sample_rate;
                    if let Some(voice) = self.voice_mut(id) {
                        voice.stop(fade_seconds, sample_rate);
                    }
                }
                MixerCommand::StopAll(fade_seconds) => {
                    let sample_rate = self.sample_rate;
                    for voice in self.voices.iter_mut().flatten() {
                        voice.stop(fade_seconds, sample_rate);
                    }
                }
                MixerCommand::Volumes(volumes) => self.target_volumes = volumes,
                MixerCommand::Environment(environment) => self.target_environment = environment,
            }
        }
    }

    fn voice_mut(&mut self, id: VoiceId) -> Option<&mut Voice> {
        self.voices
            .iter_mut()
            .flatten()
            .find(|voice| voice.id == id)
            .map(Box::as_mut)
    }

    fn insert_voice(&mut self, voice: Box<Voice>) {
        if let Some(slot) = self.voices.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(voice);
            return;
        }
        let gains = self.target_volumes.categories;
        let incoming = voice.perceived_loudness(gains[voice.category.index()]);
        let quietest = self
            .voices
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                slot.as_ref().map(|current| {
                    (
                        index,
                        current.perceived_loudness(gains[current.category.index()]),
                    )
                })
            })
            .min_by(|first, second| first.1.total_cmp(&second.1));
        match quietest {
            Some((index, loudness)) if loudness < incoming => {
                if let Some(stolen) = self.voices[index].replace(voice) {
                    self.absorb_output(stolen.last_output);
                    self.retire(stolen);
                }
                self.stats.stolen_voices.fetch_add(1, Ordering::Relaxed);
            }
            _ => {
                self.retire(voice);
                self.stats.rejected_voices.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    fn smooth_controls(&mut self, frames: usize) {
        let gain_smoothing = self.block_smoothing(frames, GAIN_SMOOTHING_SECONDS);
        approach(
            &mut self.volumes.master,
            self.target_volumes.master,
            gain_smoothing,
        );
        for (current, target) in self
            .volumes
            .categories
            .iter_mut()
            .zip(self.target_volumes.categories)
        {
            approach(current, target, gain_smoothing);
        }
        let smoothing = self.block_smoothing(frames, ENVIRONMENT_SMOOTHING_SECONDS);
        let target = self.target_environment;
        let environment = &mut self.environment;
        for (current, target) in [
            (&mut environment.room_size, target.room_size),
            (&mut environment.reverb_seconds, target.reverb_seconds),
            (&mut environment.damping, target.damping),
            (&mut environment.reverb_level, target.reverb_level),
        ] {
            approach(current, target, smoothing);
        }
        approach(
            &mut environment.underwater,
            target.underwater,
            gain_smoothing,
        );
    }

    fn block_smoothing(&self, frames: usize, seconds: f32) -> f32 {
        1.0 - (-(frames as f32) / (seconds * self.sample_rate)).exp()
    }

    fn mix_voices(&mut self, frames: usize) {
        let mut active = 0;
        for index in 0..MAXIMUM_VOICES {
            let Some(voice) = self.voices[index].as_mut() else {
                continue;
            };
            active += 1;
            let mut buses = VoiceBuses {
                left: &mut self.left[..frames],
                right: &mut self.right[..frames],
                reverb: &mut self.reverb_input[..frames],
            };
            let category_gain = self.volumes.categories[voice.category.index()];
            voice.mix(&mut buses, self.sample_rate, category_gain);
            if voice.finished
                && let Some(finished) = self.voices[index].take()
            {
                self.absorb_output(finished.last_output);
                self.retire(finished);
            }
        }
        self.stats.active_voices.store(active, Ordering::Relaxed);
    }

    fn absorb_output(&mut self, last_output: [f32; 2]) {
        for (residual, sample) in self.residual.iter_mut().zip(last_output) {
            *residual += sample;
        }
    }

    fn retire(&mut self, voice: Box<Voice>) {
        drop(self.retired.push(voice));
    }

    fn add_residual(&mut self, frames: usize) {
        if self.residual.iter().all(|sample| sample.abs() < 1.0e-6) {
            self.residual = [0.0; 2];
            return;
        }
        let decay = (-1.0 / (RESIDUAL_SECONDS * self.sample_rate)).exp();
        for index in 0..frames {
            self.left[index] += self.residual[0];
            self.right[index] += self.residual[1];
            self.residual[0] *= decay;
            self.residual[1] *= decay;
        }
    }

    fn apply_underwater(&mut self, frames: usize) {
        let amount = self.environment.underwater.clamp(0.0, 1.0);
        let bypassed = amount < 0.001;
        let cutoff = FULL_BANDWIDTH_HZ * (UNDERWATER_LOWPASS_HZ / FULL_BANDWIDTH_HZ).powf(amount);
        let coefficient = if bypassed {
            1.0
        } else {
            lowpass_coefficient(cutoff, self.sample_rate)
        };
        let [left_filter, right_filter] = &mut self.underwater_filters;
        left_filter.set_coefficient(coefficient);
        right_filter.set_coefficient(coefficient);
        if bypassed {
            if let Some(last) = frames.checked_sub(1) {
                left_filter.process(self.left[last]);
                right_filter.process(self.right[last]);
            }
            return;
        }
        for index in 0..frames {
            self.left[index] = left_filter.process(self.left[index]);
            self.right[index] = right_filter.process(self.right[index]);
        }
    }

    fn apply_master(&mut self, frames: usize) {
        let release = 1.0 - (-1.0 / (LIMITER_RELEASE_SECONDS * self.sample_rate)).exp();
        let mut peak = 0.0f32;
        for index in 0..frames {
            let left = self.left[index] * self.volumes.master;
            let right = self.right[index] * self.volumes.master;
            let level = left.abs().max(right.abs());
            self.limiter_gain += (1.0 - self.limiter_gain) * release;
            if level * self.limiter_gain > LIMITER_CEILING {
                self.limiter_gain = LIMITER_CEILING / level;
            }
            self.left[index] = left * self.limiter_gain;
            self.right[index] = right * self.limiter_gain;
            peak = peak.max(level * self.limiter_gain);
        }
        self.stats.peak.store(peak.to_bits(), Ordering::Relaxed);
    }
}

pub fn mixer_channel(sample_rate: u32) -> (MixerHandle, Mixer) {
    let sample_rate = sample_rate.max(8_000);
    let (command_producer, command_consumer) = RingBuffer::new(COMMAND_CAPACITY);
    let (retired_producer, retired_consumer) = RingBuffer::new(LIVE_VOICE_LIMIT + MAXIMUM_VOICES);
    let stats = Arc::new(MixerStats::default());
    let handle = MixerHandle {
        commands: command_producer,
        retired: retired_consumer,
        live: HashSet::with_capacity(LIVE_VOICE_LIMIT),
        stats: Arc::clone(&stats),
        sample_rate,
        next_id: 0,
    };
    let mixer = Mixer {
        sample_rate: sample_rate as f32,
        voices: std::array::from_fn(|_| None),
        commands: command_consumer,
        retired: retired_producer,
        volumes: MixerVolumes::default(),
        target_volumes: MixerVolumes::default(),
        environment: AcousticEnvironment::default(),
        target_environment: AcousticEnvironment::default(),
        reverb: Reverb::new(sample_rate as f32),
        underwater_filters: [OnePole::default(); 2],
        residual: [0.0; 2],
        limiter_gain: 1.0,
        stats,
        left: vec![0.0; BLOCK_FRAMES].into_boxed_slice(),
        right: vec![0.0; BLOCK_FRAMES].into_boxed_slice(),
        reverb_input: vec![0.0; BLOCK_FRAMES].into_boxed_slice(),
    };
    (handle, mixer)
}

fn approach(current: &mut f32, target: f32, amount: f32) {
    *current += (target - *current) * amount;
}

#[cfg(test)]
mod tests {
    use vox_vpack::audio::parse_sound_patch;

    use vox_vpack::audio::AudioCategory;

    use super::*;
    use crate::clip::AudioClip;
    use crate::stream::open_stream;
    use crate::synth::PatchVoice;
    use crate::voice::VoiceSource;

    const SAMPLE_RATE: u32 = 48_000;
    const TONE: &[u8] = include_bytes!("../fixtures/tone.ogg");

    fn constant_clip(seconds: f32) -> Arc<AudioClip> {
        let samples = vec![0.25; (seconds * SAMPLE_RATE as f32) as usize];
        Arc::new(AudioClip::from_samples(samples, 1, SAMPLE_RATE).expect("clipe"))
    }

    fn request(source: VoiceSource, gain: f32) -> VoiceRequest {
        VoiceRequest {
            source,
            category: AudioCategory::Effects,
            priority: 50,
            pitch: 1.0,
            positional: true,
            fade_in_seconds: 0.0,
            parameters: VoiceParameters {
                gain,
                ..VoiceParameters::default()
            },
        }
    }

    fn looping(gain: f32) -> VoiceRequest {
        request(
            VoiceSource::Clip {
                clip: constant_clip(1.0),
                looping: true,
            },
            gain,
        )
    }

    fn render(mixer: &mut Mixer, seconds: f32) -> Vec<f32> {
        let mut output = vec![0.0; (seconds * SAMPLE_RATE as f32) as usize * 2];
        mixer.render(&mut output, 2);
        output
    }

    fn energy(samples: &[f32]) -> f32 {
        samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32
    }

    #[test]
    fn mixes_procedural_clip_and_stream_on_the_same_bus() {
        let (mut handle, mut mixer) = mixer_channel(SAMPLE_RATE);
        let patch = parse_sound_patch("p", r#"{"kind":"noise","lowpass_hz":3000}"#).expect("patch");
        let clip = Arc::new(AudioClip::decode(TONE).expect("tom"));
        let (mut feeder, reader) = open_stream(Arc::from(TONE), true).expect("stream");
        feeder.feed();
        let sources = [
            VoiceSource::Patch(PatchVoice::new(&patch, SAMPLE_RATE, 1.0, 3)),
            VoiceSource::Clip {
                clip,
                looping: false,
            },
            VoiceSource::Stream(reader),
        ];
        for source in sources {
            handle.start(request(source, 0.5)).expect("voz");
        }
        let output = render(&mut mixer, 0.3);
        assert_eq!(handle.stats().active_voices, 3);
        assert!(energy(&output) > 1.0e-3);
        assert!(output.iter().all(|sample| sample.abs() <= 1.0));
        render(&mut mixer, 0.4);
        assert_eq!(handle.stats().active_voices, 2);
    }

    #[test]
    fn finished_voice_returns_to_the_handle() {
        let (mut handle, mut mixer) = mixer_channel(SAMPLE_RATE);
        let clip = constant_clip(0.05);
        let id = handle
            .start(request(
                VoiceSource::Clip {
                    clip: Arc::clone(&clip),
                    looping: false,
                },
                1.0,
            ))
            .expect("voz");
        render(&mut mixer, 0.1);
        assert_eq!(Arc::strong_count(&clip), 2);
        handle.collect_finished();
        assert!(!handle.is_live(id));
        assert_eq!(Arc::strong_count(&clip), 1);
        assert!(energy(&render(&mut mixer, 0.1)) < 1.0e-8);
    }

    #[test]
    fn stop_fades_without_a_click() {
        let (mut handle, mut mixer) = mixer_channel(SAMPLE_RATE);
        let id = handle.start(looping(1.0)).expect("voz");
        render(&mut mixer, 0.2);
        handle.stop(id, 0.05);
        let output = render(&mut mixer, 0.2);
        let largest_step = output
            .chunks_exact(2)
            .map(|frame| frame[0])
            .collect::<Vec<_>>()
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(largest_step < 0.01, "salto {largest_step}");
        assert_eq!(*output.last().expect("amostras"), 0.0);
    }

    #[test]
    fn louder_voice_steals_the_quietest_and_quiet_one_is_rejected() {
        let (mut handle, mut mixer) = mixer_channel(SAMPLE_RATE);
        let mut quietest = None;
        for index in 0..MAXIMUM_VOICES {
            let gain = if index == 10 { 0.01 } else { 0.1 };
            let id = handle.start(looping(gain));
            if index == 10 {
                quietest = id;
            }
        }
        render(&mut mixer, 0.01);
        let muffled = handle
            .start(VoiceRequest {
                parameters: VoiceParameters {
                    gain: 0.05,
                    lowpass_hz: 100.0,
                    ..VoiceParameters::default()
                },
                ..looping(0.05)
            })
            .expect("voz");
        let loud = handle.start(looping(0.5)).expect("voz");
        let ignored = handle.start(looping(0.001)).expect("voz");
        render(&mut mixer, 0.01);
        handle.collect_finished();
        let stats = handle.stats();
        assert_eq!(stats.active_voices as usize, MAXIMUM_VOICES);
        assert!(!handle.is_live(quietest.expect("voz baixa")));
        assert!(handle.is_live(loud));
        assert!(!handle.is_live(ignored));
        assert!(!handle.is_live(muffled));
        assert_eq!(stats.stolen_voices, 1);
        assert_eq!(stats.rejected_voices, 2);
    }

    #[test]
    fn category_volume_and_underwater_change_the_output() {
        let (mut handle, mut mixer) = mixer_channel(SAMPLE_RATE);
        let patch = parse_sound_patch(
            "p",
            r#"{"kind":"noise","color":"white","lowpass_hz":15000}"#,
        )
        .expect("patch");
        handle
            .start(request(
                VoiceSource::Patch(PatchVoice::new(&patch, SAMPLE_RATE, 1.0, 3)),
                0.5,
            ))
            .expect("voz");
        let open = energy(&render(&mut mixer, 0.5));
        handle.set_environment(AcousticEnvironment {
            underwater: 1.0,
            ..AcousticEnvironment::default()
        });
        render(&mut mixer, 0.5);
        let submerged = energy(&render(&mut mixer, 0.5));
        assert!(open > 5.0 * submerged);
        let mut volumes = MixerVolumes::default();
        volumes.categories[AudioCategory::Effects.index()] = 0.0;
        handle.set_volumes(volumes);
        render(&mut mixer, 1.0);
        assert!(energy(&render(&mut mixer, 0.2)) < 1.0e-8);
    }

    #[test]
    fn limiter_keeps_the_sum_of_loud_voices_below_the_ceiling() {
        let (mut handle, mut mixer) = mixer_channel(SAMPLE_RATE);
        for _ in 0..40 {
            handle.start(looping(4.0)).expect("voz");
        }
        let output = render(&mut mixer, 0.2);
        assert!(
            output
                .iter()
                .all(|sample| sample.abs() <= LIMITER_CEILING + 1.0e-3)
        );
    }

    #[test]
    fn renders_mono_and_surround_layouts() {
        let (mut handle, mut mixer) = mixer_channel(SAMPLE_RATE);
        handle.start(looping(1.0)).expect("voz");
        let mut mono = vec![0.0; 1000];
        mixer.render(&mut mono, 1);
        assert!(energy(&mono) > 0.0);
        let mut surround = vec![1.0; 600];
        mixer.render(&mut surround, 6);
        assert!(
            surround
                .chunks_exact(6)
                .all(|frame| frame[2..].iter().all(|&sample| sample == 0.0))
        );
    }
}
