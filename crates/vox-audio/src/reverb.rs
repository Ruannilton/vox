use crate::mixer::AcousticEnvironment;
use crate::synth::{OnePole, lowpass_coefficient};

const LINE_COUNT: usize = 8;
const REFLECTION_COUNT: usize = 6;
const LINE_SECONDS: [f32; LINE_COUNT] = [
    0.0297, 0.0371, 0.0411, 0.0437, 0.0533, 0.0617, 0.0683, 0.0797,
];
const REFLECTION_RATIOS: [f32; REFLECTION_COUNT] = [0.31, 0.47, 0.62, 0.79, 0.91, 1.0];
const REFLECTION_GAINS: [f32; REFLECTION_COUNT] = [0.55, -0.48, 0.42, 0.36, -0.3, 0.25];
const MAXIMUM_REFLECTION_SECONDS: f32 = 0.12;
const SPEED_OF_SOUND: f32 = 343.0;
const HADAMARD_SCALE: f32 = 0.353_553_4;
const BRIGHT_DAMPING_HZ: f32 = 12_000.0;
const DARK_DAMPING_HZ: f32 = 1_200.0;
const SILENCE: f32 = 1.0e-5;
const SILENCE_SECONDS: f32 = 0.2;

pub(crate) struct Reverb {
    lines: [DelayLine; LINE_COUNT],
    line_gains: [f32; LINE_COUNT],
    dampers: [OnePole; LINE_COUNT],
    reflections: DelayLine,
    reflection_delays: [f32; REFLECTION_COUNT],
    sample_rate: f32,
    level: f32,
    quiet_frames: usize,
}

struct DelayLine {
    samples: Box<[f32]>,
    index: usize,
}

impl Reverb {
    pub(crate) fn new(sample_rate: f32) -> Self {
        Self {
            lines: LINE_SECONDS.map(|seconds| DelayLine::new((seconds * sample_rate) as usize)),
            line_gains: [0.0; LINE_COUNT],
            dampers: [OnePole::default(); LINE_COUNT],
            reflections: DelayLine::new((MAXIMUM_REFLECTION_SECONDS * sample_rate) as usize + 2),
            reflection_delays: [1.0; REFLECTION_COUNT],
            sample_rate,
            level: 0.0,
            quiet_frames: 0,
        }
    }

    pub(crate) fn configure(&mut self, environment: &AcousticEnvironment) {
        let damping_hz = BRIGHT_DAMPING_HZ
            + (DARK_DAMPING_HZ - BRIGHT_DAMPING_HZ) * environment.damping.clamp(0.0, 1.0);
        let coefficient = lowpass_coefficient(damping_hz, self.sample_rate);
        let decay = environment.reverb_seconds.max(0.05);
        for ((gain, damper), seconds) in self
            .line_gains
            .iter_mut()
            .zip(&mut self.dampers)
            .zip(LINE_SECONDS)
        {
            *gain = 10.0f32.powf(-3.0 * seconds / decay);
            damper.set_coefficient(coefficient);
        }
        let longest = (2.0 * environment.room_size / SPEED_OF_SOUND)
            .clamp(0.002, MAXIMUM_REFLECTION_SECONDS)
            * self.sample_rate;
        for (delay, ratio) in self.reflection_delays.iter_mut().zip(REFLECTION_RATIOS) {
            *delay = longest * ratio;
        }
        self.level = environment.reverb_level;
    }

    pub(crate) fn process(&mut self, input: &[f32], left: &mut [f32], right: &mut [f32]) {
        let input_peak = input
            .iter()
            .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        let silence_limit = (SILENCE_SECONDS * self.sample_rate) as usize;
        if input_peak < SILENCE && self.quiet_frames > silence_limit {
            return;
        }
        let mut output_peak = input_peak;
        for (index, &sample) in input.iter().enumerate() {
            let [reflected_left, reflected_right] = self.reflect(sample);
            let mut outputs = [0.0f32; LINE_COUNT];
            for (line_index, output) in outputs.iter_mut().enumerate() {
                let delayed = self.lines[line_index].oldest() * self.line_gains[line_index];
                *output = self.dampers[line_index].process(delayed);
            }
            let tail_left = outputs[0] + outputs[2] - outputs[4] + outputs[6];
            let tail_right = outputs[1] - outputs[3] + outputs[5] + outputs[7];
            hadamard(&mut outputs);
            for (line, feedback) in self.lines.iter_mut().zip(outputs) {
                line.push(flush_denormal(feedback + sample * HADAMARD_SCALE));
            }
            let wet = [
                (reflected_left + tail_left) * self.level,
                (reflected_right + tail_right) * self.level,
            ];
            left[index] += wet[0];
            right[index] += wet[1];
            output_peak = output_peak
                .max(tail_left.abs())
                .max(tail_right.abs())
                .max(reflected_left.abs());
        }
        if output_peak < SILENCE {
            self.quiet_frames += input.len();
        } else {
            self.quiet_frames = 0;
        }
    }

    fn reflect(&mut self, sample: f32) -> [f32; 2] {
        self.reflections.push(sample);
        let mut output = [0.0f32; 2];
        for (index, (delay, gain)) in self
            .reflection_delays
            .iter()
            .zip(REFLECTION_GAINS)
            .enumerate()
        {
            output[index % 2] += self.reflections.recent(*delay as usize) * gain;
        }
        output
    }
}

impl DelayLine {
    fn new(length: usize) -> Self {
        Self {
            samples: vec![0.0; length.max(2)].into_boxed_slice(),
            index: 0,
        }
    }

    fn oldest(&self) -> f32 {
        self.samples[self.index]
    }

    fn recent(&self, delay: usize) -> f32 {
        let length = self.samples.len();
        let delay = delay.min(length - 1) + 1;
        self.samples[(self.index + length - delay) % length]
    }

    fn push(&mut self, sample: f32) {
        self.samples[self.index] = sample;
        self.index = (self.index + 1) % self.samples.len();
    }
}

fn hadamard(values: &mut [f32; LINE_COUNT]) {
    let mut span = 1;
    while span < LINE_COUNT {
        for start in (0..LINE_COUNT).step_by(span * 2) {
            for index in start..start + span {
                let first = values[index];
                let second = values[index + span];
                values[index] = first + second;
                values[index + span] = first - second;
            }
        }
        span *= 2;
    }
    for value in values {
        *value *= HADAMARD_SCALE;
    }
}

fn flush_denormal(value: f32) -> f32 {
    if value.abs() < 1.0e-15 { 0.0 } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;

    fn tail_energy(environment: &AcousticEnvironment, from_seconds: f32) -> f32 {
        let mut reverb = Reverb::new(SAMPLE_RATE);
        reverb.configure(environment);
        let mut input = vec![0.0; 72_000];
        input[0] = 1.0;
        let mut left = vec![0.0; input.len()];
        let mut right = vec![0.0; input.len()];
        for block in 0..input.len() / 256 {
            let range = block * 256..(block + 1) * 256;
            reverb.process(
                &input[range.clone()],
                &mut left[range.clone()],
                &mut right[range],
            );
        }
        let start = (from_seconds * SAMPLE_RATE) as usize;
        left[start..]
            .iter()
            .chain(&right[start..])
            .map(|sample| sample * sample)
            .sum()
    }

    fn environment(room_size: f32, reverb_seconds: f32, reverb_level: f32) -> AcousticEnvironment {
        AcousticEnvironment {
            room_size,
            reverb_seconds,
            reverb_level,
            ..AcousticEnvironment::default()
        }
    }

    #[test]
    fn cave_tail_outlasts_room_and_open_sky() {
        let cave = tail_energy(&environment(30.0, 4.0, 0.6), 0.5);
        let room = tail_energy(&environment(4.0, 0.4, 0.5), 0.5);
        let open_sky = tail_energy(&environment(60.0, 0.2, 0.0), 0.5);
        assert!(cave > 50.0 * room, "caverna {cave} sala {room}");
        assert_eq!(open_sky, 0.0);
    }

    #[test]
    fn long_reverb_stays_stable() {
        let late = tail_energy(&environment(40.0, 8.0, 1.0), 1.2);
        let early = tail_energy(&environment(40.0, 8.0, 1.0), 0.0);
        assert!(late.is_finite() && late < early);
    }
}
