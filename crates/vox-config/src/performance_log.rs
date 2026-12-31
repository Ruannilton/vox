use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::catalog::{read_setting, setting_catalog};
use crate::config::{Config, ConfigError};
use crate::ini_writer::replace_file;

const PERFORMANCE_LOG_FORMAT_VERSION: u32 = 1;
const MAXIMUM_MEASUREMENTS: usize = 32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerformanceLog {
    format_version: u32,
    measurements: Vec<PerformanceMeasurement>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerformanceMeasurement {
    pub graphics_card: String,
    pub engine_version: String,
    pub optimized_build: bool,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub graphics_milliseconds: f32,
    pub processor_milliseconds: f32,
    pub settings: BTreeMap<String, String>,
}

impl Default for PerformanceLog {
    fn default() -> Self {
        Self {
            format_version: PERFORMANCE_LOG_FORMAT_VERSION,
            measurements: Vec::new(),
        }
    }
}

impl PerformanceLog {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(log) if log.format_version == PERFORMANCE_LOG_FORMAT_VERSION => log,
            Ok(log) => {
                warn!(
                    "Medicoes de '{}' ignoradas: formato {}",
                    path.display(),
                    log.format_version
                );
                Self::default()
            }
            Err(error) => {
                warn!("Medicoes de '{}' ignoradas: {}", path.display(), error);
                Self::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| ConfigError::Invalid(error.to_string()))?;
        replace_file(path, &text)
    }

    pub fn record(&mut self, measurement: PerformanceMeasurement) {
        self.measurements
            .retain(|existing| !existing.same_conditions(&measurement));
        self.measurements.push(measurement);
        let excess = self.measurements.len().saturating_sub(MAXIMUM_MEASUREMENTS);
        self.measurements.drain(..excess);
    }

    pub fn measurements(&self) -> &[PerformanceMeasurement] {
        &self.measurements
    }
}

impl PerformanceMeasurement {
    pub(crate) fn is_valid(&self) -> bool {
        let valid_time = |milliseconds: f32| milliseconds.is_finite() && milliseconds > 0.0;
        self.width > 0
            && self.height > 0
            && self.frames > 0
            && valid_time(self.graphics_milliseconds)
            && valid_time(self.processor_milliseconds)
    }

    fn same_conditions(&self, other: &Self) -> bool {
        self.graphics_card == other.graphics_card
            && self.optimized_build == other.optimized_build
            && (self.width, self.height) == (other.width, other.height)
            && self.settings == other.settings
    }
}

pub fn measured_settings(configuration: &Config) -> BTreeMap<String, String> {
    setting_catalog()
        .iter()
        .filter(|descriptor| !matches!(descriptor.section, "save" | "audio"))
        .map(|descriptor| {
            (
                format!("{}.{}", descriptor.section, descriptor.key),
                read_setting(configuration, descriptor).to_ini_text(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measurement(width: u32, graphics_milliseconds: f32) -> PerformanceMeasurement {
        PerformanceMeasurement {
            graphics_card: "Placa".to_owned(),
            engine_version: "0.1.0".to_owned(),
            optimized_build: true,
            width,
            height: 720,
            frames: 600,
            graphics_milliseconds,
            processor_milliseconds: 2.0,
            settings: BTreeMap::new(),
        }
    }

    #[test]
    fn performance_log_replaces_equivalent_measurement_and_keeps_newest_last() {
        let mut log = PerformanceLog::default();
        log.record(measurement(1280, 4.0));
        log.record(measurement(1920, 6.0));
        log.record(measurement(1280, 5.0));
        let times: Vec<f32> = log
            .measurements()
            .iter()
            .map(|entry| entry.graphics_milliseconds)
            .collect();
        assert_eq!(times, [6.0, 5.0]);
        for width in 1..=MAXIMUM_MEASUREMENTS as u32 {
            log.record(measurement(width, 1.0));
        }
        assert_eq!(log.measurements().len(), MAXIMUM_MEASUREMENTS);
        assert_eq!(log.measurements()[0].width, 1);
    }

    #[test]
    fn performance_log_survives_the_disk_and_ignores_unreadable_files() {
        let directory =
            std::env::temp_dir().join(format!("vox-performance-log-{}", std::process::id()));
        let path = directory.join("medicoes").join("vox.json");
        assert_eq!(PerformanceLog::load(&path), PerformanceLog::default());
        let mut log = PerformanceLog::default();
        log.record(measurement(1280, 4.25));
        log.save(&path).expect("gravar");
        assert_eq!(PerformanceLog::load(&path), log);
        fs::write(&path, r#"{"format_version":9,"measurements":[]}"#).expect("gravar");
        assert_eq!(PerformanceLog::load(&path), PerformanceLog::default());
        fs::write(&path, "{").expect("gravar");
        assert_eq!(PerformanceLog::load(&path), PerformanceLog::default());
        let _ = fs::remove_dir_all(directory);
    }
}
