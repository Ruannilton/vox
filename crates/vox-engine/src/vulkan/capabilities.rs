use std::ffi::{CStr, CString};

use ash::vk;
use tracing::{info, warn};
use vox_framegraph::GeometryPipelineKind;

use crate::voxel_types::{DESCRIPTOR_SET_BINDING_COUNT, PUSH_CONSTANTS_SIZE};

const MINIMUM_API_VERSION: u32 = vk::make_api_version(0, 1, 3, 0);
const TARGET_API_VERSION: u32 = vk::make_api_version(0, 1, 4, 0);
const NON_STORAGE_BUFFER_BINDINGS: u32 = 4;
const REQUIRED_STORAGE_BUFFERS_PER_STAGE: u32 =
    DESCRIPTOR_SET_BINDING_COUNT as u32 - NON_STORAGE_BUFFER_BINDINGS;
const REQUIRED_WORKGROUP_INVOCATIONS: u32 = 512;
const REQUIRED_WORKGROUP_SIZE: [u32; 3] = [256, 8, 8];
const PEAK_GEOMETRY_GROUPS: u32 = 116_000;
const DISCRETE_DEVICE_SCORE: u32 = 2;
const OTHER_DEVICE_SCORE: u32 = 1;

const COMMON_DEVICE_EXTENSIONS: [&CStr; 3] = [
    ash::khr::swapchain::NAME,
    ash::ext::memory_budget::NAME,
    ash::khr::push_descriptor::NAME,
];
const MESH_SHADER_DEVICE_EXTENSIONS: [&CStr; 4] = [
    ash::khr::swapchain::NAME,
    ash::ext::memory_budget::NAME,
    ash::khr::push_descriptor::NAME,
    ash::ext::mesh_shader::NAME,
];

const REQUIRED_SUBGROUP_OPERATIONS: [(vk::SubgroupFeatureFlags, &str); 4] = [
    (vk::SubgroupFeatureFlags::BASIC, "subgrupo basic"),
    (vk::SubgroupFeatureFlags::VOTE, "subgrupo vote"),
    (vk::SubgroupFeatureFlags::BALLOT, "subgrupo ballot"),
    (vk::SubgroupFeatureFlags::ARITHMETIC, "subgrupo arithmetic"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeviceFeatureSupport {
    pub(crate) shader_int16: bool,
    pub(crate) shader_int64: bool,
    pub(crate) fragment_stores_and_atomics: bool,
    pub(crate) shader_draw_parameters: bool,
    pub(crate) storage_buffer_16_bit: bool,
    pub(crate) uniform_and_storage_buffer_16_bit: bool,
    pub(crate) timeline_semaphore: bool,
    pub(crate) scalar_block_layout: bool,
    pub(crate) buffer_device_address: bool,
    pub(crate) dynamic_rendering: bool,
    pub(crate) synchronization2: bool,
    pub(crate) shader_demote_to_helper_invocation: bool,
    pub(crate) mesh_shader: bool,
    pub(crate) multi_draw_indirect: bool,
    pub(crate) draw_indirect_count: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeviceLimitSupport {
    pub(crate) max_compute_work_group_count: [u32; 3],
    pub(crate) max_compute_work_group_invocations: u32,
    pub(crate) max_compute_work_group_size: [u32; 3],
    pub(crate) max_push_constants_size: u32,
    pub(crate) max_storage_buffers_per_stage: u32,
    pub(crate) max_mesh_work_group_count: Option<[u32; 3]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SubgroupSupport {
    pub(crate) size: u32,
    pub(crate) minimum_size: u32,
    pub(crate) maximum_size: u32,
    pub(crate) stages: vk::ShaderStageFlags,
    pub(crate) operations: vk::SubgroupFeatureFlags,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeviceCapabilities {
    pub(crate) name: String,
    pub(crate) api_version: u32,
    pub(crate) device_type: vk::PhysicalDeviceType,
    pub(crate) extensions: Vec<CString>,
    pub(crate) features: DeviceFeatureSupport,
    pub(crate) limits: DeviceLimitSupport,
    pub(crate) subgroup: SubgroupSupport,
    pub(crate) graphics_family: Option<u32>,
    pub(crate) dedicated_compute_family: Option<u32>,
}

impl DeviceCapabilities {
    pub(crate) fn query(
        instance: &ash::Instance,
        physical_device: vk::PhysicalDevice,
        surface_loader: &ash::khr::surface::Instance,
        surface: vk::SurfaceKHR,
    ) -> Self {
        // SAFETY: `physical_device` foi enumerado por `instance`.
        let available_extensions = unsafe {
            instance
                .enumerate_device_extension_properties(physical_device)
                .unwrap_or_default()
        };
        let extensions: Vec<CString> = available_extensions
            .iter()
            .filter_map(|extension| extension.extension_name_as_c_str().ok())
            .map(CStr::to_owned)
            .collect();
        let has_mesh_shader_extension = extensions
            .iter()
            .any(|extension| extension.as_c_str() == ash::ext::mesh_shader::NAME);

        // SAFETY: `physical_device` foi enumerado por `instance`.
        let properties = unsafe { instance.get_physical_device_properties(physical_device) };
        let (subgroup, max_mesh_work_group_count) =
            query_extended_properties(instance, physical_device, has_mesh_shader_extension);
        let (graphics_family, dedicated_compute_family) =
            query_queue_families(instance, physical_device, surface_loader, surface);
        let limits = properties.limits;

        Self {
            name: properties
                .device_name_as_c_str()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            api_version: properties.api_version,
            device_type: properties.device_type,
            extensions,
            features: query_features(instance, physical_device, has_mesh_shader_extension),
            limits: DeviceLimitSupport {
                max_compute_work_group_count: limits.max_compute_work_group_count,
                max_compute_work_group_invocations: limits.max_compute_work_group_invocations,
                max_compute_work_group_size: limits.max_compute_work_group_size,
                max_push_constants_size: limits.max_push_constants_size,
                max_storage_buffers_per_stage: limits.max_per_stage_descriptor_storage_buffers,
                max_mesh_work_group_count,
            },
            subgroup,
            graphics_family,
            dedicated_compute_family,
        }
    }

    pub(crate) fn has_extension(&self, name: &CStr) -> bool {
        self.extensions
            .iter()
            .any(|extension| extension.as_c_str() == name)
    }

    pub(crate) fn missing_requirements(&self, kind: GeometryPipelineKind) -> Vec<String> {
        let mut missing = Vec::new();
        if self.api_version < MINIMUM_API_VERSION {
            missing.push(format!(
                "Vulkan {} (a placa oferece {})",
                version_text(MINIMUM_API_VERSION),
                version_text(self.api_version)
            ));
        }
        if self.graphics_family.is_none() {
            missing.push("fila grafica com apresentacao".to_string());
        }
        for extension in required_device_extensions(kind) {
            if !self.has_extension(extension) {
                missing.push(extension.to_string_lossy().into_owned());
            }
        }
        missing.extend(
            self.required_features(kind)
                .into_iter()
                .filter(|(supported, _)| !supported)
                .map(|(_, name)| name.to_string()),
        );
        missing.extend(self.missing_limits());
        missing.extend(self.missing_subgroup_support());
        missing
    }

    pub(crate) fn warnings(&self, kind: GeometryPipelineKind) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.api_version < TARGET_API_VERSION {
            warnings.push(format!(
                "Vulkan {} abaixo da versao alvo {}",
                version_text(self.api_version),
                version_text(TARGET_API_VERSION)
            ));
        }
        let (limit_name, group_limit) = match kind {
            GeometryPipelineKind::MeshShader | GeometryPipelineKind::ComputeTerrain => (
                "maxMeshWorkGroupCount",
                self.limits
                    .max_mesh_work_group_count
                    .map_or(0, |count| count[0]),
            ),
            GeometryPipelineKind::ComputeExpansion => (
                "maxComputeWorkGroupCount",
                self.limits.max_compute_work_group_count[0],
            ),
        };
        if group_limit < PEAK_GEOMETRY_GROUPS {
            warnings.push(format!(
                "{limit_name}[0] de {group_limit} abaixo do pico medido no terreno proximo ({PEAK_GEOMETRY_GROUPS})"
            ));
        }
        warnings
    }

    pub(crate) fn log(&self, kind: GeometryPipelineKind) {
        info!(
            "Dispositivo selecionado: {} ({:?}, Vulkan {}, pipeline de geometria {:?})",
            self.name,
            self.device_type,
            version_text(self.api_version),
            kind
        );
        info!(
            "Limites: grupos_compute={:?} invocacoes={} tamanho_grupo={:?} grupos_mesh={:?} push_constants={} storage_buffers_por_estagio={}",
            self.limits.max_compute_work_group_count,
            self.limits.max_compute_work_group_invocations,
            self.limits.max_compute_work_group_size,
            self.limits.max_mesh_work_group_count,
            self.limits.max_push_constants_size,
            self.limits.max_storage_buffers_per_stage
        );
        info!(
            "Subgrupo: tamanho={} (de {} a {}) estagios={:?} operacoes={:?}",
            self.subgroup.size,
            self.subgroup.minimum_size,
            self.subgroup.maximum_size,
            self.subgroup.stages,
            self.subgroup.operations
        );
        for warning in self.warnings(kind) {
            warn!("{}: {}", self.name, warning);
        }
    }

    fn score(&self) -> u32 {
        if self.device_type == vk::PhysicalDeviceType::DISCRETE_GPU {
            DISCRETE_DEVICE_SCORE
        } else {
            OTHER_DEVICE_SCORE
        }
    }

    fn required_features(&self, kind: GeometryPipelineKind) -> Vec<(bool, &'static str)> {
        let features = &self.features;
        let mut required = vec![
            (features.shader_int16, "shaderInt16"),
            (features.shader_int64, "shaderInt64"),
            (
                features.fragment_stores_and_atomics,
                "fragmentStoresAndAtomics",
            ),
            (features.shader_draw_parameters, "shaderDrawParameters"),
            (features.storage_buffer_16_bit, "storageBuffer16BitAccess"),
            (
                features.uniform_and_storage_buffer_16_bit,
                "uniformAndStorageBuffer16BitAccess",
            ),
            (features.timeline_semaphore, "timelineSemaphore"),
            (features.scalar_block_layout, "scalarBlockLayout"),
            (features.buffer_device_address, "bufferDeviceAddress"),
            (features.dynamic_rendering, "dynamicRendering"),
            (features.synchronization2, "synchronization2"),
            (
                features.shader_demote_to_helper_invocation,
                "shaderDemoteToHelperInvocation",
            ),
        ];
        if kind.requires_mesh_shader() {
            required.push((features.mesh_shader, "meshShader"));
        }
        if kind != GeometryPipelineKind::MeshShader {
            required.push((features.multi_draw_indirect, "multiDrawIndirect"));
            required.push((features.draw_indirect_count, "drawIndirectCount"));
        }
        required
    }

    fn missing_limits(&self) -> Vec<String> {
        let limits = &self.limits;
        let scalar_limits = [
            (
                "maxComputeWorkGroupInvocations",
                limits.max_compute_work_group_invocations,
                REQUIRED_WORKGROUP_INVOCATIONS,
            ),
            (
                "maxComputeWorkGroupSize[0]",
                limits.max_compute_work_group_size[0],
                REQUIRED_WORKGROUP_SIZE[0],
            ),
            (
                "maxComputeWorkGroupSize[1]",
                limits.max_compute_work_group_size[1],
                REQUIRED_WORKGROUP_SIZE[1],
            ),
            (
                "maxComputeWorkGroupSize[2]",
                limits.max_compute_work_group_size[2],
                REQUIRED_WORKGROUP_SIZE[2],
            ),
            (
                "maxPushConstantsSize",
                limits.max_push_constants_size,
                PUSH_CONSTANTS_SIZE,
            ),
            (
                "maxPerStageDescriptorStorageBuffers",
                limits.max_storage_buffers_per_stage,
                REQUIRED_STORAGE_BUFFERS_PER_STAGE,
            ),
        ];
        scalar_limits
            .into_iter()
            .filter(|(_, available, required)| available < required)
            .map(|(name, available, required)| format!("{name} >= {required} (tem {available})"))
            .collect()
    }

    fn missing_subgroup_support(&self) -> Vec<String> {
        let mut missing: Vec<String> = REQUIRED_SUBGROUP_OPERATIONS
            .into_iter()
            .filter(|(operation, _)| !self.subgroup.operations.contains(*operation))
            .map(|(_, name)| name.to_string())
            .collect();
        if !self.subgroup.stages.contains(vk::ShaderStageFlags::COMPUTE) {
            missing.push("subgrupo no estagio compute".to_string());
        }
        missing
    }
}

pub(crate) fn required_device_extensions(kind: GeometryPipelineKind) -> &'static [&'static CStr] {
    match kind {
        GeometryPipelineKind::MeshShader | GeometryPipelineKind::ComputeTerrain => {
            &MESH_SHADER_DEVICE_EXTENSIONS
        }
        GeometryPipelineKind::ComputeExpansion => &COMMON_DEVICE_EXTENSIONS,
    }
}

pub(crate) fn choose_device(
    devices: &[DeviceCapabilities],
    kind: GeometryPipelineKind,
) -> Option<usize> {
    let mut best: Option<(u32, usize)> = None;
    for (index, device) in devices.iter().enumerate() {
        let missing = device.missing_requirements(kind);
        if !missing.is_empty() {
            info!(
                "Dispositivo ignorado: {} (falta: {})",
                device.name,
                missing.join(", ")
            );
            continue;
        }
        let score = device.score();
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, index));
        }
    }
    best.map(|(_, index)| index)
}

fn version_text(version: u32) -> String {
    format!(
        "{}.{}.{}",
        vk::api_version_major(version),
        vk::api_version_minor(version),
        vk::api_version_patch(version)
    )
}

fn query_features(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    has_mesh_shader_extension: bool,
) -> DeviceFeatureSupport {
    let mut vulkan11 = vk::PhysicalDeviceVulkan11Features::default();
    let mut vulkan12 = vk::PhysicalDeviceVulkan12Features::default();
    let mut vulkan13 = vk::PhysicalDeviceVulkan13Features::default();
    let mut mesh_shader = vk::PhysicalDeviceMeshShaderFeaturesEXT::default();
    let mut features = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut vulkan11)
        .push_next(&mut vulkan12)
        .push_next(&mut vulkan13);
    if has_mesh_shader_extension {
        features = features.push_next(&mut mesh_shader);
    }
    // SAFETY: `physical_device` pertence a `instance` e a cadeia aponta para valores vivos.
    unsafe { instance.get_physical_device_features2(physical_device, &mut features) };
    let base = features.features;

    DeviceFeatureSupport {
        shader_int16: base.shader_int16 == vk::TRUE,
        shader_int64: base.shader_int64 == vk::TRUE,
        fragment_stores_and_atomics: base.fragment_stores_and_atomics == vk::TRUE,
        shader_draw_parameters: vulkan11.shader_draw_parameters == vk::TRUE,
        storage_buffer_16_bit: vulkan11.storage_buffer16_bit_access == vk::TRUE,
        uniform_and_storage_buffer_16_bit: vulkan11.uniform_and_storage_buffer16_bit_access
            == vk::TRUE,
        timeline_semaphore: vulkan12.timeline_semaphore == vk::TRUE,
        scalar_block_layout: vulkan12.scalar_block_layout == vk::TRUE,
        buffer_device_address: vulkan12.buffer_device_address == vk::TRUE,
        dynamic_rendering: vulkan13.dynamic_rendering == vk::TRUE,
        synchronization2: vulkan13.synchronization2 == vk::TRUE,
        shader_demote_to_helper_invocation: vulkan13.shader_demote_to_helper_invocation == vk::TRUE,
        mesh_shader: mesh_shader.mesh_shader == vk::TRUE,
        multi_draw_indirect: base.multi_draw_indirect == vk::TRUE,
        draw_indirect_count: vulkan12.draw_indirect_count == vk::TRUE,
    }
}

fn query_extended_properties(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    has_mesh_shader_extension: bool,
) -> (SubgroupSupport, Option<[u32; 3]>) {
    let mut subgroup = vk::PhysicalDeviceSubgroupProperties::default();
    let mut vulkan13 = vk::PhysicalDeviceVulkan13Properties::default();
    let mut mesh_shader = vk::PhysicalDeviceMeshShaderPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceProperties2::default()
        .push_next(&mut subgroup)
        .push_next(&mut vulkan13);
    if has_mesh_shader_extension {
        properties = properties.push_next(&mut mesh_shader);
    }
    // SAFETY: `physical_device` pertence a `instance` e a cadeia aponta para valores vivos.
    unsafe { instance.get_physical_device_properties2(physical_device, &mut properties) };

    (
        SubgroupSupport {
            size: subgroup.subgroup_size,
            minimum_size: vulkan13.min_subgroup_size,
            maximum_size: vulkan13.max_subgroup_size,
            stages: subgroup.supported_stages,
            operations: subgroup.supported_operations,
        },
        has_mesh_shader_extension.then_some(mesh_shader.max_mesh_work_group_count),
    )
}

fn query_queue_families(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    surface_loader: &ash::khr::surface::Instance,
    surface: vk::SurfaceKHR,
) -> (Option<u32>, Option<u32>) {
    // SAFETY: `physical_device` foi enumerado por `instance`.
    let families = unsafe { instance.get_physical_device_queue_family_properties(physical_device) };
    let mut graphics_family = None;
    let mut dedicated_compute_family = None;
    for (family_index, family) in (0u32..).zip(&families) {
        // SAFETY: `surface` e `physical_device` pertencem a mesma instancia e o indice e valido.
        let can_present = unsafe {
            surface_loader
                .get_physical_device_surface_support(physical_device, family_index, surface)
                .unwrap_or(false)
        };
        let has_graphics = family.queue_flags.contains(vk::QueueFlags::GRAPHICS);
        if has_graphics && can_present && graphics_family.is_none() {
            graphics_family = Some(family_index);
        }
        if family.queue_flags.contains(vk::QueueFlags::COMPUTE)
            && !has_graphics
            && dedicated_compute_family.is_none()
        {
            dedicated_compute_family = Some(family_index);
        }
    }
    (graphics_family, dedicated_compute_family)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh_shader_device(name: &str, device_type: vk::PhysicalDeviceType) -> DeviceCapabilities {
        DeviceCapabilities {
            name: name.to_string(),
            api_version: TARGET_API_VERSION,
            device_type,
            extensions: MESH_SHADER_DEVICE_EXTENSIONS
                .iter()
                .map(|extension| CString::from(*extension))
                .collect(),
            features: DeviceFeatureSupport {
                shader_int16: true,
                shader_int64: true,
                fragment_stores_and_atomics: true,
                shader_draw_parameters: true,
                storage_buffer_16_bit: true,
                uniform_and_storage_buffer_16_bit: true,
                timeline_semaphore: true,
                scalar_block_layout: true,
                buffer_device_address: true,
                dynamic_rendering: true,
                synchronization2: true,
                shader_demote_to_helper_invocation: true,
                mesh_shader: true,
                multi_draw_indirect: true,
                draw_indirect_count: true,
            },
            limits: DeviceLimitSupport {
                max_compute_work_group_count: [PEAK_GEOMETRY_GROUPS, 65_535, 65_535],
                max_compute_work_group_invocations: 1024,
                max_compute_work_group_size: [1024, 1024, 64],
                max_push_constants_size: 256,
                max_storage_buffers_per_stage: 1_048_576,
                max_mesh_work_group_count: Some([PEAK_GEOMETRY_GROUPS, 65_535, 65_535]),
            },
            subgroup: SubgroupSupport {
                size: 32,
                minimum_size: 32,
                maximum_size: 32,
                stages: vk::ShaderStageFlags::COMPUTE,
                operations: vk::SubgroupFeatureFlags::BASIC
                    | vk::SubgroupFeatureFlags::VOTE
                    | vk::SubgroupFeatureFlags::BALLOT
                    | vk::SubgroupFeatureFlags::ARITHMETIC,
            },
            graphics_family: Some(0),
            dedicated_compute_family: Some(2),
        }
    }

    fn device_without_mesh_shader(name: &str) -> DeviceCapabilities {
        let mut device = mesh_shader_device(name, vk::PhysicalDeviceType::DISCRETE_GPU);
        device
            .extensions
            .retain(|extension| extension.as_c_str() != ash::ext::mesh_shader::NAME);
        device.features.mesh_shader = false;
        device.limits.max_mesh_work_group_count = None;
        device
    }

    #[test]
    fn mesh_shader_device_is_accepted_without_task_shader() {
        let device = mesh_shader_device("mesh", vk::PhysicalDeviceType::DISCRETE_GPU);
        for kind in GeometryPipelineKind::ALL {
            assert!(device.missing_requirements(kind).is_empty());
            assert!(device.warnings(kind).is_empty());
        }
    }

    #[test]
    fn device_without_mesh_shader_only_runs_compute_expansion() {
        let device = device_without_mesh_shader("sem mesh");
        assert_eq!(
            device.missing_requirements(GeometryPipelineKind::MeshShader),
            ["VK_EXT_mesh_shader", "meshShader"]
        );
        let devices = [device];
        assert_eq!(
            choose_device(&devices, GeometryPipelineKind::MeshShader),
            None
        );
        assert_eq!(
            choose_device(&devices, GeometryPipelineKind::ComputeExpansion),
            Some(0)
        );
    }

    #[test]
    fn discrete_device_wins_and_ties_keep_the_first() {
        let integrated = mesh_shader_device("integrada", vk::PhysicalDeviceType::INTEGRATED_GPU);
        let first = mesh_shader_device("primeira", vk::PhysicalDeviceType::DISCRETE_GPU);
        let second = mesh_shader_device("segunda", vk::PhysicalDeviceType::DISCRETE_GPU);
        let devices = [integrated.clone(), first, second];
        assert_eq!(
            choose_device(&devices, GeometryPipelineKind::MeshShader),
            Some(1)
        );

        let devices = [device_without_mesh_shader("sem mesh"), integrated];
        assert_eq!(
            choose_device(&devices, GeometryPipelineKind::MeshShader),
            Some(1)
        );
        assert_eq!(
            choose_device(&devices, GeometryPipelineKind::ComputeExpansion),
            Some(0)
        );
        assert_eq!(choose_device(&[], GeometryPipelineKind::MeshShader), None);
    }

    #[test]
    fn each_missing_requirement_rejects_the_device() {
        let removals: [(&str, fn(&mut DeviceCapabilities)); 11] = [
            ("Vulkan 1.3.0", |device| {
                device.api_version = vk::make_api_version(0, 1, 2, 0)
            }),
            ("fila grafica", |device| device.graphics_family = None),
            ("VK_KHR_push_descriptor", |device| {
                device
                    .extensions
                    .retain(|extension| extension.as_c_str() != ash::khr::push_descriptor::NAME)
            }),
            ("bufferDeviceAddress", |device| {
                device.features.buffer_device_address = false
            }),
            ("timelineSemaphore", |device| {
                device.features.timeline_semaphore = false
            }),
            ("maxComputeWorkGroupInvocations", |device| {
                device.limits.max_compute_work_group_invocations = 256
            }),
            ("maxComputeWorkGroupSize[0]", |device| {
                device.limits.max_compute_work_group_size[0] = 128
            }),
            ("maxPushConstantsSize", |device| {
                device.limits.max_push_constants_size = PUSH_CONSTANTS_SIZE - 1
            }),
            ("maxPerStageDescriptorStorageBuffers", |device| {
                device.limits.max_storage_buffers_per_stage = REQUIRED_STORAGE_BUFFERS_PER_STAGE - 1
            }),
            ("subgrupo arithmetic", |device| {
                device.subgroup.operations = vk::SubgroupFeatureFlags::BASIC
                    | vk::SubgroupFeatureFlags::VOTE
                    | vk::SubgroupFeatureFlags::BALLOT
            }),
            ("subgrupo no estagio compute", |device| {
                device.subgroup.stages = vk::ShaderStageFlags::FRAGMENT
            }),
        ];
        for (expected, remove) in removals {
            let mut device = mesh_shader_device("incompleta", vk::PhysicalDeviceType::DISCRETE_GPU);
            remove(&mut device);
            for kind in GeometryPipelineKind::ALL {
                let missing = device.missing_requirements(kind);
                assert_eq!(missing.len(), 1, "{expected}: {missing:?}");
                assert!(missing[0].starts_with(expected), "{expected}: {missing:?}");
                assert_eq!(choose_device(std::slice::from_ref(&device), kind), None);
            }
        }
    }

    #[test]
    fn low_group_limit_and_old_version_only_warn() {
        let mut device = mesh_shader_device("limitada", vk::PhysicalDeviceType::DISCRETE_GPU);
        device.api_version = MINIMUM_API_VERSION;
        device.limits.max_mesh_work_group_count = Some([65_535, 65_535, 65_535]);
        device.limits.max_compute_work_group_count = [65_535; 3];
        for kind in GeometryPipelineKind::ALL {
            assert!(device.missing_requirements(kind).is_empty());
            assert_eq!(device.warnings(kind).len(), 2);
        }
    }
}
