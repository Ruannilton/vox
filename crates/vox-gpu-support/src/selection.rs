use tracing::info;
use vox_config::GeometryPipelinePreference;
use vox_framegraph::GeometryPipelineKind;

use crate::capabilities::DeviceCapabilities;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceSelection {
    pub index: usize,
    pub kind: GeometryPipelineKind,
    pub preference_missing: Vec<String>,
}

pub fn choose_device(
    devices: &[DeviceCapabilities],
    preference: GeometryPipelinePreference,
) -> Option<DeviceSelection> {
    let mut best: Option<(u32, DeviceSelection)> = None;
    for (index, device) in devices.iter().enumerate() {
        let Some((kind, preference_missing)) = resolve_pipeline(device, preference) else {
            continue;
        };
        let score = device.score();
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((
                score,
                DeviceSelection {
                    index,
                    kind,
                    preference_missing,
                },
            ));
        }
    }
    best.map(|(_, selection)| selection)
}

fn resolve_pipeline(
    device: &DeviceCapabilities,
    preference: GeometryPipelinePreference,
) -> Option<(GeometryPipelineKind, Vec<String>)> {
    let [preferred, alternative] = pipeline_order(preference);
    let preferred_missing = device.missing_requirements(preferred);
    if preferred_missing.is_empty() {
        return Some((preferred, Vec::new()));
    }
    let alternative_missing = device.missing_requirements(alternative);
    if alternative_missing.is_empty() {
        let preference_missing = if preference == GeometryPipelinePreference::Auto {
            Vec::new()
        } else {
            preferred_missing
        };
        return Some((alternative, preference_missing));
    }
    info!(
        "Dispositivo ignorado: {} (falta: {})",
        device.name,
        alternative_missing.join(", ")
    );
    None
}

pub(crate) fn pipeline_order(preference: GeometryPipelinePreference) -> [GeometryPipelineKind; 2] {
    match preference {
        GeometryPipelinePreference::Auto | GeometryPipelinePreference::MeshShader => [
            GeometryPipelineKind::MeshShader,
            GeometryPipelineKind::ComputeExpansion,
        ],
        GeometryPipelinePreference::Compute => [
            GeometryPipelineKind::ComputeExpansion,
            GeometryPipelineKind::MeshShader,
        ],
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::*;
    use crate::capabilities::tests::{device_without_mesh_shader, mesh_shader_device};

    fn chosen(
        devices: &[DeviceCapabilities],
        preference: GeometryPipelinePreference,
    ) -> (usize, GeometryPipelineKind, bool) {
        let selection = choose_device(devices, preference).expect("placa aceita");
        (
            selection.index,
            selection.kind,
            selection.preference_missing.is_empty(),
        )
    }

    #[test]
    fn every_preference_resolves_on_every_device() {
        use GeometryPipelineKind::{ComputeExpansion, MeshShader};
        use GeometryPipelinePreference::{Auto, Compute, MeshShader as PreferMeshShader};

        let complete = [mesh_shader_device(
            "completa",
            vk::PhysicalDeviceType::DISCRETE_GPU,
        )];
        let limited = [device_without_mesh_shader("sem mesh")];
        for (preference, on_complete, on_limited) in [
            (Auto, (0, MeshShader, true), (0, ComputeExpansion, true)),
            (
                PreferMeshShader,
                (0, MeshShader, true),
                (0, ComputeExpansion, false),
            ),
            (
                Compute,
                (0, ComputeExpansion, true),
                (0, ComputeExpansion, true),
            ),
        ] {
            assert_eq!(chosen(&complete, preference), on_complete, "{preference:?}");
            assert_eq!(chosen(&limited, preference), on_limited, "{preference:?}");
        }
    }

    #[test]
    fn compute_falls_back_to_mesh_shader_when_indirect_draws_are_missing() {
        let mut device = mesh_shader_device("sem indireto", vk::PhysicalDeviceType::DISCRETE_GPU);
        device.features.draw_indirect_count = false;
        let selection = choose_device(&[device], GeometryPipelinePreference::Compute)
            .expect("mesh shader atende");
        assert_eq!(selection.kind, GeometryPipelineKind::MeshShader);
        assert_eq!(selection.preference_missing, ["drawIndirectCount"]);
    }

    #[test]
    fn preference_never_changes_the_device() {
        let integrated = mesh_shader_device("integrada", vk::PhysicalDeviceType::INTEGRATED_GPU);
        let first = mesh_shader_device("primeira", vk::PhysicalDeviceType::DISCRETE_GPU);
        let second = mesh_shader_device("segunda", vk::PhysicalDeviceType::DISCRETE_GPU);
        let limited = device_without_mesh_shader("sem mesh");
        for preference in GeometryPipelinePreference::ALL {
            let devices = [integrated.clone(), first.clone(), second.clone()];
            assert_eq!(chosen(&devices, preference).0, 1);
            assert_eq!(
                chosen(&[integrated.clone(), limited.clone()], preference).0,
                1
            );
            assert_eq!(choose_device(&[], preference), None);
        }
    }

    #[test]
    fn device_missing_common_requirements_is_rejected() {
        let mut device = mesh_shader_device("incompleta", vk::PhysicalDeviceType::DISCRETE_GPU);
        device.features.buffer_device_address = false;
        for preference in GeometryPipelinePreference::ALL {
            assert_eq!(
                choose_device(std::slice::from_ref(&device), preference),
                None
            );
        }
    }
}
