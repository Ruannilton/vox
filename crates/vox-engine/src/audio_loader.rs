use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use vox_audio::{
    AudioClip, PatchVoice, StreamFeeder, StreamState, VoiceSource, ogg_duration_seconds,
    open_stream,
};
use vox_vpack::audio::{SoundPatch, SoundSource};

use crate::job_system::{JobPriority, JobSystem};

const STREAMED_ABOVE_SECONDS: f32 = 10.0;

#[derive(Clone, Debug)]
pub(crate) struct SoundAsset {
    pub(crate) name: String,
    pub(crate) data: Arc<[u8]>,
}

pub(crate) struct SoundBank {
    samples: Vec<SampleSlot>,
    patches: Vec<SoundPatch>,
    feeders: Vec<ActiveFeeder>,
    job_system: Option<Arc<JobSystem>>,
    cancelled: Arc<AtomicBool>,
}

pub(crate) struct SourceRequest {
    pub(crate) source: SoundSource,
    pub(crate) looping: bool,
    pub(crate) pitch: f32,
    pub(crate) seed: u32,
    pub(crate) sample_rate: u32,
}

struct SampleSlot {
    name: String,
    data: Arc<[u8]>,
    is_streamed: bool,
    clip: Arc<Mutex<ClipState>>,
}

struct ActiveFeeder {
    feeder: Arc<Mutex<StreamFeeder>>,
    is_busy: Arc<AtomicBool>,
    is_finished: Arc<AtomicBool>,
}

struct BusyGuard(Arc<AtomicBool>);

#[derive(Clone, Default)]
enum ClipState {
    #[default]
    Waiting,
    Loading,
    Ready(Arc<AudioClip>),
    Broken,
}

impl SoundBank {
    pub(crate) fn new(
        assets: &[SoundAsset],
        patches: Vec<SoundPatch>,
        job_system: Option<Arc<JobSystem>>,
    ) -> Self {
        let _zone = vox_tracy::zone_span("audio_bank_load");
        let samples = assets
            .iter()
            .map(|asset| SampleSlot {
                name: asset.name.clone(),
                data: Arc::clone(&asset.data),
                is_streamed: ogg_duration_seconds(&asset.data)
                    .is_some_and(|seconds| seconds > STREAMED_ABOVE_SECONDS),
                clip: Arc::default(),
            })
            .collect();
        let bank = Self {
            samples,
            patches,
            feeders: Vec::new(),
            job_system,
            cancelled: Arc::default(),
        };
        for slot in bank.samples.iter().filter(|slot| !slot.is_streamed) {
            bank.load(slot, JobPriority::Background);
        }
        bank
    }

    pub(crate) fn open(&mut self, request: &SourceRequest) -> Option<VoiceSource> {
        match request.source {
            SoundSource::Patch(index) => self.patches.get(index as usize).map(|patch| {
                VoiceSource::Patch(PatchVoice::new(
                    patch,
                    request.sample_rate,
                    request.pitch,
                    request.seed,
                ))
            }),
            SoundSource::Asset(index) => {
                let slot = self.samples.get(index as usize)?;
                if slot.is_streamed {
                    return self.open_streamed(index as usize, request.looping);
                }
                let state = slot.clip.lock().clone();
                match state {
                    ClipState::Ready(clip) => Some(VoiceSource::Clip {
                        clip,
                        looping: request.looping,
                    }),
                    ClipState::Waiting => {
                        self.load(slot, JobPriority::Interactive);
                        None
                    }
                    ClipState::Loading | ClipState::Broken => None,
                }
            }
        }
    }

    pub(crate) fn pump_streams(&mut self) {
        if self.feeders.is_empty() {
            return;
        }
        let _zone = vox_tracy::zone_span("audio_streams");
        self.feeders
            .retain(|active| !active.is_finished.load(Ordering::Acquire));
        for active in &self.feeders {
            active.pump(self.job_system.as_ref());
        }
    }

    pub(crate) fn stream_count(&self) -> usize {
        self.feeders.len()
    }

    pub(crate) fn cancel_and_wait(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        for active in self.feeders.drain(..) {
            while active.is_busy.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
        }
    }

    fn open_streamed(&mut self, index: usize, looping: bool) -> Option<VoiceSource> {
        let slot = &self.samples[index];
        let (feeder, reader) = match open_stream(Arc::clone(&slot.data), looping) {
            Ok(stream) => stream,
            Err(error) => {
                tracing::warn!("Som '{}' nao abriu: {}", slot.name, error);
                return None;
            }
        };
        let active = ActiveFeeder {
            feeder: Arc::new(Mutex::new(feeder)),
            is_busy: Arc::default(),
            is_finished: Arc::default(),
        };
        active.pump(self.job_system.as_ref());
        self.feeders.push(active);
        Some(VoiceSource::Stream(reader))
    }

    fn load(&self, slot: &SampleSlot, priority: JobPriority) {
        {
            let mut state = slot.clip.lock();
            if !matches!(*state, ClipState::Waiting) {
                return;
            }
            *state = ClipState::Loading;
        }
        let clip = Arc::clone(&slot.clip);
        let data = Arc::clone(&slot.data);
        let name = slot.name.clone();
        let cancelled = Arc::clone(&self.cancelled);
        let decode = move || {
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            let _zone = vox_tracy::zone_span("audio_decode");
            *clip.lock() = match AudioClip::decode(&data) {
                Ok(decoded) => ClipState::Ready(Arc::new(decoded)),
                Err(error) => {
                    tracing::warn!("Som '{}' nao decodificou: {}", name, error);
                    ClipState::Broken
                }
            };
        };
        match self.job_system.as_ref() {
            Some(job_system) => {
                if !job_system.submit(priority, decode) {
                    *slot.clip.lock() = ClipState::Waiting;
                }
            }
            None => decode(),
        }
    }
}

impl ActiveFeeder {
    fn pump(&self, job_system: Option<&Arc<JobSystem>>) {
        if self.is_busy.load(Ordering::Acquire) {
            return;
        }
        let needs_samples = {
            let feeder = self.feeder.lock();
            feeder.is_abandoned() || feeder.needs_samples()
        };
        if !needs_samples {
            return;
        }
        self.is_busy.store(true, Ordering::Release);
        let feeder = Arc::clone(&self.feeder);
        let is_finished = Arc::clone(&self.is_finished);
        let busy = BusyGuard(Arc::clone(&self.is_busy));
        let feed = move || {
            let _busy = busy;
            let _zone = vox_tracy::zone_span("audio_stream_feed");
            if feeder.lock().feed() == StreamState::Finished {
                is_finished.store(true, Ordering::Release);
            }
        };
        match job_system {
            Some(job_system) => {
                let _ = job_system.submit(JobPriority::Simulation, feed);
            }
            None => feed(),
        }
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONE: &[u8] = include_bytes!("../../vox-audio/fixtures/tone.ogg");

    fn tone_bank(job_system: Option<Arc<JobSystem>>) -> SoundBank {
        SoundBank::new(
            &[
                SoundAsset {
                    name: "t:tone".to_owned(),
                    data: TONE.into(),
                },
                SoundAsset {
                    name: "t:broken".to_owned(),
                    data: vec![0u8; 32].into(),
                },
            ],
            Vec::new(),
            job_system,
        )
    }

    fn request(index: u32) -> SourceRequest {
        SourceRequest {
            source: SoundSource::Asset(index),
            looping: false,
            pitch: 1.0,
            seed: 1,
            sample_rate: 48_000,
        }
    }

    #[test]
    fn audio_loader_opens_decoded_clip_and_skips_broken_one() {
        let mut bank = tone_bank(None);
        assert!(matches!(
            bank.open(&request(0)),
            Some(VoiceSource::Clip { looping: false, .. })
        ));
        assert!(bank.open(&request(1)).is_none());
        assert!(bank.open(&request(9)).is_none());
    }

    #[test]
    fn audio_loader_cancels_streams_without_leaving_jobs() {
        let job_system = Arc::new(JobSystem::new(1));
        let mut bank = tone_bank(Some(Arc::clone(&job_system)));
        let reader = bank.open_streamed(0, true);
        assert!(reader.is_some());
        assert_eq!(bank.stream_count(), 1);
        bank.cancel_and_wait();
        assert_eq!(bank.stream_count(), 0);
        job_system.shutdown();
    }
}
