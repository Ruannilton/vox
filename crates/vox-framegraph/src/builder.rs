use std::borrow::Cow;

use ash::vk;

use crate::types::{
    BufferDesc, ColorAttachmentDesc, DepthAttachmentDesc, FrameGraph, GeometryPipelineKind,
    INVALID_BLOCK, INVALID_PASS, INVALID_RESOURCE, ImageDesc, MAX_COLOR_ATTACHMENTS, PassCallback,
    PassHandle, PhysicalResource, QueueType, RenderPassNode, ResourceAccess, ResourceHandle,
    ResourceKind, ResourceUsage, VirtualResource,
};

impl FrameGraph {
    pub fn begin_frame(has_async_compute: bool) -> Self {
        Self {
            geometry_pipeline: GeometryPipelineKind::default(),
            has_async_compute,
            physical_resources: Vec::new(),
            virtual_resources: Vec::new(),
            passes: Vec::new(),
            execution_order: Vec::new(),
            graphics_order: Vec::new(),
            async_compute_order: Vec::new(),
            cross_queue_dependencies: Vec::new(),
            inter_frame_async_wait_required: false,
            backbuffer_target: INVALID_RESOURCE,
            total_barriers: 0,
            culled_pass_count: 0,
        }
    }

    pub fn reset_for_frame(&mut self, has_async_compute: bool) {
        self.has_async_compute = has_async_compute;
        self.physical_resources.clear();
        self.virtual_resources.clear();
        self.passes.clear();
        self.execution_order.clear();
        self.graphics_order.clear();
        self.async_compute_order.clear();
        self.cross_queue_dependencies.clear();
        self.inter_frame_async_wait_required = false;
        self.backbuffer_target = INVALID_RESOURCE;
        self.total_barriers = 0;
        self.culled_pass_count = 0;
    }

    pub fn set_geometry_pipeline(&mut self, geometry_pipeline: GeometryPipelineKind) {
        self.geometry_pipeline = geometry_pipeline;
    }

    pub fn import_buffer(
        &mut self,
        name: impl Into<Cow<'static, str>>,
        buffer: vk::Buffer,
        size: vk::DeviceSize,
        initial_stage: vk::PipelineStageFlags2,
    ) -> ResourceHandle {
        let resource_name = name.into();
        let physical = PhysicalResource {
            physical_id: 0,
            name: resource_name.clone(),
            kind: ResourceKind::Buffer,
            is_external: true,
            buffer_desc: BufferDesc {
                size,
                usage: vk::BufferUsageFlags::empty(),
            },
            image_desc: ImageDesc::default(),
            initial_layout: vk::ImageLayout::UNDEFINED,
            initial_stage,
            vk_buffer: buffer,
            vk_image: vk::Image::null(),
            vk_image_view: vk::ImageView::null(),
            first_pass: -1,
            last_pass: -1,
            backing_block_index: INVALID_BLOCK,
            estimated_size: size,
            memory_type_bits: 0,
        };
        let virtual_resource = VirtualResource {
            name: resource_name,
            kind: ResourceKind::Buffer,
            physical_id: 0,
            version: 0,
            is_external: true,
            producer: INVALID_PASS,
            ref_count: 0,
        };
        self.register_resource(physical, virtual_resource)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn import_image(
        &mut self,
        name: impl Into<Cow<'static, str>>,
        image: vk::Image,
        image_view: vk::ImageView,
        format: vk::Format,
        extent: vk::Extent3D,
        aspect: vk::ImageAspectFlags,
        initial_layout: vk::ImageLayout,
        mip_levels: u32,
        array_layers: u32,
        initial_stage: vk::PipelineStageFlags2,
    ) -> ResourceHandle {
        let resource_name = name.into();
        let normalized_mips = mip_levels.max(1);
        let normalized_layers = array_layers.max(1);
        let physical = PhysicalResource {
            physical_id: 0,
            name: resource_name.clone(),
            kind: ResourceKind::Image,
            is_external: true,
            buffer_desc: BufferDesc::default(),
            image_desc: ImageDesc {
                extent,
                format,
                usage: vk::ImageUsageFlags::empty(),
                aspect,
                mip_levels: normalized_mips,
                array_layers: normalized_layers,
            },
            initial_layout,
            initial_stage,
            vk_buffer: vk::Buffer::null(),
            vk_image: image,
            vk_image_view: image_view,
            first_pass: -1,
            last_pass: -1,
            backing_block_index: INVALID_BLOCK,
            estimated_size: 0,
            memory_type_bits: 0,
        };
        let virtual_resource = VirtualResource {
            name: resource_name,
            kind: ResourceKind::Image,
            physical_id: 0,
            version: 0,
            is_external: true,
            producer: INVALID_PASS,
            ref_count: 0,
        };
        self.register_resource(physical, virtual_resource)
    }

    pub fn create_buffer(
        &mut self,
        name: impl Into<Cow<'static, str>>,
        description: BufferDesc,
        memory_type_bits: u32,
    ) -> ResourceHandle {
        let resource_name = name.into();
        let physical = PhysicalResource {
            physical_id: 0,
            name: resource_name.clone(),
            kind: ResourceKind::Buffer,
            is_external: false,
            buffer_desc: description,
            image_desc: ImageDesc::default(),
            initial_layout: vk::ImageLayout::UNDEFINED,
            initial_stage: vk::PipelineStageFlags2::TOP_OF_PIPE,
            vk_buffer: vk::Buffer::null(),
            vk_image: vk::Image::null(),
            vk_image_view: vk::ImageView::null(),
            first_pass: -1,
            last_pass: -1,
            backing_block_index: INVALID_BLOCK,
            estimated_size: description.size,
            memory_type_bits,
        };
        let virtual_resource = VirtualResource {
            name: resource_name,
            kind: ResourceKind::Buffer,
            physical_id: 0,
            version: 0,
            is_external: false,
            producer: INVALID_PASS,
            ref_count: 0,
        };
        self.register_resource(physical, virtual_resource)
    }

    pub fn create_image(
        &mut self,
        name: impl Into<Cow<'static, str>>,
        mut description: ImageDesc,
        estimated_size: vk::DeviceSize,
        memory_type_bits: u32,
    ) -> ResourceHandle {
        if description.mip_levels == 0 {
            description.mip_levels = 1;
        }
        if description.array_layers == 0 {
            description.array_layers = 1;
        }
        let resolved_size = if estimated_size == 0 {
            estimate_image_bytes(description)
        } else {
            estimated_size
        };
        let resource_name = name.into();
        let physical = PhysicalResource {
            physical_id: 0,
            name: resource_name.clone(),
            kind: ResourceKind::Image,
            is_external: false,
            buffer_desc: BufferDesc::default(),
            image_desc: description,
            initial_layout: vk::ImageLayout::UNDEFINED,
            initial_stage: vk::PipelineStageFlags2::TOP_OF_PIPE,
            vk_buffer: vk::Buffer::null(),
            vk_image: vk::Image::null(),
            vk_image_view: vk::ImageView::null(),
            first_pass: -1,
            last_pass: -1,
            backing_block_index: INVALID_BLOCK,
            estimated_size: resolved_size,
            memory_type_bits,
        };
        let virtual_resource = VirtualResource {
            name: resource_name,
            kind: ResourceKind::Image,
            physical_id: 0,
            version: 0,
            is_external: false,
            producer: INVALID_PASS,
            ref_count: 0,
        };
        self.register_resource(physical, virtual_resource)
    }

    pub fn add_pass(
        &mut self,
        name: impl Into<Cow<'static, str>>,
        queue: QueueType,
        execute: Option<PassCallback>,
        has_side_effects: bool,
        telemetry_tag: u32,
    ) -> PassHandle {
        let node = RenderPassNode {
            name: name.into(),
            queue,
            telemetry_tag,
            is_graphics: false,
            render_extent: vk::Extent2D::default(),
            color_attachments: [ColorAttachmentDesc::default(); MAX_COLOR_ATTACHMENTS],
            color_attachment_count: 0,
            has_depth_attachment: false,
            depth_attachment: DepthAttachmentDesc::default(),
            reads: Vec::new(),
            writes: Vec::new(),
            execute,
            culled: false,
            has_side_effects,
            buffer_barriers: Vec::new(),
            image_barriers: Vec::new(),
            aliased_image_transitions: 0,
        };
        self.passes.push(node);
        PassHandle((self.passes.len() - 1) as u32)
    }

    pub fn add_graphics_pass(
        &mut self,
        name: impl Into<Cow<'static, str>>,
        render_extent: vk::Extent2D,
        execute: Option<PassCallback>,
        has_side_effects: bool,
        telemetry_tag: u32,
    ) -> PassHandle {
        let handle = self.add_pass(
            name,
            QueueType::Graphics,
            execute,
            has_side_effects,
            telemetry_tag,
        );
        let pass = &mut self.passes[handle.0 as usize];
        pass.is_graphics = true;
        pass.render_extent = render_extent;
        handle
    }

    pub fn read(
        &mut self,
        pass_handle: PassHandle,
        resource_handle: ResourceHandle,
        usage: ResourceUsage,
    ) -> ResourceHandle {
        debug_assert!(
            self.is_valid_pass(pass_handle) && self.is_valid_resource(resource_handle),
            "FrameGraph::read chamado com handle invalido"
        );
        if !self.is_valid_pass(pass_handle) || !self.is_valid_resource(resource_handle) {
            return INVALID_RESOURCE;
        }
        self.passes[pass_handle.0 as usize]
            .reads
            .push(ResourceAccess {
                handle: resource_handle,
                usage,
            });
        self.virtual_resources[resource_handle.0 as usize].ref_count += 1;
        resource_handle
    }

    #[must_use]
    pub fn write(
        &mut self,
        pass_handle: PassHandle,
        resource_handle: ResourceHandle,
        usage: ResourceUsage,
    ) -> ResourceHandle {
        debug_assert!(
            self.is_valid_pass(pass_handle) && self.is_valid_resource(resource_handle),
            "FrameGraph::write chamado com handle invalido"
        );
        if !self.is_valid_pass(pass_handle) || !self.is_valid_resource(resource_handle) {
            return INVALID_RESOURCE;
        }
        let previous = self.virtual_resources[resource_handle.0 as usize].clone();
        let next = VirtualResource {
            name: previous.name,
            kind: previous.kind,
            physical_id: previous.physical_id,
            version: previous.version + 1,
            is_external: previous.is_external,
            producer: pass_handle,
            ref_count: 0,
        };
        self.virtual_resources.push(next);
        let next_handle = ResourceHandle((self.virtual_resources.len() - 1) as u32);
        self.passes[pass_handle.0 as usize]
            .writes
            .push(ResourceAccess {
                handle: next_handle,
                usage,
            });
        next_handle
    }

    #[must_use]
    pub fn read_write(
        &mut self,
        pass_handle: PassHandle,
        resource_handle: ResourceHandle,
        usage: ResourceUsage,
    ) -> ResourceHandle {
        debug_assert!(
            self.is_valid_pass(pass_handle) && self.is_valid_resource(resource_handle),
            "FrameGraph::read_write chamado com handle invalido"
        );
        if self.read(pass_handle, resource_handle, usage) == INVALID_RESOURCE {
            return INVALID_RESOURCE;
        }
        self.write(pass_handle, resource_handle, usage)
    }

    #[must_use]
    pub fn attach_color(
        &mut self,
        pass_handle: PassHandle,
        resource_handle: ResourceHandle,
        load_op: vk::AttachmentLoadOp,
        store_op: vk::AttachmentStoreOp,
        clear_value: vk::ClearValue,
        infer_load_op: bool,
    ) -> ResourceHandle {
        debug_assert!(
            self.is_valid_pass(pass_handle) && self.is_valid_resource(resource_handle),
            "FrameGraph::attach_color chamado com handle invalido"
        );
        if !self.is_valid_pass(pass_handle) || !self.is_valid_resource(resource_handle) {
            return INVALID_RESOURCE;
        }
        let current_count = self.passes[pass_handle.0 as usize].color_attachment_count as usize;
        if current_count >= MAX_COLOR_ATTACHMENTS {
            return INVALID_RESOURCE;
        }
        let has_producer =
            self.virtual_resources[resource_handle.0 as usize].producer != INVALID_PASS;
        let output_handle =
            if (load_op == vk::AttachmentLoadOp::LOAD || infer_load_op) && has_producer {
                self.read_write(
                    pass_handle,
                    resource_handle,
                    ResourceUsage::ColorAttachmentReadWrite,
                )
            } else {
                self.write(
                    pass_handle,
                    resource_handle,
                    ResourceUsage::ColorAttachmentWrite,
                )
            };
        if output_handle == INVALID_RESOURCE {
            return INVALID_RESOURCE;
        }
        let pass = &mut self.passes[pass_handle.0 as usize];
        pass.color_attachments[current_count] = ColorAttachmentDesc {
            handle: output_handle,
            load_op,
            store_op,
            clear_value,
            infer_load_op,
        };
        pass.color_attachment_count += 1;
        output_handle
    }

    #[must_use]
    pub fn attach_depth(
        &mut self,
        pass_handle: PassHandle,
        resource_handle: ResourceHandle,
        load_op: vk::AttachmentLoadOp,
        store_op: vk::AttachmentStoreOp,
        clear_value: vk::ClearValue,
        read_only: bool,
    ) -> ResourceHandle {
        debug_assert!(
            self.is_valid_pass(pass_handle) && self.is_valid_resource(resource_handle),
            "FrameGraph::attach_depth chamado com handle invalido"
        );
        if !self.is_valid_pass(pass_handle) || !self.is_valid_resource(resource_handle) {
            return INVALID_RESOURCE;
        }
        let output_handle = if read_only {
            self.read(
                pass_handle,
                resource_handle,
                ResourceUsage::DepthAttachmentReadOnly,
            )
        } else if load_op == vk::AttachmentLoadOp::LOAD {
            self.read_write(
                pass_handle,
                resource_handle,
                ResourceUsage::DepthAttachmentWrite,
            )
        } else {
            self.write(
                pass_handle,
                resource_handle,
                ResourceUsage::DepthAttachmentWrite,
            )
        };
        if output_handle == INVALID_RESOURCE {
            return INVALID_RESOURCE;
        }
        let pass = &mut self.passes[pass_handle.0 as usize];
        pass.has_depth_attachment = true;
        pass.depth_attachment = DepthAttachmentDesc {
            handle: output_handle,
            load_op,
            store_op,
            clear_value,
            read_only,
        };
        output_handle
    }

    pub fn set_backbuffer_target(&mut self, resource_handle: ResourceHandle) {
        self.backbuffer_target = resource_handle;
    }

    pub fn vk_buffer(&self, resource_handle: ResourceHandle) -> vk::Buffer {
        self.physical_resource(resource_handle)
            .map(|resource| resource.vk_buffer)
            .unwrap_or(vk::Buffer::null())
    }

    pub fn vk_image(&self, resource_handle: ResourceHandle) -> vk::Image {
        self.physical_resource(resource_handle)
            .map(|resource| resource.vk_image)
            .unwrap_or(vk::Image::null())
    }

    pub fn vk_image_view(&self, resource_handle: ResourceHandle) -> vk::ImageView {
        self.physical_resource(resource_handle)
            .map(|resource| resource.vk_image_view)
            .unwrap_or(vk::ImageView::null())
    }

    pub fn physical_resource(
        &self,
        resource_handle: ResourceHandle,
    ) -> Option<&PhysicalResource> {
        if !self.is_valid_resource(resource_handle) {
            return None;
        }
        let physical_id = self.virtual_resources[resource_handle.0 as usize].physical_id as usize;
        self.physical_resources.get(physical_id)
    }

    fn register_resource(
        &mut self,
        mut physical: PhysicalResource,
        mut virtual_resource: VirtualResource,
    ) -> ResourceHandle {
        let physical_id = self.physical_resources.len() as u32;
        physical.physical_id = physical_id;
        self.physical_resources.push(physical);
        virtual_resource.physical_id = physical_id;
        self.virtual_resources.push(virtual_resource);
        ResourceHandle((self.virtual_resources.len() - 1) as u32)
    }

    fn is_valid_pass(&self, pass_handle: PassHandle) -> bool {
        pass_handle != INVALID_PASS && (pass_handle.0 as usize) < self.passes.len()
    }

    fn is_valid_resource(&self, resource_handle: ResourceHandle) -> bool {
        resource_handle != INVALID_RESOURCE
            && (resource_handle.0 as usize) < self.virtual_resources.len()
    }
}

fn estimate_image_bytes(description: ImageDesc) -> vk::DeviceSize {
    let mut mip_width = (description.extent.width as u64).max(1);
    let mut mip_height = (description.extent.height as u64).max(1);
    let mut mip_depth = (description.extent.depth as u64).max(1);
    let layers = (description.array_layers as u64).max(1);
    let pixel_bytes = bytes_per_pixel(description.format) as u64;
    let levels = description.mip_levels.max(1);

    let mut total_bytes: u64 = 0;
    for _ in 0..levels {
        total_bytes += mip_width * mip_height * mip_depth * layers * pixel_bytes;
        mip_width = (mip_width / 2).max(1);
        mip_height = (mip_height / 2).max(1);
        mip_depth = (mip_depth / 2).max(1);
    }
    total_bytes
}

fn bytes_per_pixel(format: vk::Format) -> u32 {
    match format {
        vk::Format::D32_SFLOAT
        | vk::Format::R32_SFLOAT
        | vk::Format::R8G8B8A8_UNORM
        | vk::Format::B8G8R8A8_SRGB => 4,
        vk::Format::R16G16B16A16_SFLOAT => 8,
        vk::Format::R32G32B32A32_SFLOAT => 16,
        _ => 4,
    }
}
