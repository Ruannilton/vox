use std::collections::{HashMap, HashSet};
use std::mem::size_of;

use ash::vk;
use vox_vpack::{FluidDefinition, default_water_fluid_definition};

use crate::config::Config;
use crate::voxel_fluid::{
    FluidDensePage, fluid_brick_index, fluid_chunk_and_local, fluid_local_index,
};
use crate::voxel_hydrology::{HYDRO_REGION_SIZE, HydrologyTableSlot, hydrology_region_coord};
use crate::voxel_hydrology_window::{RegionReleaseTimeline, RegionTileTable};
use crate::voxel_river_falls::{RIVER_FALL_BLOCK_SIDE, RiverFall, RiverFallBlock};
use crate::voxel_types::{
    CHUNK_SIZE, CHUNK_VOXEL_COUNT, ChunkCoordinate, FLUID_WORK_QUEUE_STATE_WORDS, FluidGlobals,
    FluidMicroParticle, MacroWaterChunkDesc,
};
use crate::voxel_water_settlement::GeneratedWater;
use crate::vulkan::{GpuBuffer, GpuContext};

pub const FLUID_SLOT_INVALID: u32 = u32::MAX;
pub const FLUID_OCCUPANCY_WORDS_PER_SLOT: usize = 1024;
pub const FLUID_COARSE_OCCUPANCY_WORDS_PER_SLOT: usize = 16;
pub const FLUID_COARSE_CELL_COUNT: usize = 512;
const FLUID_VISUAL_MIN_MASS: u16 = 24;
const CHUNK_DESCRIPTORS_PER_SLOT: u32 = 2;
const SETTLED_TILE_BYTES: usize =
    (HYDRO_REGION_SIZE * HYDRO_REGION_SIZE) as usize * size_of::<u16>();
const SETTLED_TILE_WRITES_PER_FRAME: usize = 2;
const RIVER_FALL_BLOCK_CAPACITY: usize = 4096;

#[derive(Clone, Copy, Debug)]
struct FluidSlotEntry {
    slot_index: u32,
    generation: u32,
}

#[derive(Default)]
struct SimulatedWater {
    occupancy: HashMap<ChunkCoordinate, Box<[u32; FLUID_OCCUPANCY_WORDS_PER_SLOT]>>,
    drained: HashSet<ChunkCoordinate>,
}

struct RiverFallStream {
    buffer: GpuBuffer,
    water: GeneratedWater,
    camera_chunk: Option<ChunkCoordinate>,
    reach: i32,
    blocks: Vec<RiverFallBlock>,
    frames_to_write: u32,
}

#[derive(Clone, Copy, Debug)]
struct RetiringFluidSlot {
    slot_index: u32,
    release_timeline_value: u64,
}

pub struct VoxelFluidGpu {
    pub fluid_definitions: GpuBuffer,
    pub fluid_occupancy_pool: GpuBuffer,
    pub fluid_cell_pool: GpuBuffer,
    pub macro_simulated_layers: GpuBuffer,
    macro_simulated_layers_staging: GpuBuffer,
    pub fluid_work_queue: GpuBuffer,
    pub macro_water_chunks: GpuBuffer,
    macro_water_chunks_staging: GpuBuffer,
    pub micro_particles: GpuBuffer,
    pub micro_particle_state: GpuBuffer,
    pub coarse_fluid_occupancy_pool: GpuBuffer,
    pub coarse_fluid_id_pool: GpuBuffer,
    pub coarse_fluid_work_queue: GpuBuffer,
    pub fluid_globals_buffer: GpuBuffer,
    pub staging_ring: GpuBuffer,
    settled_surfaces: GpuBuffer,
    settled_surfaces_staging: GpuBuffer,
    settled_table: Option<RegionTileTable>,
    settled_surfaces_initialized: bool,
    settled_hydrology_side: u32,
    settled_entries_bytes: usize,
    macro_grid_radius: i32,
    macro_grid_side: u32,
    macro_grid_cells: u32,
    last_macro_grid_origin: [i32; 2],
    pub max_slots: u32,
    pub frames_in_flight: u32,
    pub upload_chunks_per_frame: u32,
    pub fluid_def_count: u32,
    pub max_work_items: u32,
    pub micro_capacity: u32,
    active_slots: HashMap<ChunkCoordinate, FluidSlotEntry>,
    free_slots: Vec<u32>,
    slot_generations: Vec<u32>,
    retiring_slots: Vec<RetiringFluidSlot>,
    simulated_water: SimulatedWater,
    river_falls: RiverFallStream,
}

impl VoxelFluidGpu {
    pub fn create(
        gpu: &GpuContext,
        config: &Config,
        fluid_defs: &[FluidDefinition],
    ) -> ash::prelude::VkResult<Self> {
        let max_slots = if config.fluids_enabled {
            config.fluid_gpu_slots.max(1)
        } else {
            1
        };
        let frames_in_flight = config.frames_in_flight.max(1);
        let upload_chunks_per_frame = config.fluid_upload_chunks_per_frame.max(1);
        let visible_cap = config.visible_capacity.max(1);
        let max_work_items = if config.fluids_enabled {
            max_slots.min(visible_cap) * 4096
        } else {
            1
        };
        let micro_capacity = if config.fluids_enabled {
            config.fluid_micro_particle_capacity.max(1)
        } else {
            1
        };

        let effective_defs: Vec<FluidDefinition> = if fluid_defs.len() >= 2 {
            fluid_defs.to_vec()
        } else {
            vec![FluidDefinition::default(), default_water_fluid_definition()]
        };
        let fluid_def_count = effective_defs.len() as u32;

        let bda_usage = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;

        let fluid_definitions = GpuBuffer::create(
            gpu,
            (effective_defs.len() * size_of::<FluidDefinition>()) as u64,
            bda_usage,
        )?;
        let fluid_occupancy_pool = GpuBuffer::create(
            gpu,
            (max_slots as u64) * (FLUID_OCCUPANCY_WORDS_PER_SLOT as u64) * 4,
            bda_usage,
        )?;
        let fluid_cell_pool = GpuBuffer::create(
            gpu,
            (max_slots as u64) * (CHUNK_VOXEL_COUNT as u64) * 4,
            bda_usage,
        )?;
        let macro_grid_radius = config
            .radius_generation
            .max(config.radius_vision)
            .clamp(8, 24) as i32;
        let macro_grid_side = (macro_grid_radius * 2 + 1) as u32;
        let macro_grid_cells = (macro_grid_side * macro_grid_side).max(1);
        let macro_layers_bytes = (frames_in_flight as u64) * (macro_grid_cells as u64) * 4;
        let macro_simulated_layers = GpuBuffer::create(gpu, macro_layers_bytes, bda_usage)?;
        let macro_simulated_layers_staging = GpuBuffer::create_host_sequential(
            gpu,
            macro_layers_bytes,
            vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let fluid_work_queue = GpuBuffer::create(
            gpu,
            (frames_in_flight as u64)
                * ((FLUID_WORK_QUEUE_STATE_WORDS as u64) + (max_work_items as u64))
                * 4,
            bda_usage | vk::BufferUsageFlags::INDIRECT_BUFFER,
        )?;
        let macro_water_chunks_bytes = (frames_in_flight as u64)
            * ((max_slots * CHUNK_DESCRIPTORS_PER_SLOT) as u64)
            * (size_of::<MacroWaterChunkDesc>() as u64);
        let macro_water_chunks = GpuBuffer::create(gpu, macro_water_chunks_bytes, bda_usage)?;
        let macro_water_chunks_staging = GpuBuffer::create_host_sequential(
            gpu,
            macro_water_chunks_bytes,
            vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let micro_particles = GpuBuffer::create(
            gpu,
            (micro_capacity as u64) * (size_of::<FluidMicroParticle>() as u64),
            bda_usage,
        )?;
        let micro_particle_state = GpuBuffer::create(
            gpu,
            64,
            bda_usage | vk::BufferUsageFlags::INDIRECT_BUFFER,
        )?;
        let coarse_fluid_occupancy_pool = GpuBuffer::create(
            gpu,
            (FLUID_COARSE_OCCUPANCY_WORDS_PER_SLOT as u64) * 4,
            bda_usage,
        )?;
        let coarse_fluid_id_pool = GpuBuffer::create(
            gpu,
            FLUID_COARSE_CELL_COUNT as u64,
            bda_usage,
        )?;
        let coarse_fluid_work_queue = GpuBuffer::create(
            gpu,
            ((FLUID_WORK_QUEUE_STATE_WORDS as u64) + 64) * 4,
            bda_usage | vk::BufferUsageFlags::INDIRECT_BUFFER,
        )?;
        let fluid_globals_buffer = GpuBuffer::create_host_sequential(
            gpu,
            (frames_in_flight as u64) * (size_of::<FluidGlobals>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
        )?;
        let staging_chunk_bytes =
            ((FLUID_OCCUPANCY_WORDS_PER_SLOT as u64) + (CHUNK_VOXEL_COUNT as u64)) * 4;
        let staging_ring = GpuBuffer::create_host_sequential(
            gpu,
            (frames_in_flight as u64) * (upload_chunks_per_frame as u64) * staging_chunk_bytes,
            vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let hydrology_side = config.hydrology_window_side();
        let settled_bytes = if config.fluids_enabled {
            vox_config::settled_surfaces_bytes(hydrology_side)
        } else {
            size_of::<u64>() as u64
        };
        let settled_surfaces = GpuBuffer::create(gpu, settled_bytes, bda_usage)?;
        let settled_surfaces_staging = GpuBuffer::create_host_sequential(
            gpu,
            settled_bytes,
            vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let settled_entries_bytes = vox_config::hydrology_entries_bytes(hydrology_side) as usize;

        let settled_table = config.fluids_enabled.then(|| unsafe {
            RegionTileTable::new(
                hydrology_side,
                config.hydrology_window_reach(),
                settled_surfaces_staging.mapped_ptr as *mut HydrologyTableSlot,
                settled_surfaces_staging.mapped_ptr.add(settled_entries_bytes),
                SETTLED_TILE_BYTES,
            )
        });

        let river_falls = RiverFallStream {
            buffer: GpuBuffer::create_host_sequential(
                gpu,
                (frames_in_flight as u64) * river_fall_slice_bytes() as u64,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            )?,
            water: GeneratedWater::default(),
            camera_chunk: None,
            reach: macro_grid_radius * CHUNK_SIZE,
            blocks: Vec::new(),
            frames_to_write: 0,
        };

        let mut free_slots = Vec::with_capacity(max_slots as usize);
        for slot in (0..max_slots).rev() {
            free_slots.push(slot);
        }

        let buffers = Self {
            fluid_definitions,
            fluid_occupancy_pool,
            fluid_cell_pool,
            macro_simulated_layers,
            macro_simulated_layers_staging,
            fluid_work_queue,
            macro_water_chunks,
            macro_water_chunks_staging,
            micro_particles,
            micro_particle_state,
            coarse_fluid_occupancy_pool,
            coarse_fluid_id_pool,
            coarse_fluid_work_queue,
            fluid_globals_buffer,
            staging_ring,
            settled_surfaces,
            settled_surfaces_staging,
            settled_table,
            settled_surfaces_initialized: false,
            settled_hydrology_side: hydrology_side,
            settled_entries_bytes,
            macro_grid_radius,
            macro_grid_side,
            macro_grid_cells,
            last_macro_grid_origin: [0, 0],
            max_slots,
            frames_in_flight,
            upload_chunks_per_frame,
            fluid_def_count,
            max_work_items,
            micro_capacity,
            active_slots: HashMap::new(),
            free_slots,
            slot_generations: vec![0; max_slots as usize],
            retiring_slots: Vec::new(),
            simulated_water: SimulatedWater::default(),
            river_falls,
        };
        #[cfg(debug_assertions)]
        crate::debug::journal::vram_capture::name_buffers!(
            buffers;
            fluid_definitions,
            fluid_occupancy_pool,
            fluid_cell_pool,
            macro_simulated_layers,
            fluid_work_queue,
            macro_water_chunks,
            micro_particles,
            micro_particle_state,
            coarse_fluid_occupancy_pool,
            coarse_fluid_id_pool,
            coarse_fluid_work_queue,
            fluid_globals_buffer,
            settled_surfaces,
        );
        Ok(buffers)
    }

    pub fn acquire_slot(&mut self, coord: ChunkCoordinate) -> Option<(u32, u32)> {
        if let Some(&existing) = self.active_slots.get(&coord) {
            return Some((existing.slot_index, existing.generation));
        }
        let slot_index = self.free_slots.pop()?;
        let generation = self.slot_generations[slot_index as usize].wrapping_add(1);
        self.slot_generations[slot_index as usize] = generation;
        self.active_slots.insert(
            coord,
            FluidSlotEntry {
                slot_index,
                generation,
            },
        );
        Some((slot_index, generation))
    }

    pub fn retire_slot(&mut self, coord: ChunkCoordinate, expected_gen: u32, release_timeline: u64) {
        if let Some(&entry) = self.active_slots.get(&coord)
            && entry.generation == expected_gen
        {
            self.active_slots.remove(&coord);
            self.retiring_slots.push(RetiringFluidSlot {
                slot_index: entry.slot_index,
                release_timeline_value: release_timeline,
            });
        }
    }

    pub fn collect_retired_slots(&mut self, completed_graphics_timeline: u64) {
        let mut index = 0;
        while index < self.retiring_slots.len() {
            if completed_graphics_timeline >= self.retiring_slots[index].release_timeline_value {
                let retired = self.retiring_slots.swap_remove(index);
                self.free_slots.push(retired.slot_index);
            } else {
                index += 1;
            }
        }
    }

    pub fn active_slot_count(&self) -> u32 {
        self.active_slots.len() as u32
    }

    pub fn slot_of(&self, coord: ChunkCoordinate) -> u32 {
        self.active_slots
            .get(&coord)
            .map(|e| e.slot_index)
            .unwrap_or(FLUID_SLOT_INVALID)
    }

    pub fn globals_address(&self, gpu: &GpuContext, frame_index: u32) -> u64 {
        let base = unsafe {
            gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(self.fluid_globals_buffer.handle),
            )
        };
        let slot = (frame_index % self.frames_in_flight) as u64;
        base + slot * (size_of::<FluidGlobals>() as u64)
    }

    pub(crate) fn river_fall_block_count(&self) -> u32 {
        self.river_falls.blocks.len() as u32
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        self.river_falls.buffer.destroy(gpu);
        self.settled_surfaces_staging.destroy(gpu);
        self.settled_surfaces.destroy(gpu);
        self.staging_ring.destroy(gpu);
        self.fluid_globals_buffer.destroy(gpu);
        self.coarse_fluid_work_queue.destroy(gpu);
        self.coarse_fluid_id_pool.destroy(gpu);
        self.coarse_fluid_occupancy_pool.destroy(gpu);
        self.micro_particle_state.destroy(gpu);
        self.micro_particles.destroy(gpu);
        self.macro_water_chunks_staging.destroy(gpu);
        self.macro_water_chunks.destroy(gpu);
        self.fluid_work_queue.destroy(gpu);
        self.macro_simulated_layers_staging.destroy(gpu);
        self.macro_simulated_layers.destroy(gpu);
        self.fluid_cell_pool.destroy(gpu);
        self.fluid_occupancy_pool.destroy(gpu);
        self.fluid_definitions.destroy(gpu);
    }
}

impl SimulatedWater {
    fn has_fluid_at(&self, world_voxel: [i32; 3]) -> Option<bool> {
        let (coord, local) = fluid_chunk_and_local(world_voxel);
        if self.drained.contains(&coord) {
            return Some(false);
        }
        let occupancy = self.occupancy.get(&coord)?;
        let word = occupancy[fluid_brick_index(local[0], local[1], local[2])];
        Some((word >> brick_bit_index(local[0], local[1], local[2])) & 1 != 0)
    }

    fn visible_fall(&self, fall: &RiverFall) -> Option<RiverFallBlock> {
        if self.has_fluid_at(fall.source_voxel) == Some(false) {
            return None;
        }
        let mut block = fall.block;
        for (cell, film_voxel) in fall.block.film_voxels() {
            if self.has_fluid_at(film_voxel) == Some(true) {
                block.film_mask &= !(1 << cell);
            }
        }
        (block.film_mask != 0).then_some(block)
    }
}

impl RiverFallStream {
    #[allow(clippy::too_many_arguments)]
    fn update(
        &mut self,
        gpu: &GpuContext,
        frame_slot: usize,
        frames_in_flight: u32,
        camera_chunk: ChunkCoordinate,
        water: GeneratedWater,
        simulated_water: &SimulatedWater,
        has_water_change: bool,
    ) {
        let _zone = vox_tracy::zone_span("river_falls_upload");
        if has_water_change
            || self.camera_chunk != Some(camera_chunk)
            || !self.water.is_same_as(&water)
        {
            self.blocks = nearby_river_falls(&water, simulated_water, camera_chunk, self.reach);
            self.camera_chunk = Some(camera_chunk);
            self.water = water;
            self.frames_to_write = frames_in_flight;
            vox_tracy::plot_f64("river_fall_blocks", self.blocks.len() as f64);
        }
        if self.frames_to_write == 0 {
            return;
        }
        self.frames_to_write -= 1;
        let bytes: &[u8] = bytemuck::cast_slice(&self.blocks);
        // SAFETY: cada quadro em voo tem uma fatia própria e nearby_river_falls limita a quantidade à capacidade da fatia.
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                self.buffer
                    .mapped_ptr
                    .add(frame_slot * river_fall_slice_bytes()),
                bytes.len(),
            );
        }
        let _ = self.buffer.flush_allocation(gpu);
    }
}

pub fn pack_fluid_page_y_to_x(
    page: &FluidDensePage,
    out_occupancy: &mut [u32; FLUID_OCCUPANCY_WORDS_PER_SLOT],
    out_cells: &mut [u32; CHUNK_VOXEL_COUNT],
) {
    let _zone = vox_tracy::zone_span("fluid_upload");
    out_occupancy.fill(0);
    out_cells.fill(0);

    for y in 0..CHUNK_SIZE as usize {
        for z in 0..CHUNK_SIZE as usize {
            for x in 0..CHUNK_SIZE as usize {
                let cpu_idx = fluid_local_index(x, y, z);
                let fluid_id = page.fluid_id[cpu_idx];
                let mass = page.mass[cpu_idx];
                if fluid_id == 0 || mass < FLUID_VISUAL_MIN_MASS {
                    continue;
                }
                let gpu_idx = x | (z << 5) | (y << 10);
                let visual_level = ((mass as u32) * 255 / 1024).clamp(1, 255);
                let flow_x = page.flow_xz[cpu_idx][0] as u8 as u32;
                let flow_z = page.flow_xz[cpu_idx][1] as u8 as u32;
                // bits 0..8 = fluid_id | bits 8..16 = visual_level | bits 16..24 = flow_x | bits 24..32 = flow_z
                out_cells[gpu_idx] =
                    (fluid_id as u32) | (visual_level << 8) | (flow_x << 16) | (flow_z << 24);

                let brick = fluid_brick_index(x, y, z);
                out_occupancy[brick] |= 1u32 << brick_bit_index(x, y, z);
            }
        }
    }
}

fn brick_bit_index(local_x: usize, local_y: usize, local_z: usize) -> usize {
    (local_x & 3) | ((local_z & 3) << 2) | ((local_y & 1) << 4)
}

const fn river_fall_slice_bytes() -> usize {
    RIVER_FALL_BLOCK_CAPACITY * size_of::<RiverFallBlock>()
}

fn nearby_river_falls(
    water: &GeneratedWater,
    simulated_water: &SimulatedWater,
    camera_chunk: ChunkCoordinate,
    reach: i32,
) -> Vec<RiverFallBlock> {
    let camera_x = camera_chunk[0] * CHUNK_SIZE + CHUNK_SIZE / 2;
    let camera_z = camera_chunk[2] * CHUNK_SIZE + CHUNK_SIZE / 2;
    let first_region = hydrology_region_coord(camera_x - reach, camera_z - reach);
    let last_region = hydrology_region_coord(camera_x + reach, camera_z + reach);
    let squared_distance = |block: &RiverFallBlock| {
        let offset_x = i64::from(block.world_x + RIVER_FALL_BLOCK_SIDE / 2 - camera_x);
        let offset_z = i64::from(block.world_z + RIVER_FALL_BLOCK_SIDE / 2 - camera_z);
        offset_x * offset_x + offset_z * offset_z
    };
    let squared_reach = i64::from(reach) * i64::from(reach);
    let mut blocks: Vec<RiverFallBlock> = (first_region[1]..=last_region[1])
        .flat_map(|region_z| {
            (first_region[0]..=last_region[0]).map(move |region_x| [region_x, region_z])
        })
        .filter_map(|region| water.tile(region))
        .flat_map(|tile| tile.river_falls.iter())
        .filter(|fall| squared_distance(&fall.block) <= squared_reach)
        .filter_map(|fall| simulated_water.visible_fall(fall))
        .collect();
    if blocks.len() > RIVER_FALL_BLOCK_CAPACITY {
        blocks.sort_by_key(squared_distance);
        blocks.truncate(RIVER_FALL_BLOCK_CAPACITY);
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_fluid::{FLUID_MASS_UNIT, FluidManager};
    use crate::voxel_river_falls::{FlowField, Spillway, find_river_falls};

    const POOL_TOP: i32 = 17;
    const SILL_TOP: i32 = 20;

    fn water_with_one_fall() -> GeneratedWater {
        let mut terrain_tops = vec![40; 64];
        let mut surface_levels = vec![0; 64];
        for (column, top, level) in [(25, POOL_TOP, 21 * 64), (26, SILL_TOP, 0), (27, 5, 8 * 64)] {
            terrain_tops[column] = top;
            surface_levels[column] = level;
        }
        let field = FlowField {
            origin: [0, 0],
            width: 8,
            terrain_tops: &terrain_tops,
            surface_levels: &surface_levels,
            is_channel: &[true; 64],
            basin_of: &[0; 64],
        };
        let falls = find_river_falls(
            &field,
            &[Spillway {
                column: 26,
                source: 25,
                basin: 0,
            }],
        );
        GeneratedWater::with_river_falls([0, 0], falls)
    }

    fn occupancy_with(
        world_voxel: [usize; 3],
    ) -> HashMap<ChunkCoordinate, Box<[u32; FLUID_OCCUPANCY_WORDS_PER_SLOT]>> {
        let [x, y, z] = world_voxel;
        let mut occupancy = Box::new([0u32; FLUID_OCCUPANCY_WORDS_PER_SLOT]);
        occupancy[fluid_brick_index(x, y, z)] |= 1 << brick_bit_index(x, y, z);
        HashMap::from([([0, 0, 0], occupancy)])
    }

    #[test]
    fn river_falls_follow_the_simulated_water() {
        let water = water_with_one_fall();
        let visible = |occupancy, drained: &[ChunkCoordinate], camera_chunk| {
            let simulated_water = SimulatedWater {
                occupancy,
                drained: drained.iter().copied().collect(),
            };
            nearby_river_falls(&water, &simulated_water, camera_chunk, 256).len()
        };
        let source = [1, SILL_TOP as usize, 3];
        let film = [2, SILL_TOP as usize + 1, 3];
        assert_eq!(visible(HashMap::new(), &[], [0, 0, 0]), 1);
        assert_eq!(visible(HashMap::new(), &[], [20, 0, 0]), 0);
        assert_eq!(visible(HashMap::new(), &[[0, 0, 0]], [0, 0, 0]), 0);
        assert_eq!(visible(occupancy_with(source), &[], [0, 0, 0]), 1);
        assert_eq!(visible(occupancy_with([9, 9, 9]), &[], [0, 0, 0]), 0);
        let mut flooded = occupancy_with(source);
        flooded.get_mut(&[0, 0, 0]).unwrap()[fluid_brick_index(film[0], film[1], film[2])] |=
            1 << brick_bit_index(film[0], film[1], film[2]);
        assert_eq!(visible(flooded, &[], [0, 0, 0]), 0);
    }

    #[test]
    fn pack_fluid_page_y_to_x_matches_layout_and_bits() {
        let mut manager = FluidManager::new(2, 4096);
        let page_idx = manager.ensure_dense_page([0, 0, 0]).unwrap();
        let cpu_idx = fluid_local_index(3, 5, 7);
        manager.pages[page_idx].fluid_id[cpu_idx] = 2;
        manager.pages[page_idx].mass[cpu_idx] = FLUID_MASS_UNIT / 2;
        manager.pages[page_idx].flow_xz[cpu_idx] = [10, -5];

        let mut occ = [0u32; FLUID_OCCUPANCY_WORDS_PER_SLOT];
        let mut cells = [0u32; CHUNK_VOXEL_COUNT];
        pack_fluid_page_y_to_x(&manager.pages[page_idx], &mut occ, &mut cells);

        let gpu_idx = 3 | (7 << 5) | (5 << 10);
        let packed = cells[gpu_idx];
        assert_eq!(packed & 0xFF, 2);
        assert_eq!((packed >> 8) & 0xFF, 127);
        assert_eq!((packed >> 16) & 0xFF, 10u8 as u32);
        assert_eq!((packed >> 24) & 0xFF, (-5i8) as u8 as u32);
        assert!(occ.iter().any(|&w| w != 0));
    }
}

pub fn aggregate_coarse_fluid_4x4x4(
    page: &FluidDensePage,
    out_occupancy: &mut [u32; FLUID_COARSE_OCCUPANCY_WORDS_PER_SLOT],
    out_ids: &mut [u8; FLUID_COARSE_CELL_COUNT],
) {
    out_occupancy.fill(0);
    out_ids.fill(0);
    for cy in 0..8usize {
        for cz in 0..8usize {
            for cx in 0..8usize {
                let mut found_fluid = 0u8;
                'search: for dy in 0..4usize {
                    for dz in 0..4usize {
                        for dx in 0..4usize {
                            let idx = fluid_local_index(cx * 4 + dx, cy * 4 + dy, cz * 4 + dz);
                            let fid = page.fluid_id[idx];
                            if fid != 0 && page.mass[idx] > 0 {
                                found_fluid = fid;
                                break 'search;
                            }
                        }
                    }
                }
                if found_fluid != 0 {
                    let linear = cx | (cz << 3) | (cy << 6);
                    out_occupancy[linear >> 5] |= 1u32 << (linear & 31);
                    out_ids[linear] = found_fluid;
                }
            }
        }
    }
}

impl VoxelFluidGpu {
    pub fn work_queue_slot_bytes(&self) -> u64 {
        ((FLUID_WORK_QUEUE_STATE_WORDS as u64) + (self.max_work_items as u64)) * 4
    }

    pub fn coarse_work_queue_slot_bytes(&self, coarse_visible_cap: u32) -> u64 {
        ((FLUID_WORK_QUEUE_STATE_WORDS as u64) + (coarse_visible_cap.max(1) as u64) * 64) * 4
    }

    pub fn write_frame_globals(
        &self,
        gpu: &GpuContext,
        frame_slot: u32,
        camera_fluid_state: [f32; 4],
        _macro_chunk_count: u32,
        _macro_grid_origin_chunk: [i32; 2],
        _macro_grid_side: u32,
    ) -> u64 {
        let slot = (frame_slot % self.frames_in_flight) as u64;
        let wq_slot_bytes = self.work_queue_slot_bytes();
        let addr = |buf: &GpuBuffer| unsafe {
            gpu.device.get_buffer_device_address(
                &vk::BufferDeviceAddressInfo::default().buffer(buf.handle),
            )
        };
        let globals = FluidGlobals {
            fluid_definitions_address: addr(&self.fluid_definitions),
            fluid_occupancy_pool_address: addr(&self.fluid_occupancy_pool),
            fluid_cell_pool_address: addr(&self.fluid_cell_pool),
            fluid_chunk_slots_address: addr(&self.macro_simulated_layers)
                + slot * (self.macro_grid_cells as u64) * 4,
            fluid_work_queue_address: addr(&self.fluid_work_queue) + slot * wq_slot_bytes,
            macro_water_chunks_address: addr(&self.macro_water_chunks)
                + slot
                    * (self.chunk_descriptor_capacity() as u64)
                    * (size_of::<MacroWaterChunkDesc>() as u64),
            micro_particles_address: addr(&self.micro_particles),
            micro_particle_state_address: addr(&self.micro_particle_state),
            coarse_fluid_occupancy_pool_address: addr(&self.coarse_fluid_occupancy_pool),
            coarse_fluid_id_pool_address: addr(&self.coarse_fluid_id_pool),
            coarse_fluid_work_queue_address: addr(&self.coarse_fluid_work_queue),
            settled_surfaces_address: if self.settled_table.is_some() {
                addr(&self.settled_surfaces)
            } else {
                0
            },
            camera_fluid_state,
            counts: [
                self.active_slots.len() as u32,
                self.max_work_items,
                self.micro_capacity,
                self.fluid_def_count,
            ],
            reserved: [
                self.last_macro_grid_origin[0] as u32,
                self.last_macro_grid_origin[1] as u32,
                self.macro_grid_side,
                self.described_chunk_count(),
            ],
            river_falls_address: addr(&self.river_falls.buffer)
                + slot * river_fall_slice_bytes() as u64,
            river_fall_block_count: self.river_fall_block_count(),
            river_fall_reach: self.river_falls.reach as f32,
        };
        let byte_offset = (slot * (size_of::<FluidGlobals>() as u64)) as usize;
        unsafe {
            let dst = self.fluid_globals_buffer.mapped_ptr.add(byte_offset) as *mut FluidGlobals;
            *dst = globals;
        }
        addr(&self.fluid_globals_buffer) + byte_offset as u64
    }

    pub fn sync_dirty_pages_and_descriptors(
        &mut self,
        gpu: &GpuContext,
        command_buffer: vk::CommandBuffer,
        frame_slot: u32,
        completed_graphics_timeline: u64,
        next_release_timeline: u64,
        camera_chunk: ChunkCoordinate,
        fluid_bridge: &crate::voxel_fluid_worker::FluidBridge,
    ) -> u32 {
        let _zone = vox_tracy::zone_span("fluid_gpu_sync");
        self.collect_retired_slots(completed_graphics_timeline);
        let generated_water = fluid_bridge.generated_water();
        let _ = self.store_settled_surfaces(
            gpu,
            command_buffer,
            camera_chunk,
            RegionReleaseTimeline {
                completed_value: completed_graphics_timeline,
                next_release_value: next_release_timeline,
            },
            &generated_water,
        );
        let deltas = fluid_bridge.try_take_gpu_deltas(self.upload_chunks_per_frame as usize);
        let slot_in_ring = (frame_slot % self.frames_in_flight) as usize;
        let staging_chunk_bytes =
            (FLUID_OCCUPANCY_WORDS_PER_SLOT + CHUNK_VOXEL_COUNT) * size_of::<u32>();
        let mut upload_count = 0usize;
        let mut has_water_change = false;

        for delta in deltas {
            match delta {
                crate::voxel_fluid_worker::FluidGpuDelta::Upsert {
                    coord,
                    occupancy,
                    cells,
                } => {
                    self.simulated_water.drained.remove(&coord);
                    if upload_count >= self.upload_chunks_per_frame as usize {
                        break;
                    }
                    let Some((slot_index, _)) = self.acquire_slot(coord) else {
                        fluid_bridge.requeue_gpu_delta_if_absent(
                            crate::voxel_fluid_worker::FluidGpuDelta::Upsert {
                                coord,
                                occupancy,
                                cells,
                            },
                        );
                        continue;
                    };
                    let staging_offset = (slot_in_ring * self.upload_chunks_per_frame as usize
                        + upload_count)
                        * staging_chunk_bytes;
                    let occ_bytes = FLUID_OCCUPANCY_WORDS_PER_SLOT * size_of::<u32>();
                    let cells_bytes = CHUNK_VOXEL_COUNT * size_of::<u32>();
                    unsafe {
                        let occ_ptr = self.staging_ring.mapped_ptr.add(staging_offset)
                            as *mut [u32; FLUID_OCCUPANCY_WORDS_PER_SLOT];
                        let cells_ptr = self.staging_ring.mapped_ptr.add(staging_offset + occ_bytes)
                            as *mut [u32; CHUNK_VOXEL_COUNT];
                        std::ptr::copy_nonoverlapping(
                            occupancy.as_ptr(),
                            occ_ptr as *mut u32,
                            FLUID_OCCUPANCY_WORDS_PER_SLOT,
                        );
                        std::ptr::copy_nonoverlapping(
                            cells.as_ptr(),
                            cells_ptr as *mut u32,
                            CHUNK_VOXEL_COUNT,
                        );
                        let occ_region = [vk::BufferCopy::default()
                            .src_offset(staging_offset as u64)
                            .dst_offset((slot_index as u64) * occ_bytes as u64)
                            .size(occ_bytes as u64)];
                        gpu.device.cmd_copy_buffer(
                            command_buffer,
                            self.staging_ring.handle,
                            self.fluid_occupancy_pool.handle,
                            &occ_region,
                        );
                        let cells_region = [vk::BufferCopy::default()
                            .src_offset((staging_offset + occ_bytes) as u64)
                            .dst_offset((slot_index as u64) * cells_bytes as u64)
                            .size(cells_bytes as u64)];
                        gpu.device.cmd_copy_buffer(
                            command_buffer,
                            self.staging_ring.handle,
                            self.fluid_cell_pool.handle,
                            &cells_region,
                        );
                    }
                    self.simulated_water.occupancy.insert(coord, occupancy);
                    has_water_change = true;
                    upload_count += 1;
                }
                crate::voxel_fluid_worker::FluidGpuDelta::Drained { coord } => {
                    self.simulated_water.occupancy.remove(&coord);
                    self.simulated_water.drained.insert(coord);
                    has_water_change = true;
                    if let Some(&entry) = self.active_slots.get(&coord) {
                        self.retire_slot(coord, entry.generation, next_release_timeline);
                    }
                }
                crate::voxel_fluid_worker::FluidGpuDelta::Remove { coord } => {
                    self.simulated_water.occupancy.remove(&coord);
                    self.simulated_water.drained.remove(&coord);
                    has_water_change = true;
                    if let Some(&entry) = self.active_slots.get(&coord) {
                        self.retire_slot(coord, entry.generation, next_release_timeline);
                    }
                }
            }
        }

        self.river_falls.update(
            gpu,
            slot_in_ring,
            self.frames_in_flight,
            camera_chunk,
            generated_water,
            &self.simulated_water,
            has_water_change,
        );

        let desc_base_index = slot_in_ring * self.chunk_descriptor_capacity() as usize;
        let desc_byte_offset = desc_base_index * size_of::<MacroWaterChunkDesc>();
        let described_count = self.described_chunk_count() as usize;
        unsafe {
            let dst = self.macro_water_chunks_staging.mapped_ptr.add(desc_byte_offset)
                as *mut MacroWaterChunkDesc;
            let mut idx = 0usize;
            for (&coord, &entry) in &self.active_slots {
                if idx >= self.max_slots as usize {
                    break;
                }
                *dst.add(idx) = MacroWaterChunkDesc {
                    chunk_world_origin: [
                        coord[0] * CHUNK_SIZE,
                        coord[1] * CHUNK_SIZE,
                        coord[2] * CHUNK_SIZE,
                    ],
                    water_surface_y: 0.0,
                    fluid_id: entry.slot_index,
                    body_id: 0,
                    mask_flags: 0,
                    reserved: 0,
                    neighbor_slots: [
                        self.slot_of([coord[0] + 1, coord[1], coord[2]]),
                        self.slot_of([coord[0] - 1, coord[1], coord[2]]),
                        self.slot_of([coord[0], coord[1] + 1, coord[2]]),
                        self.slot_of([coord[0], coord[1] - 1, coord[2]]),
                        self.slot_of([coord[0], coord[1], coord[2] + 1]),
                        self.slot_of([coord[0], coord[1], coord[2] - 1]),
                    ],
                    padding: [0, 0],
                };
                idx += 1;
            }
            let drained_count = described_count.saturating_sub(idx);
            for (offset, &coord) in self.simulated_water.drained.iter().take(drained_count).enumerate() {
                *dst.add(idx + offset) = MacroWaterChunkDesc {
                    chunk_world_origin: coord.map(|axis| axis * CHUNK_SIZE),
                    fluid_id: FLUID_SLOT_INVALID,
                    neighbor_slots: [FLUID_SLOT_INVALID; 6],
                    ..MacroWaterChunkDesc::default()
                };
            }
        }
        if described_count > 0 {
            let copy_bytes = (described_count * size_of::<MacroWaterChunkDesc>()) as u64;
            let _ = self.macro_water_chunks_staging.flush_allocation(gpu);
            let region = [vk::BufferCopy::default()
                .src_offset(desc_byte_offset as u64)
                .dst_offset(desc_byte_offset as u64)
                .size(copy_bytes)];
            unsafe {
                gpu.device.cmd_copy_buffer(
                    command_buffer,
                    self.macro_water_chunks_staging.handle,
                    self.macro_water_chunks.handle,
                    &region,
                );
            }
        }
        let macro_origin = [
            camera_chunk[0] - self.macro_grid_radius,
            camera_chunk[2] - self.macro_grid_radius,
        ];
        self.last_macro_grid_origin = macro_origin;
        let layer_slice_bytes = (self.macro_grid_cells as usize) * size_of::<u32>();
        let layer_byte_offset = slot_in_ring * layer_slice_bytes;
        unsafe {
            let layer_masks = std::slice::from_raw_parts_mut(
                self.macro_simulated_layers_staging
                    .mapped_ptr
                    .add(layer_byte_offset) as *mut u32,
                self.macro_grid_cells as usize,
            );
            layer_masks.fill(0);
            let grid_side = self.macro_grid_side as i32;
            for coord in self.active_slots.keys().chain(self.simulated_water.drained.iter()) {
                let offset_x = coord[0] - macro_origin[0];
                let offset_z = coord[2] - macro_origin[1];
                if offset_x >= 0
                    && offset_x < grid_side
                    && offset_z >= 0
                    && offset_z < grid_side
                {
                    let column_index = (offset_x + offset_z * grid_side) as usize;
                    layer_masks[column_index] |= 1u32 << (coord[1].clamp(0, 31) as u32);
                }
            }
        }
        let _ = self.macro_simulated_layers_staging.flush_allocation(gpu);
        let layer_region = [vk::BufferCopy::default()
            .src_offset(layer_byte_offset as u64)
            .dst_offset(layer_byte_offset as u64)
            .size(layer_slice_bytes as u64)];
        unsafe {
            gpu.device.cmd_copy_buffer(
                command_buffer,
                self.macro_simulated_layers_staging.handle,
                self.macro_simulated_layers.handle,
                &layer_region,
            );
        }
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(
                vk::PipelineStageFlags2::COMPUTE_SHADER
                    | gpu.geometry.kind().geometry_pipeline_stage(),
            )
            .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)];
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                command_buffer,
                &vk::DependencyInfo::default().memory_barriers(&barrier),
            );
        }

        vox_tracy::plot_f64("fluid_active_gpu_slots", self.active_slots.len() as f64);
        vox_tracy::plot_f64("fluid_suppressed_coords", self.simulated_water.drained.len() as f64);

        self.active_slots.len() as u32
    }

    fn described_chunk_count(&self) -> u32 {
        ((self.active_slots.len() + self.simulated_water.drained.len()) as u32)
            .min(self.chunk_descriptor_capacity())
    }

    fn chunk_descriptor_capacity(&self) -> u32 {
        self.max_slots * CHUNK_DESCRIPTORS_PER_SLOT
    }

    fn store_settled_surfaces(
        &mut self,
        gpu: &GpuContext,
        command_buffer: vk::CommandBuffer,
        camera_chunk: ChunkCoordinate,
        timeline: RegionReleaseTimeline,
        water: &GeneratedWater,
    ) -> bool {
        let Some(table) = &mut self.settled_table else {
            return false;
        };
        let _zone = vox_tracy::zone_span("settled_water_upload");
        let change = table.update(
            camera_chunk,
            timeline,
            SETTLED_TILE_WRITES_PER_FRAME,
            |_| true,
            |region| {
                water
                    .tile(region)
                    .map(|tile| bytemuck::cast_slice(&tile.surfaces))
            },
        );
        if self.settled_surfaces_initialized && change.added.is_empty() && change.removed.is_empty()
        {
            return false;
        }
        let _ = self.settled_surfaces_staging.flush_allocation(gpu);
        let mut copy_regions: Vec<vk::BufferCopy> = Vec::with_capacity(1 + change.added.len());
        copy_regions.push(
            vk::BufferCopy::default()
                .src_offset(0)
                .dst_offset(0)
                .size(self.settled_entries_bytes as u64),
        );
        let side = self.settled_hydrology_side as i32;
        for region in change.added {
            let slot_index =
                (region[0].rem_euclid(side) + region[1].rem_euclid(side) * side) as usize;
            let offset = (self.settled_entries_bytes + slot_index * SETTLED_TILE_BYTES) as u64;
            if copy_regions.iter().any(|existing| existing.dst_offset == offset) {
                continue;
            }
            copy_regions.push(
                vk::BufferCopy::default()
                    .src_offset(offset)
                    .dst_offset(offset)
                    .size(SETTLED_TILE_BYTES as u64),
            );
        }
        unsafe {
            gpu.device.cmd_copy_buffer(
                command_buffer,
                self.settled_surfaces_staging.handle,
                self.settled_surfaces.handle,
                &copy_regions,
            );
        }
        self.settled_surfaces_initialized = true;
        true
    }
}
