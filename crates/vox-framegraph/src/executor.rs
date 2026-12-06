use ash::vk;

use crate::types::{ExecutorHooks, FrameGraph, MAX_COLOR_ATTACHMENTS, PassHandle, QueueType};

impl FrameGraph {
    pub fn execute(
        &mut self,
        device: Option<&ash::Device>,
        command_buffer: vk::CommandBuffer,
        hooks: &mut ExecutorHooks<'_>,
    ) {
        self.execute_queue(device, command_buffer, QueueType::Graphics, hooks);
    }

    pub fn execute_queue(
        &mut self,
        device: Option<&ash::Device>,
        command_buffer: vk::CommandBuffer,
        queue: QueueType,
        hooks: &mut ExecutorHooks<'_>,
    ) {
        let order = match queue {
            QueueType::Graphics => self.graphics_order.clone(),
            QueueType::AsyncCompute => self.async_compute_order.clone(),
        };
        execute_pass_slice(self, device, command_buffer, &order, hooks);
    }

    pub fn find_first_cross_queue_consumer_index(&self) -> usize {
        let mut earliest_index = self.graphics_order.len();
        for (index, &pass_handle) in self.graphics_order.iter().enumerate() {
            for dependency in &self.cross_queue_dependencies {
                if dependency.destination_queue == QueueType::Graphics
                    && dependency.destination_pass == pass_handle
                {
                    if index < earliest_index {
                        earliest_index = index;
                    }
                    break;
                }
            }
        }
        earliest_index
    }

    pub fn execute_graphics_range(
        &mut self,
        device: Option<&ash::Device>,
        command_buffer: vk::CommandBuffer,
        start_index: usize,
        end_index: usize,
        hooks: &mut ExecutorHooks<'_>,
    ) {
        let total = self.graphics_order.len();
        let clamped_start = start_index.min(total);
        let clamped_end = end_index.clamp(clamped_start, total);
        let slice = self.graphics_order[clamped_start..clamped_end].to_vec();
        execute_pass_slice(self, device, command_buffer, &slice, hooks);
    }
}

fn execute_pass_slice(
    frame_graph: &mut FrameGraph,
    device: Option<&ash::Device>,
    command_buffer: vk::CommandBuffer,
    execution_order: &[PassHandle],
    hooks: &mut ExecutorHooks<'_>,
) {
    for &pass_handle in execution_order {
        let pass_index = pass_handle.0 as usize;

        if let Some(vk_device) = device {
            if command_buffer != vk::CommandBuffer::null() {
                let pass = &frame_graph.passes[pass_index];
                if !pass.buffer_barriers.is_empty() || !pass.image_barriers.is_empty() {
                    let dependency_info = vk::DependencyInfo::default()
                        .buffer_memory_barriers(&pass.buffer_barriers)
                        .image_memory_barriers(&pass.image_barriers);
                    unsafe {
                        vk_device.cmd_pipeline_barrier2(command_buffer, &dependency_info);
                    }
                }
            }
        }

        let mut pass_token = 0u64;
        if let Some(on_begin) = hooks.on_pass_begin.as_mut() {
            pass_token = on_begin(command_buffer, &frame_graph.passes[pass_index]);
        }

        let is_graphics = frame_graph.passes[pass_index].is_graphics;
        if let Some(vk_device) = device {
            if is_graphics && command_buffer != vk::CommandBuffer::null() {
                begin_dynamic_rendering(vk_device, command_buffer, frame_graph, pass_index);
            }
        }

        let callback = frame_graph.passes[pass_index].execute.take();
        if let (Some(execute_fn), Some(vk_device)) = (callback, device) {
            execute_fn(vk_device, command_buffer, frame_graph);
        }

        if let Some(vk_device) = device {
            if is_graphics && command_buffer != vk::CommandBuffer::null() {
                unsafe {
                    vk_device.cmd_end_rendering(command_buffer);
                }
            }
        }

        if let Some(on_end) = hooks.on_pass_end.as_mut() {
            on_end(command_buffer, &frame_graph.passes[pass_index], pass_token);
        }
    }
}

fn begin_dynamic_rendering(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    frame_graph: &FrameGraph,
    pass_index: usize,
) {
    let pass = &frame_graph.passes[pass_index];
    let color_count = (pass.color_attachment_count as usize).min(MAX_COLOR_ATTACHMENTS);
    let mut color_attachments = [vk::RenderingAttachmentInfo::default(); MAX_COLOR_ATTACHMENTS];
    for (attachment_index, slot) in color_attachments.iter_mut().take(color_count).enumerate() {
        let desc = pass.color_attachments[attachment_index];
        *slot = vk::RenderingAttachmentInfo::default()
            .image_view(frame_graph.get_vk_image_view(desc.handle))
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(desc.load_op)
            .store_op(desc.store_op)
            .clear_value(desc.clear_value);
    }

    let depth_attachment = if pass.has_depth_attachment {
        let depth_layout = if pass.depth_attachment.read_only {
            vk::ImageLayout::DEPTH_READ_ONLY_OPTIMAL
        } else {
            vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL
        };
        Some(
            vk::RenderingAttachmentInfo::default()
                .image_view(frame_graph.get_vk_image_view(pass.depth_attachment.handle))
                .image_layout(depth_layout)
                .load_op(pass.depth_attachment.load_op)
                .store_op(pass.depth_attachment.store_op)
                .clear_value(pass.depth_attachment.clear_value),
        )
    } else {
        None
    };

    let mut rendering_info = vk::RenderingInfo::default()
        .render_area(vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: pass.render_extent,
        })
        .layer_count(1)
        .color_attachments(&color_attachments[..color_count]);
    if let Some(depth_info) = depth_attachment.as_ref() {
        rendering_info = rendering_info.depth_attachment(depth_info);
    }

    unsafe {
        device.cmd_begin_rendering(command_buffer, &rendering_info);
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: pass.render_extent.width as f32,
            height: pass.render_extent.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        device.cmd_set_viewport(command_buffer, 0, &[viewport]);
        let scissor = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: pass.render_extent,
        };
        device.cmd_set_scissor(command_buffer, 0, &[scissor]);
    }
}
