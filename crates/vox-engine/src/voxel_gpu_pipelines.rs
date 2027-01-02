use std::ffi::CStr;
use std::fs;
use std::path::Path;

use ash::vk;
use tracing::info;

use crate::config::Config;
use crate::geometry_pipeline::{GeometryFamily, GeometryPipelineDescription, GeometryTarget};
use crate::job_system::JobSystem;
use crate::slang_linker::{WorldgenEntryPoint, WorldgenLinkOutput};
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_types::DESCRIPTOR_SET_BINDING_COUNT;
use crate::vulkan::GpuContext;

pub const RT_GUIDE_NORMAL_BLOCK_FORMAT: vk::Format = vk::Format::R32_UINT;
pub const RT_ALBEDO_ROUGHNESS_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
pub const RT_OIT_ACCUM_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
pub const RT_OIT_REVEAL_FORMAT: vk::Format = vk::Format::R8_UNORM;
const GEOMETRY_MODE_CONSTANT: u32 = 0;
const TRANSLUCENT_PASS_CONSTANT: u32 = 2;
const SECOND_PHASE_SPECIALIZATION: [(u32, u32); 1] = [(GEOMETRY_MODE_CONSTANT, 1)];
const TRANSLUCENT_SPECIALIZATION: [(u32, u32); 2] =
    [(GEOMETRY_MODE_CONSTANT, 0), (TRANSLUCENT_PASS_CONSTANT, 1)];

pub(crate) fn init_pipelines_and_descriptors(
    gpu: &GpuContext,
    config: &Config,
    swapchain_format: vk::Format,
    shader_dir: &Path,
    linked_worldgen: &WorldgenLinkOutput,
    voxel_gpu: &mut VoxelGpu,
    job_system: &JobSystem,
) -> ash::prelude::VkResult<()> {
    voxel_gpu.shader_module = load_shader_module(&gpu.device, &shader_dir.join("voxel.spv"))?;
    for entry_point in WorldgenEntryPoint::ALL {
        voxel_gpu.worldgen_shader_modules[entry_point as usize] =
            create_shader_module_from_bytes(&gpu.device, linked_worldgen.spirv(entry_point))?;
    }
    voxel_gpu.edit_shader_module = load_shader_module(&gpu.device, &shader_dir.join("edit.spv"))?;
    voxel_gpu.render_shader_module =
        load_shader_module(&gpu.device, &shader_dir.join("render.spv"))?;
    voxel_gpu.heavy_shader_module = load_shader_module(&gpu.device, &shader_dir.join("heavy.spv"))?;
    voxel_gpu.lod_shader_module = load_shader_module(&gpu.device, &shader_dir.join("lod.spv"))?;
    voxel_gpu.light_shader_module = load_shader_module(&gpu.device, &shader_dir.join("light.spv"))?;

    voxel_gpu.worldgen_columns_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.worldgen_shader_modules[WorldgenEntryPoint::Columns2d as usize],
        c"worldgen_columns_2d",
    )?;
    voxel_gpu.generation_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.worldgen_shader_modules[WorldgenEntryPoint::GenerateVoxels as usize],
        c"generate_voxels",
    )?;
    voxel_gpu.decorate_underground_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.worldgen_shader_modules[WorldgenEntryPoint::DecorateUnderground as usize],
        c"decorate_underground",
    )?;
    voxel_gpu.generate_ores_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.worldgen_shader_modules[WorldgenEntryPoint::GenerateOres as usize],
        c"generate_ores",
    )?;
    voxel_gpu.worldgen_probe_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.worldgen_shader_modules[WorldgenEntryPoint::ProbeColumns as usize],
        c"probe_worldgen_columns",
    )?;
    if let Some(vegetation) = &mut voxel_gpu.vegetation {
        vegetation.compile_pipeline(
            gpu,
            voxel_gpu.worldgen_shader_modules[WorldgenEntryPoint::VegetationCandidates as usize],
            job_system,
        );
    }
    voxel_gpu.packing_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.shader_module, c"pack_chunk")?;
    voxel_gpu.stamp_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.shader_module, c"stamp_chunk_voxels")?;
    voxel_gpu.export_mirror_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.shader_module, c"export_mirror")?;
    voxel_gpu.edit_pipeline = create_compute_pipeline(gpu, voxel_gpu.edit_shader_module, c"main")?;

    voxel_gpu.build_work_queue_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.render_shader_module, c"build_work_queue")?;
    voxel_gpu.finalize_work_queue_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.render_shader_module, c"finalize_work_queue")?;
    voxel_gpu.build_work_queue_p2_chunks_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.render_shader_module,
        c"build_work_queue_p2_chunks",
    )?;
    voxel_gpu.build_work_queue_p2_bricks_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.render_shader_module,
        c"build_work_queue_p2_bricks",
    )?;
    voxel_gpu.finalize_work_queue_p2_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.render_shader_module,
        c"finalize_work_queue_p2",
    )?;

    voxel_gpu.build_heavy_queue_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.heavy_shader_module, c"build_heavy_queue")?;
    voxel_gpu.finalize_heavy_queue_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.heavy_shader_module, c"finalize_heavy_queue")?;
    voxel_gpu.build_heavy_queue_p2_chunks_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.heavy_shader_module,
        c"build_heavy_queue_p2_chunks",
    )?;
    voxel_gpu.build_heavy_queue_p2_items_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.heavy_shader_module,
        c"build_heavy_queue_p2_items",
    )?;
    voxel_gpu.finalize_heavy_queue_p2_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.heavy_shader_module,
        c"finalize_heavy_queue_p2",
    )?;

    voxel_gpu.lod_generate_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.worldgen_shader_modules[WorldgenEntryPoint::LodGenerate as usize],
        c"lod_generate",
    )?;
    voxel_gpu.coarse_stamp_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.lod_shader_module, c"lod_stamp_cells")?;
    voxel_gpu.coarse_build_queue_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.lod_shader_module, c"build_coarse_work_queue")?;
    voxel_gpu.coarse_finalize_queue_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.lod_shader_module,
        c"finalize_coarse_work_queue",
    )?;
    voxel_gpu.coarse_build_queue_p2_chunks_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.lod_shader_module,
        c"build_coarse_work_queue_p2_chunks",
    )?;
    voxel_gpu.coarse_build_queue_p2_regions_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.lod_shader_module,
        c"build_coarse_work_queue_p2_regions",
    )?;
    voxel_gpu.coarse_finalize_queue_p2_pipeline = create_compute_pipeline(
        gpu,
        voxel_gpu.lod_shader_module,
        c"finalize_coarse_work_queue_p2",
    )?;

    voxel_gpu.light_seed_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.light_shader_module, c"light_seed")?;
    voxel_gpu.light_propagate_pipeline =
        create_compute_pipeline(gpu, voxel_gpu.light_shader_module, c"light_propagate")?;

    let create_geometry = |description: GeometryPipelineDescription| {
        gpu.geometry.create_pipeline(gpu, shader_dir, &description)
    };
    let opaque_description = GeometryPipelineDescription {
        family: GeometryFamily::Terrain,
        specialization: &[],
        fragment_module: voxel_gpu.render_shader_module,
        fragment_entry: c"shade_voxel",
        layout: gpu.graphics_pipeline_layout,
        target: GeometryTarget::GBuffer,
        cull_mode: vk::CullModeFlags::NONE,
    };
    let heavy_description = GeometryPipelineDescription {
        family: GeometryFamily::HeavyMeshlets,
        ..opaque_description
    };
    let coarse_description = GeometryPipelineDescription {
        family: GeometryFamily::DistantTerrain,
        cull_mode: vk::CullModeFlags::BACK,
        ..opaque_description
    };
    voxel_gpu.mesh_pipeline = create_geometry(opaque_description)?;
    voxel_gpu.mesh_p2_pipeline = create_geometry(GeometryPipelineDescription {
        specialization: &SECOND_PHASE_SPECIALIZATION,
        ..opaque_description
    })?;
    voxel_gpu.heavy_mesh_pipeline = create_geometry(heavy_description)?;
    voxel_gpu.heavy_mesh_p2_pipeline = create_geometry(GeometryPipelineDescription {
        specialization: &SECOND_PHASE_SPECIALIZATION,
        ..heavy_description
    })?;
    voxel_gpu.coarse_mesh_pipeline = create_geometry(coarse_description)?;
    voxel_gpu.coarse_mesh_p2_pipeline = create_geometry(GeometryPipelineDescription {
        specialization: &SECOND_PHASE_SPECIALIZATION,
        ..coarse_description
    })?;
    let translucent_description = GeometryPipelineDescription {
        specialization: &TRANSLUCENT_SPECIALIZATION,
        fragment_entry: c"shade_translucent",
        target: GeometryTarget::Translucent,
        ..opaque_description
    };
    voxel_gpu.translucent_mesh_pipeline = create_geometry(translucent_description)?;
    voxel_gpu.translucent_heavy_mesh_pipeline = create_geometry(GeometryPipelineDescription {
        family: GeometryFamily::HeavyMeshlets,
        ..translucent_description
    })?;

    for variant in 0..4 {
        voxel_gpu.composite_pipelines[variant] = create_composite_pipeline(
            gpu,
            voxel_gpu.render_shader_module,
            swapchain_format,
            variant as u32,
        )?;
    }

    let mob_proxy_path = shader_dir.join("mob_proxy.spv");
    voxel_gpu.mob_proxy_shader_module = load_shader_module(&gpu.device, &mob_proxy_path)?;
    let mob_push_range = [vk::PushConstantRange::default()
        .stage_flags(gpu.geometry.kind().draw_shader_stages())
        .offset(0)
        .size(std::mem::size_of::<crate::voxel_types::MobProxyPushConstants>() as u32)];
    let mob_layout_info =
        vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&mob_push_range);
    voxel_gpu.mob_proxy_pipeline_layout =
        unsafe { gpu.device.create_pipeline_layout(&mob_layout_info, None)? };
    voxel_gpu.mob_proxy_pipeline = create_geometry(GeometryPipelineDescription {
        family: GeometryFamily::MobProxies,
        fragment_module: voxel_gpu.mob_proxy_shader_module,
        fragment_entry: c"shade_mob_proxy",
        layout: voxel_gpu.mob_proxy_pipeline_layout,
        ..opaque_description
    })?;

    let mob_render_path = shader_dir.join("mob_render.spv");
    if mob_render_path.exists() {
        voxel_gpu.mob_render_shader_module = load_shader_module(&gpu.device, &mob_render_path)?;
        let mob_render_push_range = [vk::PushConstantRange::default()
            .stage_flags(
                vk::ShaderStageFlags::COMPUTE | gpu.geometry.kind().draw_shader_stages(),
            )
            .offset(0)
            .size(std::mem::size_of::<crate::voxel_types::MobPushConstants>() as u32)];
        let mob_render_layout_info =
            vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&mob_render_push_range);
        voxel_gpu.mob_pipeline_layout = unsafe {
            gpu.device
                .create_pipeline_layout(&mob_render_layout_info, None)?
        };
        let cull_stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(voxel_gpu.mob_render_shader_module)
            .name(c"mob_cull");
        let cull_info = vk::ComputePipelineCreateInfo::default()
            .stage(cull_stage)
            .layout(voxel_gpu.mob_pipeline_layout);
        voxel_gpu.mob_cull_pipeline = unsafe {
            gpu.device
                .create_compute_pipelines(gpu.pipeline_cache.handle, &[cull_info], None)
                .map_err(|(_, err)| err)?[0]
        };
        voxel_gpu.mob_mesh_pipeline = create_geometry(GeometryPipelineDescription {
            family: GeometryFamily::MobMeshlets,
            fragment_module: voxel_gpu.mob_render_shader_module,
            fragment_entry: c"shade_mob_meshlet",
            layout: voxel_gpu.mob_pipeline_layout,
            ..opaque_description
        })?;
    }

    if config.fluids_enabled {
        let fluid_render_path = shader_dir.join("fluid_render.spv");
        if fluid_render_path.exists() {
            voxel_gpu.fluid_render_shader_module =
                load_shader_module(&gpu.device, &fluid_render_path)?;
            let create_compute = |entry: &std::ffi::CStr| -> ash::prelude::VkResult<vk::Pipeline> {
                let stage = vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::COMPUTE)
                    .module(voxel_gpu.fluid_render_shader_module)
                    .name(entry);
                let info = vk::ComputePipelineCreateInfo::default()
                    .stage(stage)
                    .layout(gpu.compute_pipeline_layout);
                unsafe {
                    gpu.device
                        .create_compute_pipelines(gpu.pipeline_cache.handle, &[info], None)
                        .map_err(|(_, err)| err)
                        .map(|list| list[0])
                }
            };
            voxel_gpu.fluid_build_wq_pipeline = create_compute(c"build_fluid_work_queue")?;
            voxel_gpu.fluid_finalize_wq_pipeline = create_compute(c"finalize_fluid_work_queue")?;
            voxel_gpu.fluid_coarse_build_wq_pipeline =
                create_compute(c"build_coarse_fluid_work_queue")?;
            voxel_gpu.fluid_coarse_finalize_wq_pipeline =
                create_compute(c"finalize_coarse_fluid_work_queue")?;
            let fluid_description = GeometryPipelineDescription {
                family: GeometryFamily::FluidSurface,
                fragment_module: voxel_gpu.fluid_render_shader_module,
                fragment_entry: c"shade_fluid",
                target: GeometryTarget::Translucent,
                ..opaque_description
            };
            voxel_gpu.fluid_meso_mesh_pipeline = create_geometry(fluid_description)?;
            voxel_gpu.fluid_macro_mesh_pipeline = create_geometry(GeometryPipelineDescription {
                family: GeometryFamily::FluidMacro,
                ..fluid_description
            })?;
            voxel_gpu.fluid_river_fall_pipeline = create_geometry(GeometryPipelineDescription {
                family: GeometryFamily::RiverFalls,
                fragment_entry: c"shade_river_fall",
                ..fluid_description
            })?;
            voxel_gpu.fluid_coarse_mesh_pipeline = create_geometry(GeometryPipelineDescription {
                family: GeometryFamily::DistantFluid,
                ..fluid_description
            })?;
        }
        let fluid_particles_path = shader_dir.join("fluid_particles.spv");
        if fluid_particles_path.exists() {
            voxel_gpu.fluid_particles_shader_module =
                load_shader_module(&gpu.device, &fluid_particles_path)?;
            let step_stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(voxel_gpu.fluid_particles_shader_module)
                .name(c"fluid_micro_step");
            let step_info = vk::ComputePipelineCreateInfo::default()
                .stage(step_stage)
                .layout(gpu.compute_pipeline_layout);
            voxel_gpu.fluid_micro_step_pipeline = unsafe {
                gpu.device
                    .create_compute_pipelines(gpu.pipeline_cache.handle, &[step_info], None)
                    .map_err(|(_, err)| err)?[0]
            };
            voxel_gpu.fluid_micro_mesh_pipeline = create_geometry(GeometryPipelineDescription {
                family: GeometryFamily::FluidDroplets,
                fragment_module: voxel_gpu.fluid_particles_shader_module,
                fragment_entry: c"fluid_micro_fragment",
                target: GeometryTarget::Translucent,
                ..opaque_description
            })?;
        }
    }

    let subvoxel_path = shader_dir.join("subvoxel.spv");
    if subvoxel_path.exists() {
        voxel_gpu.subvoxel_shader_module = load_shader_module(&gpu.device, &subvoxel_path)?;
        voxel_gpu.subvoxel_cull_reset_pipeline = create_compute_pipeline(
            gpu,
            voxel_gpu.subvoxel_shader_module,
            c"subvoxel_cull_reset",
        )?;
        voxel_gpu.subvoxel_cull_pipeline = create_compute_pipeline(
            gpu,
            voxel_gpu.subvoxel_shader_module,
            c"subvoxel_cull",
        )?;
        voxel_gpu.subvoxel_cull_finalize_pipeline = create_compute_pipeline(
            gpu,
            voxel_gpu.subvoxel_shader_module,
            c"subvoxel_cull_finalize",
        )?;
        voxel_gpu.subvoxel_hash_clear_pipeline = create_compute_pipeline(
            gpu,
            voxel_gpu.subvoxel_shader_module,
            c"subvoxel_hash_clear",
        )?;
        voxel_gpu.subvoxel_hash_build_pipeline = create_compute_pipeline(
            gpu,
            voxel_gpu.subvoxel_shader_module,
            c"subvoxel_hash_build",
        )?;
        let subvoxel_description = GeometryPipelineDescription {
            family: GeometryFamily::Subvoxels,
            fragment_module: voxel_gpu.subvoxel_shader_module,
            ..opaque_description
        };
        voxel_gpu.subvoxel_opaque_outside_pipeline = create_geometry(GeometryPipelineDescription {
            specialization: &[(GEOMETRY_MODE_CONSTANT, 0)],
            fragment_entry: c"shade_subvoxel_opaque_outside",
            cull_mode: vk::CullModeFlags::BACK,
            ..subvoxel_description
        })?;
        voxel_gpu.subvoxel_opaque_inside_pipeline = create_geometry(GeometryPipelineDescription {
            specialization: &[(GEOMETRY_MODE_CONSTANT, 1)],
            fragment_entry: c"shade_subvoxel_opaque_inside",
            cull_mode: vk::CullModeFlags::FRONT,
            ..subvoxel_description
        })?;
        voxel_gpu.subvoxel_translucent_pipeline = create_geometry(GeometryPipelineDescription {
            specialization: &[(GEOMETRY_MODE_CONSTANT, 2)],
            fragment_entry: c"shade_subvoxel_translucent",
            target: GeometryTarget::TranslucentWithoutDepth,
            cull_mode: vk::CullModeFlags::FRONT,
            ..subvoxel_description
        })?;
    }

    create_and_update_descriptor_set(gpu, config, voxel_gpu)?;
    info!("Pipelines e descriptor set do voxel engine criados");
    Ok(())
}

pub(crate) fn create_composite_pipeline(
    gpu: &GpuContext,
    render_shader_module: vk::ShaderModule,
    swapchain_format: vk::Format,
    variant: u32,
) -> ash::prelude::VkResult<vk::Pipeline> {
    let variant_bytes = variant.to_ne_bytes();
    let variant_map = [vk::SpecializationMapEntry::default()
        .constant_id(1)
        .offset(0)
        .size(std::mem::size_of::<u32>())];
    let variant_spec = vk::SpecializationInfo::default()
        .map_entries(&variant_map)
        .data(&variant_bytes);
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(render_shader_module)
            .name(c"composite_vertex"),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(render_shader_module)
            .name(c"composite_image")
            .specialization_info(&variant_spec),
    ];
    let color_formats = [swapchain_format];
    let mut rendering_info =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic_state =
        vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let blend_attachments = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend =
        vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);

    let pipeline_info = vk::GraphicsPipelineCreateInfo::default()
        .push_next(&mut rendering_info)
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&rasterization)
        .multisample_state(&multisample)
        .color_blend_state(&color_blend)
        .dynamic_state(&dynamic_state)
        .layout(gpu.graphics_pipeline_layout);

    create_graphics_pipeline(gpu, &pipeline_info)
}

pub(crate) fn create_shader_module_from_bytes(
    device: &ash::Device,
    bytes: &[u8],
) -> ash::prelude::VkResult<vk::ShaderModule> {
    assert!(
        bytes.len().is_multiple_of(4),
        "SPIR-V deve ser multiplo de 4 bytes"
    );
    let words: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect();
    let create_info = vk::ShaderModuleCreateInfo::default().code(&words);
    unsafe { device.create_shader_module(&create_info, None) }
}

pub(crate) fn load_shader_module(
    device: &ash::Device,
    path: &Path,
) -> ash::prelude::VkResult<vk::ShaderModule> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::error!("falha ao ler shader SPIR-V '{}': {}", path.display(), err);
            return Err(vk::Result::ERROR_INITIALIZATION_FAILED);
        }
    };
    if !bytes.len().is_multiple_of(4) {
        tracing::error!(
            "SPIR-V invalido (tamanho {} nao multiplo de 4) em '{}'",
            bytes.len(),
            path.display()
        );
        return Err(vk::Result::ERROR_INITIALIZATION_FAILED);
    }
    let words: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect();
    let create_info = vk::ShaderModuleCreateInfo::default().code(&words);
    unsafe { device.create_shader_module(&create_info, None) }
}

pub(crate) fn create_compute_pipeline(
    gpu: &GpuContext,
    shader_module: vk::ShaderModule,
    entry_point: &CStr,
) -> ash::prelude::VkResult<vk::Pipeline> {
    create_device_compute_pipeline(
        &gpu.device,
        gpu.pipeline_cache.handle,
        gpu.compute_pipeline_layout,
        shader_module,
        entry_point,
    )
}

pub(crate) fn create_device_compute_pipeline(
    device: &ash::Device,
    pipeline_cache: vk::PipelineCache,
    layout: vk::PipelineLayout,
    shader_module: vk::ShaderModule,
    entry_point: &CStr,
) -> ash::prelude::VkResult<vk::Pipeline> {
    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::COMPUTE)
        .module(shader_module)
        .name(entry_point);
    let create_info = vk::ComputePipelineCreateInfo::default()
        .stage(stage)
        .layout(layout);
    let pipelines = unsafe {
        device
            .create_compute_pipelines(pipeline_cache, &[create_info], None)
            .map_err(|(_, create_error)| create_error)?
    };
    Ok(pipelines[0])
}

fn create_and_update_descriptor_set(
    gpu: &GpuContext,
    config: &Config,
    voxel_gpu: &mut VoxelGpu,
) -> ash::prelude::VkResult<()> {
    let pool_sizes = [
        vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(DESCRIPTOR_SET_BINDING_COUNT as u32),
        vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(2),
        vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
            .descriptor_count(2),
    ];
    let pool_info = vk::DescriptorPoolCreateInfo::default()
        .pool_sizes(&pool_sizes)
        .max_sets(1);
    voxel_gpu.descriptor_pool = unsafe { gpu.device.create_descriptor_pool(&pool_info, None)? };

    let set_layouts = [gpu.voxel_set_layout];
    let allocate_info = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(voxel_gpu.descriptor_pool)
        .set_layouts(&set_layouts);
    voxel_gpu.descriptor_set = unsafe { gpu.device.allocate_descriptor_sets(&allocate_info)? }[0];
    update_descriptor_set(gpu, config, voxel_gpu);
    Ok(())
}

pub(crate) fn update_descriptor_set(gpu: &GpuContext, config: &Config, voxel_gpu: &VoxelGpu) {

    let light_pool_handle = if config.legacy_block_light {
        voxel_gpu.light_pool.handle
    } else {
        voxel_gpu.dummy_buffer.handle
    };
    let light_jobs_handle = if config.legacy_block_light {
        voxel_gpu.light_jobs.handle
    } else {
        voxel_gpu.dummy_buffer.handle
    };

    let mut binding_buffers = [voxel_gpu.dummy_buffer.handle; DESCRIPTOR_SET_BINDING_COUNT];
    binding_buffers[0] = voxel_gpu.scratch.handle;
    binding_buffers[1] = voxel_gpu.generation_jobs.handle;
    binding_buffers[2] = voxel_gpu.occupancy_pool.handle;
    binding_buffers[3] = voxel_gpu.material_plane_pool.handle;
    binding_buffers[4] = voxel_gpu.chunk_headers.handle;
    binding_buffers[6] = voxel_gpu.visible_chunks.handle;
    binding_buffers[7] = voxel_gpu.block_registry.handle;
    binding_buffers[10] = voxel_gpu.mesh_templates.handle;
    binding_buffers[11] = voxel_gpu.template_vertices.handle;
    binding_buffers[12] = voxel_gpu.template_triangles.handle;
    binding_buffers[13] = voxel_gpu.edit_jobs.handle;
    binding_buffers[14] = voxel_gpu.voxel_edits.handle;
    binding_buffers[15] = voxel_gpu.edit_results.handle;
    binding_buffers[16] = voxel_gpu.mirror_export_ring.handle;
    binding_buffers[17] = voxel_gpu.work_queue.handle;
    binding_buffers[18] = voxel_gpu.chunk_result_flags.handle;
    binding_buffers[19] = voxel_gpu.template_uvs.handle;
    binding_buffers[20] = voxel_gpu.mirror_heightmap_ring.handle;
    binding_buffers[21] = voxel_gpu.target_highlight_ubo.handle;
    binding_buffers[22] = voxel_gpu.biome_definitions.handle;
    binding_buffers[23] = voxel_gpu.biome_noise_layers.handle;
    binding_buffers[24] = voxel_gpu.biome_globals.handle;
    binding_buffers[26] = voxel_gpu.chunk_grid.handle;
    binding_buffers[27] = light_pool_handle;
    binding_buffers[28] = light_jobs_handle;
    binding_buffers[29] = voxel_gpu.heavy_templates.handle;
    binding_buffers[30] = voxel_gpu.template_meshlets.handle;
    binding_buffers[31] = voxel_gpu.heavy_queue_state.handle;
    binding_buffers[32] = voxel_gpu.heavy_queue_items.handle;
    binding_buffers[33] = voxel_gpu.template_colors.handle;
    binding_buffers[34] = voxel_gpu.coarse_generation_jobs.handle;
    binding_buffers[35] = voxel_gpu.coarse_occupancy_pool.handle;
    binding_buffers[36] = voxel_gpu.coarse_material_pool.handle;
    binding_buffers[37] = voxel_gpu.coarse_chunk_headers.handle;
    binding_buffers[38] = voxel_gpu.coarse_visible_chunks.handle;
    binding_buffers[39] = voxel_gpu.coarse_work_queue.handle;
    binding_buffers[40] = voxel_gpu.light_emitter_definitions.handle;
    binding_buffers[41] = voxel_gpu.chunk_emitter_masks.handle;
    binding_buffers[42] = voxel_gpu.sparse_template_descriptors.handle;
    binding_buffers[43] = voxel_gpu.sparse_bitmasks.handle;
    binding_buffers[44] = voxel_gpu.sparse_palettes.handle;
    binding_buffers[45] = voxel_gpu.sparse_color_indices.handle;
    binding_buffers[46] = voxel_gpu.full_stamp_jobs.handle;
    binding_buffers[47] = voxel_gpu.full_stamp_edits.handle;
    binding_buffers[48] = voxel_gpu.coarse_stamp_jobs.handle;
    binding_buffers[49] = voxel_gpu.coarse_stamp_cells.handle;
    binding_buffers[50] = voxel_gpu.worldgen_probe_globals.handle;
    if let Some(vegetation) = &voxel_gpu.vegetation {
        binding_buffers[51] = vegetation.globals.handle;
    }
    binding_buffers[52] = voxel_gpu.underground.globals.handle;

    let mut buffer_infos = [vk::DescriptorBufferInfo::default(); DESCRIPTOR_SET_BINDING_COUNT];
    for (index, &buffer_handle) in binding_buffers.iter().enumerate() {
        buffer_infos[index] = vk::DescriptorBufferInfo::default()
            .buffer(buffer_handle)
            .offset(0)
            .range(vk::WHOLE_SIZE);
    }
    buffer_infos[21] = vk::DescriptorBufferInfo::default()
        .buffer(voxel_gpu.target_highlight_ubo.handle)
        .offset(0)
        .range(voxel_gpu.target_highlight_alignment);
    buffer_infos[25] = vk::DescriptorBufferInfo::default()
        .buffer(voxel_gpu.light_globals_ubo.handle)
        .offset(0)
        .range(voxel_gpu.light_globals_alignment);

    let image_infos = [
        vk::DescriptorImageInfo::default()
            .sampler(voxel_gpu.texture_sampler)
            .image_view(voxel_gpu.albedo_palette.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL),
        vk::DescriptorImageInfo::default()
            .sampler(voxel_gpu.texture_sampler)
            .image_view(voxel_gpu.pbr_dummy.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL),
    ];

    let mut writes = Vec::with_capacity(DESCRIPTOR_SET_BINDING_COUNT);
    for binding_index in 0..DESCRIPTOR_SET_BINDING_COUNT {
        if binding_index == 8 || binding_index == 9 {
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(voxel_gpu.descriptor_set)
                    .dst_binding(binding_index as u32)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&image_infos[binding_index - 8..binding_index - 7]),
            );
        } else if binding_index == 21 || binding_index == 25 {
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(voxel_gpu.descriptor_set)
                    .dst_binding(binding_index as u32)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
                    .buffer_info(&buffer_infos[binding_index..binding_index + 1]),
            );
        } else {
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(voxel_gpu.descriptor_set)
                    .dst_binding(binding_index as u32)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(&buffer_infos[binding_index..binding_index + 1]),
            );
        }
    }

    unsafe {
        gpu.device.update_descriptor_sets(&writes, &[]);
    }
}

pub(crate) fn create_graphics_pipeline(
    gpu: &GpuContext,
    create_info: &vk::GraphicsPipelineCreateInfo,
) -> ash::prelude::VkResult<vk::Pipeline> {
    let infos = [*create_info];
    // SAFETY: O chamador garante que todos os shaders, layouts e descritores referenciados em `create_info` sao validos durante a criacao.
    let pipelines = unsafe {
        gpu.device
            .create_graphics_pipelines(gpu.pipeline_cache.handle, &infos, None)
            .map_err(|(_, error)| error)?
    };
    Ok(pipelines[0])
}
