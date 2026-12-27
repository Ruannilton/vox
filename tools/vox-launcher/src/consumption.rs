use vox_config::{CostLevel, CostReference, EstimateOrigin, PerformanceMeasurement, SettingCost};

const ACCEPTABLE_RATIO: f32 = 0.70;
const WARNING_RATIO: f32 = 0.90;
const MARGIN_NUMERATOR: u64 = 9;
const MARGIN_DENOMINATOR: u64 = 10;
const MEGABYTE: f64 = 1024.0 * 1024.0;
const GIGABYTE: f64 = 1024.0 * MEGABYTE;
const SMALLEST_TIME_DIFFERENCE: f32 = 0.05;
const UNMEASURED_TEXT: &str = "Sem medição";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RatioClass {
    Acceptable,
    Warning,
    Critical,
}

pub(crate) fn level_segments(level: CostLevel) -> usize {
    match level {
        CostLevel::None | CostLevel::Unmeasured => 0,
        CostLevel::Light => 1,
        CostLevel::Medium => 2,
        CostLevel::Heavy => 3,
    }
}

pub(crate) fn level_class(level: CostLevel) -> RatioClass {
    match level {
        CostLevel::None | CostLevel::Light | CostLevel::Unmeasured => RatioClass::Acceptable,
        CostLevel::Medium => RatioClass::Warning,
        CostLevel::Heavy => RatioClass::Critical,
    }
}

pub(crate) fn ratio_class(ratio: f32) -> RatioClass {
    if ratio <= ACCEPTABLE_RATIO {
        RatioClass::Acceptable
    } else if ratio <= WARNING_RATIO {
        RatioClass::Warning
    } else {
        RatioClass::Critical
    }
}

pub(crate) fn cost_label(cost: &SettingCost) -> String {
    match cost.resource {
        Some(resource) => format!("{} · {}", cost.level.label(), resource.label()),
        None => cost.level.label().to_string(),
    }
}

pub(crate) fn usable_video_memory(capacity: u64) -> u64 {
    capacity / MARGIN_DENOMINATOR * MARGIN_NUMERATOR
}

pub(crate) fn video_memory_ratio(bytes: u64, capacity: u64) -> Option<f32> {
    let usable = usable_video_memory(capacity);
    (usable > 0).then(|| (bytes as f64 / usable as f64) as f32)
}

pub(crate) fn video_memory_text(bytes: u64, capacity: Option<u64>) -> String {
    let used = memory_text(bytes);
    let comparison = capacity.and_then(|capacity| {
        video_memory_ratio(bytes, capacity).map(|ratio| (usable_video_memory(capacity), ratio))
    });
    match comparison {
        Some((usable, ratio)) => format!(
            "{used} de {} ({})",
            memory_text(usable),
            percentage_text(ratio)
        ),
        None => format!("{used} · placa não identificada"),
    }
}

pub(crate) fn frame_time_ratio(milliseconds: f32, budget: f32) -> Option<f32> {
    (budget > 0.0).then(|| milliseconds / budget)
}

pub(crate) fn frame_time_text(milliseconds: Option<f32>, budget: f32) -> String {
    let Some(milliseconds) = milliseconds else {
        return UNMEASURED_TEXT.to_string();
    };
    match frame_time_ratio(milliseconds, budget) {
        Some(ratio) => format!(
            "{} ms de {} ms ({})",
            decimal_text(f64::from(milliseconds)),
            decimal_text(f64::from(budget)),
            percentage_text(ratio)
        ),
        None => format!("{} ms", decimal_text(f64::from(milliseconds))),
    }
}

pub(crate) fn video_memory_difference(current: u64, saved: u64) -> Option<String> {
    if current == saved {
        return None;
    }
    let sign = if current > saved { "+" } else { "−" };
    Some(format!("{sign}{}", memory_text(current.abs_diff(saved))))
}

pub(crate) fn frame_time_difference(current: Option<f32>, saved: Option<f32>) -> Option<String> {
    let difference = current? - saved?;
    if difference.abs() < SMALLEST_TIME_DIFFERENCE {
        return None;
    }
    let sign = if difference > 0.0 { "+" } else { "−" };
    Some(format!(
        "{sign}{} ms",
        decimal_text(f64::from(difference.abs()))
    ))
}

pub(crate) fn estimate_origin_text(
    origin: EstimateOrigin,
    reference: &CostReference,
    latest: Option<&PerformanceMeasurement>,
) -> String {
    let memory = "Memória: comparada com a sua placa, com margem de 10%.";
    match (origin, latest) {
        (EstimateOrigin::Measured, Some(latest)) => format!(
            "{memory} Tempos: medidos neste computador durante o jogo, com estas opções, em {} a {}x{}, para um quadro a 60 FPS.",
            latest.graphics_card, latest.width, latest.height
        ),
        (EstimateOrigin::Similar, Some(latest)) => format!(
            "{memory} Tempos: estimados a partir do que foi medido neste computador com opções parecidas, em {} a {}x{}, para um quadro a 60 FPS. O do processador é o da medição mais parecida.",
            latest.graphics_card, latest.width, latest.height
        ),
        _ => format!(
            "{memory} Tempo da placa de vídeo: estimado por medições em {} a {}x{}, versão {}, para um quadro a 60 FPS. Jogue alguns minutos por este launcher para usar o seu computador.",
            reference.graphics_card, reference.width, reference.height, reference.engine_version
        ),
    }
}

fn memory_text(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes >= GIGABYTE {
        format!("{} GB", decimal_text(bytes / GIGABYTE))
    } else {
        format!("{:.0} MB", bytes / MEGABYTE)
    }
}

fn percentage_text(ratio: f32) -> String {
    format!("{:.0}%", ratio * 100.0)
}

fn decimal_text(value: f64) -> String {
    format!("{value:.1}").replace('.', ",")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vox_config::{ResourceKind, default_cost_table};

    use super::*;

    fn cost(level: CostLevel, resource: Option<ResourceKind>) -> SettingCost {
        SettingCost {
            level,
            resource,
            video_memory_bytes: 0,
            graphics_milliseconds: None,
            processor_milliseconds: None,
        }
    }

    #[test]
    fn launcher_consumption_levels_fill_segments() {
        assert_eq!(level_segments(CostLevel::None), 0);
        assert_eq!(level_segments(CostLevel::Light), 1);
        assert_eq!(level_segments(CostLevel::Medium), 2);
        assert_eq!(level_segments(CostLevel::Heavy), 3);
        assert_eq!(level_segments(CostLevel::Unmeasured), 0);
    }

    #[test]
    fn launcher_consumption_labels_without_cost_and_without_measurement() {
        assert_eq!(cost_label(&cost(CostLevel::None, None)), "Sem custo");
        assert_eq!(
            cost_label(&cost(CostLevel::Unmeasured, None)),
            "Sem medição"
        );
        assert_eq!(
            cost_label(&cost(CostLevel::Medium, Some(ResourceKind::Graphics))),
            "Médio · Placa de vídeo"
        );
        assert_eq!(frame_time_text(None, 16.7), "Sem medição");
        assert_eq!(frame_time_difference(None, Some(1.0)), None);
    }

    #[test]
    fn launcher_consumption_explains_where_the_times_come_from() {
        let reference = &default_cost_table().reference;
        let latest = PerformanceMeasurement {
            graphics_card: "Placa do jogador".to_string(),
            engine_version: "0.1.0".to_string(),
            optimized_build: true,
            width: 1280,
            height: 720,
            frames: 600,
            graphics_milliseconds: 4.0,
            processor_milliseconds: 2.0,
            settings: BTreeMap::new(),
        };
        let text = |origin, latest| estimate_origin_text(origin, reference, latest);
        assert!(text(EstimateOrigin::Reference, None).contains(&reference.graphics_card));
        let measured = text(EstimateOrigin::Measured, Some(&latest));
        assert!(measured.contains("Placa do jogador a 1280x720"));
        assert!(measured.contains("com estas opções"));
        assert!(text(EstimateOrigin::Similar, Some(&latest)).contains("opções parecidas"));
    }

    #[test]
    fn launcher_consumption_ratio_classes() {
        assert_eq!(ratio_class(0.70), RatioClass::Acceptable);
        assert_eq!(ratio_class(0.71), RatioClass::Warning);
        assert_eq!(ratio_class(0.90), RatioClass::Warning);
        assert_eq!(ratio_class(0.91), RatioClass::Critical);
    }

    #[test]
    fn launcher_consumption_texts_and_differences() {
        let gigabyte = 1024 * 1024 * 1024;
        assert_eq!(usable_video_memory(10 * gigabyte), 9 * gigabyte);
        assert_eq!(
            video_memory_text(gigabyte, None),
            "1,0 GB · placa não identificada"
        );
        assert_eq!(video_memory_difference(gigabyte, gigabyte), None);
        assert_eq!(
            video_memory_difference(0, 1024 * 1024),
            Some("−1 MB".to_string())
        );
        assert_eq!(
            frame_time_difference(Some(2.0), Some(1.0)),
            Some("+1,0 ms".to_string())
        );
    }
}
