use std::ptr;

use ash::vk;
use bytemuck::cast_slice;
use tracing::{info, warn};
use vox_vpack::{
    TEXTURE_MIP_LEVELS_CAP, TextureMipChain, TextureMipLevelInfo, worldgen_column_topographic_cpu,
};

use crate::config::{Config, TextureFilterMode};
use crate::texture_mips::{
    texture_mip_chain_level_count, texture_mip_chain_log, texture_mip_chain_total_bytes,
};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_river_terraces::terrace_river_beds;
use crate::vulkan::{
    GpuBuffer, GpuContext, GpuImage, submit_one_time_compute, upload_bytes_to_device_buffer,
};

pub(crate) fn upload_baked_mob_atlas(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    atlas: &crate::mob_baker::BakedMobAtlas,
    voxel_gpu: &VoxelGpu,
) -> ash::prelude::VkResult<()> {
    if !atlas.vertices.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&atlas.vertices),
            voxel_gpu.mob_vertices.handle,
        )?;
    }
    if !atlas.triangles.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&atlas.triangles),
            voxel_gpu.mob_triangles.handle,
        )?;
    }
    if !atlas.meshlets.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&atlas.meshlets),
            voxel_gpu.mob_meshlets.handle,
        )?;
    }
    if !atlas.part_frames.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&atlas.part_frames),
            voxel_gpu.mob_part_frames.handle,
        )?;
    }
    if !atlas.archetypes.is_empty() {
        let gpu_archetypes: Vec<crate::voxel_types::MobArchetypeGpu> =
            atlas.archetypes.iter().map(|arch| arch.gpu).collect();
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&gpu_archetypes),
            voxel_gpu.mob_archetypes.handle,
        )?;
    }
    if !atlas.texture_descs.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&atlas.texture_descs),
            voxel_gpu.mob_texture_descs.handle,
        )?;
    }
    if !atlas.texture_pixels.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&atlas.texture_pixels),
            voxel_gpu.mob_texture_pixels.handle,
        )?;
    }
    Ok(())
}

pub(crate) fn upload_initial_assets(
    gpu: &GpuContext,
    config: &Config,
    assets: &VoxelAssets,
    biome_generator_ids: &[u32],
    voxel_gpu: &mut VoxelGpu,
) -> ash::prelude::VkResult<()> {
    let command_buffer = voxel_gpu.compute_command_buffers[0];
    upload_asset_templates(gpu, command_buffer, assets, voxel_gpu)?;
    upload_asset_registry(gpu, command_buffer, assets, voxel_gpu)?;
    upload_sparse_template_pools(gpu, command_buffer, assets, voxel_gpu)?;
    upload_biome_tables(gpu, command_buffer, config, assets, biome_generator_ids, voxel_gpu)?;
    upload_emitter_definitions(gpu, command_buffer, assets, voxel_gpu)?;
    upload_fluid_initial_state(gpu, command_buffer, assets, voxel_gpu)?;
    upload_asset_textures(gpu, command_buffer, config, assets, voxel_gpu)?;
    Ok(())
}

fn upload_fluid_initial_state(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    assets: &VoxelAssets,
    voxel_gpu: &VoxelGpu,
) -> ash::prelude::VkResult<()> {
    let Some(fluid_gpu) = voxel_gpu.fluid_gpu.as_ref() else {
        return Ok(());
    };
    let defs: Vec<vox_vpack::FluidDefinition> = if assets.fluid_definitions.len() >= 2 {
        assets.fluid_definitions.clone()
    } else {
        vec![
            vox_vpack::FluidDefinition::default(),
            vox_vpack::default_water_fluid_definition(),
        ]
    };
    upload_bytes_to_device_buffer(
        gpu,
        command_buffer,
        cast_slice(&defs),
        fluid_gpu.fluid_definitions.handle,
    )?;
    if !fluid_gpu.fluid_chunk_slots.mapped_ptr.is_null() {
        unsafe {
            ptr::write_bytes(
                fluid_gpu.fluid_chunk_slots.mapped_ptr,
                0xFF,
                fluid_gpu.fluid_chunk_slots.size as usize,
            );
        }
    }
    submit_one_time_compute(gpu, command_buffer, |device, cmd| unsafe {
        for handle in [
            fluid_gpu.fluid_occupancy_pool.handle,
            fluid_gpu.coarse_fluid_occupancy_pool.handle,
            fluid_gpu.coarse_fluid_id_pool.handle,
            fluid_gpu.micro_particles.handle,
            fluid_gpu.micro_particle_state.handle,
            fluid_gpu.fluid_work_queue.handle,
            fluid_gpu.coarse_fluid_work_queue.handle,
        ] {
            device.cmd_fill_buffer(cmd, handle, 0, vk::WHOLE_SIZE, 0);
        }
    })
}

fn upload_asset_templates(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    assets: &VoxelAssets,
    voxel_gpu: &VoxelGpu,
) -> ash::prelude::VkResult<()> {
    if !assets.templates.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.templates),
            voxel_gpu.mesh_templates.handle,
        )?;
    }
    if !assets.vertices.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.vertices),
            voxel_gpu.template_vertices.handle,
        )?;
    }
    if !assets.triangles.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.triangles),
            voxel_gpu.template_triangles.handle,
        )?;
    }
    if !assets.uvs.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.uvs),
            voxel_gpu.template_uvs.handle,
        )?;
    }
    if !assets.heavy_templates.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.heavy_templates),
            voxel_gpu.heavy_templates.handle,
        )?;
    }
    if !assets.meshlets.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.meshlets),
            voxel_gpu.template_meshlets.handle,
        )?;
    }
    if !assets.colors.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.colors),
            voxel_gpu.template_colors.handle,
        )?;
    }
    Ok(())
}

fn upload_asset_registry(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    assets: &VoxelAssets,
    voxel_gpu: &VoxelGpu,
) -> ash::prelude::VkResult<()> {
    if !assets.registry.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.registry),
            voxel_gpu.block_registry.handle,
        )?;
    }
    Ok(())
}

fn upload_sparse_template_pools(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    assets: &VoxelAssets,
    voxel_gpu: &VoxelGpu,
) -> ash::prelude::VkResult<()> {
    if !assets.sparse_descriptors.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.sparse_descriptors),
            voxel_gpu.sparse_template_descriptors.handle,
        )?;
    }
    if !assets.sparse_bitmasks.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.sparse_bitmasks),
            voxel_gpu.sparse_bitmasks.handle,
        )?;
    }
    if !assets.sparse_palettes.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.sparse_palettes),
            voxel_gpu.sparse_palettes.handle,
        )?;
    }
    if !assets.sparse_colors.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            &assets.sparse_colors,
            voxel_gpu.sparse_color_indices.handle,
        )?;
    }
    info!(
        "Pools sparse publicados — {} descritores | {} words bitmask | {} cores | {} indices",
        assets.sparse_descriptors.len(),
        assets.sparse_bitmasks.len(),
        assets.sparse_palettes.len(),
        assets.sparse_colors.len()
    );
    Ok(())
}

fn upload_biome_tables(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    config: &Config,
    assets: &VoxelAssets,
    biome_generator_ids: &[u32],
    voxel_gpu: &mut VoxelGpu,
) -> ash::prelude::VkResult<()> {
    if !assets.biome_custom_params.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            &assets.biome_custom_params,
            voxel_gpu.biome_custom_params.handle,
        )?;
    }
    let custom_params_base_address = unsafe {
        gpu.device.get_buffer_device_address(
            &vk::BufferDeviceAddressInfo::default().buffer(voxel_gpu.biome_custom_params.handle),
        )
    };
    if !assets.biomes.biomes.is_empty() {
        let mut patched_biomes = assets.biomes.biomes.clone();
        for (index, biome) in patched_biomes.iter_mut().enumerate() {
            biome.generator_type_id = biome_generator_ids.get(index).copied().unwrap_or(0);
            if biome.custom_params_size > 0 {
                biome.custom_params_address =
                    custom_params_base_address.wrapping_add(biome.custom_params_address);
            } else {
                biome.custom_params_address = 0;
            }
        }
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&patched_biomes),
            voxel_gpu.biome_definitions.handle,
        )?;
    }
    if !assets.biomes.layers.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.biomes.layers),
            voxel_gpu.biome_noise_layers.handle,
        )?;
    }
    if !assets.compiled_noise_graphs.headers.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.compiled_noise_graphs.headers),
            voxel_gpu.noise_graph_headers.handle,
        )?;
    }
    if !assets.compiled_noise_graphs.ops.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.compiled_noise_graphs.ops),
            voxel_gpu.noise_graph_ops.handle,
        )?;
    }
    let graph_headers_address = unsafe {
        gpu.device.get_buffer_device_address(
            &vk::BufferDeviceAddressInfo::default().buffer(voxel_gpu.noise_graph_headers.handle),
        )
    };
    let graph_ops_address = unsafe {
        gpu.device.get_buffer_device_address(
            &vk::BufferDeviceAddressInfo::default().buffer(voxel_gpu.noise_graph_ops.handle),
        )
    };
    let column_tiles_address = unsafe {
        gpu.device.get_buffer_device_address(
            &vk::BufferDeviceAddressInfo::default().buffer(voxel_gpu.column_tiles_scratch.handle),
        )
    };
    let hydrology_slots_address = unsafe {
        gpu.device.get_buffer_device_address(
            &vk::BufferDeviceAddressInfo::default().buffer(voxel_gpu.hydrology_table_slots.handle),
        )
    };
    let hydrology_tiles_address = unsafe {
        gpu.device.get_buffer_device_address(
            &vk::BufferDeviceAddressInfo::default().buffer(voxel_gpu.hydrology_tiles_pool.handle),
        )
    };
    let hydrology_header_address = unsafe {
        gpu.device.get_buffer_device_address(
            &vk::BufferDeviceAddressInfo::default().buffer(voxel_gpu.hydrology_table_header.handle),
        )
    };
    let mut hydrology_slots = vec![
        crate::voxel_hydrology::HydrologyTableSlot {
            region_x: 0,
            region_z: 0,
            tile_index: u32::MAX,
            reserved: 0,
        };
        32
    ];
    if config.fluids_enabled && assets.can_use_cpu_worldgen_parity {
        let mut hydro_cache = crate::voxel_hydrology::HydrologyCache::new(16);
        let tile_bytes = crate::voxel_hydrology::HYDRO_TILE_TEXELS
            * std::mem::size_of::<crate::voxel_hydrology::HydroTileSample>();
        let mut packed_tiles = vec![0u8; 16 * tile_bytes];
        let mut tile_index = 0u32;
        let mut ocean_texels = 0usize;
        let mut lake_texels = 0usize;
        let mut river_texels = 0usize;
        let mut generated_tiles = Vec::new();
        for region_x in -2..=1 {
            for region_z in -2..=1 {
                generated_tiles.push(hydro_cache.get_or_build_topographic(
                    [region_x, region_z],
                    assets.biomes.globals,
                    &assets.biomes.biomes,
                    &assets.biomes.layers,
                    &assets.compiled_noise_graphs,
                    1,
                ));
            }
        }
        voxel_gpu.prewarmed_hydro_tiles = terrace_river_beds(
            &generated_tiles,
            assets.biomes.globals.sea_level.round() as i32,
            |world_x, world_z| {
                let (height, _, _) = worldgen_column_topographic_cpu(
                    assets.biomes.globals,
                    &assets.biomes.biomes,
                    &assets.biomes.layers,
                    &assets.compiled_noise_graphs,
                    world_x,
                    world_z,
                );
                height as i32
            },
        );
        for tile in &voxel_gpu.prewarmed_hydro_tiles {
            let [region_x, region_z] = tile.region_coord;
            for sample in tile.samples.iter() {
                match sample.water_kind() {
                    crate::voxel_hydrology::HYDRO_WATER_KIND_OCEAN => ocean_texels += 1,
                    crate::voxel_hydrology::HYDRO_WATER_KIND_LAKE => lake_texels += 1,
                    crate::voxel_hydrology::HYDRO_WATER_KIND_RIVER => river_texels += 1,
                    _ => {}
                }
            }
            let start = tile_index as usize * tile_bytes;
            let end = start + tile_bytes;
            packed_tiles[start..end].copy_from_slice(cast_slice(tile.samples.as_ref()));
            let mut slot_index =
                crate::voxel_hydrology::hydrology_slot_hash(region_x, region_z, 31);
            for _ in 0..32 {
                if hydrology_slots[slot_index].tile_index == u32::MAX {
                    hydrology_slots[slot_index] =
                        crate::voxel_hydrology::HydrologyTableSlot {
                            region_x,
                            region_z,
                            tile_index,
                            reserved: 0,
                        };
                    break;
                }
                slot_index = (slot_index + 1) & 31;
            }
            tile_index += 1;
        }
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            &packed_tiles,
            voxel_gpu.hydrology_tiles_pool.handle,
        )?;
        info!(
            "Hidrologia pre-aquecida — {} regioes | oceano={} lago={} rio={}",
            tile_index, ocean_texels, lake_texels, river_texels
        );
    }
    upload_bytes_to_device_buffer(
        gpu,
        command_buffer,
        cast_slice(&hydrology_slots),
        voxel_gpu.hydrology_table_slots.handle,
    )?;
    let hydrology_header = crate::voxel_hydrology::HydrologyTableHeader {
        slots_address: hydrology_slots_address,
        tiles_address: hydrology_tiles_address,
        slot_mask: 31,
        tile_capacity: 16,
        region_size: crate::voxel_hydrology::HYDRO_REGION_SIZE as u32,
        tile_res: crate::voxel_hydrology::HYDRO_TILE_RES as u32,
    };
    upload_bytes_to_device_buffer(
        gpu,
        command_buffer,
        bytemuck::bytes_of(&hydrology_header),
        voxel_gpu.hydrology_table_header.handle,
    )?;
    let mut patched_globals = assets.biomes.globals;
    if patched_globals.num_graphs == 0 {
        patched_globals.num_graphs = assets.compiled_noise_graphs.headers.len() as u32;
    }
    patched_globals.graph_headers_address = graph_headers_address;
    patched_globals.graph_ops_address = graph_ops_address;
    patched_globals.column_tiles_address = column_tiles_address;
    patched_globals.hydrology_table_address = if config.fluids_enabled {
        hydrology_header_address
    } else {
        0
    };
    patched_globals.hydrology_table_meta = [32, crate::voxel_hydrology::HYDRO_TILE_RES as u32];
    upload_bytes_to_device_buffer(
        gpu,
        command_buffer,
        bytemuck::bytes_of(&patched_globals),
        voxel_gpu.biome_globals.handle,
    )?;
    Ok(())
}

fn upload_emitter_definitions(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    assets: &VoxelAssets,
    voxel_gpu: &VoxelGpu,
) -> ash::prelude::VkResult<()> {
    if !assets.emitter_definitions.is_empty() {
        upload_bytes_to_device_buffer(
            gpu,
            command_buffer,
            cast_slice(&assets.emitter_definitions),
            voxel_gpu.light_emitter_definitions.handle,
        )?;
    }
    Ok(())
}

fn upload_asset_textures(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    config: &Config,
    assets: &VoxelAssets,
    voxel_gpu: &mut VoxelGpu,
) -> ash::prelude::VkResult<()> {
    let _zone = vox_tracy::zone_span("assets_texture_vpack_upload");
    let chain = &assets.texture_mip_chain;
    let requested_levels = texture_mip_chain_level_count(
        assets.texture_width,
        assets.texture_height,
        config.texture_max_mip_levels,
        config.texture_mipmaps,
    );
    let effective_levels = requested_levels.min(chain.level_count.max(1));
    texture_mip_chain_log("VPACK", chain, effective_levels);

    voxel_gpu.albedo_mip_levels = effective_levels;
    voxel_gpu.albedo_palette = GpuImage::create_2d_array(
        gpu,
        chain.width.max(1),
        chain.height.max(1),
        chain.layers.max(1),
        effective_levels,
        vk::Format::R8G8B8A8_UNORM,
        vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_DST
            | vk::ImageUsageFlags::TRANSFER_SRC,
        vk::ImageAspectFlags::COLOR,
    )?;

    voxel_gpu.pbr_dummy = GpuImage::create_2d_array(
        gpu,
        1,
        1,
        1,
        1,
        vk::Format::R8G8B8A8_UNORM,
        vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_DST
            | vk::ImageUsageFlags::TRANSFER_SRC,
        vk::ImageAspectFlags::COLOR,
    )?;

    voxel_gpu.texture_sampler = create_block_texture_sampler(gpu, config, effective_levels)?;

    let upload_bytes =
        texture_mip_chain_total_bytes(chain.width, chain.height, chain.layers, effective_levels)
            as usize;
    if upload_bytes > 0 && upload_bytes <= chain.pixels.len() {
        let _mip_zone = vox_tracy::zone_span("assets_texture_mip_upload");
        upload_to_device_image(
            gpu,
            command_buffer,
            &chain.pixels[..upload_bytes],
            voxel_gpu.albedo_palette.image,
            &chain.levels[..effective_levels as usize],
            chain.layers,
        )?;
    }

    let black_texel = [0u8, 0, 0, 255];
    let dummy_levels = [TextureMipLevelInfo {
        width: 1,
        height: 1,
        offset: 0,
        size: 4,
    }];
    upload_to_device_image(
        gpu,
        command_buffer,
        &black_texel,
        voxel_gpu.pbr_dummy.image,
        &dummy_levels,
        1,
    )?;
    Ok(())
}

fn upload_to_device_image(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    pixels: &[u8],
    destination_image: vk::Image,
    levels: &[TextureMipLevelInfo],
    layers: u32,
) -> ash::prelude::VkResult<()> {
    let mip_levels = levels.len() as u32;
    assert!(mip_levels >= 1 && (mip_levels as usize) <= TEXTURE_MIP_LEVELS_CAP);

    let byte_size = pixels.len() as vk::DeviceSize;
    let mut staging =
        GpuBuffer::create_host_sequential(gpu, byte_size, vk::BufferUsageFlags::TRANSFER_SRC)?;
    unsafe {
        ptr::copy_nonoverlapping(pixels.as_ptr(), staging.mapped_ptr, pixels.len());
    }

    let mut regions = Vec::with_capacity(levels.len());
    for (level_index, level_info) in levels.iter().enumerate() {
        regions.push(
            vk::BufferImageCopy::default()
                .buffer_offset(level_info.offset)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .mip_level(level_index as u32)
                        .base_array_layer(0)
                        .layer_count(layers),
                )
                .image_extent(vk::Extent3D {
                    width: level_info.width,
                    height: level_info.height,
                    depth: 1,
                }),
        );
    }

    let subresource_range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .base_mip_level(0)
        .level_count(mip_levels)
        .base_array_layer(0)
        .layer_count(layers);

    let upload_result = submit_one_time_compute(gpu, command_buffer, |device, cmd| {
        let to_transfer = [vk::ImageMemoryBarrier2::default()
            .image(destination_image)
            .subresource_range(subresource_range)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_stage_mask(vk::PipelineStageFlags2::NONE)
            .src_access_mask(vk::AccessFlags2::NONE)
            .dst_stage_mask(vk::PipelineStageFlags2::COPY)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)];
        let dep_to_transfer = vk::DependencyInfo::default().image_memory_barriers(&to_transfer);
        unsafe {
            device.cmd_pipeline_barrier2(cmd, &dep_to_transfer);
            device.cmd_copy_buffer_to_image(
                cmd,
                staging.handle,
                destination_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &regions,
            );
        }
        let to_read = [vk::ImageMemoryBarrier2::default()
            .image(destination_image)
            .subresource_range(subresource_range)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_stage_mask(vk::PipelineStageFlags2::COPY)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .dst_access_mask(vk::AccessFlags2::SHADER_READ)];
        let dep_to_read = vk::DependencyInfo::default().image_memory_barriers(&to_read);
        unsafe {
            device.cmd_pipeline_barrier2(cmd, &dep_to_read);
        }
    });

    staging.destroy(gpu);
    upload_result
}

fn create_block_texture_sampler(
    gpu: &GpuContext,
    config: &Config,
    mip_levels: u32,
) -> ash::prelude::VkResult<vk::Sampler> {
    let mut min_filter = vk::Filter::NEAREST;
    let mut mipmap_mode = vk::SamplerMipmapMode::NEAREST;
    let mut max_lod: f32 = 0.0;
    let mut mip_lod_bias: f32 = 0.0;
    let mut anisotropy_enable = false;
    let mut max_anisotropy: f32 = 1.0;

    if config.texture_mipmaps {
        match config.texture_filter {
            TextureFilterMode::Trilinear => {
                min_filter = vk::Filter::LINEAR;
                mipmap_mode = vk::SamplerMipmapMode::LINEAR;
            }
            TextureFilterMode::NearestMipLinear => {
                min_filter = vk::Filter::NEAREST;
                mipmap_mode = vk::SamplerMipmapMode::LINEAR;
            }
            TextureFilterMode::Nearest => {
                min_filter = vk::Filter::NEAREST;
                mipmap_mode = vk::SamplerMipmapMode::NEAREST;
            }
        }
        let effective_levels = mip_levels.max(1);
        max_lod = (effective_levels - 1) as f32;
        mip_lod_bias = config.texture_lod_bias.clamp(
            -gpu.device_max_sampler_lod_bias,
            gpu.device_max_sampler_lod_bias,
        );

        if config.texture_anisotropy > 1 {
            if gpu.device_sampler_anisotropy_supported {
                anisotropy_enable = true;
                max_anisotropy =
                    (config.texture_anisotropy as f32).min(gpu.device_max_sampler_anisotropy);
            } else {
                warn!(
                    "Anisotropia solicitada ({}) mas samplerAnisotropy indisponivel",
                    config.texture_anisotropy
                );
            }
        }
    }

    let sampler_info = vk::SamplerCreateInfo::default()
        .mag_filter(vk::Filter::NEAREST)
        .min_filter(min_filter)
        .mipmap_mode(mipmap_mode)
        .address_mode_u(vk::SamplerAddressMode::REPEAT)
        .address_mode_v(vk::SamplerAddressMode::REPEAT)
        .address_mode_w(vk::SamplerAddressMode::REPEAT)
        .mip_lod_bias(mip_lod_bias)
        .anisotropy_enable(anisotropy_enable)
        .max_anisotropy(max_anisotropy)
        .min_lod(0.0)
        .max_lod(max_lod);
    let sampler = unsafe { gpu.device.create_sampler(&sampler_info, None)? };
    Ok(sampler)
}

#[allow(dead_code)]
fn _keep_chain_import(_chain: &TextureMipChain) {}
