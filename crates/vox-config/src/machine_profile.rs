use crate::catalog::{apply_values, read_setting, setting_catalog};
use crate::config::Config;
use crate::performance_log::{PerformanceLog, PerformanceMeasurement};
use crate::resource_cost::{CostTable, has_effect, model_total};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    pub origin: EstimateOrigin,
    pub(crate) screen_ratio: f32,
    pub(crate) graphics_factor: f32,
    pub(crate) processor_factor: f32,
    pub(crate) processor_milliseconds: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EstimateOrigin {
    Reference,
    Similar,
    Measured,
}

#[derive(Clone, Debug, Default)]
pub struct MachineProfile {
    measured: Vec<MeasuredConfiguration>,
}

#[derive(Clone, Debug)]
struct MeasuredConfiguration {
    configuration: Config,
    measurement: PerformanceMeasurement,
}

impl Default for Calibration {
    fn default() -> Self {
        Self {
            origin: EstimateOrigin::Reference,
            screen_ratio: 1.0,
            graphics_factor: 1.0,
            processor_factor: 1.0,
            processor_milliseconds: None,
        }
    }
}

impl MachineProfile {
    pub fn from_log(log: &PerformanceLog) -> Self {
        let Ok(base) = Config::parse_from_str("", "medicoes") else {
            return Self::default();
        };
        let mut measured: Vec<MeasuredConfiguration> = log
            .measurements()
            .iter()
            .filter(|measurement| measurement.is_valid())
            .filter_map(|measurement| {
                Some(MeasuredConfiguration {
                    configuration: measured_configuration(&base, measurement)?,
                    measurement: measurement.clone(),
                })
            })
            .collect();
        if let Some(latest) = measured.last().map(|entry| entry.measurement.clone()) {
            measured.retain(|entry| {
                entry.measurement.graphics_card == latest.graphics_card
                    && entry.measurement.optimized_build == latest.optimized_build
            });
        }
        Self { measured }
    }

    pub fn latest(&self) -> Option<&PerformanceMeasurement> {
        self.measured.last().map(|entry| &entry.measurement)
    }

    pub fn calibrate(&self, configuration: &Config, costs: &CostTable) -> Calibration {
        let Some(latest) = self.latest() else {
            return Calibration::default();
        };
        let distances: Vec<usize> = self
            .measured
            .iter()
            .map(|entry| setting_distance(&entry.configuration, configuration))
            .collect();
        let nearest = distances.iter().copied().min().unwrap_or(0);

        let mut frames = 0.0;
        let mut graphics_factor = 0.0;
        let mut processor_factor = 0.0;
        let mut processor_milliseconds = 0.0;
        for (entry, _) in self
            .measured
            .iter()
            .zip(&distances)
            .filter(|(_, distance)| **distance == nearest)
        {
            let measurement = &entry.measurement;
            let weight = measurement.frames as f32;
            let screen_ratio = costs.reference.screen_ratio(measurement);
            frames += weight;
            graphics_factor += weight
                * measured_factor(
                    measurement.graphics_milliseconds,
                    model_total(&costs.graphics, &entry.configuration, screen_ratio),
                );
            processor_factor += weight
                * costs.processor.as_ref().map_or(1.0, |model| {
                    measured_factor(
                        measurement.processor_milliseconds,
                        model_total(model, &entry.configuration, screen_ratio),
                    )
                });
            processor_milliseconds += weight * measurement.processor_milliseconds;
        }

        Calibration {
            origin: if nearest == 0 {
                EstimateOrigin::Measured
            } else {
                EstimateOrigin::Similar
            },
            screen_ratio: costs.reference.screen_ratio(latest),
            graphics_factor: graphics_factor / frames,
            processor_factor: processor_factor / frames,
            processor_milliseconds: Some(processor_milliseconds / frames),
        }
    }
}

fn measured_factor(measured: f32, predicted: f32) -> f32 {
    if predicted > 0.0 {
        measured / predicted
    } else {
        1.0
    }
}

fn measured_configuration(base: &Config, measurement: &PerformanceMeasurement) -> Option<Config> {
    let values: Vec<(&str, &str, String)> = setting_catalog()
        .iter()
        .filter_map(|descriptor| {
            let value = measurement
                .settings
                .get(&format!("{}.{}", descriptor.section, descriptor.key))?;
            Some((descriptor.section, descriptor.key, value.clone()))
        })
        .collect();
    apply_values(base, &values).ok()
}

fn setting_distance(left: &Config, right: &Config) -> usize {
    setting_catalog()
        .iter()
        .filter(|descriptor| {
            let affects =
                |configuration| has_effect(configuration, descriptor.section, descriptor.key);
            (affects(left) || affects(right))
                && read_setting(left, descriptor) != read_setting(right, descriptor)
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::preset_values;
    use crate::config::RenderQualityPreset;
    use crate::performance_log::measured_settings;
    use crate::resource_cost::{default_cost_table, estimate_resources};

    fn preset(preset: RenderQualityPreset) -> Config {
        let base = Config::parse_from_str("", "teste").expect("base valida");
        apply_values(&base, &preset_values(&base, preset)).expect("preset valido")
    }

    fn measurement(configuration: &Config, graphics: f32) -> PerformanceMeasurement {
        PerformanceMeasurement {
            graphics_card: "Placa".to_owned(),
            engine_version: "0.1.0".to_owned(),
            optimized_build: true,
            width: 1280,
            height: 720,
            frames: 600,
            graphics_milliseconds: graphics,
            processor_milliseconds: 3.5,
            settings: measured_settings(configuration),
        }
    }

    fn profile(measurements: Vec<PerformanceMeasurement>) -> MachineProfile {
        let mut log = PerformanceLog::default();
        for measurement in measurements {
            log.record(measurement);
        }
        MachineProfile::from_log(&log)
    }

    #[test]
    fn machine_profile_returns_the_measured_times_for_the_measured_settings() {
        let costs = default_cost_table();
        let medium = preset(RenderQualityPreset::Medium);
        let ultra = preset(RenderQualityPreset::Ultra);
        let machine = profile(vec![measurement(&medium, 5.0), measurement(&ultra, 20.0)]);
        for (configuration, expected) in [(&medium, 5.0f32), (&ultra, 20.0)] {
            let calibration = machine.calibrate(configuration, costs);
            assert_eq!(calibration.origin, EstimateOrigin::Measured);
            let estimate = estimate_resources(configuration, costs, &calibration);
            let graphics = estimate.graphics_milliseconds.expect("gpu");
            assert!((graphics - expected).abs() < 0.01, "{graphics}");
            assert_eq!(estimate.processor_milliseconds, Some(3.5));
        }
    }

    #[test]
    fn machine_profile_scales_similar_settings_from_the_closest_measurement() {
        let costs = default_cost_table();
        let ultra = preset(RenderQualityPreset::Ultra);
        let low = preset(RenderQualityPreset::Low);
        let machine = profile(vec![measurement(&low, 100.0), measurement(&ultra, 20.0)]);
        let reduced = apply_values(&ultra, &[("lighting", "gi_quality", "reduced".to_owned())])
            .expect("variante valida");
        let calibration = machine.calibrate(&reduced, costs);
        assert_eq!(calibration.origin, EstimateOrigin::Similar);
        assert_eq!(
            calibration.graphics_factor,
            machine.calibrate(&ultra, costs).graphics_factor
        );
        let graphics = estimate_resources(&reduced, costs, &calibration)
            .graphics_milliseconds
            .expect("gpu");
        assert!(graphics > 10.0 && graphics < 20.0, "{graphics}");
    }

    #[test]
    fn machine_profile_ignores_settings_without_effect() {
        let costs = default_cost_table();
        let low = preset(RenderQualityPreset::Low);
        let machine = profile(vec![measurement(&low, 2.0)]);
        let other = apply_values(
            &low,
            &[
                ("lighting", "gi_quality", "reduced".to_owned()),
                ("save", "autosave_minutes", "30".to_owned()),
            ],
        )
        .expect("variante valida");
        assert_eq!(
            machine.calibrate(&other, costs).origin,
            EstimateOrigin::Measured
        );
    }

    #[test]
    fn machine_profile_uses_only_the_current_card_and_build() {
        let costs = default_cost_table();
        let low = preset(RenderQualityPreset::Low);
        let ultra = preset(RenderQualityPreset::Ultra);
        let mut old_card = measurement(&low, 50.0);
        old_card.graphics_card = "Antiga".to_owned();
        let mut slow_build = measurement(&low, 60.0);
        slow_build.optimized_build = false;
        let mut broken = measurement(&low, 70.0);
        broken.graphics_milliseconds = 0.0;
        broken.width = 640;
        let machine = profile(vec![
            old_card,
            slow_build,
            measurement(&ultra, 20.0),
            broken,
        ]);
        assert_eq!(machine.measured.len(), 1);
        assert_eq!(
            machine.calibrate(&low, costs).origin,
            EstimateOrigin::Similar
        );
        assert_eq!(
            MachineProfile::default().calibrate(&low, costs),
            Calibration::default()
        );
    }
}
