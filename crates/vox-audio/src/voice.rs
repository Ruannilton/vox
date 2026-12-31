use std::sync::Arc;

use vox_vpack::audio::AudioCategory;

use crate::clip::AudioClip;
use crate::spatial::pan_gains;
use crate::stream::StreamReader;
use crate::synth::{OnePole, PatchVoice, lowpass_coefficient};

pub const FULL_BANDWIDTH_HZ: f32 = 18_000.0;
const DELAY_LINE_SAMPLES: usize = 128;
const INTERAURAL_DELAY_SECONDS: f32 = 0.000_66;
const PARAMETER_SMOOTHING_SECONDS: f32 = 0.02;
const AUDIBLE_BANDWIDTH_HZ: f32 = 4_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceParameters {
    pub gain: f32,
    pub pan: f32,
    pub lowpass_hz: f32,
    pub reverb_send: f32,
}

pub enum VoiceSource {
    Clip { clip: Arc<AudioClip>, looping: bool },
    Stream(StreamReader),
    Patch(PatchVoice),
}

pub struct VoiceRequest {
    pub source: VoiceSource,
    pub category: AudioCategory,
    pub priority: u8,
    pub pitch: f32,
    pub positional: bool,
    pub fade_in_seconds: f32,
    pub parameters: VoiceParameters,
}

pub(crate) struct Voice {
    pub(crate) id: VoiceId,
    pub(crate) category: AudioCategory,
    pub(crate) last_output: [f32; 2],
    pub(crate) finished: bool,
    priority: u8,
    positional: bool,
    cursor: SourceCursor,
    target: VoiceParameters,
    smoothed: Option<VoiceParameters>,
    fade: f32,
    fade_step: f32,
    filters: [OnePole; 2],
    delay_line: [f32; DELAY_LINE_SAMPLES],
    delay_index: usize,
}

pub(crate) struct VoiceBuses<'a> {
    pub(crate) left: &'a mut [f32],
    pub(crate) right: &'a mut [f32],
    pub(crate) reverb: &'a mut [f32],
}

enum SourceCursor {
    Clip {
        clip: Arc<AudioClip>,
        looping: bool,
        position: f64,
        step: f64,
    },
    Stream {
        reader: StreamReader,
        previous: [f32; 2],
        next: [f32; 2],
        fraction: f32,
        step: f32,
    },
    Patch(PatchVoice),
}

impl Default for VoiceParameters {
    fn default() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            lowpass_hz: FULL_BANDWIDTH_HZ,
            reverb_send: 0.0,
        }
    }
}

impl Voice {
    pub(crate) fn new(id: VoiceId, request: VoiceRequest, sample_rate: f32) -> Self {
        let pitch = request.pitch.clamp(0.1, 8.0);
        let cursor = match request.source {
            VoiceSource::Clip { clip, looping } => {
                let step =
                    f64::from(clip.sample_rate()) * f64::from(pitch) / f64::from(sample_rate);
                SourceCursor::Clip {
                    clip,
                    looping,
                    position: 0.0,
                    step,
                }
            }
            VoiceSource::Stream(reader) => {
                let step = reader.sample_rate() as f32 * pitch / sample_rate;
                SourceCursor::Stream {
                    reader,
                    previous: [0.0; 2],
                    next: [0.0; 2],
                    fraction: 1.0,
                    step,
                }
            }
            VoiceSource::Patch(patch) => SourceCursor::Patch(patch),
        };
        let has_fade = request.fade_in_seconds > 0.0;
        Self {
            id,
            category: request.category,
            last_output: [0.0; 2],
            finished: false,
            priority: request.priority,
            positional: request.positional,
            cursor,
            target: request.parameters,
            smoothed: None,
            fade: if has_fade { 0.0 } else { 1.0 },
            fade_step: if has_fade {
                1.0 / (request.fade_in_seconds * sample_rate)
            } else {
                0.0
            },
            filters: [OnePole::default(); 2],
            delay_line: [0.0; DELAY_LINE_SAMPLES],
            delay_index: 0,
        }
    }

    pub(crate) fn set_parameters(&mut self, parameters: VoiceParameters) {
        self.target = parameters;
    }

    pub(crate) fn stop(&mut self, fade_seconds: f32, sample_rate: f32) {
        self.fade_step = -1.0 / (fade_seconds.max(0.005) * sample_rate);
    }

    pub(crate) fn perceived_loudness(&self, category_gain: f32) -> f32 {
        let bandwidth = (self.target.lowpass_hz / AUDIBLE_BANDWIDTH_HZ).clamp(0.0, 1.0);
        let importance = 0.25 + f32::from(self.priority) / 100.0;
        let fade = if self.fade_step < 0.0 { self.fade } else { 1.0 };
        self.target.gain * category_gain * bandwidth.sqrt() * importance * fade
    }

    pub(crate) fn mix(&mut self, buses: &mut VoiceBuses<'_>, sample_rate: f32, category_gain: f32) {
        let smoothing = 1.0 - (-1.0 / (PARAMETER_SMOOTHING_SECONDS * sample_rate)).exp();
        let mut current = self.smoothed.unwrap_or(self.target);
        let block_smoothing =
            1.0 - (-(buses.left.len() as f32) / (PARAMETER_SMOOTHING_SECONDS * sample_rate)).exp();
        current.lowpass_hz += (self.target.lowpass_hz - current.lowpass_hz) * block_smoothing;
        let coefficient = if current.lowpass_hz >= FULL_BANDWIDTH_HZ * 0.98 {
            1.0
        } else {
            lowpass_coefficient(current.lowpass_hz, sample_rate)
        };
        for filter in &mut self.filters {
            filter.set_coefficient(coefficient);
        }
        let interaural = INTERAURAL_DELAY_SECONDS * sample_rate;
        for index in 0..buses.left.len() {
            let Some(frame) = self.cursor.next_frame() else {
                self.finished = true;
                break;
            };
            current.gain += (self.target.gain - current.gain) * smoothing;
            current.pan += (self.target.pan - current.pan) * smoothing;
            current.reverb_send += (self.target.reverb_send - current.reverb_send) * smoothing;
            self.fade = (self.fade + self.fade_step).clamp(0.0, 1.0);
            let level = current.gain * self.fade * category_gain;
            let filtered = [
                self.filters[0].process(frame[0]),
                self.filters[1].process(frame[1]),
            ];
            let mono = (filtered[0] + filtered[1]) * 0.5;
            let output = if self.positional {
                self.delay_line[self.delay_index] = mono;
                let gains = pan_gains(current.pan);
                let left = self.delayed(current.pan.max(0.0) * interaural) * gains[0];
                let right = self.delayed((-current.pan).max(0.0) * interaural) * gains[1];
                self.delay_index = (self.delay_index + 1) % DELAY_LINE_SAMPLES;
                [left * level, right * level]
            } else {
                [filtered[0] * level, filtered[1] * level]
            };
            buses.left[index] += output[0];
            buses.right[index] += output[1];
            buses.reverb[index] += mono * level * current.reverb_send;
            self.last_output = output;
            if self.fade_step < 0.0 && self.fade <= 0.0 {
                self.finished = true;
                break;
            }
        }
        self.smoothed = Some(current);
        self.finished |= self.cursor.is_finished();
    }

    fn delayed(&self, delay: f32) -> f32 {
        let delay = delay.min((DELAY_LINE_SAMPLES - 2) as f32);
        let whole = delay as usize;
        let fraction = delay - whole as f32;
        let read = |offset: usize| {
            self.delay_line[(self.delay_index + DELAY_LINE_SAMPLES - offset) % DELAY_LINE_SAMPLES]
        };
        let newer = read(whole);
        newer + (read(whole + 1) - newer) * fraction
    }
}

impl SourceCursor {
    fn is_finished(&self) -> bool {
        match self {
            Self::Clip {
                clip,
                looping,
                position,
                ..
            } => !looping && *position >= clip.frame_count() as f64,
            Self::Stream { reader, .. } => reader.is_drained(),
            Self::Patch(patch) => patch.is_finished(),
        }
    }

    fn next_frame(&mut self) -> Option<[f32; 2]> {
        match self {
            Self::Clip {
                clip,
                looping,
                position,
                step,
            } => {
                let frame_count = clip.frame_count();
                if *position >= frame_count as f64 {
                    if !*looping {
                        return None;
                    }
                    *position %= frame_count as f64;
                }
                let index = *position as usize;
                let fraction = (*position - index as f64) as f32;
                let following = if index + 1 < frame_count {
                    clip.frame(index + 1)
                } else if *looping {
                    clip.frame(0)
                } else {
                    [0.0; 2]
                };
                *position += *step;
                Some(interpolate(clip.frame(index), following, fraction))
            }
            Self::Stream {
                reader,
                previous,
                next,
                fraction,
                step,
            } => {
                while *fraction >= 1.0 {
                    let Some(frame) = reader.next_frame() else {
                        return Some([0.0; 2]);
                    };
                    *previous = *next;
                    *next = frame;
                    *fraction -= 1.0;
                }
                let output = interpolate(*previous, *next, *fraction);
                *fraction += *step;
                Some(output)
            }
            Self::Patch(patch) => {
                if patch.is_finished() {
                    return None;
                }
                let sample = patch.next_sample();
                Some([sample, sample])
            }
        }
    }
}

fn interpolate(first: [f32; 2], second: [f32; 2], fraction: f32) -> [f32; 2] {
    std::array::from_fn(|channel| first[channel] + (second[channel] - first[channel]) * fraction)
}
