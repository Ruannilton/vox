use vox_framegraph::GeometryPipelineKind;

use crate::capabilities::{DeviceCapabilities, MINIMUM_VIDEO_MEMORY_GIBIBYTES};

const LISTED_REQUIREMENTS: usize = 4;
const DRIVER_HINT: &str = "Atualize o driver da placa de vídeo e tente de novo. Se o aviso continuar, a placa não consegue rodar o Vox.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRejection {
    pub device_name: String,
    pub missing: Vec<String>,
}

pub fn rejected_devices(devices: &[DeviceCapabilities]) -> Vec<DeviceRejection> {
    devices
        .iter()
        .filter_map(|device| {
            let missing = GeometryPipelineKind::ALL
                .into_iter()
                .map(|kind| device.missing_requirements(kind))
                .min_by_key(Vec::len)
                .filter(|missing| !missing.is_empty())?;
            Some(DeviceRejection {
                device_name: device.name.clone(),
                missing,
            })
        })
        .collect()
}

pub fn unsupported_message(rejections: &[DeviceRejection]) -> String {
    let requirement = format!(
        "O Vox precisa de uma placa de vídeo com Vulkan 1.3 e {MINIMUM_VIDEO_MEMORY_GIBIBYTES} GB de memória."
    );
    if rejections.is_empty() {
        return format!(
            "{requirement}\n\nNenhuma placa com Vulkan foi encontrada neste computador.\n\n{DRIVER_HINT}"
        );
    }
    let devices: Vec<String> = rejections
        .iter()
        .map(|rejection| {
            format!(
                "{}: falta {}.",
                rejection.device_name,
                requirement_list(&rejection.missing)
            )
        })
        .collect();
    format!("{requirement}\n\n{}\n\n{DRIVER_HINT}", devices.join("\n"))
}

fn requirement_list(missing: &[String]) -> String {
    let listed = missing
        .iter()
        .take(LISTED_REQUIREMENTS)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    match missing.len().saturating_sub(LISTED_REQUIREMENTS) {
        0 => listed,
        1 => format!("{listed} e mais 1 recurso"),
        hidden => format!("{listed} e mais {hidden} recursos"),
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::*;
    use crate::capabilities::tests::{device_without_mesh_shader, mesh_shader_device};

    #[test]
    fn only_devices_without_any_pipeline_are_rejected() {
        let mut old = device_without_mesh_shader("antiga");
        old.api_version = vk::make_api_version(0, 1, 2, 175);
        let mut partial = device_without_mesh_shader("parcial");
        partial.features.shader_int64 = false;
        let usable = device_without_mesh_shader("compute");
        let rejections = rejected_devices(&[old, partial, usable]);
        assert_eq!(rejections.len(), 2);
        assert_eq!(
            rejections[0].missing,
            ["Vulkan 1.3.0 (a placa oferece 1.2.175)"]
        );
        assert_eq!(rejections[1].missing, ["shaderInt64"]);
    }

    #[test]
    fn message_explains_each_device() {
        let names = |count: usize| (0..count).map(|index| format!("recurso{index}")).collect();
        let message = unsupported_message(&[
            DeviceRejection {
                device_name: "Placa A".to_string(),
                missing: names(1),
            },
            DeviceRejection {
                device_name: "Placa B".to_string(),
                missing: names(6),
            },
        ]);
        assert!(message.starts_with("O Vox precisa de uma placa de vídeo com Vulkan 1.3 e 4 GB"));
        assert!(message.contains("Placa A: falta recurso0.\n"));
        assert!(message.contains("recurso3 e mais 2 recursos."));
        assert!(message.ends_with(DRIVER_HINT));
        assert!(unsupported_message(&[]).contains("Nenhuma placa com Vulkan"));
    }

    #[test]
    fn supported_devices_are_not_listed() {
        let device = mesh_shader_device("mesh", vk::PhysicalDeviceType::DISCRETE_GPU);
        assert!(rejected_devices(&[device]).is_empty());
    }
}
