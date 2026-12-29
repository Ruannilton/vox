use ash::vk;
use bytemuck::cast_slice;
use vox_vpack::types::UndergroundGlobals;

use crate::voxel_assets::VoxelAssets;
use crate::vulkan::{GpuBuffer, GpuContext};

// bit 0 = caves enabled | bit 1 = underground biomes enabled | bit 2 = ores enabled
const UNDERGROUND_FLAG_CAVES: u32 = 1;
const UNDERGROUND_FLAG_BIOMES: u32 = 2;
const UNDERGROUND_FLAG_ORES: u32 = 4;
const TABLE_ALIGNMENT: usize = 16;

pub struct UndergroundGpu {
    pub(crate) globals: GpuBuffer,
    tables: GpuBuffer,
    pub(crate) has_underground_biomes: bool,
    pub(crate) has_ore_rules: bool,
}

impl UndergroundGpu {
    pub(crate) fn create(gpu: &GpuContext, assets: &VoxelAssets) -> ash::prelude::VkResult<Self> {
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let addressable = storage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;

        let mut bytes: Vec<u8> = Vec::new();
        let append_aligned = |buffer: &mut Vec<u8>, slice: &[u8]| -> u64 {
            while !buffer.len().is_multiple_of(TABLE_ALIGNMENT) {
                buffer.push(0);
            }
            let offset = buffer.len() as u64;
            buffer.extend_from_slice(slice);
            offset
        };

        let cave_config_offset =
            append_aligned(&mut bytes, bytemuck::bytes_of(&assets.cave_config.config));
        let cave_layers_offset = if assets.cave_config.layers.is_empty() {
            None
        } else {
            Some(append_aligned(
                &mut bytes,
                cast_slice(&assets.cave_config.layers),
            ))
        };
        let underground_climate_offset = append_aligned(
            &mut bytes,
            bytemuck::bytes_of(&assets.underground_biomes.climate),
        );
        let underground_biomes_offset = if assets.underground_biomes.biomes.is_empty() {
            None
        } else {
            Some(append_aligned(
                &mut bytes,
                cast_slice(&assets.underground_biomes.biomes),
            ))
        };
        let surface_filters_offset = if assets.underground_biomes.surface_filters.is_empty() {
            None
        } else {
            Some(append_aligned(
                &mut bytes,
                cast_slice(&assets.underground_biomes.surface_filters),
            ))
        };
        let ore_rules_offset = if assets.ore_rules.rules.is_empty() {
            None
        } else {
            Some(append_aligned(
                &mut bytes,
                cast_slice(&assets.ore_rules.rules),
            ))
        };
        let ore_host_blocks_offset = if assets.ore_rules.host_blocks.is_empty() {
            None
        } else {
            Some(append_aligned(
                &mut bytes,
                cast_slice(&assets.ore_rules.host_blocks),
            ))
        };
        let ore_replace_pairs_offset = if assets.ore_rules.replace_pairs.is_empty() {
            None
        } else {
            Some(append_aligned(
                &mut bytes,
                cast_slice(&assets.ore_rules.replace_pairs),
            ))
        };
        let ore_biome_chances_offset = if assets.ore_rules.biome_chances.is_empty() {
            None
        } else {
            Some(append_aligned(
                &mut bytes,
                cast_slice(&assets.ore_rules.biome_chances),
            ))
        };
        let ore_proximity_rules_offset = if assets.ore_rules.proximity_rules.is_empty() {
            None
        } else {
            Some(append_aligned(
                &mut bytes,
                cast_slice(&assets.ore_rules.proximity_rules),
            ))
        };
        let ore_proximity_blocks_offset = if assets.ore_rules.proximity_blocks.is_empty() {
            None
        } else {
            Some(append_aligned(
                &mut bytes,
                cast_slice(&assets.ore_rules.proximity_blocks),
            ))
        };

        if bytes.len() < TABLE_ALIGNMENT {
            bytes.resize(TABLE_ALIGNMENT, 0);
        }

        let tables = GpuBuffer::create_host_sequential(gpu, bytes.len() as u64, addressable)?;
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), tables.mapped_ptr, bytes.len());
        }
        tables.flush_allocation(gpu)?;

        let base_address = unsafe {
            gpu.device
                .get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(tables.handle))
        };

        let has_underground_biomes = !assets.underground_biomes.biomes.is_empty();
        let has_ore_rules = !assets.ore_rules.rules.is_empty();
        let mut flags = 0u32;
        if assets.cave_config.is_enabled() {
            flags |= UNDERGROUND_FLAG_CAVES;
        }
        if has_underground_biomes {
            flags |= UNDERGROUND_FLAG_BIOMES;
        }
        if has_ore_rules {
            flags |= UNDERGROUND_FLAG_ORES;
        }

        let globals_data = UndergroundGlobals {
            cave_config_address: base_address + cave_config_offset,
            cave_layers_address: cave_layers_offset.map_or(0, |offset| base_address + offset),
            underground_climate_address: base_address + underground_climate_offset,
            underground_biomes_address: underground_biomes_offset
                .map_or(0, |offset| base_address + offset),
            underground_surface_filters_address: surface_filters_offset
                .map_or(0, |offset| base_address + offset),
            ore_rules_address: ore_rules_offset.map_or(0, |offset| base_address + offset),
            ore_host_blocks_address: ore_host_blocks_offset
                .map_or(0, |offset| base_address + offset),
            ore_replace_pairs_address: ore_replace_pairs_offset
                .map_or(0, |offset| base_address + offset),
            ore_biome_chances_address: ore_biome_chances_offset
                .map_or(0, |offset| base_address + offset),
            ore_proximity_rules_address: ore_proximity_rules_offset
                .map_or(0, |offset| base_address + offset),
            ore_proximity_blocks_address: ore_proximity_blocks_offset
                .map_or(0, |offset| base_address + offset),
            cave_layer_count: assets.cave_config.layers.len() as u32,
            underground_biome_count: assets.underground_biomes.biomes.len() as u32,
            ore_rule_count: assets.ore_rules.rules.len() as u32,
            surface_biome_count: assets.biomes.globals.num_biomas,
            cave_graph_id: assets.cave_config.cave_graph_id,
            cave_graph_mode: assets.cave_config.cave_graph_mode,
            cave_graph_threshold: assets.cave_config.cave_graph_threshold,
            flags,
            reserved: [0; 2],
        };

        let globals = GpuBuffer::create_host_sequential(
            gpu,
            size_of::<UndergroundGlobals>() as u64,
            storage,
        )?;
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytemuck::bytes_of(&globals_data).as_ptr(),
                globals.mapped_ptr,
                size_of::<UndergroundGlobals>(),
            );
        }
        globals.flush_allocation(gpu)?;

        Ok(Self {
            globals,
            tables,
            has_underground_biomes,
            has_ore_rules,
        })
    }

    pub(crate) fn destroy(&mut self, gpu: &GpuContext) {
        self.tables.destroy(gpu);
        self.globals.destroy(gpu);
    }
}
