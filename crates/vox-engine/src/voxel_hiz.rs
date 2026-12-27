use std::mem::size_of;
use std::path::Path;

use ash::vk;
use glam::Mat4;
use vox_framegraph::push_descriptors;

use crate::config::{BRICKS_PER_CHUNK, Config};
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_gpu_pipelines::load_shader_module;
use crate::voxel_types::{
    COARSE_REGIONS_PER_CHUNK, HEAVY_QUEUE_CAPACITY, HIZ_REJECTED_STATE_WORDS, HeavyWorkItem,
    HiZGlobals, HiZPushConstants,
};
use crate::vulkan::{GpuBuffer, GpuContext, GpuImage, submit_one_time_graphics};

const HIZ_MAX_MIP_LEVELS: u32 = 16;
const HIZ_FLAG_VALID: u32 = 1;
const HIZ_FLAG_USE_MINMAX_SAMPLER: u32 = 2;

pub struct HiZRejectedFrameBuffers {
    pub full_chunks: GpuBuffer,
    pub full_bricks: GpuBuffer,
    pub coarse_chunks: GpuBuffer,
    pub coarse_regions: GpuBuffer,
    pub heavy_chunks: GpuBuffer,
    pub heavy_items: GpuBuffer,
    pub addresses: [u64; 6],
}

pub struct VoxelHiZ {
    pub shader_module: vk::ShaderModule,
    pub build_mip0_pipeline: vk::Pipeline,
    pub downsample_pipeline: vk::Pipeline,
    pub minmax_sampler: vk::Sampler,
    pub depth_sampler: vk::Sampler,
    pub pyramid_image: GpuImage,
    pub pyramid_mip_views: Vec<vk::ImageView>,
    pub pyramid_width: u32,
    pub pyramid_height: u32,
    pub pyramid_mip_levels: u32,
    pub pyramid_current_layout: vk::ImageLayout,
    pub rejected_frames: Vec<HiZRejectedFrameBuffers>,
    pub previous_view_projection: Mat4,
    pub previous_camera_position: [f32; 3],
    pub hiz_valid: bool,
}

impl HiZRejectedFrameBuffers {
    fn create(gpu: &GpuContext, config: &Config) -> ash::prelude::VkResult<Self> {
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::INDIRECT_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::TRANSFER_SRC;

        let full_chunks = GpuBuffer::create(
            gpu,
            ((HIZ_REJECTED_STATE_WORDS as u64) + (config.visible_capacity as u64))
                * (size_of::<u32>() as u64),
            usage,
        )?;
        let full_bricks = GpuBuffer::create(
            gpu,
            ((HIZ_REJECTED_STATE_WORDS as u64)
                + (config.visible_capacity as u64) * BRICKS_PER_CHUNK)
                * (size_of::<u32>() as u64),
            usage,
        )?;
        let coarse_chunks = GpuBuffer::create(
            gpu,
            ((HIZ_REJECTED_STATE_WORDS as u64) + (config.coarse_visible_capacity as u64))
                * (size_of::<u32>() as u64),
            usage,
        )?;
        let coarse_regions = GpuBuffer::create(
            gpu,
            ((HIZ_REJECTED_STATE_WORDS as u64)
                + (config.coarse_visible_capacity as u64) * (COARSE_REGIONS_PER_CHUNK as u64))
                * (size_of::<u32>() as u64),
            usage,
        )?;
        let heavy_chunks = GpuBuffer::create(
            gpu,
            ((HIZ_REJECTED_STATE_WORDS as u64) + (config.visible_capacity as u64))
                * (size_of::<u32>() as u64),
            usage,
        )?;
        let heavy_items = GpuBuffer::create(
            gpu,
            (HIZ_REJECTED_STATE_WORDS as u64) * (size_of::<u32>() as u64)
                + (HEAVY_QUEUE_CAPACITY as u64) * (size_of::<HeavyWorkItem>() as u64),
            usage,
        )?;

        let addresses = [
            full_chunks.device_address(gpu),
            full_bricks.device_address(gpu),
            coarse_chunks.device_address(gpu),
            coarse_regions.device_address(gpu),
            heavy_chunks.device_address(gpu),
            heavy_items.device_address(gpu),
        ];

        let buffers = Self {
            full_chunks,
            full_bricks,
            coarse_chunks,
            coarse_regions,
            heavy_chunks,
            heavy_items,
            addresses,
        };
        #[cfg(debug_assertions)]
        crate::debug::journal::vram_capture::name_buffers!(
            buffers;
            full_chunks,
            full_bricks,
            coarse_chunks,
            coarse_regions,
            heavy_chunks,
            heavy_items,
        );
        Ok(buffers)
    }

    fn destroy(&mut self, gpu: &GpuContext) {
        self.heavy_items.destroy(gpu);
        self.heavy_chunks.destroy(gpu);
        self.coarse_regions.destroy(gpu);
        self.coarse_chunks.destroy(gpu);
        self.full_bricks.destroy(gpu);
        self.full_chunks.destroy(gpu);
    }
}

impl VoxelHiZ {
    pub fn create(
        gpu: &GpuContext,
        config: &Config,
        shader_dir: &Path,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<Self> {
        let shader_module = load_shader_module(&gpu.device, &shader_dir.join("hiz.spv"))?;
        let build_mip0_pipeline =
            create_hiz_compute_pipeline(gpu, shader_module, c"hiz_build_mip0")?;
        let downsample_pipeline =
            create_hiz_compute_pipeline(gpu, shader_module, c"hiz_downsample")?;

        let mut reduction_info = vk::SamplerReductionModeCreateInfo::default()
            .reduction_mode(vk::SamplerReductionMode::MIN);
        let mut minmax_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .min_lod(0.0)
            .max_lod(vk::LOD_CLAMP_NONE);
        if gpu.device_sampler_filter_minmax_supported {
            minmax_info = minmax_info.push_next(&mut reduction_info);
        } else {
            minmax_info = minmax_info
                .mag_filter(vk::Filter::NEAREST)
                .min_filter(vk::Filter::NEAREST);
        }
        let minmax_sampler = unsafe { gpu.device.create_sampler(&minmax_info, None)? };

        let depth_sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::NEAREST)
            .min_filter(vk::Filter::NEAREST)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .min_lod(0.0)
            .max_lod(0.0);
        let depth_sampler = unsafe { gpu.device.create_sampler(&depth_sampler_info, None)? };

        let mut rejected_frames = Vec::with_capacity(config.frames_in_flight as usize);
        for _ in 0..config.frames_in_flight {
            rejected_frames.push(HiZRejectedFrameBuffers::create(gpu, config)?);
        }

        let (pyramid_image, pyramid_mip_views, pyramid_width, pyramid_height, pyramid_mip_levels) =
            create_pyramid_resources(gpu, one_time_cmd, extent)?;

        Ok(Self {
            shader_module,
            build_mip0_pipeline,
            downsample_pipeline,
            minmax_sampler,
            depth_sampler,
            pyramid_image,
            pyramid_mip_views,
            pyramid_width,
            pyramid_height,
            pyramid_mip_levels,
            pyramid_current_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            rejected_frames,
            previous_view_projection: Mat4::IDENTITY,
            previous_camera_position: [0.0; 3],
            hiz_valid: false,
        })
    }

    pub fn recreate_pyramid(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<()> {
        for view in self.pyramid_mip_views.drain(..) {
            if view != vk::ImageView::null() {
                unsafe { gpu.device.destroy_image_view(view, None) };
            }
        }
        self.pyramid_image.destroy(gpu);
        let (pyramid_image, pyramid_mip_views, pyramid_width, pyramid_height, pyramid_mip_levels) =
            create_pyramid_resources(gpu, one_time_cmd, extent)?;
        self.pyramid_image = pyramid_image;
        self.pyramid_mip_views = pyramid_mip_views;
        self.pyramid_width = pyramid_width;
        self.pyramid_height = pyramid_height;
        self.pyramid_mip_levels = pyramid_mip_levels;
        self.pyramid_current_layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        self.hiz_valid = false;
        Ok(())
    }

    pub fn recreate_rejected_buffers(
        &mut self,
        gpu: &GpuContext,
        config: &Config,
    ) -> ash::prelude::VkResult<()> {
        for mut frame in self.rejected_frames.drain(..) {
            frame.destroy(gpu);
        }
        let mut rejected_frames = Vec::with_capacity(config.frames_in_flight as usize);
        for _ in 0..config.frames_in_flight {
            rejected_frames.push(HiZRejectedFrameBuffers::create(gpu, config)?);
        }
        self.rejected_frames = rejected_frames;
        self.hiz_valid = false;
        Ok(())
    }

    pub fn update_globals(
        &self,
        voxel_gpu: &VoxelGpu,
        frame_slot: u32,
        active: bool,
        minmax_supported: bool,
        extent: vk::Extent2D,
    ) {
        let addresses = self.rejected_frames[frame_slot as usize].addresses;
        let mut flags = 0u32;
        if active && self.hiz_valid {
            flags |= HIZ_FLAG_VALID;
        }
        if minmax_supported {
            flags |= HIZ_FLAG_USE_MINMAX_SAMPLER;
        }
        let globals = HiZGlobals {
            prev_view_projection: self.previous_view_projection.to_cols_array_2d(),
            hiz_dims: [
                self.pyramid_width,
                self.pyramid_height,
                self.pyramid_mip_levels,
                flags,
            ],
            full_dims: [extent.width.max(1), extent.height.max(1), 0, 0],
            padding_0: 0,
            padding_1: 0,
            rejected_full_chunks_address: addresses[0],
            rejected_full_bricks_address: addresses[1],
            rejected_coarse_chunks_address: addresses[2],
            rejected_coarse_regions_address: addresses[3],
            rejected_heavy_chunks_address: addresses[4],
            rejected_heavy_items_address: addresses[5],
        };
        unsafe {
            let dst = voxel_gpu
                .hiz_globals_ubo
                .mapped_ptr
                .add((frame_slot as usize) * (voxel_gpu.hiz_globals_alignment as usize))
                as *mut HiZGlobals;
            *dst = globals;
        }
    }

    pub fn record_mip_chain(
        &self,
        device: &ash::Device,
        gpu: &GpuContext,
        command_buffer: vk::CommandBuffer,
        depth_view: vk::ImageView,
        depth_extent: vk::Extent2D,
    ) {
        let Some(push_loader) = gpu.push_descriptor_loader.as_ref() else {
            return;
        };
        if self.pyramid_mip_views.is_empty() {
            return;
        }

        let depth_info = [vk::DescriptorImageInfo::default()
            .sampler(self.depth_sampler)
            .image_view(depth_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let mip0_info = [vk::DescriptorImageInfo::default()
            .image_view(self.pyramid_mip_views[0])
            .image_layout(vk::ImageLayout::GENERAL)];
        let mip0_writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(2)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&mip0_info),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.hiz_pipeline_layout,
            0,
            &mip0_writes,
        );

        let mip0_push = HiZPushConstants {
            source_width: depth_extent.width.max(1),
            source_height: depth_extent.height.max(1),
            destination_width: self.pyramid_width,
            destination_height: self.pyramid_height,
        };
        unsafe {
            device.cmd_push_constants(
                command_buffer,
                gpu.hiz_pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&mip0_push),
            );
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                self.build_mip0_pipeline,
            );
            device.cmd_dispatch(
                command_buffer,
                self.pyramid_width.div_ceil(8),
                self.pyramid_height.div_ceil(8),
                1,
            );
        }

        let mut source_width = self.pyramid_width;
        let mut source_height = self.pyramid_height;
        for mip_level in 1..self.pyramid_mip_levels {
            let dest_width = (source_width >> 1).max(1);
            let dest_height = (source_height >> 1).max(1);

            let mip_barrier = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(self.pyramid_image.image)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .base_mip_level(mip_level - 1)
                        .level_count(1)
                        .base_array_layer(0)
                        .layer_count(1),
                )];
            let dep_info = vk::DependencyInfo::default().image_memory_barriers(&mip_barrier);
            unsafe { device.cmd_pipeline_barrier2(command_buffer, &dep_info) };

            let src_info = [vk::DescriptorImageInfo::default()
                .image_view(self.pyramid_mip_views[(mip_level - 1) as usize])
                .image_layout(vk::ImageLayout::GENERAL)];
            let dst_info = [vk::DescriptorImageInfo::default()
                .image_view(self.pyramid_mip_views[mip_level as usize])
                .image_layout(vk::ImageLayout::GENERAL)];
            let mip_writes = [
                vk::WriteDescriptorSet::default()
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&src_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&dst_info),
            ];
            push_descriptors(
                push_loader,
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                gpu.hiz_pipeline_layout,
                0,
                &mip_writes,
            );

            let mip_push = HiZPushConstants {
                source_width,
                source_height,
                destination_width: dest_width,
                destination_height: dest_height,
            };
            unsafe {
                device.cmd_push_constants(
                    command_buffer,
                    gpu.hiz_pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    bytemuck::bytes_of(&mip_push),
                );
                device.cmd_bind_pipeline(
                    command_buffer,
                    vk::PipelineBindPoint::COMPUTE,
                    self.downsample_pipeline,
                );
                device.cmd_dispatch(
                    command_buffer,
                    dest_width.div_ceil(8),
                    dest_height.div_ceil(8),
                    1,
                );
            }
            source_width = dest_width;
            source_height = dest_height;
        }
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        for frame in &mut self.rejected_frames {
            frame.destroy(gpu);
        }
        self.rejected_frames.clear();
        for view in self.pyramid_mip_views.drain(..) {
            if view != vk::ImageView::null() {
                unsafe { gpu.device.destroy_image_view(view, None) };
            }
        }
        self.pyramid_image.destroy(gpu);
        unsafe {
            if self.depth_sampler != vk::Sampler::null() {
                gpu.device.destroy_sampler(self.depth_sampler, None);
                self.depth_sampler = vk::Sampler::null();
            }
            if self.minmax_sampler != vk::Sampler::null() {
                gpu.device.destroy_sampler(self.minmax_sampler, None);
                self.minmax_sampler = vk::Sampler::null();
            }
            if self.downsample_pipeline != vk::Pipeline::null() {
                gpu.device.destroy_pipeline(self.downsample_pipeline, None);
                self.downsample_pipeline = vk::Pipeline::null();
            }
            if self.build_mip0_pipeline != vk::Pipeline::null() {
                gpu.device.destroy_pipeline(self.build_mip0_pipeline, None);
                self.build_mip0_pipeline = vk::Pipeline::null();
            }
            if self.shader_module != vk::ShaderModule::null() {
                gpu.device.destroy_shader_module(self.shader_module, None);
                self.shader_module = vk::ShaderModule::null();
            }
        }
    }
}

pub fn compute_hiz_dimensions(width: u32, height: u32) -> (u32, u32, u32) {
    let pyramid_width = (width >> 1).max(1);
    let pyramid_height = (height >> 1).max(1);
    let mip_levels =
        crate::texture_mips::texture_mip_chain_level_count(pyramid_width, pyramid_height, 0, true)
            .min(HIZ_MAX_MIP_LEVELS);
    (pyramid_width, pyramid_height, mip_levels)
}

fn create_hiz_compute_pipeline(
    gpu: &GpuContext,
    shader_module: vk::ShaderModule,
    entry_point: &std::ffi::CStr,
) -> ash::prelude::VkResult<vk::Pipeline> {
    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::COMPUTE)
        .module(shader_module)
        .name(entry_point);
    let create_info = vk::ComputePipelineCreateInfo::default()
        .stage(stage)
        .layout(gpu.hiz_pipeline_layout);
    let pipelines = unsafe {
        gpu.device
            .create_compute_pipelines(gpu.pipeline_cache.handle, &[create_info], None)
            .map_err(|(_, err)| err)?
    };
    Ok(pipelines[0])
}

fn create_pyramid_resources(
    gpu: &GpuContext,
    one_time_cmd: vk::CommandBuffer,
    extent: vk::Extent2D,
) -> ash::prelude::VkResult<(GpuImage, Vec<vk::ImageView>, u32, u32, u32)> {
    let (pyramid_width, pyramid_height, pyramid_mip_levels) =
        compute_hiz_dimensions(extent.width, extent.height);
    let pyramid_image = GpuImage::create_screen_2d_mips(
        gpu,
        pyramid_width,
        pyramid_height,
        pyramid_mip_levels,
        vk::Format::R32_SFLOAT,
        vk::ImageUsageFlags::STORAGE
            | vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_DST,
        vk::ImageAspectFlags::COLOR,
    )?;

    let mut pyramid_mip_views = Vec::with_capacity(pyramid_mip_levels as usize);
    for mip_level in 0..pyramid_mip_levels {
        let view_info = vk::ImageViewCreateInfo::default()
            .image(pyramid_image.image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(vk::Format::R32_SFLOAT)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .base_mip_level(mip_level)
                    .level_count(1)
                    .base_array_layer(0)
                    .layer_count(1),
            );
        let view = unsafe { gpu.device.create_image_view(&view_info, None)? };
        pyramid_mip_views.push(view);
    }

    let full_range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .base_mip_level(0)
        .level_count(pyramid_mip_levels)
        .base_array_layer(0)
        .layer_count(1);
    submit_one_time_graphics(gpu, one_time_cmd, |device, cmd| {
        let to_clear = [vk::ImageMemoryBarrier2::default()
            .image(pyramid_image.image)
            .subresource_range(full_range)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .dst_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)];
        let dep_in = vk::DependencyInfo::default().image_memory_barriers(&to_clear);
        let zero_clear = vk::ClearColorValue {
            float32: [0.0, 0.0, 0.0, 0.0],
        };
        let to_read = [vk::ImageMemoryBarrier2::default()
            .image(pyramid_image.image)
            .subresource_range(full_range)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_stage_mask(vk::PipelineStageFlags2::CLEAR)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)];
        let dep_out = vk::DependencyInfo::default().image_memory_barriers(&to_read);
        unsafe {
            device.cmd_pipeline_barrier2(cmd, &dep_in);
            device.cmd_clear_color_image(
                cmd,
                pyramid_image.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &zero_clear,
                &[full_range],
            );
            device.cmd_pipeline_barrier2(cmd, &dep_out);
        }
    })?;

    Ok((
        pyramid_image,
        pyramid_mip_views,
        pyramid_width,
        pyramid_height,
        pyramid_mip_levels,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiz_dimensions_power_of_two_and_mips() {
        assert_eq!(compute_hiz_dimensions(1280, 720), (640, 360, 10));
        assert_eq!(compute_hiz_dimensions(1920, 1080), (960, 540, 10));
        assert_eq!(compute_hiz_dimensions(1281, 721), (640, 360, 10));
        assert_eq!(compute_hiz_dimensions(1, 1), (1, 1, 1));
    }
}
