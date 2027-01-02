use super::*;

pub(super) fn push_hiz_descriptors(
    command_buffer: vk::CommandBuffer,
    bind_point: vk::PipelineBindPoint,
    layout: vk::PipelineLayout,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_hiz: &VoxelHiZ,
    hiz_globals_offset: vk::DeviceSize,
) {
    let Some(push_loader) = gpu.push_descriptor_loader.as_ref() else {
        return;
    };
    let pyramid_info = [vk::DescriptorImageInfo::default()
        .sampler(voxel_hiz.minmax_sampler)
        .image_view(voxel_hiz.pyramid_image.view)
        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
    let hiz_globals_info = [vk::DescriptorBufferInfo::default()
        .buffer(voxel_gpu.hiz_globals_ubo.handle)
        .offset(hiz_globals_offset)
        .range(size_of::<HiZGlobals>() as vk::DeviceSize)];
    let writes = [
        vk::WriteDescriptorSet::default()
            .dst_binding(FRAME_PUSH_BINDING_HIZ_PYRAMID)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&pyramid_info),
        vk::WriteDescriptorSet::default()
            .dst_binding(FRAME_PUSH_BINDING_HIZ_GLOBALS)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .buffer_info(&hiz_globals_info),
    ];
    push_descriptors(push_loader, command_buffer, bind_point, layout, 1, &writes);
}

pub(super) fn bind_compute_and_push_rt_globals(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [vk::WriteDescriptorSet::default()
            .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .buffer_info(&rt_globals_info)];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_world_compute(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_hiz: &VoxelHiZ,
    dynamic_offsets: [u32; 2],
    hiz_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    group_count_x: u32,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    push_hiz_descriptors(
        command_buffer,
        vk::PipelineBindPoint::COMPUTE,
        gpu.compute_pipeline_layout,
        gpu,
        voxel_gpu,
        voxel_hiz,
        hiz_globals_offset,
    );
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(command_buffer, group_count_x, 1, 1);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_world_compute_indirect(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_hiz: &VoxelHiZ,
    dynamic_offsets: [u32; 2],
    hiz_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    indirect_buffer: vk::Buffer,
    indirect_offset: vk::DeviceSize,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    push_hiz_descriptors(
        command_buffer,
        vk::PipelineBindPoint::COMPUTE,
        gpu.compute_pipeline_layout,
        gpu,
        voxel_gpu,
        voxel_hiz,
        hiz_globals_offset,
    );
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch_indirect(command_buffer, indirect_buffer, indirect_offset);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_geometry_assembly(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_hiz: &VoxelHiZ,
    dynamic_offsets: [u32; 2],
    hiz_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    dispatch: AssemblyDispatch,
) {
    let push_constants = push_constants.with_geometry_address(dispatch.address);
    match dispatch.groups {
        AssemblyGroups::Direct(group_count) => dispatch_world_compute(
            device,
            command_buffer,
            gpu,
            voxel_gpu,
            voxel_hiz,
            dynamic_offsets,
            hiz_globals_offset,
            &push_constants,
            dispatch.pipeline,
            group_count,
        ),
        AssemblyGroups::Indirect { buffer, offset } => dispatch_world_compute_indirect(
            device,
            command_buffer,
            gpu,
            voxel_gpu,
            voxel_hiz,
            dynamic_offsets,
            hiz_globals_offset,
            &push_constants,
            dispatch.pipeline,
            buffer,
            offset,
        ),
    }
}

pub(super) fn expanded_draw(
    device: &ash::Device,
    frame_graph: &FrameGraph,
    faces: Option<ResourceHandle>,
    phase: GeometryPhase,
) -> Option<GeometryDraw> {
    faces.map(|handle| GeometryDraw::Expanded {
        buffer: frame_graph.vk_buffer(handle),
        address: buffer_address(device, frame_graph, handle),
        phase,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_light_direct_screen(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    direct_radiance_view: vk::ImageView,
    direct_filtered_view: vk::ImageView,
    gbuffer_current: usize,
    gbuffer_previous: usize,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    extent: vk::Extent2D,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let albedo_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.albedo_roughness.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let prev_depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let prev_guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let dr = [vk::DescriptorImageInfo::default()
            .image_view(direct_radiance_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let df = [vk::DescriptorImageInfo::default()
            .image_view(direct_filtered_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rtg = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&albedo_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&prev_depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&prev_guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DIRECT_RADIANCE)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&dr),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DIRECT_FILTERED)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&df),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rtg),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(
            command_buffer,
            extent.width.max(1).div_ceil(8),
            extent.height.max(1).div_ceil(8),
            1,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn bind_rt_compute_descriptors(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    rt_radiance_view: vk::ImageView,
    rt_denoise_scratch_view: vk::ImageView,
    rt_filtered_view: vk::ImageView,
    gbuffer_current: usize,
    gbuffer_previous: usize,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let albedo_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.albedo_roughness.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let prev_depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let prev_guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_previous].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let rad = [vk::DescriptorImageInfo::default()
            .image_view(rt_radiance_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let scratch = [vk::DescriptorImageInfo::default()
            .image_view(rt_denoise_scratch_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let fo = [vk::DescriptorImageInfo::default()
            .image_view(rt_filtered_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rtg = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&albedo_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&prev_depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_PREV_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&prev_guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RADIANCE)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&rad),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_HISTORY_A)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&scratch),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_HISTORY_B)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&scratch),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_FILTERED_OUT)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&fo),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rtg),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_rt_screen(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    rt_radiance_view: vk::ImageView,
    rt_denoise_scratch_view: vk::ImageView,
    rt_filtered_view: vk::ImageView,
    gbuffer_current: usize,
    gbuffer_previous: usize,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    extent: vk::Extent2D,
    half_width_checkerboard: bool,
) {
    bind_rt_compute_descriptors(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        targets,
        rt_radiance_view,
        rt_denoise_scratch_view,
        rt_filtered_view,
        gbuffer_current,
        gbuffer_previous,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    let dispatch_width = if half_width_checkerboard {
        extent.width.max(1).div_ceil(2)
    } else {
        extent.width.max(1)
    };
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(
            command_buffer,
            dispatch_width.div_ceil(8),
            extent.height.max(1).div_ceil(8),
            1,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_rt_indirect(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    rt_radiance_view: vk::ImageView,
    rt_denoise_scratch_view: vk::ImageView,
    rt_filtered_view: vk::ImageView,
    gbuffer_current: usize,
    gbuffer_previous: usize,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    indirect_buffer: vk::Buffer,
    indirect_offset: vk::DeviceSize,
) {
    bind_rt_compute_descriptors(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        targets,
        rt_radiance_view,
        rt_denoise_scratch_view,
        rt_filtered_view,
        gbuffer_current,
        gbuffer_previous,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch_indirect(command_buffer, indirect_buffer, indirect_offset);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_rt_single(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
) {
    bind_compute_and_push_rt_globals(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(command_buffer, 1, 1, 1);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_mesh_draw_commands(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_hiz: &VoxelHiZ,
    extent: vk::Extent2D,
    dynamic_offsets: [u32; 2],
    hiz_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    coarse_push_constants: &VoxelPushConstants,
    visible_count: u32,
    coarse_visible_count: u32,
    state_offset: vk::DeviceSize,
    heavy_state_offset: vk::DeviceSize,
    coarse_state_offset: vk::DeviceSize,
    indirect_word_offset: vk::DeviceSize,
    expanded_terrain: Option<GeometryDraw>,
    full_pipeline: vk::Pipeline,
    heavy_pipeline: vk::Pipeline,
    coarse_pipeline: vk::Pipeline,
) {
    let viewport = [vk::Viewport::default()
        .width(extent.width as f32)
        .height(extent.height as f32)
        .min_depth(0.0)
        .max_depth(1.0)];
    let scissor = [vk::Rect2D::default().extent(extent)];
    unsafe {
        device.cmd_set_viewport(command_buffer, 0, &viewport);
        device.cmd_set_scissor(command_buffer, 0, &scissor);
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    push_hiz_descriptors(
        command_buffer,
        vk::PipelineBindPoint::GRAPHICS,
        gpu.graphics_pipeline_layout,
        gpu,
        voxel_gpu,
        voxel_hiz,
        hiz_globals_offset,
    );
    unsafe {
        if visible_count > 0 {
            device.cmd_push_constants(
                command_buffer,
                gpu.graphics_pipeline_layout,
                gpu.geometry.kind().draw_shader_stages(),
                0,
                bytemuck::bytes_of(push_constants),
            );
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                full_pipeline,
            );
            gpu.geometry.record_draw(
                command_buffer,
                GeometryFamily::Terrain,
                expanded_terrain.unwrap_or(GeometryDraw::Indirect {
                    buffer: voxel_gpu.work_queue.handle,
                    offset: state_offset + indirect_word_offset,
                }),
            );
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                heavy_pipeline,
            );
            gpu.geometry.record_draw(
                command_buffer,
                GeometryFamily::HeavyMeshlets,
                GeometryDraw::Indirect {
                    buffer: voxel_gpu.heavy_queue_state.handle,
                    offset: heavy_state_offset + indirect_word_offset,
                },
            );
        }
        if coarse_visible_count > 0 {
            device.cmd_push_constants(
                command_buffer,
                gpu.graphics_pipeline_layout,
                gpu.geometry.kind().draw_shader_stages(),
                0,
                bytemuck::bytes_of(coarse_push_constants),
            );
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                coarse_pipeline,
            );
            gpu.geometry.record_draw(
                command_buffer,
                GeometryFamily::DistantTerrain,
                GeometryDraw::Indirect {
                    buffer: voxel_gpu.coarse_work_queue.handle,
                    offset: coarse_state_offset + indirect_word_offset,
                },
            );
        }
    }
}

pub(super) fn record_fluid_build_wq_pass(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    visible_count: u32,
    fluid_wq_offset: vk::DeviceSize,
) {
    let Some(fluid_gpu) = voxel_gpu.fluid_gpu.as_ref() else {
        return;
    };
    if visible_count == 0
        || voxel_gpu.fluid_build_wq_pipeline == vk::Pipeline::null()
        || voxel_gpu.fluid_finalize_wq_pipeline == vk::Pipeline::null()
    {
        return;
    }
    unsafe {
        device.cmd_fill_buffer(
            command_buffer,
            fluid_gpu.fluid_work_queue.handle,
            fluid_wq_offset,
            32,
            0,
        );
        let fill_barrier = [vk::BufferMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(
                vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
            )
            .buffer(fluid_gpu.fluid_work_queue.handle)
            .offset(fluid_wq_offset)
            .size(32)];
        device.cmd_pipeline_barrier2(
            command_buffer,
            &vk::DependencyInfo::default().buffer_memory_barriers(&fill_barrier),
        );
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [vk::WriteDescriptorSet::default()
            .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .buffer_info(&rt_globals_info)];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            voxel_gpu.fluid_build_wq_pipeline,
        );
        device.cmd_dispatch(command_buffer, visible_count, 1, 1);
        let build_barrier = [vk::BufferMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(
                vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE,
            )
            .buffer(fluid_gpu.fluid_work_queue.handle)
            .offset(fluid_wq_offset)
            .size(32)];
        device.cmd_pipeline_barrier2(
            command_buffer,
            &vk::DependencyInfo::default().buffer_memory_barriers(&build_barrier),
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            voxel_gpu.fluid_finalize_wq_pipeline,
        );
        device.cmd_dispatch(command_buffer, 1, 1, 1);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn bind_wboit_mesh_state(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    extent: vk::Extent2D,
    depth_view: vk::ImageView,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
) {
    let viewport = [vk::Viewport::default()
        .width(extent.width as f32)
        .height(extent.height as f32)
        .min_depth(0.0)
        .max_depth(1.0)];
    let scissor = [vk::Rect2D::default().extent(extent)];
    unsafe {
        device.cmd_set_viewport(command_buffer, 0, &viewport);
        device.cmd_set_scissor(command_buffer, 0, &scissor);
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(depth_view)
            .image_layout(vk::ImageLayout::DEPTH_READ_ONLY_OPTIMAL)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rt_globals_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            1,
            &writes,
        );
    }
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.graphics_pipeline_layout,
            gpu.geometry.kind().draw_shader_stages(),
            0,
            bytemuck::bytes_of(push_constants),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_cloud_layer(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    depth_view: vk::ImageView,
    cloud_view: vk::ImageView,
    cloud_extent: vk::Extent3D,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(depth_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let cloud_info = [vk::DescriptorImageInfo::default()
            .image_view(cloud_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_CLOUD_OUTPUT)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&cloud_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rt_globals_info),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(
            command_buffer,
            cloud_extent.width.div_ceil(CLOUD_GROUP_SIZE),
            cloud_extent.height.div_ceil(CLOUD_GROUP_SIZE),
            1,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_particles_update(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    particles: &ParticleFrame,
) {
    bind_compute_and_push_rt_globals(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    let (indirect_buffer, indirect_size) = particles.indirect;
    let shader_access = vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::SHADER_WRITE;
    let indirect_barrier = |source_stage, source_access, target_stage, target_access| {
        let barrier = [vk::BufferMemoryBarrier2::default()
            .src_stage_mask(source_stage)
            .src_access_mask(source_access)
            .dst_stage_mask(target_stage)
            .dst_access_mask(target_access)
            .buffer(indirect_buffer)
            .offset(0)
            .size(indirect_size)];
        unsafe {
            device.cmd_pipeline_barrier2(
                command_buffer,
                &vk::DependencyInfo::default().buffer_memory_barriers(&barrier),
            );
        }
    };
    indirect_barrier(
        vk::PipelineStageFlags2::COMPUTE_SHADER,
        shader_access,
        vk::PipelineStageFlags2::ALL_TRANSFER,
        vk::AccessFlags2::TRANSFER_WRITE,
    );
    unsafe {
        device.cmd_fill_buffer(command_buffer, indirect_buffer, 0, indirect_size, 0);
    }
    indirect_barrier(
        vk::PipelineStageFlags2::ALL_TRANSFER,
        vk::AccessFlags2::TRANSFER_WRITE,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
        shader_access,
    );
    unsafe {
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            particles.update_pipeline,
        );
        device.cmd_dispatch(command_buffer, particles.update_groups, 1, 1);
    }
    indirect_barrier(
        vk::PipelineStageFlags2::COMPUTE_SHADER,
        shader_access,
        vk::PipelineStageFlags2::COMPUTE_SHADER,
        shader_access,
    );
    unsafe {
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            particles.finalize_pipeline,
        );
        device.cmd_dispatch(command_buffer, 1, 1, 1);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_particles_draw(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    extent: vk::Extent2D,
    depth_view: vk::ImageView,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    particles: &ParticleFrame,
) {
    bind_wboit_mesh_state(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        extent,
        depth_view,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            particles.draw_pipeline,
        );
        gpu.geometry.record_draw(
            command_buffer,
            GeometryFamily::Particles,
            GeometryDraw::Indirect {
                buffer: particles.indirect.0,
                offset: 0,
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_fluid_pass(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    extent: vk::Extent2D,
    depth_view: vk::ImageView,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    _visible_count: u32,
    macro_tile_count: u32,
    active_meso_slots: u32,
    fluid_wq_offset: vk::DeviceSize,
) {
    let Some(fluid_gpu) = voxel_gpu.fluid_gpu.as_ref() else {
        return;
    };
    bind_wboit_mesh_state(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        extent,
        depth_view,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        if macro_tile_count > 0 && voxel_gpu.fluid_macro_mesh_pipeline != vk::Pipeline::null() {
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                voxel_gpu.fluid_macro_mesh_pipeline,
            );
            let fine_group_count = FLUID_MACRO_FINE_GRID_SIDE
                * FLUID_MACRO_FINE_GRID_SIDE
                * FLUID_MACRO_GROUPS_PER_CHUNK;
            gpu.geometry.record_draw(
                command_buffer,
                GeometryFamily::FluidMacro,
                GeometryDraw::Groups(macro_tile_count + fine_group_count),
            );
        }
        let river_fall_blocks = fluid_gpu.river_fall_block_count();
        if river_fall_blocks > 0 && voxel_gpu.fluid_river_fall_pipeline != vk::Pipeline::null() {
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                voxel_gpu.fluid_river_fall_pipeline,
            );
            gpu.geometry.record_draw(
                command_buffer,
                GeometryFamily::RiverFalls,
                GeometryDraw::Groups(river_fall_blocks),
            );
        }
        if active_meso_slots > 0 && voxel_gpu.fluid_meso_mesh_pipeline != vk::Pipeline::null() {
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                voxel_gpu.fluid_meso_mesh_pipeline,
            );
            gpu.geometry.record_draw(
                command_buffer,
                GeometryFamily::FluidSurface,
                GeometryDraw::Indirect {
                    buffer: fluid_gpu.fluid_work_queue.handle,
                    offset: fluid_wq_offset + 8,
                },
            );
        }
        if voxel_gpu.fluid_micro_mesh_pipeline != vk::Pipeline::null() {
            device.cmd_bind_pipeline(
                command_buffer,
                vk::PipelineBindPoint::GRAPHICS,
                voxel_gpu.fluid_micro_mesh_pipeline,
            );
            gpu.geometry.record_draw(
                command_buffer,
                GeometryFamily::FluidDroplets,
                GeometryDraw::Indirect {
                    buffer: fluid_gpu.micro_particle_state.handle,
                    offset: 4,
                },
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_translucent_pass(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    extent: vk::Extent2D,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    visible_count: u32,
    state_offset: vk::DeviceSize,
    heavy_state_offset: vk::DeviceSize,
) {
    if visible_count == 0 {
        return;
    }
    let viewport = [vk::Viewport::default()
        .width(extent.width as f32)
        .height(extent.height as f32)
        .min_depth(0.0)
        .max_depth(1.0)];
    let scissor = [vk::Rect2D::default().extent(extent)];
    unsafe {
        device.cmd_set_viewport(command_buffer, 0, &viewport);
        device.cmd_set_scissor(command_buffer, 0, &scissor);
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [vk::WriteDescriptorSet::default()
            .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .buffer_info(&rt_globals_info)];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            1,
            &writes,
        );
    }
    let indirect_offset = (WORK_QUEUE_INDIRECT_X_WORD * 4) as vk::DeviceSize;
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.graphics_pipeline_layout,
            gpu.geometry.kind().draw_shader_stages(),
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            voxel_gpu.translucent_mesh_pipeline,
        );
        gpu.geometry.record_draw(
            command_buffer,
            GeometryFamily::Terrain,
            GeometryDraw::Indirect {
                buffer: voxel_gpu.work_queue.handle,
                offset: state_offset + indirect_offset,
            },
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            voxel_gpu.translucent_heavy_mesh_pipeline,
        );
        gpu.geometry.record_draw(
            command_buffer,
            GeometryFamily::HeavyMeshlets,
            GeometryDraw::Indirect {
                buffer: voxel_gpu.heavy_queue_state.handle,
                offset: heavy_state_offset + indirect_offset,
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record_upscale_blit(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    source_image: vk::Image,
    source_extent: vk::Extent2D,
    destination_image: vk::Image,
    destination_extent: vk::Extent2D,
) {
    let color_layer = vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1);
    let corner = |extent: vk::Extent2D| vk::Offset3D {
        x: extent.width as i32,
        y: extent.height as i32,
        z: 1,
    };
    let regions = [vk::ImageBlit2::default()
        .src_subresource(color_layer)
        .src_offsets([vk::Offset3D::default(), corner(source_extent)])
        .dst_subresource(color_layer)
        .dst_offsets([vk::Offset3D::default(), corner(destination_extent)])];
    let blit_info = vk::BlitImageInfo2::default()
        .src_image(source_image)
        .src_image_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
        .dst_image(destination_image)
        .dst_image_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
        .regions(&regions)
        .filter(vk::Filter::LINEAR);
    unsafe { device.cmd_blit_image2(command_buffer, &blit_info) };
}

pub(super) fn record_composite_pass(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    filtered_view: vk::ImageView,
    direct_filtered_view: vk::ImageView,
    sun_shadow_view: vk::ImageView,
    oit_accum_view: vk::ImageView,
    oit_reveal_view: vk::ImageView,
    cloud_view: vk::ImageView,
    gbuffer_current: usize,
    extent: vk::Extent2D,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    composite_variant: usize,
) {
    let viewport = [vk::Viewport::default()
        .width(extent.width as f32)
        .height(extent.height as f32)
        .min_depth(0.0)
        .max_depth(1.0)];
    let scissor = [vk::Rect2D::default().extent(extent)];
    unsafe {
        device.cmd_set_viewport(command_buffer, 0, &viewport);
        device.cmd_set_scissor(command_buffer, 0, &scissor);
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let albedo_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.albedo_roughness.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let filtered_out_info = [vk::DescriptorImageInfo::default()
            .image_view(filtered_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let direct_filtered_info = [vk::DescriptorImageInfo::default()
            .image_view(direct_filtered_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let sun_shadow_info = [vk::DescriptorImageInfo::default()
            .image_view(sun_shadow_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let oit_accum_info = [vk::DescriptorImageInfo::default()
            .image_view(oit_accum_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let oit_reveal_info = [vk::DescriptorImageInfo::default()
            .image_view(oit_reveal_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let cloud_info = [vk::DescriptorImageInfo::default()
            .image_view(cloud_view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&albedo_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_FILTERED_OUT)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&filtered_out_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DIRECT_FILTERED)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&direct_filtered_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_HISTORY_B)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&sun_shadow_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rt_globals_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_OIT_ACCUM)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&oit_accum_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_OIT_REVEAL)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&oit_reveal_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_CLOUD_IMAGE)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&cloud_info),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            gpu.graphics_pipeline_layout,
            1,
            &writes,
        );
    }
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.graphics_pipeline_layout,
            gpu.geometry.kind().draw_shader_stages(),
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::GRAPHICS,
            voxel_gpu.composite_pipelines[composite_variant.min(3)],
        );
        device.cmd_draw(command_buffer, 3, 1, 0, 0);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_sun_shadow_trace(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    voxel_rt: &VoxelRt,
    targets: &RenderTargets,
    sun_shadow_view: vk::ImageView,
    gbuffer_current: usize,
    half_extent: vk::Extent2D,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let sun_shadow_info = [vk::DescriptorImageInfo::default()
            .image_view(sun_shadow_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let rt_globals_info = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_HISTORY_B)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&sun_shadow_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rt_globals_info),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
    unsafe {
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
        device.cmd_bind_pipeline(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            voxel_rt.sun_shadow_pipeline,
        );
        device.cmd_dispatch(
            command_buffer,
            half_extent.width.div_ceil(8),
            half_extent.height.div_ceil(8),
            1,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_sc_mark(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    targets: &RenderTargets,
    gbuffer_current: usize,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    extent: vk::Extent2D,
) {
    unsafe {
        device.cmd_bind_descriptor_sets(
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            0,
            &[voxel_gpu.descriptor_set],
            &dynamic_offsets,
        );
        device.cmd_push_constants(
            command_buffer,
            gpu.compute_pipeline_layout,
            vk::ShaderStageFlags::COMPUTE,
            0,
            bytemuck::bytes_of(push_constants),
        );
    }
    if let Some(push_loader) = gpu.push_descriptor_loader.as_ref() {
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.depth_buffer[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let guide_info = [vk::DescriptorImageInfo::default()
            .image_view(targets.guide_normal_block[gbuffer_current].view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let rtg = [vk::DescriptorBufferInfo::default()
            .buffer(voxel_gpu.rt_globals_ubo.handle)
            .offset(rt_globals_offset)
            .range(size_of::<RtGlobals>() as vk::DeviceSize)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_DEPTH)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&depth_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&guide_info),
            vk::WriteDescriptorSet::default()
                .dst_binding(FRAME_PUSH_BINDING_RT_GLOBALS)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&rtg),
        ];
        push_descriptors(
            push_loader,
            command_buffer,
            vk::PipelineBindPoint::COMPUTE,
            gpu.compute_pipeline_layout,
            1,
            &writes,
        );
    }
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(
            command_buffer,
            extent.width.max(1).div_ceil(2).div_ceil(8),
            extent.height.max(1).div_ceil(2).div_ceil(8),
            1,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_sc_compute(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    group_x: u32,
    group_y: u32,
    group_z: u32,
) {
    bind_compute_and_push_rt_globals(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch(command_buffer, group_x, group_y, group_z);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_sc_indirect(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    gpu: &GpuContext,
    voxel_gpu: &VoxelGpu,
    dynamic_offsets: [u32; 2],
    rt_globals_offset: vk::DeviceSize,
    push_constants: &VoxelPushConstants,
    pipeline: vk::Pipeline,
    indirect_buffer: vk::Buffer,
    indirect_offset: vk::DeviceSize,
) {
    bind_compute_and_push_rt_globals(
        device,
        command_buffer,
        gpu,
        voxel_gpu,
        dynamic_offsets,
        rt_globals_offset,
        push_constants,
    );
    unsafe {
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
        device.cmd_dispatch_indirect(command_buffer, indirect_buffer, indirect_offset);
    }
}
