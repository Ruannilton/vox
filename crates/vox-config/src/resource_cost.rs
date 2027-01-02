use std::sync::OnceLock;

use serde::Deserialize;

use crate::catalog::{
    SettingDescriptor, SettingKind, SettingValue, apply_values, dependent_values, read_setting,
    setting_catalog,
};
use crate::config::Config;
use crate::machine_profile::Calibration;
use crate::performance_log::PerformanceMeasurement;

const DEFAULT_COST_TABLE_TEXT: &str = include_str!("../cost_table.json");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResourceEstimate {
    pub video_memory_bytes: u64,
    pub graphics_milliseconds: Option<f32>,
    pub processor_milliseconds: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CostTable {
    pub reference: CostReference,
    pub thresholds: CostThresholds,
    pub graphics: CostModel,
    pub processor: Option<CostModel>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CostReference {
    pub graphics_card: String,
    pub processor: Option<String>,
    pub width: u32,
    pub height: u32,
    pub engine_version: String,
    pub frame_budget_milliseconds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct CostThresholds {
    pub light: f32,
    pub medium: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CostModel {
    pub base_milliseconds: f32,
    pub screen_scale: Option<CostSetting>,
    pub values: Vec<ValueCost>,
    pub steps: Vec<StepCost>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CostSetting {
    pub section: String,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ValueCost {
    pub section: String,
    pub key: String,
    pub value: String,
    pub milliseconds: f32,
    pub only_when: Option<CostCondition>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CostCondition {
    pub section: String,
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct StepCost {
    pub section: String,
    pub key: String,
    pub reference_value: u32,
    pub milliseconds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostLevel {
    None,
    Light,
    Medium,
    Heavy,
    Unmeasured,
}

impl CostReference {
    pub(crate) fn screen_ratio(&self, measurement: &PerformanceMeasurement) -> f32 {
        let pixels = |width: u32, height: u32| u64::from(width) * u64::from(height);
        let reference = pixels(self.width, self.height).max(1);
        (pixels(measurement.width, measurement.height) as f64 / reference as f64) as f32
    }
}

impl CostLevel {
    pub fn label(self) -> &'static str {
        match self {
            CostLevel::None => "Sem custo",
            CostLevel::Light => "Leve",
            CostLevel::Medium => "Médio",
            CostLevel::Heavy => "Pesado",
            CostLevel::Unmeasured => "Sem medição",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    VideoMemory,
    Graphics,
    Processor,
}

impl ResourceKind {
    pub fn label(self) -> &'static str {
        match self {
            ResourceKind::VideoMemory => "Memória de vídeo",
            ResourceKind::Graphics => "Placa de vídeo",
            ResourceKind::Processor => "Processador",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingCost {
    pub level: CostLevel,
    pub resource: Option<ResourceKind>,
    pub video_memory_bytes: u64,
    pub graphics_milliseconds: Option<f32>,
    pub processor_milliseconds: Option<f32>,
}

pub fn default_cost_table() -> &'static CostTable {
    static TABLE: OnceLock<CostTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        serde_json::from_str(DEFAULT_COST_TABLE_TEXT).expect("cost_table.json embutido invalido")
    })
}

pub fn estimate_resources(
    configuration: &Config,
    costs: &CostTable,
    calibration: &Calibration,
) -> ResourceEstimate {
    ResourceEstimate {
        video_memory_bytes: configuration.provisioned_device_bytes,
        graphics_milliseconds: Some(
            model_total(&costs.graphics, configuration, calibration.screen_ratio)
                * calibration.graphics_factor,
        ),
        processor_milliseconds: match &costs.processor {
            Some(model) => Some(
                model_total(model, configuration, calibration.screen_ratio)
                    * calibration.processor_factor,
            ),
            None => calibration.processor_milliseconds,
        },
    }
}

pub fn setting_cost(
    configuration: &Config,
    descriptor: &SettingDescriptor,
    costs: &CostTable,
    video_memory_capacity: Option<u64>,
    calibration: &Calibration,
) -> SettingCost {
    let without_cost = SettingCost {
        level: CostLevel::None,
        resource: None,
        video_memory_bytes: 0,
        graphics_milliseconds: Some(0.0),
        processor_milliseconds: None,
    };
    if !has_effect(configuration, descriptor.section, descriptor.key) {
        return without_cost;
    }
    let cheapest = cheapest_value(configuration, descriptor);
    if read_setting(configuration, descriptor) == cheapest {
        return without_cost;
    }
    let values = dependent_values(configuration, descriptor, &cheapest);
    let Ok(cheaper) = apply_values(configuration, &values) else {
        return SettingCost {
            level: CostLevel::Unmeasured,
            graphics_milliseconds: None,
            ..without_cost
        };
    };

    let video_memory_bytes = configuration
        .provisioned_device_bytes
        .saturating_sub(cheaper.provisioned_device_bytes);
    let difference = |model: &CostModel, factor: f32| {
        model_measures(model, configuration, descriptor).then(|| {
            let current = model_total(model, configuration, calibration.screen_ratio);
            let cheapest = model_total(model, &cheaper, calibration.screen_ratio);
            (current - cheapest).max(0.0) * factor
        })
    };
    let graphics_milliseconds = difference(&costs.graphics, calibration.graphics_factor);
    let processor_milliseconds = costs
        .processor
        .as_ref()
        .and_then(|model| difference(model, calibration.processor_factor));

    let budget = costs.reference.frame_budget_milliseconds;
    let memory_fraction = video_memory_capacity
        .filter(|capacity| *capacity > 0 && video_memory_bytes > 0)
        .map(|capacity| (video_memory_bytes as f64 / capacity as f64) as f32);
    let fractions = [
        (
            ResourceKind::Graphics,
            graphics_milliseconds.map(|milliseconds| milliseconds / budget),
        ),
        (
            ResourceKind::Processor,
            processor_milliseconds.map(|milliseconds| milliseconds / budget),
        ),
        (ResourceKind::VideoMemory, memory_fraction),
    ];
    let heaviest = fractions
        .into_iter()
        .filter_map(|(resource, fraction)| fraction.map(|fraction| (resource, fraction)))
        .max_by(|left, right| left.1.total_cmp(&right.1));
    let time_measured = graphics_milliseconds.is_some() || processor_milliseconds.is_some();
    let unknown_memory_weight = video_memory_bytes > 0 && memory_fraction.is_none();

    let (level, resource) = match heaviest {
        Some((resource, fraction))
            if fraction > 0.0 && (time_measured || fraction >= costs.thresholds.light) =>
        {
            (level_for(fraction, costs.thresholds), Some(resource))
        }
        _ if time_measured && !unknown_memory_weight => (CostLevel::None, None),
        _ => (CostLevel::Unmeasured, None),
    };

    SettingCost {
        level,
        resource,
        video_memory_bytes,
        graphics_milliseconds,
        processor_milliseconds,
    }
}

pub(crate) fn has_effect(configuration: &Config, section: &str, key: &str) -> bool {
    let features = &configuration.render_features;
    match (section, key) {
        ("lighting", "mode") => true,
        ("lighting", "shadows" | "ao" | "direct_mode" | "gi_mode" | "max_jobs_per_frame") => {
            features.is_lit()
        }
        ("lighting", "gi_quality") => features.gi_wavefront_restir_active(),
        ("streaming", "auto_fit_memory") => false,
        ("save" | "world" | "audio", _) => false,
        ("lighting", "gi_bounce_shadows" | "path_tracing_radius") => features.gi_active(),
        ("lighting", "surface_cache_filter" | "surface_cache_ray_budget") => {
            features.gi_surface_cache_active()
        }
        ("lighting", "max_light_instances") => features.needs_light_grid(),
        ("streaming", "shadow_distance") => features.sun_shadows_active(),
        ("textures", "lod_bias" | "max_mip_levels") => configuration.texture_mipmaps,
        ("fluids", "enabled") => true,
        ("fluids", _) => configuration.fluids_enabled,
        _ => true,
    }
}

pub(crate) fn model_total(model: &CostModel, configuration: &Config, screen_ratio: f32) -> f32 {
    let mut total = 0.0;
    for cost in &model.values {
        if has_effect(configuration, &cost.section, &cost.key)
            && setting_matches(configuration, &cost.section, &cost.key, &cost.value)
            && condition_holds(configuration, cost.only_when.as_ref())
        {
            total += cost.milliseconds;
        }
    }
    for step in &model.steps {
        if has_effect(configuration, &step.section, &step.key)
            && let Some(SettingValue::Integer(current)) =
                setting_value(configuration, &step.section, &step.key)
        {
            total += step.milliseconds * (current as f32 - step.reference_value as f32);
        }
    }
    (model.base_milliseconds + total * screen_ratio * screen_pixel_fraction(model, configuration))
        .max(0.0)
}

fn level_for(fraction: f32, thresholds: CostThresholds) -> CostLevel {
    if fraction < thresholds.light {
        CostLevel::Light
    } else if fraction <= thresholds.medium {
        CostLevel::Medium
    } else {
        CostLevel::Heavy
    }
}

fn cheapest_value(configuration: &Config, descriptor: &SettingDescriptor) -> SettingValue {
    let requested = &configuration.requested_distances;
    match (descriptor.section, descriptor.key) {
        ("streaming", "vision_limit") => SettingValue::Integer(4),
        ("streaming", "generation") => SettingValue::Integer(requested.radius_vision),
        ("streaming", "unload") => SettingValue::Integer(requested.radius_generation + 1),
        ("lod", "radius_coarse") => SettingValue::Integer(requested.lod_radius_full + 1),
        ("lod", "radius_coarse_unload") => SettingValue::Integer(requested.lod_radius_coarse + 1),
        ("lighting", "path_tracing_radius") | ("textures", "max_mip_levels") => {
            SettingValue::Integer(1)
        }
        ("occlusion", "hiz") => SettingValue::Toggle(true),
        _ => match descriptor.kind {
            SettingKind::Toggle => SettingValue::Toggle(false),
            SettingKind::Integer { minimum, .. } => SettingValue::Integer(minimum),
            SettingKind::Decimal { maximum, .. } => SettingValue::Decimal(maximum),
            SettingKind::Choice(choices) => SettingValue::Choice(
                choices
                    .first()
                    .map(|option| option.value.to_owned())
                    .unwrap_or_default(),
            ),
        },
    }
}

fn screen_pixel_fraction(model: &CostModel, configuration: &Config) -> f32 {
    let scale = model
        .screen_scale
        .as_ref()
        .and_then(|setting| setting_value(configuration, &setting.section, &setting.key));
    match scale {
        Some(SettingValue::Integer(percent)) => (percent as f32 / 100.0).powi(2),
        _ => 1.0,
    }
}

fn model_measures(
    model: &CostModel,
    configuration: &Config,
    descriptor: &SettingDescriptor,
) -> bool {
    model.values.iter().any(|cost| {
        cost.section == descriptor.section
            && cost.key == descriptor.key
            && condition_holds(configuration, cost.only_when.as_ref())
    }) || model.screen_scale.as_ref().is_some_and(|setting| {
        setting.section == descriptor.section && setting.key == descriptor.key
    }) || model
        .steps
        .iter()
        .any(|step| step.section == descriptor.section && step.key == descriptor.key)
}

fn condition_holds(configuration: &Config, condition: Option<&CostCondition>) -> bool {
    condition.is_none_or(|condition| {
        setting_matches(
            configuration,
            &condition.section,
            &condition.key,
            &condition.value,
        )
    })
}

fn setting_matches(configuration: &Config, section: &str, key: &str, expected: &str) -> bool {
    setting_value(configuration, section, key).is_some_and(|value| value.to_ini_text() == expected)
}

fn setting_value(configuration: &Config, section: &str, key: &str) -> Option<SettingValue> {
    setting_catalog()
        .iter()
        .find(|descriptor| descriptor.section == section && descriptor.key == key)
        .map(|descriptor| read_setting(configuration, descriptor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{preset_values, quality_presets};
    use crate::config::RenderQualityPreset;

    #[test]
    fn resource_estimate_matches_the_measured_presets() {
        let base = Config::parse_from_str("[streaming]\nshadow_distance=6\n", "medicao")
            .expect("base valida");
        let measured = [0.9f32, 1.16, 1.6, 2.8, 5.8, 7.7, 12.2];
        for (preset, expected) in quality_presets().iter().zip(measured) {
            let configuration =
                apply_values(&base, &preset_values(&base, *preset)).expect("preset valido");
            let estimate = estimate_resources(
                &configuration,
                default_cost_table(),
                &Calibration::default(),
            );
            let graphics = estimate.graphics_milliseconds.expect("gpu medida");
            assert!(
                (graphics - expected).abs() <= expected * 0.05,
                "{preset:?}: {graphics} x {expected}"
            );
            assert_eq!(
                estimate.video_memory_bytes,
                configuration.provisioned_device_bytes
            );
            assert_eq!(estimate.processor_milliseconds, None);
        }
    }

    #[test]
    fn resource_estimate_matches_the_measured_ultra_variants() {
        for (key, value, expected) in [
            ("render_scale", "75", 7.4f32),
            ("gi_quality", "reduced", 9.7),
        ] {
            let base = Config::parse_from_str("", "medicao").expect("base valida");
            let mut values = preset_values(&base, RenderQualityPreset::Ultra);
            values.push(("lighting", key, value.to_owned()));
            let configuration = apply_values(&base, &values).expect("variante valida");
            let graphics = estimate_resources(
                &configuration,
                default_cost_table(),
                &Calibration::default(),
            )
            .graphics_milliseconds
            .expect("gpu medida");
            assert!(
                (graphics - expected).abs() <= expected * 0.05,
                "{key}: {graphics} x {expected}"
            );
        }
    }

    #[test]
    fn resource_estimate_reports_no_cost_and_unmeasured_options() {
        let unlit =
            Config::parse_from_str("[lighting]\nmode=unlit\n", "sem_luz").expect("config valida");
        let costs = default_cost_table();
        assert_eq!(cost_of(&unlit, "shadows", costs).level, CostLevel::None);

        let lit = Config::parse_from_str("", "padrao").expect("config valida");
        assert_eq!(
            cost_of(&lit, "anisotropy", costs).level,
            CostLevel::Unmeasured
        );
        assert_eq!(cost_of(&lit, "gi_mode", costs).level, CostLevel::Heavy);
        assert_eq!(cost_of(&lit, "gi_mode", costs).processor_milliseconds, None);
    }

    fn cost_of(configuration: &Config, key: &str, costs: &CostTable) -> SettingCost {
        let descriptor = setting_catalog()
            .iter()
            .find(|descriptor| descriptor.key == key)
            .expect("chave no catalogo");
        setting_cost(
            configuration,
            descriptor,
            costs,
            Some(4 * 1024 * 1024 * 1024),
            &Calibration::default(),
        )
    }
}
