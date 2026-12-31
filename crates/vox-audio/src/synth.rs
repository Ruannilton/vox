use std::f32::consts::{PI, TAU};

use vox_vpack::audio::{
    GRANULAR_GRAIN_LIMIT, GranularPatch, MODAL_MODE_LIMIT, ModalPatch, NoiseColor, NoisePatch,
    SoundPatch,
};

const DECAY_60_DB: f32 = -6.907_755;
const RELEASE_SECONDS: f32 = 0.05;
const PINK_OUTPUT_GAIN: f32 = 0.11;
const BROWN_OUTPUT_GAIN: f32 = 3.5;
const BROWN_LEAK: f32 = 0.02;

pub struct PatchVoice {
    generator: Generator,
    random: NoiseRandom,
}

enum Generator {
    Modal(ModalState),
    Noise(NoiseState),
    Granular(Box<GranularState>),
}

#[derive(Clone, Copy, Default)]
struct Resonator {
    coefficient: f32,
    damping: f32,
    first: f32,
    second: f32,
}

struct ModalState {
    resonators: [Resonator; MODAL_MODE_LIMIT],
    transient_level: f32,
    transient_decay: f32,
    transient_filter: OnePole,
    remaining: u32,
}

struct NoiseState {
    color: NoiseColor,
    pink: [f32; 7],
    brown: f32,
    lowpass: [OnePole; 2],
    highpass: OnePole,
    phase: f32,
    phase_step: f32,
    depth: f32,
    envelope: Envelope,
}

#[derive(Clone, Copy, Default)]
struct Grain {
    elapsed: u32,
    length: u32,
    phase: f32,
    phase_step: f32,
    step_ratio: f32,
    gain: f32,
}

struct GranularState {
    grains: [Grain; GRANULAR_GRAIN_LIMIT],
    interval_samples: f32,
    countdown: f32,
    grain_samples: [f32; 2],
    phase_steps: [f32; 2],
    noise: f32,
    glide: f32,
    envelope: Envelope,
}

struct Envelope {
    elapsed: f32,
    attack: f32,
    duration: f32,
    release: f32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct OnePole {
    state: f32,
    coefficient: f32,
}

pub(crate) struct NoiseRandom(u32);

impl PatchVoice {
    pub fn new(patch: &SoundPatch, sample_rate: u32, pitch: f32, seed: u32) -> Self {
        let sample_rate = sample_rate as f32;
        let mut random = NoiseRandom::new(seed);
        let generator = match patch {
            SoundPatch::Modal(modal) => {
                Generator::Modal(ModalState::new(modal, sample_rate, pitch))
            }
            SoundPatch::Noise(noise) => {
                Generator::Noise(NoiseState::new(noise, sample_rate, pitch, &mut random))
            }
            SoundPatch::Granular(granular) => {
                Generator::Granular(Box::new(GranularState::new(granular, sample_rate, pitch)))
            }
        };
        Self { generator, random }
    }

    pub fn is_finished(&self) -> bool {
        match &self.generator {
            Generator::Modal(state) => state.remaining == 0,
            Generator::Noise(state) => state.envelope.is_finished(),
            Generator::Granular(state) => state.envelope.is_finished(),
        }
    }

    pub fn next_sample(&mut self) -> f32 {
        match &mut self.generator {
            Generator::Modal(state) => state.next_sample(&mut self.random),
            Generator::Noise(state) => state.next_sample(&mut self.random),
            Generator::Granular(state) => state.next_sample(&mut self.random),
        }
    }
}

impl ModalState {
    fn new(patch: &ModalPatch, sample_rate: f32, pitch: f32) -> Self {
        let mut resonators = [Resonator::default(); MODAL_MODE_LIMIT];
        let mut longest = if patch.transient_gain > 0.0 {
            patch.transient_seconds
        } else {
            0.0
        };
        for (resonator, mode) in resonators.iter_mut().zip(&patch.modes) {
            let frequency = (mode.frequency * pitch).min(sample_rate * 0.45);
            let angle = TAU * frequency / sample_rate;
            let radius = (DECAY_60_DB / (mode.decay_seconds * sample_rate)).exp();
            *resonator = Resonator {
                coefficient: 2.0 * radius * angle.cos(),
                damping: -radius * radius,
                first: -mode.gain * angle.sin() / radius,
                second: -mode.gain * (2.0 * angle).sin() / (radius * radius),
            };
            longest = longest.max(mode.decay_seconds);
        }
        Self {
            resonators,
            transient_level: patch.transient_gain,
            transient_decay: (DECAY_60_DB / (patch.transient_seconds * sample_rate)).exp(),
            transient_filter: OnePole::lowpass(patch.transient_lowpass_hz * pitch, sample_rate),
            remaining: (longest * sample_rate).ceil().max(1.0) as u32,
        }
    }

    fn next_sample(&mut self, random: &mut NoiseRandom) -> f32 {
        if self.remaining == 0 {
            return 0.0;
        }
        self.remaining -= 1;
        let mut output = self
            .transient_filter
            .process(random.signed() * self.transient_level);
        self.transient_level *= self.transient_decay;
        for resonator in &mut self.resonators {
            let sample =
                resonator.coefficient * resonator.first + resonator.damping * resonator.second;
            resonator.second = resonator.first;
            resonator.first = sample;
            output += sample;
        }
        output
    }
}

impl NoiseState {
    fn new(patch: &NoisePatch, sample_rate: f32, pitch: f32, random: &mut NoiseRandom) -> Self {
        Self {
            color: patch.color,
            pink: [0.0; 7],
            brown: 0.0,
            lowpass: [OnePole::lowpass(patch.lowpass_hz * pitch, sample_rate); 2],
            highpass: OnePole::lowpass(patch.highpass_hz * pitch, sample_rate),
            phase: random.unit(),
            phase_step: patch.modulation_hz / sample_rate,
            depth: patch.modulation_depth,
            envelope: Envelope::new(patch.attack_seconds, patch.duration_seconds, sample_rate),
        }
    }

    fn next_sample(&mut self, random: &mut NoiseRandom) -> f32 {
        let white = random.signed();
        let colored = match self.color {
            NoiseColor::White => white,
            NoiseColor::Pink => self.next_pink(white),
            NoiseColor::Brown => {
                self.brown = (self.brown + BROWN_LEAK * white) / (1.0 + BROWN_LEAK);
                self.brown * BROWN_OUTPUT_GAIN
            }
        };
        let [first, second] = &mut self.lowpass;
        let softened = second.process(first.process(colored));
        let filtered = softened - self.highpass.process(softened);
        self.phase = (self.phase + self.phase_step).fract();
        let modulation = 1.0 - self.depth * (0.5 + 0.5 * (TAU * self.phase).cos());
        filtered * modulation * self.envelope.advance()
    }

    fn next_pink(&mut self, white: f32) -> f32 {
        let state = &mut self.pink;
        state[0] = 0.99886 * state[0] + white * 0.055_517_9;
        state[1] = 0.99332 * state[1] + white * 0.075_075_9;
        state[2] = 0.96900 * state[2] + white * 0.153_852;
        state[3] = 0.86650 * state[3] + white * 0.310_485_6;
        state[4] = 0.55000 * state[4] + white * 0.532_952_2;
        state[5] = -0.7616 * state[5] - white * 0.016_898;
        let sum = state.iter().sum::<f32>() + white * 0.5362;
        state[6] = white * 0.115_926;
        sum * PINK_OUTPUT_GAIN
    }
}

impl GranularState {
    fn new(patch: &GranularPatch, sample_rate: f32, pitch: f32) -> Self {
        let phase_step = |frequency: f32| (frequency * pitch).min(sample_rate * 0.45) / sample_rate;
        Self {
            grains: [Grain::default(); GRANULAR_GRAIN_LIMIT],
            interval_samples: sample_rate / patch.grains_per_second,
            countdown: 0.0,
            grain_samples: patch.grain_seconds.map(|seconds| seconds * sample_rate),
            phase_steps: patch.frequency_hz.map(phase_step),
            noise: patch.noise,
            glide: patch.glide,
            envelope: Envelope::new(0.0, patch.duration_seconds, sample_rate),
        }
    }

    fn next_sample(&mut self, random: &mut NoiseRandom) -> f32 {
        self.countdown -= 1.0;
        if self.countdown <= 0.0 {
            self.spawn_grain(random);
            self.countdown = -random.unit().max(1.0e-6).ln() * self.interval_samples;
        }
        let mut output = 0.0;
        for grain in &mut self.grains {
            if grain.elapsed >= grain.length {
                continue;
            }
            let window = (PI * grain.elapsed as f32 / grain.length as f32).sin();
            let tone = (TAU * grain.phase).sin();
            let texture = tone + (random.signed() - tone) * self.noise;
            output += texture * window * window * grain.gain;
            grain.phase = (grain.phase + grain.phase_step).fract();
            grain.phase_step *= grain.step_ratio;
            grain.elapsed += 1;
        }
        output * self.envelope.advance()
    }

    fn spawn_grain(&mut self, random: &mut NoiseRandom) {
        let Some(grain) = self
            .grains
            .iter_mut()
            .find(|grain| grain.elapsed >= grain.length)
        else {
            return;
        };
        let length = random
            .between(self.grain_samples[0], self.grain_samples[1])
            .max(2.0);
        *grain = Grain {
            elapsed: 0,
            length: length as u32,
            phase: random.unit(),
            phase_step: random.between(self.phase_steps[0], self.phase_steps[1]),
            step_ratio: (self.glide * std::f32::consts::LN_2 / length).exp(),
            gain: random.between(0.4, 1.0),
        };
    }
}

impl Envelope {
    fn new(attack_seconds: f32, duration_seconds: f32, sample_rate: f32) -> Self {
        let duration = if duration_seconds > 0.0 {
            duration_seconds * sample_rate
        } else {
            f32::INFINITY
        };
        Self {
            elapsed: 0.0,
            attack: attack_seconds * sample_rate,
            duration,
            release: (RELEASE_SECONDS.max(duration_seconds * 0.4) * sample_rate).min(duration),
        }
    }

    fn is_finished(&self) -> bool {
        self.elapsed >= self.duration
    }

    fn advance(&mut self) -> f32 {
        let attack = if self.elapsed < self.attack {
            self.elapsed / self.attack
        } else {
            1.0
        };
        if self.duration.is_infinite() {
            if self.elapsed < self.attack {
                self.elapsed += 1.0;
            }
            return attack;
        }
        let release = ((self.duration - self.elapsed) / self.release).clamp(0.0, 1.0);
        self.elapsed += 1.0;
        attack * release
    }
}

impl OnePole {
    pub(crate) fn lowpass(cutoff_hz: f32, sample_rate: f32) -> Self {
        Self {
            state: 0.0,
            coefficient: lowpass_coefficient(cutoff_hz, sample_rate),
        }
    }

    pub(crate) fn set_coefficient(&mut self, coefficient: f32) {
        self.coefficient = coefficient;
    }

    pub(crate) fn process(&mut self, input: f32) -> f32 {
        self.state += self.coefficient * (input - self.state);
        self.state
    }
}

impl NoiseRandom {
    pub(crate) fn new(seed: u32) -> Self {
        Self((seed.wrapping_mul(0x9E37_79B9) ^ 0x6D2B_79F5) | 1)
    }

    pub(crate) fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }

    fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    fn between(&mut self, minimum: f32, maximum: f32) -> f32 {
        minimum + (maximum - minimum) * self.unit()
    }
}

pub(crate) fn lowpass_coefficient(cutoff_hz: f32, sample_rate: f32) -> f32 {
    1.0 - (-TAU * cutoff_hz.min(sample_rate * 0.49) / sample_rate).exp()
}

#[cfg(test)]
mod tests {
    use vox_vpack::audio::parse_sound_patch;

    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    fn render(json_source: &str, pitch: f32, samples: usize) -> (Vec<f32>, bool) {
        let patch = parse_sound_patch("teste", json_source).expect("patch valido");
        let mut voice = PatchVoice::new(&patch, SAMPLE_RATE, pitch, 7);
        let output = (0..samples).map(|_| voice.next_sample()).collect();
        (output, voice.is_finished())
    }

    fn energy(samples: &[f32]) -> f32 {
        samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32
    }

    fn rising_crossings(samples: &[f32]) -> usize {
        samples
            .windows(2)
            .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
            .count()
    }

    #[test]
    fn modal_patch_rings_at_its_frequency_and_decays() {
        let patch =
            r#"{"kind":"modal","modes":[{"frequency":480,"decay_seconds":0.5,"gain":0.8}]}"#;
        let (samples, finished) = render(patch, 1.0, 24_000);
        assert!(finished);
        let cycles = rising_crossings(&samples[..4_800]);
        assert!((47..=49).contains(&cycles), "ciclos: {cycles}");
        assert!(energy(&samples[..2_400]) > 100.0 * energy(&samples[21_600..]));
        let (higher, _) = render(patch, 2.0, 4_800);
        assert!((94..=98).contains(&rising_crossings(&higher)));
    }

    #[test]
    fn noise_patch_respects_filter_and_duration() {
        let (bright, _) = render(
            r#"{"kind":"noise","color":"white","lowpass_hz":12000}"#,
            1.0,
            48_000,
        );
        let (dark, dark_finished) = render(
            r#"{"kind":"noise","color":"white","lowpass_hz":300}"#,
            1.0,
            48_000,
        );
        assert!(energy(&bright) > 20.0 * energy(&dark));
        assert!(!dark_finished);
        let (short, finished) = render(
            r#"{"kind":"noise","lowpass_hz":4000,"duration_seconds":0.1}"#,
            1.0,
            4_801,
        );
        assert!(finished);
        assert!(short[4_795].abs() < 0.01);
    }

    #[test]
    fn granular_patch_stays_bounded_and_audible() {
        let (samples, _) = render(
            r#"{"kind":"granular","grains_per_second":120,"grain_seconds":[0.005,0.03],"frequency_hz":[300,2000],"noise":0.5}"#,
            1.0,
            48_000,
        );
        assert!(energy(&samples) > 1.0e-4);
        assert!(
            samples
                .iter()
                .all(|sample| sample.abs() < GRANULAR_GRAIN_LIMIT as f32)
        );
    }
}
