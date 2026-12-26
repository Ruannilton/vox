use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use tracing::{info, warn};
use vox_config::{Config, PerformanceLog, PerformanceMeasurement, measured_settings};

const NEW_SETTINGS_WARMUP: Duration = Duration::from_secs(10);
const RESUME_WARMUP: Duration = Duration::from_secs(2);
const MINIMUM_DURATION: Duration = Duration::from_secs(10);
const LONGEST_FRAME: Duration = Duration::from_millis(250);
const BUCKET_MILLISECONDS: f32 = 0.05;
const BUCKET_COUNT: usize = 5_000;

#[derive(Clone, Copy, Debug)]
pub struct FrameSample {
    pub interval: Duration,
    pub width: u32,
    pub height: u32,
    pub graphics_milliseconds: f32,
    pub processor_milliseconds: f32,
}

pub struct PerformanceRecorder {
    path: PathBuf,
    graphics_card: String,
    engine_version: String,
    segment: Option<Segment>,
    settings_may_have_changed: bool,
    warmup: Duration,
}

struct Segment {
    settings: BTreeMap<String, String>,
    width: u32,
    height: u32,
    measured: Duration,
    graphics: TimeHistogram,
    processor: TimeHistogram,
}

struct TimeHistogram {
    buckets: Vec<u32>,
    count: u32,
}

impl PerformanceRecorder {
    pub fn new(path: PathBuf, graphics_card: String, engine_version: String) -> Self {
        Self {
            path,
            graphics_card,
            engine_version,
            segment: None,
            settings_may_have_changed: true,
            warmup: NEW_SETTINGS_WARMUP,
        }
    }

    pub fn interrupt(&mut self) {
        self.settings_may_have_changed = true;
        self.warmup = self.warmup.max(RESUME_WARMUP);
    }

    pub fn observe(&mut self, configuration: &Config, sample: FrameSample) {
        let resized = self
            .segment
            .as_ref()
            .is_none_or(|segment| (segment.width, segment.height) != (sample.width, sample.height));
        if resized || self.settings_may_have_changed {
            self.settings_may_have_changed = false;
            let settings = measured_settings(configuration);
            let changed = self
                .segment
                .as_ref()
                .is_none_or(|segment| segment.settings != settings);
            if resized || changed {
                self.finish();
                self.warmup = NEW_SETTINGS_WARMUP;
                self.segment = Some(Segment::new(settings, sample.width, sample.height));
            }
        }
        if sample.interval > LONGEST_FRAME {
            return;
        }
        if !self.warmup.is_zero() {
            self.warmup = self.warmup.saturating_sub(sample.interval);
            return;
        }
        if let Some(segment) = &mut self.segment {
            segment.measured += sample.interval;
            segment.graphics.add(sample.graphics_milliseconds);
            segment.processor.add(sample.processor_milliseconds);
        }
    }

    pub fn finish(&mut self) {
        let Some(segment) = self.segment.take() else {
            return;
        };
        if segment.measured < MINIMUM_DURATION {
            return;
        }
        let (Some(graphics_milliseconds), Some(processor_milliseconds)) =
            (segment.graphics.median(), segment.processor.median())
        else {
            return;
        };
        let _zone = vox_tracy::zone_span("performance_measurement_save");
        let measurement = PerformanceMeasurement {
            graphics_card: self.graphics_card.clone(),
            engine_version: self.engine_version.clone(),
            optimized_build: !cfg!(debug_assertions),
            width: segment.width,
            height: segment.height,
            frames: segment.graphics.count,
            graphics_milliseconds,
            processor_milliseconds,
            settings: segment.settings,
        };
        info!(
            "Medicao de desempenho: gpu={:.2}ms cpu={:.2}ms quadros={} resolucao={}x{}",
            graphics_milliseconds,
            processor_milliseconds,
            measurement.frames,
            measurement.width,
            measurement.height
        );
        let mut log = PerformanceLog::load(&self.path);
        log.record(measurement);
        if let Err(error) = log.save(&self.path) {
            warn!(
                "Falha ao gravar a medicao em '{}': {}",
                self.path.display(),
                error
            );
        }
    }
}

impl Segment {
    fn new(settings: BTreeMap<String, String>, width: u32, height: u32) -> Self {
        Self {
            settings,
            width,
            height,
            measured: Duration::ZERO,
            graphics: TimeHistogram::new(),
            processor: TimeHistogram::new(),
        }
    }
}

impl TimeHistogram {
    fn new() -> Self {
        Self {
            buckets: vec![0; BUCKET_COUNT],
            count: 0,
        }
    }

    fn add(&mut self, milliseconds: f32) {
        let bucket = (milliseconds / BUCKET_MILLISECONDS) as usize;
        self.buckets[bucket.min(BUCKET_COUNT - 1)] += 1;
        self.count += 1;
    }

    fn median(&self) -> Option<f32> {
        let middle = self.count.div_ceil(2);
        let mut accumulated = 0;
        self.buckets
            .iter()
            .position(|samples| {
                accumulated += samples;
                accumulated >= middle && accumulated > 0
            })
            .map(|bucket| (bucket as f32 + 0.5) * BUCKET_MILLISECONDS)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const FRAME: Duration = Duration::from_millis(10);

    fn recorder(label: &str) -> PerformanceRecorder {
        let path = std::env::temp_dir()
            .join(format!(
                "vox-performance-recorder-{label}-{}",
                std::process::id()
            ))
            .join("vox.json");
        if let Some(directory) = path.parent() {
            let _ = fs::remove_dir_all(directory);
        }
        PerformanceRecorder::new(path, "Placa".to_owned(), "0.1.0".to_owned())
    }

    fn sample(graphics_milliseconds: f32) -> FrameSample {
        FrameSample {
            interval: FRAME,
            width: 1280,
            height: 720,
            graphics_milliseconds,
            processor_milliseconds: 2.0,
        }
    }

    fn play(
        recorder: &mut PerformanceRecorder,
        configuration: &Config,
        seconds: u32,
        graphics: f32,
    ) {
        for _ in 0..seconds * 100 {
            recorder.observe(configuration, sample(graphics));
        }
    }

    fn configuration(text: &str) -> Config {
        Config::parse_from_str(text, "teste").expect("configuracao valida")
    }

    fn recorded(recorder: &mut PerformanceRecorder) -> Vec<PerformanceMeasurement> {
        recorder.finish();
        let measurements = PerformanceLog::load(&recorder.path).measurements().to_vec();
        if let Some(directory) = recorder.path.parent() {
            let _ = fs::remove_dir_all(directory);
        }
        measurements
    }

    #[test]
    fn performance_recorder_ignores_warmup_and_spikes() {
        let mut recorder = recorder("warmup");
        let configuration = configuration("");
        play(&mut recorder, &configuration, 10, 40.0);
        play(&mut recorder, &configuration, 11, 5.0);
        play(&mut recorder, &configuration, 2, 90.0);
        let measurements = recorded(&mut recorder);
        assert_eq!(measurements.len(), 1);
        assert!((measurements[0].graphics_milliseconds - 5.0).abs() <= BUCKET_MILLISECONDS);
        assert!((measurements[0].processor_milliseconds - 2.0).abs() <= BUCKET_MILLISECONDS);
        assert_eq!(measurements[0].frames, 1300);
        assert_eq!(measurements[0].settings, measured_settings(&configuration));
    }

    #[test]
    fn performance_recorder_discards_short_sessions() {
        let mut recorder = recorder("short");
        play(&mut recorder, &configuration(""), 19, 5.0);
        assert!(recorded(&mut recorder).is_empty());
    }

    #[test]
    fn performance_recorder_separates_changed_settings_and_continues_after_a_pause() {
        let mut recorder = recorder("settings");
        let light = configuration("[lighting]\ngi_mode=off\n");
        let heavy = configuration("[lighting]\ngi_mode=wavefront_pt\n");
        play(&mut recorder, &light, 16, 4.0);
        recorder.interrupt();
        play(&mut recorder, &light, 8, 4.0);
        recorder.interrupt();
        play(&mut recorder, &heavy, 25, 12.0);
        let measurements = recorded(&mut recorder);
        assert_eq!(measurements.len(), 2);
        assert_eq!(measurements[0].frames, 1200);
        assert_eq!(measurements[1].settings["lighting.gi_mode"], "wavefront_pt");
        assert!((measurements[1].graphics_milliseconds - 12.0).abs() <= BUCKET_MILLISECONDS);
    }
}
