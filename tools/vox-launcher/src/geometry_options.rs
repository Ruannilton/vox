use vox_config::GeometryPipelinePreference;
use vox_gpu_support::{
    GeometryPipelineKind, GeometrySupport, MINIMUM_VIDEO_MEMORY_GIBIBYTES,
    is_below_minimum_video_memory, unsupported_message,
};

const GEOMETRY_SETTING: (&str, &str) = ("graphics", "geometry_pipeline");
const GIBIBYTE: f64 = 1024.0 * 1024.0 * 1024.0;
const RESTART_TEXT: &str = "Vale a partir da próxima abertura do jogo.";

pub(crate) fn is_geometry_setting(setting: (&str, &str)) -> bool {
    setting == GEOMETRY_SETTING
}

pub(crate) fn mesh_shader_available(support: Option<&GeometrySupport>) -> bool {
    support.is_none_or(|support| support.supports(GeometryPipelineKind::MeshShader))
}

pub(crate) fn disabled_options(support: Option<&GeometrySupport>) -> Vec<usize> {
    GeometryPipelinePreference::ALL
        .into_iter()
        .enumerate()
        .filter(|(_, preference)| {
            support.is_some_and(|support| {
                required_pipeline(*preference).is_some_and(|kind| !support.supports(kind))
            })
        })
        .map(|(index, _)| index)
        .collect()
}

pub(crate) fn geometry_notes(
    support: Option<&GeometrySupport>,
    preference: GeometryPipelinePreference,
) -> Vec<String> {
    let Some(support) = support else {
        return vec![
            "Não foi possível consultar a placa. O jogo escolhe um modo compatível ao abrir."
                .to_string(),
            RESTART_TEXT.to_string(),
        ];
    };
    let mut notes = Vec::new();
    for kind in GeometryPipelineKind::ALL {
        let missing = support.missing(kind);
        if !missing.is_empty() {
            notes.push(format!(
                "{} indisponível em {}. Falta: {}.",
                kind_label(kind),
                support.device_name,
                missing.join(", ")
            ));
        }
    }
    match support.resolve(preference) {
        Some(kind) if Some(kind) == required_pipeline(preference) => {}
        Some(kind) => notes.push(format!("O jogo vai usar {}.", kind_label(kind))),
        None => notes.push("Esta placa não atende aos requisitos do jogo.".to_string()),
    }
    notes.push(RESTART_TEXT.to_string());
    notes
}

pub(crate) fn device_problems(
    support: Option<&GeometrySupport>,
    video_memory: Option<u64>,
) -> Vec<String> {
    let unsupported = match support {
        Some(support) => support.unsupported_message(),
        None => Some(unsupported_message(&[])),
    };
    if let Some(message) = unsupported {
        return message.split("\n\n").map(str::to_string).collect();
    }
    video_memory
        .filter(|bytes| is_below_minimum_video_memory(*bytes))
        .map(|bytes| {
            format!(
                "A placa tem {:.1} GB de memória de vídeo e o mínimo é {MINIMUM_VIDEO_MEMORY_GIBIBYTES} GB. O jogo abre, mas pode ficar lento ou fechar.",
                bytes as f64 / GIBIBYTE
            )
        })
        .into_iter()
        .collect()
}

fn required_pipeline(preference: GeometryPipelinePreference) -> Option<GeometryPipelineKind> {
    match preference {
        GeometryPipelinePreference::Auto => None,
        GeometryPipelinePreference::MeshShader => Some(GeometryPipelineKind::MeshShader),
        GeometryPipelinePreference::Compute => Some(GeometryPipelineKind::ComputeExpansion),
    }
}

fn kind_label(kind: GeometryPipelineKind) -> &'static str {
    match kind {
        GeometryPipelineKind::MeshShader => "Mesh shader",
        GeometryPipelineKind::ComputeExpansion => "Compute",
    }
}

#[cfg(test)]
mod tests {
    use vox_config::{SettingKind, setting_catalog};

    use super::*;

    fn support(mesh_shader: &[&str], compute: &[&str]) -> GeometrySupport {
        let names = |missing: &[&str]| missing.iter().map(|name| name.to_string()).collect();
        GeometrySupport::new("Placa".to_string(), names(mesh_shader), names(compute))
    }

    #[test]
    fn launcher_geometry_options_follow_the_catalog_order() {
        let descriptor = setting_catalog()
            .iter()
            .find(|descriptor| is_geometry_setting((descriptor.section, descriptor.key)))
            .expect("opção no catálogo");
        let SettingKind::Choice(choices) = descriptor.kind else {
            panic!("a opção deve ser uma escolha");
        };
        let names: Vec<&str> = choices.iter().map(|choice| choice.value).collect();
        assert_eq!(
            names,
            GeometryPipelinePreference::ALL.map(|choice| choice.name())
        );
    }

    #[test]
    fn launcher_geometry_disables_only_what_the_device_lacks() {
        assert!(disabled_options(None).is_empty());
        assert!(disabled_options(Some(&support(&[], &[]))).is_empty());
        let limited = support(&["VK_EXT_mesh_shader"], &[]);
        assert_eq!(disabled_options(Some(&limited)), [1]);
        assert!(!mesh_shader_available(Some(&limited)));
        assert!(mesh_shader_available(None));
        let rejected = support(&["synchronization2"], &["synchronization2"]);
        assert_eq!(disabled_options(Some(&rejected)), [1, 2]);
    }

    #[test]
    fn launcher_device_problems_cover_missing_vulkan_and_little_memory() {
        let gibibyte = GIBIBYTE as u64;
        let complete = support(&[], &[]);
        assert!(device_problems(Some(&complete), None).is_empty());
        assert!(device_problems(Some(&complete), Some(4 * gibibyte)).is_empty());
        let little_memory = device_problems(Some(&complete), Some(2 * gibibyte));
        assert_eq!(little_memory.len(), 1);
        assert!(little_memory[0].starts_with("A placa tem 2.0 GB"));
        assert!(device_problems(None, None)[1].contains("Nenhuma placa com Vulkan"));
        let rejected = support(&["shaderInt64"], &["shaderInt64"]);
        assert_eq!(device_problems(Some(&rejected), Some(gibibyte)).len(), 3);
    }

    #[test]
    fn launcher_geometry_notes_explain_the_choice() {
        let complete = support(&[], &[]);
        let limited = support(&["VK_EXT_mesh_shader"], &[]);
        let rejected = support(&["synchronization2"], &["synchronization2"]);
        let notes = |device: &GeometrySupport, preference| {
            geometry_notes(Some(device), preference).join(" ")
        };
        assert_eq!(
            notes(&complete, GeometryPipelinePreference::Compute),
            RESTART_TEXT
        );
        assert!(
            notes(&complete, GeometryPipelinePreference::Auto)
                .contains("O jogo vai usar Mesh shader.")
        );
        let fallback = notes(&limited, GeometryPipelinePreference::MeshShader);
        assert!(fallback.contains("Mesh shader indisponível em Placa. Falta: VK_EXT_mesh_shader."));
        assert!(fallback.contains("O jogo vai usar Compute."));
        assert!(
            notes(&rejected, GeometryPipelinePreference::Auto)
                .contains("não atende aos requisitos")
        );
    }
}
