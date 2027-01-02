use ash::vk;
use vox_config::GeometryPipelinePreference;
use vox_framegraph::GeometryPipelineKind;

use crate::capabilities::{DeviceCapabilities, VULKAN_API_VERSION};
use crate::device_report::{DeviceRejection, rejected_devices, unsupported_message};
use crate::selection::{choose_device, pipeline_order};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeometrySupport {
    pub device_name: String,
    mesh_shader_missing: Vec<String>,
    compute_missing: Vec<String>,
    rejections: Vec<DeviceRejection>,
}

impl GeometrySupport {
    pub fn new(
        device_name: String,
        mesh_shader_missing: Vec<String>,
        compute_missing: Vec<String>,
    ) -> Self {
        Self {
            device_name,
            mesh_shader_missing,
            compute_missing,
            rejections: Vec::new(),
        }
    }

    pub fn from_devices(devices: &[DeviceCapabilities]) -> Option<Self> {
        let index = choose_device(devices, GeometryPipelinePreference::Auto)
            .map(|selection| selection.index)
            .or_else(|| {
                (0..devices.len()).reduce(|best, index| {
                    if devices[index].score() > devices[best].score() {
                        index
                    } else {
                        best
                    }
                })
            })?;
        let device = &devices[index];
        Some(Self {
            rejections: rejected_devices(devices),
            ..Self::new(
                device.name.clone(),
                device.missing_requirements(GeometryPipelineKind::MeshShader),
                device.missing_requirements(GeometryPipelineKind::ComputeExpansion),
            )
        })
    }

    pub fn supports(&self, kind: GeometryPipelineKind) -> bool {
        self.missing(kind).is_empty()
    }

    pub fn missing(&self, kind: GeometryPipelineKind) -> &[String] {
        match kind {
            GeometryPipelineKind::MeshShader => &self.mesh_shader_missing,
            GeometryPipelineKind::ComputeExpansion => &self.compute_missing,
        }
    }

    pub fn resolve(&self, preference: GeometryPipelinePreference) -> Option<GeometryPipelineKind> {
        pipeline_order(preference)
            .into_iter()
            .find(|kind| self.supports(*kind))
    }

    pub fn unsupported_message(&self) -> Option<String> {
        self.resolve(GeometryPipelinePreference::Auto)
            .is_none()
            .then(|| unsupported_message(&self.rejections))
    }
}

pub fn query_geometry_support() -> Option<GeometrySupport> {
    // SAFETY: a biblioteca do Vulkan carregada vive enquanto `entry` existir, até o fim da função.
    let entry = unsafe { ash::Entry::load() }.ok()?;
    let application_info = vk::ApplicationInfo::default().api_version(VULKAN_API_VERSION);
    let create_info = vk::InstanceCreateInfo::default().application_info(&application_info);
    // SAFETY: `create_info` aponta para valores vivos e não pede camadas nem extensões.
    let instance = unsafe { entry.create_instance(&create_info, None) }.ok()?;
    // SAFETY: `instance` acabou de ser criada.
    let physical_devices = unsafe { instance.enumerate_physical_devices() }.unwrap_or_default();
    let devices: Vec<DeviceCapabilities> = physical_devices
        .into_iter()
        .map(|physical_device| DeviceCapabilities::query(&instance, physical_device, None))
        .collect();
    // SAFETY: nenhum objeto criado a partir de `instance` continua em uso.
    unsafe { instance.destroy_instance(None) };
    GeometrySupport::from_devices(&devices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capabilities::tests::{device_without_mesh_shader, mesh_shader_device};

    #[test]
    fn support_describes_the_device_the_game_would_choose() {
        let integrated = mesh_shader_device("integrada", vk::PhysicalDeviceType::INTEGRATED_GPU);
        let support =
            GeometrySupport::from_devices(&[integrated, device_without_mesh_shader("dedicada")])
                .expect("placa");
        assert_eq!(support.device_name, "dedicada");
        assert_eq!(support.unsupported_message(), None);
        assert!(!support.supports(GeometryPipelineKind::MeshShader));
        for preference in GeometryPipelinePreference::ALL {
            assert_eq!(
                support.resolve(preference),
                Some(GeometryPipelineKind::ComputeExpansion)
            );
        }
        assert_eq!(GeometrySupport::from_devices(&[]), None);
    }

    #[test]
    fn unsupported_device_reports_what_is_missing() {
        let mut device = mesh_shader_device("antiga", vk::PhysicalDeviceType::DISCRETE_GPU);
        device.features.synchronization2 = false;
        let support = GeometrySupport::from_devices(&[device]).expect("placa");
        assert_eq!(support.resolve(GeometryPipelinePreference::Auto), None);
        assert_eq!(
            support.missing(GeometryPipelineKind::ComputeExpansion),
            ["synchronization2"]
        );
        let message = support.unsupported_message().expect("motivo");
        assert!(message.contains("antiga: falta synchronization2."));
    }
}
