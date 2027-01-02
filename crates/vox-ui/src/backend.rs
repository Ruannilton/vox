use core::mem::size_of;
use std::ffi::CStr;

use ash::vk;
use vk_mem::Alloc;

use crate::types::{
    AtlasTarget, AtlasUploadRegion, DEFAULT_MAX_ELEMENTS, UiElement, UiError, UiPushConstants,
    UiGeometry, UiRenderInfo, UiSetup, VramAllocCallback, VramFreeCallback,
};

const ELEMENTS_PER_GROUP: u32 = 32;
const MESH_ENTRY: &CStr = c"build_ui_mesh";
const VERTEX_ENTRY: &CStr = c"ui_shape_vertex";
const VERTICES_PER_ELEMENT: u32 = 6;
const FRAGMENT_ENTRY: &CStr = c"frag_main";
const DEFAULT_MEMORY_PRIORITY: f32 = 0.5;
pub const UI_ATLAS_SIZE: u32 = 1024;
pub const TEXT_ATLAS_SIZE: u32 = 1024;
const ATLAS_STAGING_CAPACITY_BYTES: usize = 8 * 1024 * 1024;

enum UiGeometryDraw {
    MeshShader(ash::ext::mesh_shader::Device),
    VertexShader(ash::Device),
}

pub struct UiBackend {
    device: ash::Device,
    geometry: UiGeometryDraw,
    queue: vk::Queue,
    upload_pool: vk::CommandPool,
    set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set: vk::DescriptorSet,
    sampler: vk::Sampler,
    icon_sampler: vk::Sampler,
    atlas_image: vk::Image,
    atlas_allocation: Option<vk_mem::Allocation>,
    atlas_view: vk::ImageView,
    icon_fallback_image: vk::Image,
    icon_fallback_allocation: Option<vk_mem::Allocation>,
    icon_array_view: vk::ImageView,
    owns_icon_array: bool,
    ui_atlas_image: vk::Image,
    ui_atlas_allocation: Option<vk_mem::Allocation>,
    ui_atlas_view: vk::ImageView,
    text_atlas_image: vk::Image,
    text_atlas_allocation: Option<vk_mem::Allocation>,
    text_atlas_view: vk::ImageView,
    staging_buffer: vk::Buffer,
    staging_allocation: Option<vk_mem::Allocation>,
    staging_mapped_ptr: *mut u8,
    staging_slot_size: usize,
    pending_uploads: Vec<AtlasUploadRegion>,
    elements_buffer: vk::Buffer,
    elements_allocation: Option<vk_mem::Allocation>,
    mapped_ptr: *mut u8,
    slot_range: vk::DeviceSize,
    slot_stride: vk::DeviceSize,
    max_elements: usize,
    on_vram_alloc: Option<VramAllocCallback>,
    on_vram_free: Option<VramFreeCallback>,
}

impl UiGeometryDraw {
    fn shader_stage(&self) -> vk::ShaderStageFlags {
        match self {
            Self::MeshShader(_) => vk::ShaderStageFlags::MESH_EXT,
            Self::VertexShader(_) => vk::ShaderStageFlags::VERTEX,
        }
    }

    fn record_draw(&self, command_buffer: vk::CommandBuffer, element_count: u32) {
        match self {
            // SAFETY: o chamador grava dentro de um passe com o pipeline da interface ligado.
            Self::MeshShader(loader) => unsafe {
                let group_count = element_count.div_ceil(ELEMENTS_PER_GROUP);
                loader.cmd_draw_mesh_tasks(command_buffer, group_count, 1, 1);
            },
            // SAFETY: o chamador grava dentro de um passe com o pipeline da interface ligado.
            Self::VertexShader(device) => unsafe {
                let vertex_count = element_count * VERTICES_PER_ELEMENT;
                device.cmd_draw(command_buffer, vertex_count, 1, 0, 0);
            },
        }
    }
}

impl UiBackend {
    pub fn create(setup: UiSetup, allocator: &vk_mem::Allocator) -> Result<Self, UiError> {
        if setup.spirv.is_empty() || !setup.spirv.len().is_multiple_of(4) {
            return Err(UiError::InvalidSpirv);
        }
        let max_elements = if setup.max_elements == 0 {
            DEFAULT_MAX_ELEMENTS
        } else {
            setup.max_elements
        };

        let properties = unsafe {
            setup
                .instance
                .get_physical_device_properties(setup.physical_device)
        };
        let offset_alignment = properties.limits.min_storage_buffer_offset_alignment.max(1);
        let slot_range =
            (max_elements as vk::DeviceSize) * (size_of::<UiElement>() as vk::DeviceSize);
        let slot_stride = slot_range.div_ceil(offset_alignment) * offset_alignment;
        let total_buffer_size = slot_stride * (setup.frames_in_flight.max(1) as vk::DeviceSize);

        let buffer_info = vk::BufferCreateInfo::default()
            .size(total_buffer_size)
            .usage(vk::BufferUsageFlags::STORAGE_BUFFER)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let alloc_create_info = vk_mem::AllocationCreateInfo {
            usage: vk_mem::MemoryUsage::Auto,
            flags: vk_mem::AllocationCreateFlags::HOST_ACCESS_SEQUENTIAL_WRITE
                | vk_mem::AllocationCreateFlags::MAPPED,
            required_flags: vk::MemoryPropertyFlags::HOST_COHERENT,
            priority: DEFAULT_MEMORY_PRIORITY,
            ..Default::default()
        };
        let (elements_buffer, elements_allocation) =
            unsafe { allocator.create_buffer(&buffer_info, &alloc_create_info)? };
        let alloc_info = allocator.get_allocation_info(&elements_allocation);
        if let Some(callback) = setup.on_vram_alloc {
            callback(
                allocation_tracking_key(&elements_allocation),
                alloc_info.size as usize,
            );
        }
        let mapped_ptr = alloc_info.mapped_data as *mut u8;

        let upload_pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(setup.queue_family)
            .flags(vk::CommandPoolCreateFlags::TRANSIENT);
        let upload_pool = unsafe { setup.device.create_command_pool(&upload_pool_info, None)? };

        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        let sampler = unsafe { setup.device.create_sampler(&sampler_info, None)? };

        let icon_sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::NEAREST)
            .min_filter(vk::Filter::NEAREST)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        let icon_sampler = unsafe { setup.device.create_sampler(&icon_sampler_info, None)? };

        let (icon_fallback_image, icon_fallback_allocation, icon_array_view, owns_icon_array) =
            if setup.icon_array_view == vk::ImageView::null() {
                let (image, allocation, view) = create_fallback_icon_array(
                    &setup.device,
                    setup.queue,
                    upload_pool,
                    allocator,
                    setup.on_vram_alloc,
                    setup.on_vram_free,
                )?;
                (image, Some(allocation), view, true)
            } else {
                (vk::Image::null(), None, setup.icon_array_view, false)
            };

        let (atlas_image, atlas_allocation, atlas_view) = create_and_upload_atlas_r8(
            &setup.device,
            setup.queue,
            upload_pool,
            allocator,
            1,
            1,
            &[255u8],
            setup.on_vram_alloc,
            setup.on_vram_free,
        )?;

        let (ui_atlas_image, ui_atlas_allocation, ui_atlas_view) = create_and_upload_empty_atlas(
            &setup.device,
            setup.queue,
            upload_pool,
            allocator,
            vk::Format::R8G8B8A8_UNORM,
            UI_ATLAS_SIZE,
            UI_ATLAS_SIZE,
            4,
            255,
            setup.on_vram_alloc,
            setup.on_vram_free,
        )?;

        let (text_atlas_image, text_atlas_allocation, text_atlas_view) =
            create_and_upload_empty_atlas(
                &setup.device,
                setup.queue,
                upload_pool,
                allocator,
                vk::Format::R8_UNORM,
                TEXT_ATLAS_SIZE,
                TEXT_ATLAS_SIZE,
                1,
                0,
                setup.on_vram_alloc,
                setup.on_vram_free,
            )?;

        let frames_in_flight = setup.frames_in_flight.max(1) as usize;
        let staging_slot_size = ATLAS_STAGING_CAPACITY_BYTES / frames_in_flight.max(1);
        let staging_total_size = (staging_slot_size * frames_in_flight) as vk::DeviceSize;
        let staging_info = vk::BufferCreateInfo::default()
            .size(staging_total_size)
            .usage(vk::BufferUsageFlags::TRANSFER_SRC)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let staging_alloc_info = vk_mem::AllocationCreateInfo {
            usage: vk_mem::MemoryUsage::Auto,
            flags: vk_mem::AllocationCreateFlags::HOST_ACCESS_SEQUENTIAL_WRITE
                | vk_mem::AllocationCreateFlags::MAPPED,
            required_flags: vk::MemoryPropertyFlags::HOST_COHERENT,
            priority: DEFAULT_MEMORY_PRIORITY,
            ..Default::default()
        };
        let (staging_buffer, staging_allocation) =
            unsafe { allocator.create_buffer(&staging_info, &staging_alloc_info)? };
        let staging_alloc_out = allocator.get_allocation_info(&staging_allocation);
        if let Some(callback) = setup.on_vram_alloc {
            callback(
                allocation_tracking_key(&staging_allocation),
                staging_alloc_out.size as usize,
            );
        }
        let staging_mapped_ptr = staging_alloc_out.mapped_data as *mut u8;

        let (geometry, geometry_spirv, geometry_entry) = match setup.geometry {
            UiGeometry::MeshShader { loader, spirv } => {
                (UiGeometryDraw::MeshShader(loader), spirv, MESH_ENTRY)
            }
            UiGeometry::VertexShader { spirv } => (
                UiGeometryDraw::VertexShader(setup.device.clone()),
                spirv,
                VERTEX_ENTRY,
            ),
        };
        let geometry_stage = geometry.shader_stage();
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER_DYNAMIC)
                .descriptor_count(1)
                .stage_flags(geometry_stage | vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(3)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(4)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        let set_layout_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        let set_layout = unsafe {
            setup
                .device
                .create_descriptor_set_layout(&set_layout_info, None)?
        };

        let pool_sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_BUFFER_DYNAMIC,
                descriptor_count: 1,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                descriptor_count: 4,
            },
        ];
        let descriptor_pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(1)
            .pool_sizes(&pool_sizes);
        let descriptor_pool = unsafe {
            setup
                .device
                .create_descriptor_pool(&descriptor_pool_info, None)?
        };
        let set_layouts = [set_layout];
        let alloc_set_info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(descriptor_pool)
            .set_layouts(&set_layouts);
        let descriptor_set = unsafe { setup.device.allocate_descriptor_sets(&alloc_set_info)? }[0];

        write_descriptor_set(
            &setup.device,
            descriptor_set,
            elements_buffer,
            slot_range,
            sampler,
            atlas_view,
            icon_sampler,
            icon_array_view,
            ui_atlas_view,
            text_atlas_view,
        );

        let push_constant_ranges = [vk::PushConstantRange {
            stage_flags: geometry_stage | vk::ShaderStageFlags::FRAGMENT,
            offset: 0,
            size: size_of::<UiPushConstants>() as u32,
        }];
        let pipeline_layout_info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&set_layouts)
            .push_constant_ranges(&push_constant_ranges);
        let pipeline_layout = unsafe {
            setup
                .device
                .create_pipeline_layout(&pipeline_layout_info, None)?
        };

        let geometry_module = create_shader_module(&setup.device, &geometry_spirv)?;
        let fragment_module = create_shader_module(&setup.device, &setup.spirv)?;
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(geometry_stage)
                .module(geometry_module)
                .name(geometry_entry),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(fragment_module)
                .name(FRAGMENT_ENTRY),
        ];

        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let rasterization_state = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::CLOCKWISE)
            .line_width(1.0);
        let multisample_state = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let color_blend_attachments = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let color_blend_state =
            vk::PipelineColorBlendStateCreateInfo::default().attachments(&color_blend_attachments);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic_state =
            vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let vertex_input_state = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly_state = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let color_formats = [setup.color_format];
        let mut rendering_info =
            vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);

        let pipeline_info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input_state)
            .input_assembly_state(&input_assembly_state)
            .viewport_state(&viewport_state)
            .rasterization_state(&rasterization_state)
            .multisample_state(&multisample_state)
            .color_blend_state(&color_blend_state)
            .dynamic_state(&dynamic_state)
            .layout(pipeline_layout)
            .push_next(&mut rendering_info);

        let pipeline = unsafe {
            setup
                .device
                .create_graphics_pipelines(vk::PipelineCache::null(), &[pipeline_info], None)
                .map_err(|(_, err)| err)?[0]
        };
        unsafe {
            setup.device.destroy_shader_module(geometry_module, None);
            setup.device.destroy_shader_module(fragment_module, None);
        }

        Ok(Self {
            device: setup.device,
            geometry,
            queue: setup.queue,
            upload_pool,
            set_layout,
            pipeline_layout,
            pipeline,
            descriptor_pool,
            descriptor_set,
            sampler,
            icon_sampler,
            atlas_image,
            atlas_allocation: Some(atlas_allocation),
            atlas_view,
            icon_fallback_image,
            icon_fallback_allocation,
            icon_array_view,
            owns_icon_array,
            ui_atlas_image,
            ui_atlas_allocation: Some(ui_atlas_allocation),
            ui_atlas_view,
            text_atlas_image,
            text_atlas_allocation: Some(text_atlas_allocation),
            text_atlas_view,
            staging_buffer,
            staging_allocation: Some(staging_allocation),
            staging_mapped_ptr,
            staging_slot_size,
            pending_uploads: Vec::new(),
            elements_buffer,
            elements_allocation: Some(elements_allocation),
            mapped_ptr,
            slot_range,
            slot_stride,
            max_elements: max_elements as usize,
            on_vram_alloc: setup.on_vram_alloc,
            on_vram_free: setup.on_vram_free,
        })
    }

    pub fn upload_atlas(
        &mut self,
        allocator: &vk_mem::Allocator,
        width: u32,
        height: u32,
        pixels_r8: &[u8],
    ) -> Result<(), UiError> {
        unsafe {
            let _ = self.device.device_wait_idle();
        }
        let (new_image, new_allocation, new_view) = create_and_upload_atlas_r8(
            &self.device,
            self.queue,
            self.upload_pool,
            allocator,
            width,
            height,
            pixels_r8,
            self.on_vram_alloc,
            self.on_vram_free,
        )?;

        self.destroy_atlas(allocator);
        self.atlas_image = new_image;
        self.atlas_allocation = Some(new_allocation);
        self.atlas_view = new_view;

        write_descriptor_set(
            &self.device,
            self.descriptor_set,
            self.elements_buffer,
            self.slot_range,
            self.sampler,
            self.atlas_view,
            self.icon_sampler,
            self.icon_array_view,
            self.ui_atlas_view,
            self.text_atlas_view,
        );
        Ok(())
    }

    pub fn enqueue_atlas_upload(&mut self, region: AtlasUploadRegion) {
        if region.width == 0 || region.height == 0 || region.pixels.is_empty() {
            return;
        }
        self.pending_uploads.push(region);
    }

    pub fn record_uploads(&mut self, command_buffer: vk::CommandBuffer, frame_index: usize) {
        if self.pending_uploads.is_empty() {
            return;
        }

        let slot_base = frame_index.saturating_mul(self.staging_slot_size);
        let mut slot_offset = 0usize;
        let mut ui_copies = Vec::new();
        let mut text_copies = Vec::new();
        let mut remaining = Vec::new();

        for region in self.pending_uploads.drain(..) {
            let aligned_offset = (slot_offset + 3) & !3;
            let byte_len = region.pixels.len();
            if aligned_offset + byte_len > self.staging_slot_size {
                remaining.push(region);
                continue;
            }
            unsafe {
                core::ptr::copy_nonoverlapping(
                    region.pixels.as_ptr(),
                    self.staging_mapped_ptr.add(slot_base + aligned_offset),
                    byte_len,
                );
            }
            let copy = vk::BufferImageCopy::default()
                .buffer_offset((slot_base + aligned_offset) as vk::DeviceSize)
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_offset(vk::Offset3D {
                    x: region.x as i32,
                    y: region.y as i32,
                    z: 0,
                })
                .image_extent(vk::Extent3D {
                    width: region.width,
                    height: region.height,
                    depth: 1,
                });
            match region.target {
                AtlasTarget::UiRgba8 => ui_copies.push(copy),
                AtlasTarget::TextR8 => text_copies.push(copy),
            }
            slot_offset = aligned_offset + byte_len;
        }
        self.pending_uploads = remaining;

        if ui_copies.is_empty() && text_copies.is_empty() {
            return;
        }

        let subresource_range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);

        let mut to_transfer = Vec::with_capacity(2);
        if !ui_copies.is_empty() {
            to_transfer.push(
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(self.ui_atlas_image)
                    .subresource_range(subresource_range),
            );
        }
        if !text_copies.is_empty() {
            to_transfer.push(
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(self.text_atlas_image)
                    .subresource_range(subresource_range),
            );
        }

        let mut to_shader = Vec::with_capacity(2);
        if !ui_copies.is_empty() {
            to_shader.push(
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(self.ui_atlas_image)
                    .subresource_range(subresource_range),
            );
        }
        if !text_copies.is_empty() {
            to_shader.push(
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(self.text_atlas_image)
                    .subresource_range(subresource_range),
            );
        }

        unsafe {
            self.device.cmd_pipeline_barrier2(
                command_buffer,
                &vk::DependencyInfo::default().image_memory_barriers(&to_transfer),
            );
            if !ui_copies.is_empty() {
                self.device.cmd_copy_buffer_to_image(
                    command_buffer,
                    self.staging_buffer,
                    self.ui_atlas_image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &ui_copies,
                );
            }
            if !text_copies.is_empty() {
                self.device.cmd_copy_buffer_to_image(
                    command_buffer,
                    self.staging_buffer,
                    self.text_atlas_image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &text_copies,
                );
            }
            self.device.cmd_pipeline_barrier2(
                command_buffer,
                &vk::DependencyInfo::default().image_memory_barriers(&to_shader),
            );
        }
    }

    pub fn record_draw(
        &self,
        command_buffer: vk::CommandBuffer,
        render_info: UiRenderInfo,
        elements: &[UiElement],
    ) {
        if elements.is_empty() || render_info.extent.width == 0 || render_info.extent.height == 0 {
            return;
        }
        let count = elements.len().min(self.max_elements);
        let byte_count = count * size_of::<UiElement>();
        let dynamic_offset = (render_info.frame_index as vk::DeviceSize) * self.slot_stride;

        unsafe {
            let dst = self.mapped_ptr.add(dynamic_offset as usize);
            core::ptr::copy_nonoverlapping(elements.as_ptr() as *const u8, dst, byte_count);

            self.device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline,
            );
            self.device.cmd_bind_descriptor_sets(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.descriptor_set],
                &[dynamic_offset as u32],
            );

            let push_constants = UiPushConstants {
                screen_size: [
                    render_info.extent.width as f32,
                    render_info.extent.height as f32,
                ],
                element_count: count as u32,
                target_srgb: u32::from(render_info.target_srgb),
            };
            self.device.cmd_push_constants(
                command_buffer,
                self.pipeline_layout,
                self.geometry.shader_stage() | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&push_constants),
            );

            self.geometry.record_draw(command_buffer, count as u32);
        }
    }

    pub fn destroy(&mut self, allocator: &vk_mem::Allocator) {
        unsafe {
            self.device.destroy_pipeline(self.pipeline, None);
            self.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            self.device
                .destroy_descriptor_pool(self.descriptor_pool, None);
            self.device
                .destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_sampler(self.icon_sampler, None);
            self.device.destroy_sampler(self.sampler, None);
            self.device.destroy_command_pool(self.upload_pool, None);
        }
        if self.owns_icon_array {
            unsafe {
                if self.icon_array_view != vk::ImageView::null() {
                    self.device.destroy_image_view(self.icon_array_view, None);
                    self.icon_array_view = vk::ImageView::null();
                }
            }
            if let Some(mut allocation) = self.icon_fallback_allocation.take() {
                if let Some(callback) = self.on_vram_free {
                    callback(allocation_tracking_key(&allocation));
                }
                unsafe {
                    allocator.destroy_image(self.icon_fallback_image, &mut allocation);
                }
            }
            self.icon_fallback_image = vk::Image::null();
        }
        self.destroy_atlas(allocator);
        unsafe {
            if self.ui_atlas_view != vk::ImageView::null() {
                self.device.destroy_image_view(self.ui_atlas_view, None);
                self.ui_atlas_view = vk::ImageView::null();
            }
            if self.text_atlas_view != vk::ImageView::null() {
                self.device.destroy_image_view(self.text_atlas_view, None);
                self.text_atlas_view = vk::ImageView::null();
            }
        }
        if let Some(mut allocation) = self.ui_atlas_allocation.take() {
            if let Some(callback) = self.on_vram_free {
                callback(allocation_tracking_key(&allocation));
            }
            unsafe {
                allocator.destroy_image(self.ui_atlas_image, &mut allocation);
            }
        }
        self.ui_atlas_image = vk::Image::null();
        if let Some(mut allocation) = self.text_atlas_allocation.take() {
            if let Some(callback) = self.on_vram_free {
                callback(allocation_tracking_key(&allocation));
            }
            unsafe {
                allocator.destroy_image(self.text_atlas_image, &mut allocation);
            }
        }
        self.text_atlas_image = vk::Image::null();
        if let Some(mut allocation) = self.staging_allocation.take() {
            if let Some(callback) = self.on_vram_free {
                callback(allocation_tracking_key(&allocation));
            }
            unsafe {
                allocator.destroy_buffer(self.staging_buffer, &mut allocation);
            }
        }
        self.staging_buffer = vk::Buffer::null();
        if let Some(mut allocation) = self.elements_allocation.take() {
            if let Some(callback) = self.on_vram_free {
                callback(allocation_tracking_key(&allocation));
            }
            unsafe {
                allocator.destroy_buffer(self.elements_buffer, &mut allocation);
            }
        }
        self.elements_buffer = vk::Buffer::null();
    }

    fn destroy_atlas(&mut self, allocator: &vk_mem::Allocator) {
        unsafe {
            if self.atlas_view != vk::ImageView::null() {
                self.device.destroy_image_view(self.atlas_view, None);
                self.atlas_view = vk::ImageView::null();
            }
        }
        if let Some(mut allocation) = self.atlas_allocation.take() {
            if let Some(callback) = self.on_vram_free {
                callback(allocation_tracking_key(&allocation));
            }
            unsafe {
                allocator.destroy_image(self.atlas_image, &mut allocation);
            }
        }
        self.atlas_image = vk::Image::null();
    }
}

#[allow(clippy::too_many_arguments)]
fn create_and_upload_atlas_r8(
    device: &ash::Device,
    queue: vk::Queue,
    upload_pool: vk::CommandPool,
    allocator: &vk_mem::Allocator,
    width: u32,
    height: u32,
    pixels_r8: &[u8],
    on_vram_alloc: Option<VramAllocCallback>,
    on_vram_free: Option<VramFreeCallback>,
) -> Result<(vk::Image, vk_mem::Allocation, vk::ImageView), UiError> {
    let image_info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk::Format::R8_UNORM)
        .extent(vk::Extent3D {
            width: width.max(1),
            height: height.max(1),
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    let image_alloc_info = vk_mem::AllocationCreateInfo {
        usage: vk_mem::MemoryUsage::Auto,
        priority: DEFAULT_MEMORY_PRIORITY,
        ..Default::default()
    };
    let (image, image_allocation) =
        unsafe { allocator.create_image(&image_info, &image_alloc_info)? };
    let alloc_info = allocator.get_allocation_info(&image_allocation);
    if let Some(callback) = on_vram_alloc {
        callback(
            allocation_tracking_key(&image_allocation),
            alloc_info.size as usize,
        );
    }

    let staging_size = pixels_r8.len().max(1) as vk::DeviceSize;
    let staging_info = vk::BufferCreateInfo::default()
        .size(staging_size)
        .usage(vk::BufferUsageFlags::TRANSFER_SRC)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let staging_alloc_info = vk_mem::AllocationCreateInfo {
        usage: vk_mem::MemoryUsage::Auto,
        flags: vk_mem::AllocationCreateFlags::HOST_ACCESS_SEQUENTIAL_WRITE
            | vk_mem::AllocationCreateFlags::MAPPED,
        required_flags: vk::MemoryPropertyFlags::HOST_COHERENT,
        priority: DEFAULT_MEMORY_PRIORITY,
        ..Default::default()
    };
    let (staging_buffer, mut staging_allocation) =
        unsafe { allocator.create_buffer(&staging_info, &staging_alloc_info)? };
    let staging_info_out = allocator.get_allocation_info(&staging_allocation);
    if let Some(callback) = on_vram_alloc {
        callback(
            allocation_tracking_key(&staging_allocation),
            staging_info_out.size as usize,
        );
    }

    unsafe {
        core::ptr::copy_nonoverlapping(
            pixels_r8.as_ptr(),
            staging_info_out.mapped_data as *mut u8,
            pixels_r8.len(),
        );
    }

    let alloc_cmd_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(upload_pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(1);
    let cmd = unsafe { device.allocate_command_buffers(&alloc_cmd_info)? }[0];

    let subresource_range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1);

    unsafe {
        device.begin_command_buffer(
            cmd,
            &vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )?;

        let to_transfer = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
            .src_access_mask(vk::AccessFlags2::NONE)
            .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .image(image)
            .subresource_range(subresource_range)];
        device.cmd_pipeline_barrier2(
            cmd,
            &vk::DependencyInfo::default().image_memory_barriers(&to_transfer),
        );

        let copy_region = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D {
                width: width.max(1),
                height: height.max(1),
                depth: 1,
            })];
        device.cmd_copy_buffer_to_image(
            cmd,
            staging_buffer,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &copy_region,
        );

        let to_shader_read = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .image(image)
            .subresource_range(subresource_range)];
        device.cmd_pipeline_barrier2(
            cmd,
            &vk::DependencyInfo::default().image_memory_barriers(&to_shader_read),
        );

        device.end_command_buffer(cmd)?;

        let cmd_infos = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
        let submit_infos = [vk::SubmitInfo2::default().command_buffer_infos(&cmd_infos)];
        device.queue_submit2(queue, &submit_infos, vk::Fence::null())?;
        device.queue_wait_idle(queue)?;
        device.free_command_buffers(upload_pool, &[cmd]);
    }

    if let Some(callback) = on_vram_free {
        callback(allocation_tracking_key(&staging_allocation));
    }
    unsafe {
        allocator.destroy_buffer(staging_buffer, &mut staging_allocation);
    }

    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(vk::Format::R8_UNORM)
        .subresource_range(subresource_range);
    let view = unsafe { device.create_image_view(&view_info, None)? };

    Ok((image, image_allocation, view))
}

fn create_fallback_icon_array(
    device: &ash::Device,
    queue: vk::Queue,
    upload_pool: vk::CommandPool,
    allocator: &vk_mem::Allocator,
    on_vram_alloc: Option<VramAllocCallback>,
    on_vram_free: Option<VramFreeCallback>,
) -> Result<(vk::Image, vk_mem::Allocation, vk::ImageView), UiError> {
    let image_info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk::Format::R8G8B8A8_UNORM)
        .extent(vk::Extent3D {
            width: 1,
            height: 1,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    let image_alloc_info = vk_mem::AllocationCreateInfo {
        usage: vk_mem::MemoryUsage::Auto,
        priority: DEFAULT_MEMORY_PRIORITY,
        ..Default::default()
    };
    let (image, image_allocation) =
        unsafe { allocator.create_image(&image_info, &image_alloc_info)? };
    let alloc_info = allocator.get_allocation_info(&image_allocation);
    if let Some(callback) = on_vram_alloc {
        callback(
            allocation_tracking_key(&image_allocation),
            alloc_info.size as usize,
        );
    }

    let white_pixel = [255u8, 255, 255, 255];
    let staging_info = vk::BufferCreateInfo::default()
        .size(4)
        .usage(vk::BufferUsageFlags::TRANSFER_SRC)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let staging_alloc_info = vk_mem::AllocationCreateInfo {
        usage: vk_mem::MemoryUsage::Auto,
        flags: vk_mem::AllocationCreateFlags::HOST_ACCESS_SEQUENTIAL_WRITE
            | vk_mem::AllocationCreateFlags::MAPPED,
        required_flags: vk::MemoryPropertyFlags::HOST_COHERENT,
        priority: DEFAULT_MEMORY_PRIORITY,
        ..Default::default()
    };
    let (staging_buffer, mut staging_allocation) =
        unsafe { allocator.create_buffer(&staging_info, &staging_alloc_info)? };
    let staging_info_out = allocator.get_allocation_info(&staging_allocation);
    if let Some(callback) = on_vram_alloc {
        callback(
            allocation_tracking_key(&staging_allocation),
            staging_info_out.size as usize,
        );
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            white_pixel.as_ptr(),
            staging_info_out.mapped_data as *mut u8,
            4,
        );
    }

    let cmd_alloc_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(upload_pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(1);
    let command_buffer = unsafe { device.allocate_command_buffers(&cmd_alloc_info)? }[0];
    let begin_info = vk::CommandBufferBeginInfo::default()
        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    let subresource_range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .base_mip_level(0)
        .level_count(1)
        .base_array_layer(0)
        .layer_count(1);
    let to_transfer = [vk::ImageMemoryBarrier2::default()
        .image(image)
        .subresource_range(subresource_range)
        .old_layout(vk::ImageLayout::UNDEFINED)
        .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
        .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
        .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)];
    let dep_transfer = vk::DependencyInfo::default().image_memory_barriers(&to_transfer);
    let copy_region = [vk::BufferImageCopy::default()
        .image_subresource(vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        })
        .image_extent(vk::Extent3D {
            width: 1,
            height: 1,
            depth: 1,
        })];
    let to_shader = [vk::ImageMemoryBarrier2::default()
        .image(image)
        .subresource_range(subresource_range)
        .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
        .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)];
    let dep_shader = vk::DependencyInfo::default().image_memory_barriers(&to_shader);
    unsafe {
        device.begin_command_buffer(command_buffer, &begin_info)?;
        device.cmd_pipeline_barrier2(command_buffer, &dep_transfer);
        device.cmd_copy_buffer_to_image(
            command_buffer,
            staging_buffer,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &copy_region,
        );
        device.cmd_pipeline_barrier2(command_buffer, &dep_shader);
        device.end_command_buffer(command_buffer)?;
        let command_buffers = [command_buffer];
        let submits = [vk::SubmitInfo::default().command_buffers(&command_buffers)];
        device.queue_submit(queue, &submits, vk::Fence::null())?;
        device.queue_wait_idle(queue)?;
        device.free_command_buffers(upload_pool, &command_buffers);
    }
    if let Some(callback) = on_vram_free {
        callback(allocation_tracking_key(&staging_allocation));
    }
    unsafe {
        allocator.destroy_buffer(staging_buffer, &mut staging_allocation);
    }

    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D_ARRAY)
        .format(vk::Format::R8G8B8A8_UNORM)
        .subresource_range(subresource_range);
    let view = unsafe { device.create_image_view(&view_info, None)? };
    Ok((image, image_allocation, view))
}

#[allow(clippy::too_many_arguments)]
fn create_and_upload_empty_atlas(
    device: &ash::Device,
    queue: vk::Queue,
    upload_pool: vk::CommandPool,
    allocator: &vk_mem::Allocator,
    format: vk::Format,
    width: u32,
    height: u32,
    bytes_per_pixel: usize,
    fill_value: u8,
    on_vram_alloc: Option<VramAllocCallback>,
    on_vram_free: Option<VramFreeCallback>,
) -> Result<(vk::Image, vk_mem::Allocation, vk::ImageView), UiError> {
    let image_info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(format)
        .extent(vk::Extent3D {
            width: width.max(1),
            height: height.max(1),
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    let image_alloc_info = vk_mem::AllocationCreateInfo {
        usage: vk_mem::MemoryUsage::Auto,
        priority: DEFAULT_MEMORY_PRIORITY,
        ..Default::default()
    };
    let (image, image_allocation) =
        unsafe { allocator.create_image(&image_info, &image_alloc_info)? };
    let alloc_info = allocator.get_allocation_info(&image_allocation);
    if let Some(callback) = on_vram_alloc {
        callback(
            allocation_tracking_key(&image_allocation),
            alloc_info.size as usize,
        );
    }

    let pixel_bytes = (width as usize) * (height as usize) * bytes_per_pixel;
    let staging_info = vk::BufferCreateInfo::default()
        .size(pixel_bytes.max(1) as vk::DeviceSize)
        .usage(vk::BufferUsageFlags::TRANSFER_SRC)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let staging_alloc_info = vk_mem::AllocationCreateInfo {
        usage: vk_mem::MemoryUsage::Auto,
        flags: vk_mem::AllocationCreateFlags::HOST_ACCESS_SEQUENTIAL_WRITE
            | vk_mem::AllocationCreateFlags::MAPPED,
        required_flags: vk::MemoryPropertyFlags::HOST_COHERENT,
        priority: DEFAULT_MEMORY_PRIORITY,
        ..Default::default()
    };
    let (staging_buffer, mut staging_allocation) =
        unsafe { allocator.create_buffer(&staging_info, &staging_alloc_info)? };
    let staging_info_out = allocator.get_allocation_info(&staging_allocation);
    if let Some(callback) = on_vram_alloc {
        callback(
            allocation_tracking_key(&staging_allocation),
            staging_info_out.size as usize,
        );
    }
    unsafe {
        core::ptr::write_bytes(
            staging_info_out.mapped_data as *mut u8,
            fill_value,
            pixel_bytes,
        );
    }

    let alloc_cmd_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(upload_pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(1);
    let cmd = unsafe { device.allocate_command_buffers(&alloc_cmd_info)? }[0];
    let subresource_range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1);
    unsafe {
        device.begin_command_buffer(
            cmd,
            &vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )?;
        let to_transfer = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
            .src_access_mask(vk::AccessFlags2::NONE)
            .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .image(image)
            .subresource_range(subresource_range)];
        device.cmd_pipeline_barrier2(
            cmd,
            &vk::DependencyInfo::default().image_memory_barriers(&to_transfer),
        );
        let copy_region = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D {
                width: width.max(1),
                height: height.max(1),
                depth: 1,
            })];
        device.cmd_copy_buffer_to_image(
            cmd,
            staging_buffer,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &copy_region,
        );
        let to_shader_read = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .image(image)
            .subresource_range(subresource_range)];
        device.cmd_pipeline_barrier2(
            cmd,
            &vk::DependencyInfo::default().image_memory_barriers(&to_shader_read),
        );
        device.end_command_buffer(cmd)?;
        let cmd_infos = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
        let submit_infos = [vk::SubmitInfo2::default().command_buffer_infos(&cmd_infos)];
        device.queue_submit2(queue, &submit_infos, vk::Fence::null())?;
        device.queue_wait_idle(queue)?;
        device.free_command_buffers(upload_pool, &[cmd]);
    }
    if let Some(callback) = on_vram_free {
        callback(allocation_tracking_key(&staging_allocation));
    }
    unsafe {
        allocator.destroy_buffer(staging_buffer, &mut staging_allocation);
    }

    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(format)
        .subresource_range(subresource_range);
    let view = unsafe { device.create_image_view(&view_info, None)? };
    Ok((image, image_allocation, view))
}

#[allow(clippy::too_many_arguments)]
fn write_descriptor_set(
    device: &ash::Device,
    descriptor_set: vk::DescriptorSet,
    elements_buffer: vk::Buffer,
    slot_range: vk::DeviceSize,
    sampler: vk::Sampler,
    atlas_view: vk::ImageView,
    icon_sampler: vk::Sampler,
    icon_array_view: vk::ImageView,
    ui_atlas_view: vk::ImageView,
    text_atlas_view: vk::ImageView,
) {
    let buffer_info = [vk::DescriptorBufferInfo {
        buffer: elements_buffer,
        offset: 0,
        range: slot_range,
    }];
    let image_info = [vk::DescriptorImageInfo {
        sampler,
        image_view: atlas_view,
        image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    }];
    let icon_image_info = [vk::DescriptorImageInfo {
        sampler: icon_sampler,
        image_view: icon_array_view,
        image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    }];
    let ui_atlas_info = [vk::DescriptorImageInfo {
        sampler,
        image_view: ui_atlas_view,
        image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    }];
    let text_atlas_info = [vk::DescriptorImageInfo {
        sampler,
        image_view: text_atlas_view,
        image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
    }];
    let writes = [
        vk::WriteDescriptorSet::default()
            .dst_set(descriptor_set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER_DYNAMIC)
            .buffer_info(&buffer_info),
        vk::WriteDescriptorSet::default()
            .dst_set(descriptor_set)
            .dst_binding(1)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&image_info),
        vk::WriteDescriptorSet::default()
            .dst_set(descriptor_set)
            .dst_binding(2)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&icon_image_info),
        vk::WriteDescriptorSet::default()
            .dst_set(descriptor_set)
            .dst_binding(3)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&ui_atlas_info),
        vk::WriteDescriptorSet::default()
            .dst_set(descriptor_set)
            .dst_binding(4)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&text_atlas_info),
    ];
    unsafe {
        device.update_descriptor_sets(&writes, &[]);
    }
}

fn create_shader_module(
    device: &ash::Device,
    spirv: &[u8],
) -> ash::prelude::VkResult<vk::ShaderModule> {
    let words: Vec<u32> = spirv
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes(*chunk))
        .collect();
    let module_info = vk::ShaderModuleCreateInfo::default().code(&words);
    // SAFETY: `words` vive ate o fim da chamada e contem um modulo SPIR-V do pacote de shaders.
    unsafe { device.create_shader_module(&module_info, None) }
}

fn allocation_tracking_key(allocation: &vk_mem::Allocation) -> usize {
    let raw_ptr: *const vk_mem::Allocation = allocation;
    unsafe { *(raw_ptr as *const usize) }
}
