use std::ffi::{CStr, CString};

use ash::vk;
use tracing::{info, warn};
use vox_framegraph::GeometryPipelineKind;

pub const DESCRIPTOR_SET_BINDING_COUNT: usize = 53;
pub const PUSH_CONSTANTS_SIZE: u32 = 104;
pub const MINIMUM_VIDEO_MEMORY_GIBIBYTES: u64 = 4;
pub const VULKAN_API_VERSION: u32 = vk::make_api_version(0, 1, 3, 0);

const NON_STORAGE_BUFFER_BINDINGS: u32 = 4;
const REQUIRED_STORAGE_BUFFERS_PER_STAGE: u32 =
    DESCRIPTOR_SET_BINDING_COUNT as u32 - NON_STORAGE_BUFFER_BINDINGS;
const REQUIRED_WORKGROUP_INVOCATIONS: u32 = 512;
const REQUIRED_WORKGROUP_SIZE: [u32; 3] = [256, 8, 8];
const UNFORMATTED_STORAGE_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
const PEAK_GEOMETRY_GROUPS: u32 = 116_000;
const MEBIBYTE: u64 = 1024 * 1024;
const MINIMUM_REPORTED_VIDEO_MEMORY_BYTES: u64 = 3584 * MEBIBYTE;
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
pub struct DeviceFeatureSupport {
    pub shader_int16: bool,
    pub shader_int64: bool,
    pub fragment_stores_and_atomics: bool,
    pub independent_blend: bool,
    pub unformatted_storage_images: bool,
    pub shader_draw_parameters: bool,
    pub storage_buffer_16_bit: bool,
    pub uniform_and_storage_buffer_16_bit: bool,
    pub timeline_semaphore: bool,
    pub scalar_block_layout: bool,
    pub buffer_device_address: bool,
    pub dynamic_rendering: bool,
    pub synchronization2: bool,
    pub shader_demote_to_helper_invocation: bool,
    pub mesh_shader: bool,
    pub multi_draw_indirect: bool,
    pub draw_indirect_count: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceLimitSupport {
    pub max_compute_work_group_count: [u32; 3],
    pub max_compute_work_group_invocations: u32,
    pub max_compute_work_group_size: [u32; 3],
    pub max_push_constants_size: u32,
    pub max_storage_buffers_per_stage: u32,
    pub max_mesh_work_group_count: Option<[u32; 3]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubgroupSupport {
    pub size: u32,
    pub minimum_size: u32,
    pub maximum_size: u32,
    pub stages: vk::ShaderStageFlags,
    pub operations: vk::SubgroupFeatureFlags,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceCapabilities {
    pub name: String,
    pub api_version: u32,
    pub device_type: vk::PhysicalDeviceType,
    pub video_memory_bytes: u64,
    pub extensions: Vec<CString>,
    pub features: DeviceFeatureSupport,
    pub limits: DeviceLimitSupport,
    pub subgroup: SubgroupSupport,
    pub graphics_family: Option<u32>,
    pub dedicated_compute_family: Option<u32>,
}

impl DeviceCapabilities {
    pub fn query(
        instance: &ash::Instance,
        physical_device: vk::PhysicalDevice,
        presentation: Option<(&ash::khr::surface::Instance, vk::SurfaceKHR)>,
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
            query_queue_families(instance, physical_device, presentation);
        let limits = properties.limits;

        Self {
            name: properties
                .device_name_as_c_str()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            api_version: properties.api_version,
            device_type: properties.device_type,
            video_memory_bytes: query_video_memory(instance, physical_device),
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

    pub fn has_extension(&self, name: &CStr) -> bool {
        self.extensions
            .iter()
            .any(|extension| extension.as_c_str() == name)
    }

    pub fn missing_requirements(&self, kind: GeometryPipelineKind) -> Vec<String> {
        if self.api_version < VULKAN_API_VERSION {
            return vec![format!(
                "Vulkan {} (a placa oferece {})",
                version_text(VULKAN_API_VERSION),
                version_text(self.api_version)
            )];
        }
        let mut missing = Vec::new();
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

    pub fn warnings(&self, kind: GeometryPipelineKind) -> Vec<String> {
        let mut warnings = Vec::new();
        if is_below_minimum_video_memory(self.video_memory_bytes) {
            warnings.push(format!(
                "{} MiB de memoria de video, abaixo do minimo de {MINIMUM_VIDEO_MEMORY_GIBIBYTES} GB",
                self.video_memory_bytes / MEBIBYTE
            ));
        }
        let mesh_group_limit = self
            .limits
            .max_mesh_work_group_count
            .map_or(0, |count| count[0]);
        if kind.requires_mesh_shader() && mesh_group_limit < PEAK_GEOMETRY_GROUPS {
            warnings.push(format!(
                "maxMeshWorkGroupCount[0] de {mesh_group_limit} abaixo do pico medido no terreno proximo ({PEAK_GEOMETRY_GROUPS})"
            ));
        }
        warnings
    }

    pub fn log(&self, kind: GeometryPipelineKind) {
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

    pub(crate) fn score(&self) -> u32 {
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
            (features.independent_blend, "independentBlend"),
            (
                features.unformatted_storage_images,
                "leitura e escrita de imagens sem formato declarado",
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

pub fn required_device_extensions(kind: GeometryPipelineKind) -> &'static [&'static CStr] {
    match kind {
        GeometryPipelineKind::MeshShader => &MESH_SHADER_DEVICE_EXTENSIONS,
        GeometryPipelineKind::ComputeExpansion => &COMMON_DEVICE_EXTENSIONS,
    }
}

pub fn is_below_minimum_video_memory(bytes: u64) -> bool {
    bytes < MINIMUM_REPORTED_VIDEO_MEMORY_BYTES
}

pub fn supports_unformatted_storage(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    format: vk::Format,
) -> bool {
    let mut extended = vk::FormatProperties3::default();
    let mut properties = vk::FormatProperties2::default().push_next(&mut extended);
    // SAFETY: `physical_device` pertence a `instance` e a cadeia aponta para valores vivos.
    unsafe {
        instance.get_physical_device_format_properties2(physical_device, format, &mut properties);
    }
    extended.optimal_tiling_features.contains(
        vk::FormatFeatureFlags2::STORAGE_IMAGE
            | vk::FormatFeatureFlags2::STORAGE_READ_WITHOUT_FORMAT
            | vk::FormatFeatureFlags2::STORAGE_WRITE_WITHOUT_FORMAT,
    )
}

fn version_text(version: u32) -> String {
    format!(
        "{}.{}.{}",
        vk::api_version_major(version),
        vk::api_version_minor(version),
        vk::api_version_patch(version)
    )
}

fn query_video_memory(instance: &ash::Instance, physical_device: vk::PhysicalDevice) -> u64 {
    // SAFETY: `physical_device` foi enumerado por `instance`.
    let memory = unsafe { instance.get_physical_device_memory_properties(physical_device) };
    memory
        .memory_heaps_as_slice()
        .iter()
        .filter(|heap| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
        .map(|heap| heap.size)
        .max()
        .unwrap_or(0)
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
        independent_blend: base.independent_blend == vk::TRUE,
        unformatted_storage_images: supports_unformatted_storage(
            instance,
            physical_device,
            UNFORMATTED_STORAGE_FORMAT,
        ),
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
    presentation: Option<(&ash::khr::surface::Instance, vk::SurfaceKHR)>,
) -> (Option<u32>, Option<u32>) {
    // SAFETY: `physical_device` foi enumerado por `instance`.
    let families = unsafe { instance.get_physical_device_queue_family_properties(physical_device) };
    let mut graphics_family = None;
    let mut dedicated_compute_family = None;
    for (family_index, family) in (0u32..).zip(&families) {
        // SAFETY: `surface` e `physical_device` pertencem a mesma instancia e o indice e valido.
        let can_present = presentation.is_none_or(|(surface_loader, surface)| unsafe {
            surface_loader
                .get_physical_device_surface_support(physical_device, family_index, surface)
                .unwrap_or(false)
        });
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
pub(crate) mod tests {
    use super::*;

    pub(crate) fn mesh_shader_device(
        name: &str,
        device_type: vk::PhysicalDeviceType,
    ) -> DeviceCapabilities {
        DeviceCapabilities {
            name: name.to_string(),
            api_version: VULKAN_API_VERSION,
            device_type,
            video_memory_bytes: 4096 * MEBIBYTE,
            extensions: MESH_SHADER_DEVICE_EXTENSIONS
                .iter()
                .map(|extension| CString::from(*extension))
                .collect(),
            features: DeviceFeatureSupport {
                shader_int16: true,
                shader_int64: true,
                fragment_stores_and_atomics: true,
                independent_blend: true,
                unformatted_storage_images: true,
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

    pub(crate) fn device_without_mesh_shader(name: &str) -> DeviceCapabilities {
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
        assert!(
            device
                .missing_requirements(GeometryPipelineKind::ComputeExpansion)
                .is_empty()
        );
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
            }
        }
    }

    #[test]
    fn low_group_limit_and_little_memory_only_warn() {
        let mut device = mesh_shader_device("limitada", vk::PhysicalDeviceType::DISCRETE_GPU);
        device.video_memory_bytes = 2048 * MEBIBYTE;
        device.limits.max_mesh_work_group_count = Some([65_535, 65_535, 65_535]);
        device.limits.max_compute_work_group_count = [65_535; 3];
        for kind in GeometryPipelineKind::ALL {
            assert!(device.missing_requirements(kind).is_empty());
            let expected = 1 + usize::from(kind.requires_mesh_shader());
            assert_eq!(device.warnings(kind).len(), expected);
        }
    }
}
