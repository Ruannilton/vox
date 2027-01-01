use std::ffi::CStr;
use std::sync::Arc;

use ash::vk;
use parking_lot::Mutex;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use thiserror::Error;
use tracing::{error, info, warn};
use winit::window::Window;

use crate::config::GraphicsDeviceKind;
use crate::voxel_types::{
    DESCRIPTOR_SET_BINDING_COUNT, FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS,
    FRAME_PUSH_BINDING_CLOUD_IMAGE, FRAME_PUSH_BINDING_CLOUD_OUTPUT, FRAME_PUSH_BINDING_DEPTH,
    FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK, FRAME_PUSH_BINDING_HIZ_GLOBALS,
    FRAME_PUSH_BINDING_HIZ_PYRAMID, FRAME_PUSH_BINDING_OIT_ACCUM, FRAME_PUSH_BINDING_OIT_REVEAL,
    FRAME_PUSH_BINDING_PREV_DEPTH,
    FRAME_PUSH_BINDING_PREV_GUIDE_NORMAL_BLOCK, FRAME_PUSH_BINDING_RT_GLOBALS,
    FRAME_PUSH_DESCRIPTOR_BINDING_COUNT, HiZPushConstants, PUSH_CONSTANTS_SIZE,
};
use crate::vulkan::pipeline_cache::PipelineCache;
use crate::vulkan::queues::GpuQueues;

const VALIDATION_LAYER_NAME: &CStr = c"VK_LAYER_KHRONOS_validation";
const MEMORY_PRIORITY_REQUESTED: bool = true;
const SCREEN_MEMORY_PRIORITY: f32 = 1.0;

const REQUIRED_DEVICE_EXTENSIONS: &[&CStr] = &[
    ash::khr::swapchain::NAME,
    ash::ext::mesh_shader::NAME,
    ash::ext::memory_budget::NAME,
];

#[derive(Debug, Error)]
pub enum VulkanError {
    #[error("Falha ao carregar biblioteca Vulkan: {0}")]
    LoadFailed(#[from] ash::LoadingError),
    #[error("Erro Vulkan: {0}")]
    Vk(#[from] vk::Result),
    #[error("Falha ao obter handle de janela/display: {0}")]
    WindowHandle(String),
    #[error("Nenhum dispositivo Vulkan atende aos requisitos obrigatorios")]
    NoSuitablePhysicalDevice,
}

pub struct FrameResource {
    pub command_pool: vk::CommandPool,
    pub command_buffer: vk::CommandBuffer,
    pub image_available_semaphore: vk::Semaphore,
    pub render_finished_semaphore: vk::Semaphore,
    pub in_flight_fence: vk::Fence,
}

pub struct GpuContext {
    pub entry: ash::Entry,
    pub instance: ash::Instance,
    pub debug_utils_loader: Option<ash::ext::debug_utils::Instance>,
    pub debug_utils_device: Option<ash::ext::debug_utils::Device>,
    pub debug_messenger: vk::DebugUtilsMessengerEXT,
    pub surface_loader: ash::khr::surface::Instance,
    pub surface: vk::SurfaceKHR,
    pub physical_device: vk::PhysicalDevice,
    pub device: ash::Device,
    pub swapchain_loader: ash::khr::swapchain::Device,
    pub mesh_shader_loader: ash::ext::mesh_shader::Device,
    pub push_descriptor_loader: Option<ash::khr::push_descriptor::Device>,
    pub diagnostic_checkpoints_loader: Option<ash::nv::device_diagnostic_checkpoints::Device>,
    pub queues: GpuQueues,
    pub allocator: Mutex<Option<vk_mem::Allocator>>,
    pub graphics_timeline: vk::Semaphore,
    pub compute_timeline: vk::Semaphore,
    pub coarse_timeline: vk::Semaphore,
    pub async_frame_timeline: vk::Semaphore,
    pub frames: Vec<FrameResource>,
    pub validation_layers_enabled: bool,
    pub device_sampler_anisotropy_supported: bool,
    pub device_sampler_filter_minmax_supported: bool,
    pub device_buffer_device_address_supported: bool,
    pub device_push_descriptor_supported: bool,
    pub device_performance_query_supported: bool,
    pub memory_priority_supported: bool,
    pub device_max_sampler_anisotropy: f32,
    pub device_max_sampler_lod_bias: f32,
    pub min_uniform_buffer_offset_alignment: vk::DeviceSize,
    pub compute_timestamps_supported: bool,
    pub timestamp_period_ns: f64,
    pub depth_format: vk::Format,
    pub voxel_set_layout: vk::DescriptorSetLayout,
    pub frame_push_set_layout: vk::DescriptorSetLayout,
    pub hiz_push_set_layout: vk::DescriptorSetLayout,
    pub graphics_pipeline_layout: vk::PipelineLayout,
    pub compute_pipeline_layout: vk::PipelineLayout,
    pub(crate) pipeline_cache: Arc<PipelineCache>,
    pub hiz_pipeline_layout: vk::PipelineLayout,
    destroyed: bool,
}

impl GpuContext {
    pub fn create(
        window: &Window,
        frames_in_flight: u32,
        disable_async_compute: bool,
        validation: bool,
    ) -> Result<Self, VulkanError> {
        let entry = unsafe { ash::Entry::load()? };

        let display_handle = window
            .display_handle()
            .map_err(|err| VulkanError::WindowHandle(err.to_string()))?;
        let window_handle = window
            .window_handle()
            .map_err(|err| VulkanError::WindowHandle(err.to_string()))?;

        let validation_disabled_env = std::env::var("VK_LOADER_LAYERS_DISABLE")
            .map(|value| value.contains("VK_LAYER_KHRONOS_validation"))
            .unwrap_or(false);

        let available_layers = unsafe { entry.enumerate_instance_layer_properties()? };
        let validation_enabled = validation
            && !validation_disabled_env
            && available_layers.iter().any(|layer| {
                let name = cstr_from_vulkan_name(&layer.layer_name);
                name == VALIDATION_LAYER_NAME
            });

        let mut enabled_layers: Vec<*const i8> = Vec::new();
        if validation_enabled {
            enabled_layers.push(VALIDATION_LAYER_NAME.as_ptr());
            info!("Validation layers ativas: [\"VK_LAYER_KHRONOS_validation\"]");
        } else if validation {
            warn!(
                "--validation pedido, mas VK_LAYER_KHRONOS_validation esta ausente ou desabilitada por VK_LOADER_LAYERS_DISABLE"
            );
        } else {
            info!("Validation layers desligadas (use --validation para ativar)");
        }

        let available_instance_extensions =
            unsafe { entry.enumerate_instance_extension_properties(None)? };
        let has_instance_extension = |target: &CStr| -> bool {
            available_instance_extensions.iter().any(|ext| {
                let name = cstr_from_vulkan_name(&ext.extension_name);
                name == target
            })
        };
        let debug_utils_supported = has_instance_extension(ash::ext::debug_utils::NAME);
        let synchronization_validation_supported = validation_enabled
            && unsafe {
                entry.enumerate_instance_extension_properties(Some(VALIDATION_LAYER_NAME))?
            }
            .iter()
            .any(|ext| {
                cstr_from_vulkan_name(&ext.extension_name) == ash::ext::validation_features::NAME
            });

        let mut instance_extensions =
            ash_window::enumerate_required_extensions(display_handle.as_raw())?.to_vec();
        if debug_utils_supported {
            instance_extensions.push(ash::ext::debug_utils::NAME.as_ptr());
        } else {
            warn!("VK_EXT_debug_utils ausente; mensagens de validacao detalhadas desativadas");
        }
        if synchronization_validation_supported {
            instance_extensions.push(ash::ext::validation_features::NAME.as_ptr());
            info!("Validacao de sincronizacao ativa");
        } else if validation_enabled {
            warn!(
                "VK_EXT_validation_features ausente na camada de validacao; validacao de sincronizacao desligada"
            );
        }

        let application_info = vk::ApplicationInfo::default()
            .application_name(c"Vox Engine")
            .engine_name(c"Vox Engine")
            .api_version(vk::make_api_version(0, 1, 4, 0));

        let mut debug_messenger_info = vk::DebugUtilsMessengerCreateInfoEXT::default()
            .message_severity(
                vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                    | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
            )
            .message_type(
                vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                    | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
            )
            .pfn_user_callback(Some(vulkan_debug_callback));

        let enabled_validation_features =
            [vk::ValidationFeatureEnableEXT::SYNCHRONIZATION_VALIDATION];
        let mut validation_features = vk::ValidationFeaturesEXT::default()
            .enabled_validation_features(&enabled_validation_features);

        let mut instance_create_info = vk::InstanceCreateInfo::default()
            .application_info(&application_info)
            .enabled_layer_names(&enabled_layers)
            .enabled_extension_names(&instance_extensions);
        if debug_utils_supported {
            instance_create_info = instance_create_info.push_next(&mut debug_messenger_info);
        }
        if synchronization_validation_supported {
            instance_create_info = instance_create_info.push_next(&mut validation_features);
        }

        let instance = unsafe { entry.create_instance(&instance_create_info, None)? };
        let (debug_utils_loader, debug_messenger) = if debug_utils_supported {
            let loader = ash::ext::debug_utils::Instance::new(&entry, &instance);
            let messenger =
                unsafe { loader.create_debug_utils_messenger(&debug_messenger_info, None)? };
            (Some(loader), messenger)
        } else {
            (None, vk::DebugUtilsMessengerEXT::null())
        };

        let surface_loader = ash::khr::surface::Instance::new(&entry, &instance);
        let surface = unsafe {
            ash_window::create_surface(
                &entry,
                &instance,
                display_handle.as_raw(),
                window_handle.as_raw(),
                None,
            )?
        };

        let (physical_device, graphics_family, compute_family, push_descriptor_supported) =
            select_physical_device(&instance, &surface_loader, surface)?;

        let properties = unsafe { instance.get_physical_device_properties(physical_device) };
        let (supported_base, supported_v12) = query_optional_features(&instance, physical_device);

        let device_sampler_anisotropy_supported = supported_base.sampler_anisotropy == vk::TRUE;
        let device_sampler_filter_minmax_supported =
            supported_v12.sampler_filter_minmax == vk::TRUE;
        let device_buffer_device_address_supported =
            supported_v12.buffer_device_address == vk::TRUE;
        let device_max_sampler_anisotropy = properties.limits.max_sampler_anisotropy;
        let device_max_sampler_lod_bias = properties.limits.max_sampler_lod_bias;
        let min_uniform_buffer_offset_alignment =
            properties.limits.min_uniform_buffer_offset_alignment;
        let timestamp_period_ns = properties.limits.timestamp_period as f64;
        let queue_family_properties =
            unsafe { instance.get_physical_device_queue_family_properties(physical_device) };
        let compute_timestamps_supported = queue_family_properties
            .get(compute_family as usize)
            .map(|family| family.timestamp_valid_bits > 0 && timestamp_period_ns > 0.0)
            .unwrap_or(false);
        let depth_format = select_depth_format(&instance, physical_device);

        let graphics_priority = [1.0f32];
        let compute_priority = [0.8f32];
        let mut queue_create_infos = vec![
            vk::DeviceQueueCreateInfo::default()
                .queue_family_index(graphics_family)
                .queue_priorities(&graphics_priority),
        ];
        if compute_family != graphics_family {
            queue_create_infos.push(
                vk::DeviceQueueCreateInfo::default()
                    .queue_family_index(compute_family)
                    .queue_priorities(&compute_priority),
            );
        }

        let available_device_extensions =
            unsafe { instance.enumerate_device_extension_properties(physical_device)? };
        let has_extension = |target: &CStr| -> bool {
            available_device_extensions.iter().any(|ext| {
                let name = cstr_from_vulkan_name(&ext.extension_name);
                name == target
            })
        };
        let diagnostic_checkpoints_supported =
            has_extension(ash::nv::device_diagnostic_checkpoints::NAME);
        let perf_query_ext_supported = has_extension(ash::khr::performance_query::NAME);
        let mut perf_query_features = vk::PhysicalDevicePerformanceQueryFeaturesKHR::default();
        if perf_query_ext_supported {
            let mut features2 =
                vk::PhysicalDeviceFeatures2::default().push_next(&mut perf_query_features);
            unsafe { instance.get_physical_device_features2(physical_device, &mut features2) };
        }
        let device_performance_query_supported = perf_query_ext_supported
            && perf_query_features.performance_counter_query_pools == vk::TRUE;

        let memory_priority_supported = MEMORY_PRIORITY_REQUESTED
            && has_extension(ash::ext::memory_priority::NAME)
            && query_memory_priority_feature(&instance, physical_device);
        let pageable_device_local_memory_supported = memory_priority_supported
            && has_extension(ash::ext::pageable_device_local_memory::NAME)
            && query_pageable_device_local_memory_feature(&instance, physical_device);
        info!(
            "Prioridade de memoria: {} (pageable_device_local_memory={})",
            memory_priority_supported, pageable_device_local_memory_supported
        );

        let mut device_extensions: Vec<*const i8> = vec![
            ash::khr::swapchain::NAME.as_ptr(),
            ash::ext::mesh_shader::NAME.as_ptr(),
            ash::ext::memory_budget::NAME.as_ptr(),
        ];
        if push_descriptor_supported {
            device_extensions.push(ash::khr::push_descriptor::NAME.as_ptr());
        }
        if diagnostic_checkpoints_supported {
            device_extensions.push(ash::nv::device_diagnostic_checkpoints::NAME.as_ptr());
        }
        if device_performance_query_supported {
            device_extensions.push(ash::khr::performance_query::NAME.as_ptr());
        }
        if memory_priority_supported {
            device_extensions.push(ash::ext::memory_priority::NAME.as_ptr());
        }
        if pageable_device_local_memory_supported {
            device_extensions.push(ash::ext::pageable_device_local_memory::NAME.as_ptr());
        }

        let enabled_base = vk::PhysicalDeviceFeatures::default()
            .shader_int16(true)
            .shader_int64(true)
            .fragment_stores_and_atomics(true)
            .independent_blend(true)
            .sampler_anisotropy(device_sampler_anisotropy_supported);
        let mut enabled_v11 = vk::PhysicalDeviceVulkan11Features::default()
            .shader_draw_parameters(true)
            .storage_buffer16_bit_access(true)
            .uniform_and_storage_buffer16_bit_access(true);
        let (_, device_v12_features) = query_optional_features(&instance, physical_device);
        let device_shader_float16_supported = device_v12_features.shader_float16 == vk::TRUE;
        let mut enabled_v12 = vk::PhysicalDeviceVulkan12Features::default()
            .timeline_semaphore(true)
            .scalar_block_layout(true)
            .shader_float16(device_shader_float16_supported)
            .sampler_filter_minmax(device_sampler_filter_minmax_supported)
            .buffer_device_address(device_buffer_device_address_supported);
        let mut enabled_v13 = vk::PhysicalDeviceVulkan13Features::default()
            .dynamic_rendering(true)
            .synchronization2(true)
            .shader_demote_to_helper_invocation(true);
        let mut enabled_mesh_shader = vk::PhysicalDeviceMeshShaderFeaturesEXT::default()
            .mesh_shader(true)
            .task_shader(true);
        let mut enabled_perf_query = vk::PhysicalDevicePerformanceQueryFeaturesKHR::default()
            .performance_counter_query_pools(true);
        let mut enabled_memory_priority =
            vk::PhysicalDeviceMemoryPriorityFeaturesEXT::default().memory_priority(true);
        let mut enabled_pageable_memory =
            vk::PhysicalDevicePageableDeviceLocalMemoryFeaturesEXT::default()
                .pageable_device_local_memory(true);

        let mut device_create_info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_create_infos)
            .enabled_extension_names(&device_extensions)
            .enabled_features(&enabled_base)
            .push_next(&mut enabled_v11)
            .push_next(&mut enabled_v12)
            .push_next(&mut enabled_v13)
            .push_next(&mut enabled_mesh_shader);
        if device_performance_query_supported {
            device_create_info = device_create_info.push_next(&mut enabled_perf_query);
        }
        if memory_priority_supported {
            device_create_info = device_create_info.push_next(&mut enabled_memory_priority);
        }
        if pageable_device_local_memory_supported {
            device_create_info = device_create_info.push_next(&mut enabled_pageable_memory);
        }

        let device = unsafe { instance.create_device(physical_device, &device_create_info, None)? };

        let graphics_queue = unsafe { device.get_device_queue(graphics_family, 0) };
        let compute_queue = unsafe { device.get_device_queue(compute_family, 0) };
        let queues = GpuQueues::new(
            graphics_family,
            graphics_queue,
            compute_family,
            compute_queue,
            disable_async_compute,
        );
        info!(
            "Frame Graph Async Compute: {} (graphics_family={}, compute_family={})",
            queues.async_frame_graph_enabled, graphics_family, compute_family
        );

        let swapchain_loader = ash::khr::swapchain::Device::new(&instance, &device);
        let mesh_shader_loader = ash::ext::mesh_shader::Device::new(&instance, &device);
        let debug_utils_device = debug_utils_supported
            .then(|| ash::ext::debug_utils::Device::new(&instance, &device));
        let push_descriptor_loader = push_descriptor_supported
            .then(|| ash::khr::push_descriptor::Device::new(&instance, &device));
        let diagnostic_checkpoints_loader = diagnostic_checkpoints_supported
            .then(|| ash::nv::device_diagnostic_checkpoints::Device::new(&instance, &device));

        let mut allocator_flags = vk_mem::AllocatorCreateFlags::EXT_MEMORY_BUDGET;
        if device_buffer_device_address_supported {
            allocator_flags |= vk_mem::AllocatorCreateFlags::BUFFER_DEVICE_ADDRESS;
        }
        if memory_priority_supported {
            allocator_flags |= vk_mem::AllocatorCreateFlags::EXT_MEMORY_PRIORITY;
        }
        let mut allocator_info =
            vk_mem::AllocatorCreateInfo::new(&instance, &device, physical_device);
        allocator_info.flags = allocator_flags;
        allocator_info.vulkan_api_version = vk::make_api_version(0, 1, 4, 0);
        let allocator = unsafe { vk_mem::Allocator::new(allocator_info)? };

        let graphics_timeline = create_timeline_semaphore(&device, 0)?;
        let compute_timeline = create_timeline_semaphore(&device, 0)?;
        let coarse_timeline = create_timeline_semaphore(&device, 0)?;
        let async_frame_timeline = create_timeline_semaphore(&device, 0)?;

        let mut frames = Vec::with_capacity(frames_in_flight as usize);
        for _ in 0..frames_in_flight {
            let pool_info = vk::CommandPoolCreateInfo::default()
                .queue_family_index(graphics_family)
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
            let command_pool = unsafe { device.create_command_pool(&pool_info, None)? };
            let allocate_info = vk::CommandBufferAllocateInfo::default()
                .command_pool(command_pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1);
            let command_buffer = unsafe { device.allocate_command_buffers(&allocate_info)? }[0];
            let semaphore_info = vk::SemaphoreCreateInfo::default();
            let image_available_semaphore =
                unsafe { device.create_semaphore(&semaphore_info, None)? };
            let render_finished_semaphore =
                unsafe { device.create_semaphore(&semaphore_info, None)? };
            let fence_info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
            let in_flight_fence = unsafe { device.create_fence(&fence_info, None)? };
            frames.push(FrameResource {
                command_pool,
                command_buffer,
                image_available_semaphore,
                render_finished_semaphore,
                in_flight_fence,
            });
        }

        let (
            voxel_set_layout,
            frame_push_set_layout,
            hiz_push_set_layout,
            graphics_pipeline_layout,
            compute_pipeline_layout,
            hiz_pipeline_layout,
        ) = create_voxel_layouts(&device)?;

        let pipeline_cache = Arc::new(PipelineCache::load(&device)?);

        Ok(Self {
            entry,
            instance,
            debug_utils_loader,
            debug_utils_device,
            debug_messenger,
            surface_loader,
            surface,
            physical_device,
            device,
            swapchain_loader,
            mesh_shader_loader,
            push_descriptor_loader,
            diagnostic_checkpoints_loader,
            queues,
            allocator: Mutex::new(Some(allocator)),
            graphics_timeline,
            compute_timeline,
            coarse_timeline,
            async_frame_timeline,
            frames,
            validation_layers_enabled: validation_enabled,
            device_sampler_anisotropy_supported,
            device_sampler_filter_minmax_supported,
            device_buffer_device_address_supported,
            device_push_descriptor_supported: push_descriptor_supported,
            device_performance_query_supported,
            memory_priority_supported,
            device_max_sampler_anisotropy,
            device_max_sampler_lod_bias,
            min_uniform_buffer_offset_alignment,
            pipeline_cache,
            compute_timestamps_supported,
            timestamp_period_ns,
            depth_format,
            voxel_set_layout,
            frame_push_set_layout,
            hiz_push_set_layout,
            graphics_pipeline_layout,
            compute_pipeline_layout,
            hiz_pipeline_layout,
            destroyed: false,
        })
    }

    pub fn sample_initial_gpu_timestamp(&self) -> Option<i64> {
        let pool_info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(1);
        let pool = unsafe { self.device.create_query_pool(&pool_info, None).ok()? };
        let cmd = self.frames.first()?.command_buffer;
        let result = crate::vulkan::buffer::submit_one_time_graphics(
            self,
            cmd,
            |device, command_buffer| unsafe {
                device.cmd_reset_query_pool(command_buffer, pool, 0, 1);
                device.cmd_write_timestamp2(
                    command_buffer,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    pool,
                    0,
                );
            },
        );
        let mut value = [[0u64; 2]; 1];
        let query_ok = result.is_ok()
            && unsafe {
                self.device
                    .get_query_pool_results(
                        pool,
                        0,
                        &mut value,
                        vk::QueryResultFlags::TYPE_64
                            | vk::QueryResultFlags::WAIT
                            | vk::QueryResultFlags::WITH_AVAILABILITY,
                    )
                    .is_ok()
            };
        unsafe {
            self.device.destroy_query_pool(pool, None);
        }
        if query_ok && value[0][1] != 0 {
            Some(value[0][0] as i64)
        } else {
            None
        }
    }

    pub fn screen_memory_priority(&self) -> Option<f32> {
        self.memory_priority_supported
            .then_some(SCREEN_MEMORY_PRIORITY)
    }

    pub fn device_kind(&self) -> GraphicsDeviceKind {
        let properties = unsafe {
            self.instance
                .get_physical_device_properties(self.physical_device)
        };
        match properties.device_type {
            vk::PhysicalDeviceType::DISCRETE_GPU => GraphicsDeviceKind::Discrete,
            vk::PhysicalDeviceType::INTEGRATED_GPU => GraphicsDeviceKind::Integrated,
            _ => GraphicsDeviceKind::Other,
        }
    }

    pub fn device_name(&self) -> String {
        let properties = unsafe {
            self.instance
                .get_physical_device_properties(self.physical_device)
        };
        unsafe { CStr::from_ptr(properties.device_name.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn device_local_budget_bytes(&self) -> u64 {
        let memory_properties = unsafe {
            self.instance
                .get_physical_device_memory_properties(self.physical_device)
        };
        let allocator_guard = self.allocator.lock();
        let Some(allocator) = allocator_guard.as_ref() else {
            return 0;
        };
        let budgets = match allocator.get_heap_budgets() {
            Ok(budgets) => budgets,
            Err(_) => return 0,
        };
        let mut device_budget: u64 = 0;
        let mut counted_heaps: u32 = 0;
        for type_index in 0..memory_properties.memory_type_count as usize {
            let memory_type = memory_properties.memory_types[type_index];
            if memory_type
                .property_flags
                .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
            {
                let heap_index = memory_type.heap_index as usize;
                if (counted_heaps & (1u32 << heap_index)) == 0 && heap_index < budgets.len() {
                    counted_heaps |= 1u32 << heap_index;
                    device_budget = device_budget.saturating_add(budgets[heap_index].budget);
                }
            }
        }
        device_budget
    }

    pub fn wait_idle(&self) -> ash::prelude::VkResult<()> {
        self.queues.wait_device_idle(&self.device)
    }

    pub fn cmd_begin_debug_label(
        &self,
        command_buffer: vk::CommandBuffer,
        name: &str,
        color: [f32; 4],
    ) {
        let Some(loader) = self.debug_utils_device.as_ref() else {
            return;
        };
        let mut buffer = [0u8; 128];
        let label_cstr = write_stack_cstr(name, &mut buffer);
        let label = vk::DebugUtilsLabelEXT::default()
            .label_name(label_cstr)
            .color(color);
        // SAFETY: `command_buffer` esta em gravacao e `label_cstr` permanece vivo durante a chamada.
        unsafe {
            loader.cmd_begin_debug_utils_label(command_buffer, &label);
        }
    }

    pub fn cmd_end_debug_label(&self, command_buffer: vk::CommandBuffer) {
        let Some(loader) = self.debug_utils_device.as_ref() else {
            return;
        };
        // SAFETY: `command_buffer` possui um label aberto correspondente.
        unsafe {
            loader.cmd_end_debug_utils_label(command_buffer);
        }
    }

    pub fn set_object_name<T: vk::Handle + Copy>(&self, object_handle: T, name: &str) {
        let Some(loader) = self.debug_utils_device.as_ref() else {
            return;
        };
        if name.is_empty() || object_handle.as_raw() == 0 {
            return;
        }
        let mut buffer = [0u8; 128];
        let name_cstr = write_stack_cstr(name, &mut buffer);
        let name_info = vk::DebugUtilsObjectNameInfoEXT::default()
            .object_handle(object_handle)
            .object_name(name_cstr);
        // SAFETY: `object_handle` e um handle Vulkan valido pertencente a `self.device`.
        let _ = unsafe { loader.set_debug_utils_object_name(&name_info) };
    }

    pub fn destroy_full(&mut self) {
        if self.destroyed {
            return;
        }
        self.destroyed = true;
        unsafe {
            let _ = self.queues.wait_device_idle(&self.device);
            for frame in self.frames.drain(..) {
                self.device.destroy_fence(frame.in_flight_fence, None);
                self.device
                    .destroy_semaphore(frame.render_finished_semaphore, None);
                self.device
                    .destroy_semaphore(frame.image_available_semaphore, None);
                self.device.destroy_command_pool(frame.command_pool, None);
            }
            self.device
                .destroy_semaphore(self.async_frame_timeline, None);
            self.pipeline_cache.destroy(&self.device);
            self.device.destroy_semaphore(self.coarse_timeline, None);
            self.device.destroy_semaphore(self.compute_timeline, None);
            self.device.destroy_semaphore(self.graphics_timeline, None);
            self.device
                .destroy_pipeline_layout(self.hiz_pipeline_layout, None);
            self.device
                .destroy_pipeline_layout(self.compute_pipeline_layout, None);
            self.device
                .destroy_pipeline_layout(self.graphics_pipeline_layout, None);
            self.device
                .destroy_descriptor_set_layout(self.hiz_push_set_layout, None);
            self.device
                .destroy_descriptor_set_layout(self.frame_push_set_layout, None);
            self.device
                .destroy_descriptor_set_layout(self.voxel_set_layout, None);
        }
        let _ = self.allocator.get_mut().take();
        unsafe {
            self.device.destroy_device(None);
            self.surface_loader.destroy_surface(self.surface, None);
            if let Some(loader) = self.debug_utils_loader.as_ref() {
                loader.destroy_debug_utils_messenger(self.debug_messenger, None);
            }
            self.instance.destroy_instance(None);
        }
        info!("Vulkan instance destroyed successfully");
    }
}

impl Drop for GpuContext {
    fn drop(&mut self) {
        if !self.destroyed {
            let _ = self.allocator.get_mut().take();
        }
    }
}

fn select_depth_format(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> vk::Format {
    let candidates = [vk::Format::D32_SFLOAT, vk::Format::D24_UNORM_S8_UINT];
    for candidate in candidates {
        let properties =
            unsafe { instance.get_physical_device_format_properties(physical_device, candidate) };
        if properties
            .optimal_tiling_features
            .contains(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT)
        {
            return candidate;
        }
    }
    vk::Format::D32_SFLOAT
}

fn create_voxel_layouts(
    device: &ash::Device,
) -> ash::prelude::VkResult<(
    vk::DescriptorSetLayout,
    vk::DescriptorSetLayout,
    vk::DescriptorSetLayout,
    vk::PipelineLayout,
    vk::PipelineLayout,
    vk::PipelineLayout,
)> {
    let shader_stages = vk::ShaderStageFlags::COMPUTE
        | vk::ShaderStageFlags::MESH_EXT
        | vk::ShaderStageFlags::FRAGMENT;
    let mut bindings = [vk::DescriptorSetLayoutBinding::default(); DESCRIPTOR_SET_BINDING_COUNT];
    for (binding_index, binding) in bindings.iter_mut().enumerate() {
        *binding = vk::DescriptorSetLayoutBinding::default()
            .binding(binding_index as u32)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(1)
            .stage_flags(shader_stages);
    }
    bindings[8].descriptor_type = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    bindings[9].descriptor_type = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    bindings[21] = vk::DescriptorSetLayoutBinding::default()
        .binding(21)
        .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
        .descriptor_count(1)
        .stage_flags(vk::ShaderStageFlags::FRAGMENT);
    bindings[25] = vk::DescriptorSetLayoutBinding::default()
        .binding(25)
        .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
        .descriptor_count(1)
        .stage_flags(shader_stages);

    let set_layout_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
    let voxel_set_layout = unsafe { device.create_descriptor_set_layout(&set_layout_info, None)? };

    let frame_push_compute_fragment =
        vk::ShaderStageFlags::COMPUTE | vk::ShaderStageFlags::FRAGMENT;
    let frame_push_all = vk::ShaderStageFlags::COMPUTE
        | vk::ShaderStageFlags::MESH_EXT
        | vk::ShaderStageFlags::FRAGMENT;
    let mut frame_push_bindings =
        [vk::DescriptorSetLayoutBinding::default(); FRAME_PUSH_DESCRIPTOR_BINDING_COUNT];
    for binding_index in 0..FRAME_PUSH_BINDING_HIZ_PYRAMID as usize {
        frame_push_bindings[binding_index] = vk::DescriptorSetLayoutBinding::default()
            .binding(binding_index as u32)
            .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
            .descriptor_count(1)
            .stage_flags(frame_push_compute_fragment);
    }
    for sampled_binding in [
        FRAME_PUSH_BINDING_DEPTH,
        FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK,
        FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS,
    ] {
        frame_push_bindings[sampled_binding as usize].descriptor_type =
            vk::DescriptorType::SAMPLED_IMAGE;
    }
    frame_push_bindings[FRAME_PUSH_BINDING_HIZ_PYRAMID as usize] =
        vk::DescriptorSetLayoutBinding::default()
            .binding(FRAME_PUSH_BINDING_HIZ_PYRAMID)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(frame_push_all);
    frame_push_bindings[FRAME_PUSH_BINDING_RT_GLOBALS as usize] =
        vk::DescriptorSetLayoutBinding::default()
            .binding(FRAME_PUSH_BINDING_RT_GLOBALS)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .descriptor_count(1)
            .stage_flags(frame_push_all);
    frame_push_bindings[FRAME_PUSH_BINDING_HIZ_GLOBALS as usize] =
        vk::DescriptorSetLayoutBinding::default()
            .binding(FRAME_PUSH_BINDING_HIZ_GLOBALS)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .descriptor_count(1)
            .stage_flags(frame_push_all);
    frame_push_bindings[FRAME_PUSH_BINDING_PREV_DEPTH as usize] =
        vk::DescriptorSetLayoutBinding::default()
            .binding(FRAME_PUSH_BINDING_PREV_DEPTH)
            .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
            .descriptor_count(1)
            .stage_flags(frame_push_compute_fragment);
    frame_push_bindings[FRAME_PUSH_BINDING_PREV_GUIDE_NORMAL_BLOCK as usize] =
        vk::DescriptorSetLayoutBinding::default()
            .binding(FRAME_PUSH_BINDING_PREV_GUIDE_NORMAL_BLOCK)
            .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
            .descriptor_count(1)
            .stage_flags(frame_push_compute_fragment);
    frame_push_bindings[FRAME_PUSH_BINDING_OIT_ACCUM as usize] =
        vk::DescriptorSetLayoutBinding::default()
            .binding(FRAME_PUSH_BINDING_OIT_ACCUM)
            .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT);
    frame_push_bindings[FRAME_PUSH_BINDING_OIT_REVEAL as usize] =
        vk::DescriptorSetLayoutBinding::default()
            .binding(FRAME_PUSH_BINDING_OIT_REVEAL)
            .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT);
    frame_push_bindings[FRAME_PUSH_BINDING_CLOUD_IMAGE as usize] =
        vk::DescriptorSetLayoutBinding::default()
            .binding(FRAME_PUSH_BINDING_CLOUD_IMAGE)
            .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT);
    frame_push_bindings[FRAME_PUSH_BINDING_CLOUD_OUTPUT as usize] =
        vk::DescriptorSetLayoutBinding::default()
            .binding(FRAME_PUSH_BINDING_CLOUD_OUTPUT)
            .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE);

    let frame_push_layout_info = vk::DescriptorSetLayoutCreateInfo::default()
        .flags(vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR)
        .bindings(&frame_push_bindings);
    let frame_push_set_layout =
        unsafe { device.create_descriptor_set_layout(&frame_push_layout_info, None)? };

    let hiz_push_bindings = [
        vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE),
        vk::DescriptorSetLayoutBinding::default()
            .binding(1)
            .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE),
        vk::DescriptorSetLayoutBinding::default()
            .binding(2)
            .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::COMPUTE),
    ];
    let hiz_push_layout_info = vk::DescriptorSetLayoutCreateInfo::default()
        .flags(vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR)
        .bindings(&hiz_push_bindings);
    let hiz_push_set_layout =
        unsafe { device.create_descriptor_set_layout(&hiz_push_layout_info, None)? };

    let set_layouts = [voxel_set_layout, frame_push_set_layout];
    let graphics_push_range = [vk::PushConstantRange::default()
        .stage_flags(vk::ShaderStageFlags::MESH_EXT | vk::ShaderStageFlags::FRAGMENT)
        .offset(0)
        .size(PUSH_CONSTANTS_SIZE)];
    let graphics_layout_info = vk::PipelineLayoutCreateInfo::default()
        .set_layouts(&set_layouts)
        .push_constant_ranges(&graphics_push_range);
    let graphics_pipeline_layout =
        unsafe { device.create_pipeline_layout(&graphics_layout_info, None)? };

    let compute_push_range = [vk::PushConstantRange::default()
        .stage_flags(vk::ShaderStageFlags::COMPUTE)
        .offset(0)
        .size(PUSH_CONSTANTS_SIZE)];
    let compute_layout_info = vk::PipelineLayoutCreateInfo::default()
        .set_layouts(&set_layouts)
        .push_constant_ranges(&compute_push_range);
    let compute_pipeline_layout =
        unsafe { device.create_pipeline_layout(&compute_layout_info, None)? };

    let hiz_set_layouts = [hiz_push_set_layout];
    let hiz_push_range = [vk::PushConstantRange::default()
        .stage_flags(vk::ShaderStageFlags::COMPUTE)
        .offset(0)
        .size(std::mem::size_of::<HiZPushConstants>() as u32)];
    let hiz_layout_info = vk::PipelineLayoutCreateInfo::default()
        .set_layouts(&hiz_set_layouts)
        .push_constant_ranges(&hiz_push_range);
    let hiz_pipeline_layout = unsafe { device.create_pipeline_layout(&hiz_layout_info, None)? };

    Ok((
        voxel_set_layout,
        frame_push_set_layout,
        hiz_push_set_layout,
        graphics_pipeline_layout,
        compute_pipeline_layout,
        hiz_pipeline_layout,
    ))
}

pub(crate) fn create_timeline_semaphore(
    device: &ash::Device,
    initial_value: u64,
) -> ash::prelude::VkResult<vk::Semaphore> {
    let mut type_info = vk::SemaphoreTypeCreateInfo::default()
        .semaphore_type(vk::SemaphoreType::TIMELINE)
        .initial_value(initial_value);
    let create_info = vk::SemaphoreCreateInfo::default().push_next(&mut type_info);
    unsafe { device.create_semaphore(&create_info, None) }
}

fn select_physical_device(
    instance: &ash::Instance,
    surface_loader: &ash::khr::surface::Instance,
    surface: vk::SurfaceKHR,
) -> Result<(vk::PhysicalDevice, u32, u32, bool), VulkanError> {
    let devices = unsafe { instance.enumerate_physical_devices()? };
    let mut best_candidate: Option<(u32, vk::PhysicalDevice, u32, u32, bool, String)> = None;

    for physical_device in devices {
        let properties = unsafe { instance.get_physical_device_properties(physical_device) };
        let device_name = unsafe { CStr::from_ptr(properties.device_name.as_ptr()) }
            .to_string_lossy()
            .into_owned();

        let extensions = unsafe {
            instance
                .enumerate_device_extension_properties(physical_device)
                .unwrap_or_default()
        };
        let has_extension = |required: &CStr| {
            extensions.iter().any(|ext| {
                let name = cstr_from_vulkan_name(&ext.extension_name);
                name == required
            })
        };

        let missing_extensions: Vec<&str> = REQUIRED_DEVICE_EXTENSIONS
            .iter()
            .filter(|&&required| !has_extension(required))
            .map(|ext| ext.to_str().unwrap_or("?"))
            .collect();
        if !missing_extensions.is_empty() {
            info!(
                "Dispositivo ignorado: {} — extensoes ausentes: {:?}",
                device_name, missing_extensions
            );
            continue;
        }

        if !has_required_features(instance, physical_device) {
            info!(
                "Dispositivo ignorado: {} — features obrigatorias ausentes",
                device_name
            );
            continue;
        }

        let queue_families =
            unsafe { instance.get_physical_device_queue_family_properties(physical_device) };
        let mut graphics_family: Option<u32> = None;
        let mut dedicated_compute: Option<u32> = None;
        for (index, family) in queue_families.iter().enumerate() {
            let family_index = index as u32;
            let present_supported = unsafe {
                surface_loader
                    .get_physical_device_surface_support(physical_device, family_index, surface)
                    .unwrap_or(false)
            };
            if family.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                && present_supported
                && graphics_family.is_none()
            {
                graphics_family = Some(family_index);
            }
            if family.queue_flags.contains(vk::QueueFlags::COMPUTE)
                && !family.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                && dedicated_compute.is_none()
            {
                dedicated_compute = Some(family_index);
            }
        }

        let Some(graphics_index) = graphics_family else {
            continue;
        };
        let compute_index = dedicated_compute.unwrap_or(graphics_index);
        let push_descriptor_supported = has_extension(ash::khr::push_descriptor::NAME);
        let score = if properties.device_type == vk::PhysicalDeviceType::DISCRETE_GPU {
            2
        } else {
            1
        };

        if best_candidate
            .as_ref()
            .is_none_or(|(best_score, _, _, _, _, _)| score > *best_score)
        {
            best_candidate = Some((
                score,
                physical_device,
                graphics_index,
                compute_index,
                push_descriptor_supported,
                device_name,
            ));
        }
    }

    let Some((_, device, graphics_family, compute_family, push_descriptor, name)) = best_candidate
    else {
        return Err(VulkanError::NoSuitablePhysicalDevice);
    };
    info!("Dispositivo selecionado: {}", name);
    Ok((device, graphics_family, compute_family, push_descriptor))
}

fn query_optional_features(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> (
    vk::PhysicalDeviceFeatures,
    vk::PhysicalDeviceVulkan12Features<'static>,
) {
    let mut v12 = vk::PhysicalDeviceVulkan12Features::default();
    let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut v12);
    unsafe { instance.get_physical_device_features2(physical_device, &mut features2) };
    (features2.features, v12)
}

fn query_memory_priority_feature(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> bool {
    let memory_priority = query_physical_device_features2(
        instance,
        physical_device,
        vk::PhysicalDeviceMemoryPriorityFeaturesEXT::default(),
    );
    memory_priority.memory_priority == vk::TRUE
}

fn query_pageable_device_local_memory_feature(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
) -> bool {
    let pageable_memory = query_physical_device_features2(
        instance,
        physical_device,
        vk::PhysicalDevicePageableDeviceLocalMemoryFeaturesEXT::default(),
    );
    pageable_memory.pageable_device_local_memory == vk::TRUE
}

fn write_stack_cstr<'a>(text: &str, buffer: &'a mut [u8; 128]) -> &'a CStr {
    let bytes = text.as_bytes();
    let max_len = buffer.len() - 1;
    let copy_len = bytes.len().min(max_len);
    for (index, &byte) in bytes[..copy_len].iter().enumerate() {
        buffer[index] = if byte == 0 { b'_' } else { byte };
    }
    buffer[copy_len] = 0;
    // SAFETY: `buffer[copy_len]` e zero e nenhum byte anterior e zero.
    unsafe { CStr::from_bytes_with_nul_unchecked(&buffer[..=copy_len]) }
}

fn cstr_from_vulkan_name(raw: &[core::ffi::c_char]) -> &CStr {
    // SAFETY: A especificacao Vulkan garante strings terminadas em NUL nos arrays de nomes retornados por propriedades/extensoes.
    unsafe { CStr::from_ptr(raw.as_ptr()) }
}

fn query_physical_device_features2<T: vk::ExtendsPhysicalDeviceFeatures2>(
    instance: &ash::Instance,
    physical_device: vk::PhysicalDevice,
    mut extension: T,
) -> T {
    let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut extension);
    // SAFETY: `physical_device` pertence a `instance` e `features2` encadeia `extension` valido nesta stack frame.
    unsafe {
        instance.get_physical_device_features2(physical_device, &mut features2);
    }
    extension
}

fn has_required_features(instance: &ash::Instance, physical_device: vk::PhysicalDevice) -> bool {
    let mut v11 = vk::PhysicalDeviceVulkan11Features::default();
    let mut v12 = vk::PhysicalDeviceVulkan12Features::default();
    let mut v13 = vk::PhysicalDeviceVulkan13Features::default();
    let mut mesh_shader = vk::PhysicalDeviceMeshShaderFeaturesEXT::default();
    let mut features2 = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut v11)
        .push_next(&mut v12)
        .push_next(&mut v13)
        .push_next(&mut mesh_shader);
    unsafe { instance.get_physical_device_features2(physical_device, &mut features2) };

    let base = features2.features;
    base.shader_int16 == vk::TRUE
        && base.shader_int64 == vk::TRUE
        && base.fragment_stores_and_atomics == vk::TRUE
        && v11.shader_draw_parameters == vk::TRUE
        && v11.storage_buffer16_bit_access == vk::TRUE
        && v11.uniform_and_storage_buffer16_bit_access == vk::TRUE
        && v12.timeline_semaphore == vk::TRUE
        && v12.scalar_block_layout == vk::TRUE
        && v13.dynamic_rendering == vk::TRUE
        && v13.synchronization2 == vk::TRUE
        && v13.shader_demote_to_helper_invocation == vk::TRUE
        && mesh_shader.mesh_shader == vk::TRUE
        && mesh_shader.task_shader == vk::TRUE
}

unsafe extern "system" fn vulkan_debug_callback(
    message_severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _message_type: vk::DebugUtilsMessageTypeFlagsEXT,
    p_callback_data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _p_user_data: *mut core::ffi::c_void,
) -> vk::Bool32 {
    if p_callback_data.is_null() {
        return vk::FALSE;
    }
    let message = unsafe { CStr::from_ptr((*p_callback_data).p_message) }.to_string_lossy();
    if message_severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
        error!("{}", message);
    } else if message_severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
        warn!("{}", message);
    } else {
        info!("{}", message);
    }
    vk::FALSE
}
