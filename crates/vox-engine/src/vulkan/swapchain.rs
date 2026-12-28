use ash::vk;
use tracing::info;

use crate::vulkan::context::{GpuContext, VulkanError};

pub struct SwapchainState {
    pub handle: vk::SwapchainKHR,
    pub format: vk::Format,
    pub extent: vk::Extent2D,
    pub images: Vec<vk::Image>,
    pub image_views: Vec<vk::ImageView>,
    pub render_finished_semaphores: Vec<vk::Semaphore>,
    pub scaled_output_supported: bool,
}

impl SwapchainState {
    pub fn create(context: &GpuContext, width: u32, height: u32) -> Result<Self, VulkanError> {
        let capabilities = unsafe {
            context
                .surface_loader
                .get_physical_device_surface_capabilities(
                    context.physical_device,
                    context.surface,
                )?
        };
        let formats = unsafe {
            context
                .surface_loader
                .get_physical_device_surface_formats(context.physical_device, context.surface)?
        };
        let present_modes = unsafe {
            context
                .surface_loader
                .get_physical_device_surface_present_modes(
                    context.physical_device,
                    context.surface,
                )?
        };

        let surface_format = formats
            .iter()
            .copied()
            .find(|format| {
                format.format == vk::Format::B8G8R8A8_SRGB
                    && format.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
            })
            .unwrap_or(formats[0]);

        let present_mode = present_modes
            .iter()
            .copied()
            .find(|&mode| mode == vk::PresentModeKHR::MAILBOX)
            .unwrap_or(vk::PresentModeKHR::FIFO);

        let extent = if capabilities.current_extent.width != u32::MAX {
            capabilities.current_extent
        } else {
            vk::Extent2D {
                width: width.clamp(
                    capabilities.min_image_extent.width,
                    capabilities.max_image_extent.width,
                ),
                height: height.clamp(
                    capabilities.min_image_extent.height,
                    capabilities.max_image_extent.height,
                ),
            }
        };

        let mut image_count = capabilities.min_image_count + 1;
        if capabilities.max_image_count > 0 && image_count > capabilities.max_image_count {
            image_count = capabilities.max_image_count;
        }

        let transfer_destination_supported = capabilities
            .supported_usage_flags
            .contains(vk::ImageUsageFlags::TRANSFER_DST);
        let mut image_usage = vk::ImageUsageFlags::COLOR_ATTACHMENT;
        if transfer_destination_supported {
            image_usage |= vk::ImageUsageFlags::TRANSFER_DST;
        }
        let format_features = unsafe {
            context
                .instance
                .get_physical_device_format_properties(
                    context.physical_device,
                    surface_format.format,
                )
                .optimal_tiling_features
        };
        let scaled_output_supported = transfer_destination_supported
            && format_features.contains(
                vk::FormatFeatureFlags::BLIT_SRC
                    | vk::FormatFeatureFlags::BLIT_DST
                    | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR,
            );

        let composite_alpha = select_composite_alpha(capabilities.supported_composite_alpha);
        let create_info = vk::SwapchainCreateInfoKHR::default()
            .surface(context.surface)
            .min_image_count(image_count)
            .image_format(surface_format.format)
            .image_color_space(surface_format.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(image_usage)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(capabilities.current_transform)
            .composite_alpha(composite_alpha)
            .present_mode(present_mode)
            .clipped(true);

        let handle = unsafe {
            context
                .swapchain_loader
                .create_swapchain(&create_info, None)?
        };
        let images = unsafe { context.swapchain_loader.get_swapchain_images(handle)? };

        let mut image_views = Vec::with_capacity(images.len());
        let mut render_finished_semaphores = Vec::with_capacity(images.len());
        for &image in &images {
            let view_info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(surface_format.format)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .base_mip_level(0)
                        .level_count(1)
                        .base_array_layer(0)
                        .layer_count(1),
                );
            let view = unsafe { context.device.create_image_view(&view_info, None)? };
            image_views.push(view);
            let semaphore_info = vk::SemaphoreCreateInfo::default();
            let semaphore = unsafe { context.device.create_semaphore(&semaphore_info, None)? };
            render_finished_semaphores.push(semaphore);
        }

        info!(
            "Swapchain criada: {}x{}, imagens={}, present_mode={:?}",
            extent.width,
            extent.height,
            images.len(),
            present_mode
        );

        Ok(Self {
            handle,
            format: surface_format.format,
            extent,
            images,
            image_views,
            render_finished_semaphores,
            scaled_output_supported,
        })
    }

    pub fn render_extent(&self, render_scale_percent: u32) -> vk::Extent2D {
        compute_render_extent(
            self.extent,
            render_scale_percent,
            self.scaled_output_supported,
        )
    }

    pub fn render_clear_frame(
        &self,
        context: &GpuContext,
        frame_index: usize,
        clear_color: [f32; 4],
    ) -> Result<bool, VulkanError> {
        let frame = &context.frames[frame_index];
        unsafe {
            context
                .device
                .wait_for_fences(&[frame.in_flight_fence], true, u64::MAX)?;
        }

        let acquire_result = unsafe {
            context.swapchain_loader.acquire_next_image(
                self.handle,
                100_000_000,
                frame.image_available_semaphore,
                vk::Fence::null(),
            )
        };
        let (image_index, suboptimal) = match acquire_result {
            Ok(pair) => pair,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => return Ok(true),
            Err(err) => return Err(VulkanError::Vk(err)),
        };

        unsafe {
            context.device.reset_fences(&[frame.in_flight_fence])?;
            context
                .device
                .reset_command_buffer(frame.command_buffer, vk::CommandBufferResetFlags::empty())?;
            let begin_info = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            context
                .device
                .begin_command_buffer(frame.command_buffer, &begin_info)?;

            let image = self.images[image_index as usize];
            let image_view = self.image_views[image_index as usize];
            let subresource_range = vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(1)
                .layer_count(1);

            let to_attachment = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::NONE)
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .image(image)
                .subresource_range(subresource_range)];
            let dep_to_attachment =
                vk::DependencyInfo::default().image_memory_barriers(&to_attachment);
            context
                .device
                .cmd_pipeline_barrier2(frame.command_buffer, &dep_to_attachment);

            let color_attachment = [vk::RenderingAttachmentInfo::default()
                .image_view(image_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(vk::ClearValue {
                    color: vk::ClearColorValue {
                        float32: clear_color,
                    },
                })];
            let rendering_info = vk::RenderingInfo::default()
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: self.extent,
                })
                .layer_count(1)
                .color_attachments(&color_attachment);
            context
                .device
                .cmd_begin_rendering(frame.command_buffer, &rendering_info);
            context.device.cmd_end_rendering(frame.command_buffer);

            let to_present = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(vk::AccessFlags2::NONE)
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                .image(image)
                .subresource_range(subresource_range)];
            let dep_to_present = vk::DependencyInfo::default().image_memory_barriers(&to_present);
            context
                .device
                .cmd_pipeline_barrier2(frame.command_buffer, &dep_to_present);

            context.device.end_command_buffer(frame.command_buffer)?;
        }

        let render_finished_semaphore = self.render_finished_semaphores[image_index as usize];
        let wait_infos = [vk::SemaphoreSubmitInfo::default()
            .semaphore(frame.image_available_semaphore)
            .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)];
        let cmd_infos =
            [vk::CommandBufferSubmitInfo::default().command_buffer(frame.command_buffer)];
        let signal_infos = [vk::SemaphoreSubmitInfo::default()
            .semaphore(render_finished_semaphore)
            .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)];
        let submit_infos = [vk::SubmitInfo2::default()
            .wait_semaphore_infos(&wait_infos)
            .command_buffer_infos(&cmd_infos)
            .signal_semaphore_infos(&signal_infos)];
        context
            .queues
            .submit_graphics(&context.device, &submit_infos, frame.in_flight_fence)?;

        let swapchains = [self.handle];
        let image_indices = [image_index];
        let wait_semaphores = [render_finished_semaphore];
        let present_info = vk::PresentInfoKHR::default()
            .wait_semaphores(&wait_semaphores)
            .swapchains(&swapchains)
            .image_indices(&image_indices);
        let queue_guard = context.queues.graphics.queue.lock();
        let present_result = unsafe {
            context
                .swapchain_loader
                .queue_present(*queue_guard, &present_info)
        };
        match present_result {
            Ok(present_suboptimal) => Ok(suboptimal || present_suboptimal),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(true),
            Err(err) => Err(VulkanError::Vk(err)),
        }
    }

    pub fn destroy(&mut self, context: &GpuContext) {
        unsafe {
            for semaphore in self.render_finished_semaphores.drain(..) {
                context.device.destroy_semaphore(semaphore, None);
            }
            for view in self.image_views.drain(..) {
                context.device.destroy_image_view(view, None);
            }
            if self.handle != vk::SwapchainKHR::null() {
                context
                    .swapchain_loader
                    .destroy_swapchain(self.handle, None);
                self.handle = vk::SwapchainKHR::null();
            }
        }
        self.images.clear();
    }
}

fn select_composite_alpha(
    supported: vk::CompositeAlphaFlagsKHR,
) -> vk::CompositeAlphaFlagsKHR {
    for candidate in [
        vk::CompositeAlphaFlagsKHR::OPAQUE,
        vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
        vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
        vk::CompositeAlphaFlagsKHR::INHERIT,
    ] {
        if supported.contains(candidate) {
            return candidate;
        }
    }
    vk::CompositeAlphaFlagsKHR::OPAQUE
}

fn compute_render_extent(
    output_extent: vk::Extent2D,
    render_scale_percent: u32,
    scaled_output_supported: bool,
) -> vk::Extent2D {
    if render_scale_percent >= 100 || !scaled_output_supported {
        return output_extent;
    }
    let scale_dimension = |dimension: u32| {
        let scaled = (dimension as u64 * render_scale_percent as u64 + 50) / 100;
        ((scaled as u32) & !1).max(2)
    };
    vk::Extent2D {
        width: scale_dimension(output_extent.width),
        height: scale_dimension(output_extent.height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: u32, height: u32, percent: u32, supported: bool) -> (u32, u32) {
        let extent = compute_render_extent(vk::Extent2D { width, height }, percent, supported);
        (extent.width, extent.height)
    }

    #[test]
    fn render_extent_follows_scale_and_support() {
        assert_eq!(size(1281, 721, 100, true), (1281, 721));
        assert_eq!(size(1280, 720, 75, true), (960, 540));
        assert_eq!(size(1280, 720, 50, true), (640, 360));
        assert_eq!(size(1920, 1080, 75, true), (1440, 810));
        assert_eq!(size(1366, 767, 50, true), (682, 384));
        assert_eq!(size(3, 1, 50, true), (2, 2));
        assert_eq!(size(1280, 720, 50, false), (1280, 720));
    }

    #[test]
    fn select_composite_alpha_prefers_opaque_with_fallbacks() {
        assert_eq!(
            select_composite_alpha(
                vk::CompositeAlphaFlagsKHR::OPAQUE | vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED
            ),
            vk::CompositeAlphaFlagsKHR::OPAQUE
        );
        assert_eq!(
            select_composite_alpha(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED),
            vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED
        );
        assert_eq!(
            select_composite_alpha(vk::CompositeAlphaFlagsKHR::INHERIT),
            vk::CompositeAlphaFlagsKHR::INHERIT
        );
        assert_eq!(
            select_composite_alpha(vk::CompositeAlphaFlagsKHR::empty()),
            vk::CompositeAlphaFlagsKHR::OPAQUE
        );
    }
}
