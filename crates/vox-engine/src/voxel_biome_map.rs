use std::collections::VecDeque;
use std::mem::size_of;
use std::sync::Arc;
use std::time::Duration;

use ash::vk;
use parking_lot::{Condvar, Mutex};
use vox_vpack::atmosphere::{BiomeAtmosphere, TINT_MULTIPLIER_LIMIT};

use crate::biome_lookup::BiomeLookup;
use crate::job_system::{JobPriority, JobSystem};
use crate::vulkan::{GpuBuffer, GpuContext};

pub(crate) const BIOME_MAP_TILES_PER_AXIS: i32 = 32;
pub(crate) const BIOME_MAP_TEXELS_PER_TILE: i32 = 16;
pub(crate) const BIOME_MAP_BLOCKS_PER_TEXEL: i32 = 4;
const TILE_COUNT: usize = (BIOME_MAP_TILES_PER_AXIS * BIOME_MAP_TILES_PER_AXIS) as usize;
const TEXELS_PER_TILE: usize = (BIOME_MAP_TEXELS_PER_TILE * BIOME_MAP_TEXELS_PER_TILE) as usize;
const WORDS_PER_TILE: usize = TEXELS_PER_TILE * 2;
const TILE_BYTES: vk::DeviceSize = (WORDS_PER_TILE * size_of::<u32>()) as vk::DeviceSize;
const BLOCKS_PER_TILE: i32 = BIOME_MAP_TEXELS_PER_TILE * BIOME_MAP_BLOCKS_PER_TEXEL;
const TILE_UPLOADS_PER_FRAME: usize = 64;
const TONE_FILTER_RADIUS: i32 = 2;
const PADDED_SIDE: usize = (BIOME_MAP_TEXELS_PER_TILE + TONE_FILTER_RADIUS * 2) as usize;
const BLEND_SAMPLE_STEP: i32 = 8;
const BLEND_SAMPLE_RADIUS: i32 = 4;
const BLEND_RADIUS_BLOCKS: f32 = 40.0;
const _: () = assert!(TILE_COUNT as u64 * TILE_BYTES == vox_config::BIOME_TINT_MAP_BYTES);

pub(crate) type BiomeWeights = Vec<(u16, f32)>;

pub(crate) struct VoxelBiomeMap {
    shared: Option<Arc<SharedBiomeMap>>,
    buffer: Option<GpuBuffer>,
    staging: Option<GpuBuffer>,
    window_origin: Option<[i32; 2]>,
    weights: BiomeWeights,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BiomeTile {
    coordinate: [i32; 2],
    words: Box<[u32; WORDS_PER_TILE]>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BiomeMapUpdate {
    Tile(BiomeTile),
    Window([i32; 2]),
}

struct BiomeMapBuilder {
    lookup: BiomeLookup,
    tones: Vec<[u32; 2]>,
    window_origin: Option<[i32; 2]>,
    stored: Vec<Option<[i32; 2]>>,
    finished: Vec<bool>,
}

struct SharedBiomeMap {
    job_system: Arc<JobSystem>,
    state: Mutex<BiomeMapState>,
    idle: Condvar,
    worker: Mutex<BiomeMapWorkerState>,
}

struct BiomeMapWorkerState {
    builder: BiomeMapBuilder,
    blended_block: Option<[i32; 2]>,
    builds_tiles: bool,
}

#[derive(Default)]
struct BiomeMapState {
    camera_block: Option<[i32; 2]>,
    stopping: bool,
    in_flight: bool,
    has_more_tiles: bool,
    interval_ticks: u64,
    tiles_per_step: usize,
    updates: VecDeque<BiomeMapUpdate>,
    weights: Option<BiomeWeights>,
}

struct BiomeMapPanicGuard {
    shared: Arc<SharedBiomeMap>,
    armed: bool,
}

impl VoxelBiomeMap {
    pub(crate) fn create(
        gpu: &GpuContext,
        frames_in_flight: u32,
        lookup: Option<BiomeLookup>,
        atmospheres: &[BiomeAtmosphere],
        job_system: Arc<JobSystem>,
    ) -> ash::prelude::VkResult<Self> {
        let mut map = Self {
            shared: None,
            buffer: None,
            staging: None,
            window_origin: None,
            weights: BiomeWeights::new(),
        };
        let has_atmosphere = atmospheres
            .iter()
            .any(|atmosphere| *atmosphere != BiomeAtmosphere::neutral(atmosphere.fog.base));
        let Some(lookup) = lookup.filter(|_| has_atmosphere) else {
            return Ok(map);
        };
        if atmospheres.iter().any(changes_vegetation_tone) {
            map.create_buffers(gpu, frames_in_flight)?;
        }
        let builder = BiomeMapBuilder::new(lookup, atmospheres);
        let builds_tiles = map.buffer.is_some();
        map.shared = Some(Arc::new(SharedBiomeMap {
            job_system,
            state: Mutex::new(BiomeMapState::default()),
            idle: Condvar::new(),
            worker: Mutex::new(BiomeMapWorkerState {
                builder,
                blended_block: None,
                builds_tiles,
            }),
        }));
        Ok(map)
    }

    pub(crate) fn destroy(&mut self, gpu: &GpuContext) {
        self.stop();
        for mut buffer in [self.buffer.take(), self.staging.take()]
            .into_iter()
            .flatten()
        {
            buffer.destroy(gpu);
        }
        self.window_origin = None;
    }

    pub(crate) fn weights(&self) -> &[(u16, f32)] {
        &self.weights
    }

    pub(crate) fn address(&self, gpu: &GpuContext) -> u64 {
        match (self.buffer.as_ref(), self.window_origin) {
            (Some(buffer), Some(_)) => buffer.device_address(gpu),
            _ => 0,
        }
    }

    pub(crate) fn window_texel_origin(&self) -> [i32; 4] {
        let [tile_x, tile_z] = self.window_origin.unwrap_or_default();
        [
            tile_x * BIOME_MAP_TEXELS_PER_TILE,
            tile_z * BIOME_MAP_TEXELS_PER_TILE,
            0,
            0,
        ]
    }

    pub(crate) fn record_updates(
        &mut self,
        gpu: &GpuContext,
        command_buffer: vk::CommandBuffer,
        frame_slot: u32,
        camera_position: [f32; 3],
    ) {
        let updates = self.exchange_with_worker(camera_position);
        let (Some(buffer), Some(staging)) = (self.buffer.as_ref(), self.staging.as_ref()) else {
            return;
        };
        let _zone = vox_tracy::zone_span("biome_map_upload");
        let staging_base = frame_slot as vk::DeviceSize * staging_slot_bytes();
        let mut regions: Vec<vk::BufferCopy> = Vec::with_capacity(updates.len());
        for update in updates {
            match update {
                BiomeMapUpdate::Window(origin) => self.window_origin = Some(origin),
                BiomeMapUpdate::Tile(tile) => {
                    let source_offset = staging_base + regions.len() as vk::DeviceSize * TILE_BYTES;
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            tile.words.as_ptr().cast::<u8>(),
                            staging.mapped_ptr.add(source_offset as usize),
                            TILE_BYTES as usize,
                        );
                    }
                    let copy_region = vk::BufferCopy::default()
                        .src_offset(source_offset)
                        .dst_offset(tile_slot(tile.coordinate) as vk::DeviceSize * TILE_BYTES)
                        .size(TILE_BYTES);
                    if let Some(existing) = regions
                        .iter_mut()
                        .find(|region| region.dst_offset == copy_region.dst_offset)
                    {
                        existing.src_offset = copy_region.src_offset;
                    } else {
                        regions.push(copy_region);
                    }
                }
            }
        }
        if regions.is_empty() {
            return;
        }
        if let Err(error) = staging.flush_allocation(gpu) {
            tracing::warn!("Falha ao enviar o mapa de biomas: {}", error);
            return;
        }
        copy_with_shader_barriers(gpu, command_buffer, staging.handle, buffer.handle, &regions);
    }

    fn create_buffers(
        &mut self,
        gpu: &GpuContext,
        frames_in_flight: u32,
    ) -> ash::prelude::VkResult<()> {
        let buffer = GpuBuffer::create(
            gpu,
            vox_config::BIOME_TINT_MAP_BYTES,
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
                | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        #[cfg(debug_assertions)]
        crate::debug::journal::vram_capture::name_buffer(&buffer, "biome_tint_map", None);
        self.buffer = Some(buffer);
        self.staging = Some(GpuBuffer::create_host_sequential(
            gpu,
            frames_in_flight as vk::DeviceSize * staging_slot_bytes(),
            vk::BufferUsageFlags::TRANSFER_SRC,
        )?);
        Ok(())
    }

    fn exchange_with_worker(&mut self, camera_position: [f32; 3]) -> Vec<BiomeMapUpdate> {
        let Some(shared) = self.shared.as_ref() else {
            return Vec::new();
        };
        let camera_block = [
            snap_to_texel(camera_position[0]),
            snap_to_texel(camera_position[2]),
        ];
        let (updates, should_submit) = {
            let mut state = shared.state.lock();
            let camera_changed = state.camera_block != Some(camera_block);
            if camera_changed {
                state.camera_block = Some(camera_block);
            }
            if let Some(weights) = state.weights.take() {
                self.weights = weights;
            }
            let mut updates = Vec::new();
            let mut tile_count = 0;
            while tile_count < TILE_UPLOADS_PER_FRAME
                && let Some(update) = state.updates.pop_front()
            {
                tile_count += usize::from(matches!(update, BiomeMapUpdate::Tile(_)));
                updates.push(update);
            }
            let should_submit =
                !state.stopping && !state.in_flight && (camera_changed || state.has_more_tiles);
            if should_submit {
                state.in_flight = true;
            }
            (updates, should_submit)
        };
        if should_submit {
            submit_biome_map_job(shared, 0);
        }
        updates
    }

    pub(crate) fn apply_scheduler_config(
        &mut self,
        config: &vox_config::SimulationSchedulerConfig,
    ) {
        let Some(shared) = self.shared.as_ref() else {
            return;
        };
        let mut state = shared.state.lock();
        state.interval_ticks = u64::from(config.biome_map_interval_ticks.max(1));
        state.tiles_per_step = config.biome_tiles_per_step.max(1) as usize;
    }

    pub(crate) fn stop(&mut self) {
        let Some(shared) = self.shared.as_ref() else {
            return;
        };
        let mut state = shared.state.lock();
        state.stopping = true;
        while state.in_flight {
            shared.idle.wait(&mut state);
        }
    }
}

impl Drop for BiomeMapPanicGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut state = self.shared.state.lock();
        state.in_flight = false;
        self.shared.idle.notify_all();
    }
}

impl Drop for VoxelBiomeMap {
    fn drop(&mut self) {
        self.stop();
    }
}

impl BiomeMapBuilder {
    fn new(lookup: BiomeLookup, atmospheres: &[BiomeAtmosphere]) -> Self {
        Self {
            lookup,
            tones: atmospheres
                .iter()
                .map(|atmosphere| [pack_tone(atmosphere.grass), pack_tone(atmosphere.foliage)])
                .collect(),
            window_origin: None,
            stored: vec![None; TILE_COUNT],
            finished: vec![false; TILE_COUNT],
        }
    }

    fn move_window(&mut self, camera_block: [i32; 2]) -> Vec<BiomeMapUpdate> {
        let origin = camera_block
            .map(|block| block.div_euclid(BLOCKS_PER_TILE) - BIOME_MAP_TILES_PER_AXIS / 2);
        if self.window_origin == Some(origin) {
            return Vec::new();
        }
        let previous_origin = self.window_origin.replace(origin);
        let camera_tone = self.tone_at(camera_block);
        let mut updates = Vec::new();
        for coordinate in window_tiles(origin) {
            let slot = tile_slot(coordinate);
            if self.stored[slot] == Some(coordinate) {
                continue;
            }
            let tone = previous_origin
                .and_then(|previous| self.nearest_known_tone(previous, coordinate))
                .unwrap_or(camera_tone);
            self.stored[slot] = Some(coordinate);
            self.finished[slot] = false;
            updates.push(BiomeMapUpdate::Tile(BiomeTile::flat(coordinate, tone)));
        }
        updates.push(BiomeMapUpdate::Window(origin));
        updates
    }

    fn next_tile(&mut self, camera_block: [i32; 2]) -> Option<BiomeTile> {
        let origin = self.window_origin?;
        let coordinate = window_tiles(origin)
            .filter(|coordinate| !self.finished[tile_slot(*coordinate)])
            .min_by_key(|coordinate| {
                (0..2)
                    .map(|axis| {
                        let center = coordinate[axis] * BLOCKS_PER_TILE + BLOCKS_PER_TILE / 2;
                        i64::from(center - camera_block[axis]).pow(2)
                    })
                    .sum::<i64>()
            })?;
        self.finished[tile_slot(coordinate)] = true;
        Some(self.build_tile(coordinate))
    }

    fn build_tile(&mut self, coordinate: [i32; 2]) -> BiomeTile {
        let _zone = vox_tracy::zone_span("biome_map_build");
        let origin_texel = coordinate.map(|tile| tile * BIOME_MAP_TEXELS_PER_TILE);
        let samples: Vec<[u32; 2]> = (0..PADDED_SIDE * PADDED_SIDE)
            .map(|index| {
                let texel_x = origin_texel[0] + (index % PADDED_SIDE) as i32 - TONE_FILTER_RADIUS;
                let texel_z = origin_texel[1] + (index / PADDED_SIDE) as i32 - TONE_FILTER_RADIUS;
                self.tone_at([
                    texel_x * BIOME_MAP_BLOCKS_PER_TEXEL + BIOME_MAP_BLOCKS_PER_TEXEL / 2,
                    texel_z * BIOME_MAP_BLOCKS_PER_TEXEL + BIOME_MAP_BLOCKS_PER_TEXEL / 2,
                ])
            })
            .collect();
        let mut tile = BiomeTile::flat(coordinate, [0; 2]);
        let side = BIOME_MAP_TEXELS_PER_TILE as usize;
        for texel_index in 0..TEXELS_PER_TILE {
            let tone = average_tone(&samples, texel_index % side, texel_index / side);
            tile.words[texel_index * 2] = tone[0];
            tile.words[texel_index * 2 + 1] = tone[1];
        }
        tile
    }

    fn weights_around(&mut self, camera_block: [i32; 2]) -> BiomeWeights {
        let mut weights = BiomeWeights::new();
        let mut total = 0.0;
        for step_z in -BLEND_SAMPLE_RADIUS..=BLEND_SAMPLE_RADIUS {
            for step_x in -BLEND_SAMPLE_RADIUS..=BLEND_SAMPLE_RADIUS {
                let offset = [step_x * BLEND_SAMPLE_STEP, step_z * BLEND_SAMPLE_STEP];
                let distance = ((offset[0] * offset[0] + offset[1] * offset[1]) as f32).sqrt();
                let weight = 1.0 - distance / BLEND_RADIUS_BLOCKS;
                if weight <= 0.0 {
                    continue;
                }
                let Some(biome) = self.biome_at([
                    camera_block[0] + offset[0],
                    camera_block[1] + offset[1],
                ]) else {
                    continue;
                };
                total += weight;
                match weights.iter_mut().find(|(known, _)| *known == biome) {
                    Some((_, sum)) => *sum += weight,
                    None => weights.push((biome, weight)),
                }
            }
        }
        for (_, weight) in &mut weights {
            *weight /= total;
        }
        weights
    }

    fn tone_at(&mut self, block: [i32; 2]) -> [u32; 2] {
        self.biome_at(block)
            .and_then(|biome| self.tones.get(usize::from(biome)).copied())
            .unwrap_or_else(|| [pack_tone([1.0; 3]); 2])
    }

    fn biome_at(&mut self, block: [i32; 2]) -> Option<u16> {
        self.lookup
            .biome_at(block[0], block[1])
            .and_then(|biome| u16::try_from(biome).ok())
    }

    fn nearest_known_tone(
        &mut self,
        previous: [i32; 2],
        coordinate: [i32; 2],
    ) -> Option<[u32; 2]> {
        let last = BIOME_MAP_TILES_PER_AXIS - 1;
        let nearest: [i32; 2] = std::array::from_fn(|axis| {
            coordinate[axis].clamp(previous[axis], previous[axis] + last)
        });
        let distance = (0..2)
            .map(|axis| (coordinate[axis] - nearest[axis]).abs())
            .max()
            .unwrap_or(0);
        (distance < BIOME_MAP_TILES_PER_AXIS / 2).then(|| {
            self.tone_at(nearest.map(|tile| tile * BLOCKS_PER_TILE + BLOCKS_PER_TILE / 2))
        })
    }
}

impl BiomeTile {
    fn flat(coordinate: [i32; 2], tone: [u32; 2]) -> Self {
        Self {
            coordinate,
            words: Box::new(std::array::from_fn(|index| tone[index % 2])),
        }
    }
}

pub(crate) fn copy_with_shader_barriers(
    gpu: &GpuContext,
    command_buffer: vk::CommandBuffer,
    source: vk::Buffer,
    destination: vk::Buffer,
    regions: &[vk::BufferCopy],
) {
    let shader_stages = vk::PipelineStageFlags2::COMPUTE_SHADER
        | vk::PipelineStageFlags2::MESH_SHADER_EXT
        | vk::PipelineStageFlags2::FRAGMENT_SHADER;
    let before_copy = [vk::BufferMemoryBarrier2::default()
        .src_stage_mask(shader_stages)
        .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)
        .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
        .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
        .buffer(destination)
        .size(vk::WHOLE_SIZE)];
    let after_copy = [vk::BufferMemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
        .dst_stage_mask(shader_stages)
        .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)
        .buffer(destination)
        .size(vk::WHOLE_SIZE)];
    unsafe {
        gpu.device.cmd_pipeline_barrier2(
            command_buffer,
            &vk::DependencyInfo::default().buffer_memory_barriers(&before_copy),
        );
        gpu.device
            .cmd_copy_buffer(command_buffer, source, destination, regions);
        gpu.device.cmd_pipeline_barrier2(
            command_buffer,
            &vk::DependencyInfo::default().buffer_memory_barriers(&after_copy),
        );
    }
}

fn submit_biome_map_job(shared: &Arc<SharedBiomeMap>, delay_ms: u64) {
    let worker_shared = Arc::clone(shared);
    let submitted = if delay_ms > 0 {
        shared.job_system.submit_after(
            Duration::from_millis(delay_ms),
            JobPriority::Background,
            move || {
                run_biome_map_step(worker_shared);
            },
        )
    } else {
        shared
            .job_system
            .submit(JobPriority::Background, move || {
                run_biome_map_step(worker_shared);
            })
    };
    if !submitted {
        let mut state = shared.state.lock();
        state.in_flight = false;
        shared.idle.notify_all();
    }
}

fn run_biome_map_step(shared: Arc<SharedBiomeMap>) {
    let _zone = vox_tracy::zone_span("job_biome_map_step");
    let mut panic_guard = BiomeMapPanicGuard {
        shared: Arc::clone(&shared),
        armed: true,
    };
    let (camera_block, tiles_per_step) = {
        let state = shared.state.lock();
        if state.stopping {
            drop(state);
            let mut state = shared.state.lock();
            state.in_flight = false;
            shared.idle.notify_all();
            panic_guard.armed = false;
            return;
        }
        (state.camera_block, state.tiles_per_step.max(1))
    };
    let Some(camera_block) = camera_block else {
        let mut state = shared.state.lock();
        state.in_flight = false;
        shared.idle.notify_all();
        panic_guard.armed = false;
        return;
    };
    let (weights, updates, has_more_tiles) = {
        let mut worker = shared.worker.lock();
        let weights = (worker.blended_block != Some(camera_block)).then(|| {
            worker.blended_block = Some(camera_block);
            worker.builder.weights_around(camera_block)
        });
        let mut updates = Vec::new();
        let has_more_tiles = if worker.builds_tiles {
            updates = worker.builder.move_window(camera_block);
            for _ in 0..tiles_per_step {
                if let Some(tile) = worker.builder.next_tile(camera_block) {
                    updates.push(BiomeMapUpdate::Tile(tile));
                } else {
                    break;
                }
            }
            worker.builder.finished.contains(&false)
        } else {
            false
        };
        (weights, updates, has_more_tiles)
    };
    let resubmit_delay = {
        let mut state = shared.state.lock();
        if weights.is_some() {
            state.weights = weights;
        }
        state.updates.extend(updates);
        state.has_more_tiles = has_more_tiles;
        let needs_more =
            !state.stopping && (has_more_tiles || state.camera_block != Some(camera_block));
        if !needs_more {
            state.in_flight = false;
            shared.idle.notify_all();
        }
        panic_guard.armed = false;
        needs_more.then(|| state.interval_ticks.saturating_sub(1) * 1000 / 60)
    };
    if let Some(delay_ms) = resubmit_delay {
        submit_biome_map_job(&shared, delay_ms);
    }
}

fn changes_vegetation_tone(atmosphere: &BiomeAtmosphere) -> bool {
    atmosphere.grass != [1.0; 3] || atmosphere.foliage != [1.0; 3]
}

fn staging_slot_bytes() -> vk::DeviceSize {
    TILE_UPLOADS_PER_FRAME as vk::DeviceSize * TILE_BYTES
}

fn snap_to_texel(position: f32) -> i32 {
    (position.floor() as i32).div_euclid(BIOME_MAP_BLOCKS_PER_TEXEL) * BIOME_MAP_BLOCKS_PER_TEXEL
}

fn window_tiles(origin: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
    (0..TILE_COUNT as i32).map(move |index| {
        [
            origin[0] + index % BIOME_MAP_TILES_PER_AXIS,
            origin[1] + index / BIOME_MAP_TILES_PER_AXIS,
        ]
    })
}

fn tile_slot(coordinate: [i32; 2]) -> usize {
    let [x, z] = coordinate.map(|tile| tile.rem_euclid(BIOME_MAP_TILES_PER_AXIS));
    (z * BIOME_MAP_TILES_PER_AXIS + x) as usize
}

// bits 0..8 = vermelho | bits 8..16 = verde | bits 16..24 = azul
fn pack_tone(tone: [f32; 3]) -> u32 {
    tone.iter().enumerate().fold(0, |packed, (channel, value)| {
        let quantized = (value / TINT_MULTIPLIER_LIMIT * 255.0).round().clamp(0.0, 255.0) as u32;
        packed | quantized << (channel * 8)
    })
}

fn average_tone(samples: &[[u32; 2]], texel_x: usize, texel_z: usize) -> [u32; 2] {
    let width = (TONE_FILTER_RADIUS * 2 + 1) as usize;
    let mut sums = [[0u32; 3]; 2];
    for row in texel_z..texel_z + width {
        for sample in &samples[row * PADDED_SIDE + texel_x..row * PADDED_SIDE + texel_x + width] {
            for (sum, tone) in sums.iter_mut().zip(sample) {
                for (channel, value) in sum.iter_mut().enumerate() {
                    *value += (tone >> (channel * 8)) & 0xFF;
                }
            }
        }
    }
    let sample_count = (width * width) as u32;
    sums.map(|sum| {
        sum.iter().enumerate().fold(0, |packed, (channel, value)| {
            packed | ((value + sample_count / 2) / sample_count) << (channel * 8)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voxel_biome_map_packs_multipliers_around_one() {
        let packed = pack_tone([0.0, 1.0, 2.0]);
        assert_eq!(packed & 0xFF, 0);
        assert_eq!((packed >> 8) & 0xFF, 128);
        assert_eq!((packed >> 16) & 0xFF, 255);
    }

    #[test]
    fn voxel_biome_map_tiles_use_one_slot_each() {
        let mut slots: Vec<usize> = window_tiles([-37, 12]).map(tile_slot).collect();
        slots.sort_unstable();
        assert!(slots.iter().copied().eq(0..TILE_COUNT));
    }

    #[test]
    fn voxel_biome_map_mixes_tones_between_neighbours() {
        let samples: Vec<[u32; 2]> = (0..PADDED_SIDE * PADDED_SIDE)
            .map(|index| {
                let tone = if index % PADDED_SIDE < PADDED_SIDE / 2 { 0 } else { 200 };
                [tone, 100]
            })
            .collect();
        let row: Vec<u32> = (0..BIOME_MAP_TEXELS_PER_TILE as usize)
            .map(|texel_x| average_tone(&samples, texel_x, 3)[0])
            .collect();
        assert_eq!(row[0], 0);
        assert_eq!(row[BIOME_MAP_TEXELS_PER_TILE as usize - 1], 200);
        assert!(row.windows(2).all(|pair| pair[1] >= pair[0] && pair[1] - pair[0] <= 40));
        assert_eq!(average_tone(&samples, 5, 5)[1], 100);
    }
}
