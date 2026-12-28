use std::f64::consts::TAU;
use std::path::Path;

use ash::vk;

use crate::config::{CloudMode, Config};
use crate::voxel_gpu_pipelines::{create_compute_pipeline, load_shader_module};
use crate::wind::cloud_drift;
use crate::vulkan::{GpuBuffer, GpuContext, upload_bytes_to_device_buffer_graphics};
use crate::world_clock::{WORLD_CLOCK_TICKS_PER_SECOND, WorldClock};

pub(crate) const CLOUD_MAP_SIZE: usize = 256;
const CLOUD_CELL_WIDTH: f64 = 12.0;
const CLOUD_MAP_BLOCKS: f64 = CLOUD_MAP_SIZE as f64 * CLOUD_CELL_WIDTH;
const CLOUD_OCTAVES: [(usize, f32); 4] = [(12, 1.0), (24, 0.55), (48, 0.3), (96, 0.14)];
const CLOUD_SHADOW_MINIMUM: f32 = 0.65;
const COVERAGE_VARIATION: f64 = 0.16;
const COVERAGE_CYCLES_PER_DAY: f64 = 1.7;
const COVERAGE_MAXIMUM: f64 = 0.92;
const SECONDS_PER_MINUTE: f64 = 60.0;
const _: () = assert!((CLOUD_MAP_SIZE * CLOUD_MAP_SIZE) as u64 == vox_config::CLOUD_MAP_BYTES);

pub(crate) struct VoxelClouds {
    shader_module: vk::ShaderModule,
    pipeline: vk::Pipeline,
    coverage_map: Option<GpuBuffer>,
    seed: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CloudLayerState {
    pub(crate) layer: [f32; 4],
    pub(crate) motion: [f32; 4],
}

impl VoxelClouds {
    pub(crate) fn create(
        gpu: &GpuContext,
        shader_dir: &Path,
        one_time_cmd: vk::CommandBuffer,
        seed: u32,
        enabled: bool,
    ) -> ash::prelude::VkResult<Self> {
        let shader_module = load_shader_module(&gpu.device, &shader_dir.join("clouds.spv"))?;
        let pipeline = create_compute_pipeline(gpu, shader_module, c"main")?;
        let mut clouds = Self {
            shader_module,
            pipeline,
            coverage_map: None,
            seed,
        };
        clouds.ensure_map(gpu, one_time_cmd, enabled)?;
        Ok(clouds)
    }

    pub(crate) fn ensure_map(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        enabled: bool,
    ) -> ash::prelude::VkResult<()> {
        if enabled && self.coverage_map.is_none() {
            let coverage_map = GpuBuffer::create(
                gpu,
                vox_config::CLOUD_MAP_BYTES,
                vk::BufferUsageFlags::STORAGE_BUFFER
                    | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
                    | vk::BufferUsageFlags::TRANSFER_DST,
            )?;
            #[cfg(debug_assertions)]
            crate::debug::journal::vram_capture::name_buffer(&coverage_map, "cloud_map", None);
            upload_bytes_to_device_buffer_graphics(
                gpu,
                one_time_cmd,
                &coverage_map_from_seed(self.seed),
                coverage_map.handle,
            )?;
            self.coverage_map = Some(coverage_map);
        } else if !enabled && let Some(mut coverage_map) = self.coverage_map.take() {
            coverage_map.destroy(gpu);
        }
        Ok(())
    }

    pub(crate) fn destroy(&mut self, gpu: &GpuContext) {
        if let Some(mut coverage_map) = self.coverage_map.take() {
            coverage_map.destroy(gpu);
        }
        unsafe {
            gpu.device.destroy_pipeline(self.pipeline, None);
            gpu.device.destroy_shader_module(self.shader_module, None);
        }
        self.pipeline = vk::Pipeline::null();
        self.shader_module = vk::ShaderModule::null();
    }

    pub(crate) fn map_address(&self, gpu: &GpuContext) -> u64 {
        self.coverage_map
            .as_ref()
            .map_or(0, |coverage_map| coverage_map.device_address(gpu))
    }

    pub(crate) fn active_pipeline(&self) -> Option<vk::Pipeline> {
        self.coverage_map.as_ref().map(|_| self.pipeline)
    }
}

pub(crate) fn cloud_layer_state(
    config: &Config,
    clock: &WorldClock,
    simulation_tick: u64,
    seed: u32,
) -> CloudLayerState {
    let features = config.render_features;
    let mode = match features.clouds {
        _ if !features.clouds_active() => 0.0,
        CloudMode::Off => 0.0,
        CloudMode::Simple => 1.0,
        CloudMode::Full => 2.0,
    };
    let world_ticks = clock.total_ticks(simulation_tick) as f64;
    let elapsed_seconds = world_ticks / WORLD_CLOCK_TICKS_PER_SECOND as f64;
    let elapsed_days = world_ticks / clock.day_length_ticks.max(1) as f64;
    let blocks_per_second = f64::from(config.cloud_speed) / SECONDS_PER_MINUTE;
    let offset = cloud_drift(seed, elapsed_seconds)
        .displacement
        .map(|axis| -(blocks_per_second * axis).rem_euclid(CLOUD_MAP_BLOCKS) as f32);
    let coverage = coverage_at(config.cloud_coverage, elapsed_days);
    CloudLayerState {
        layer: [
            config.cloud_height as f32,
            config.cloud_thickness as f32,
            1.0 - coverage,
            CLOUD_SHADOW_MINIMUM,
        ],
        motion: [offset[0], offset[1], 0.0, mode],
    }
}

fn coverage_at(coverage_percent: u32, elapsed_days: f64) -> f32 {
    if coverage_percent == 0 {
        return 0.0;
    }
    let phase = (elapsed_days * COVERAGE_CYCLES_PER_DAY).fract() * TAU;
    let slow_phase = (elapsed_days * COVERAGE_CYCLES_PER_DAY * 0.31).fract() * TAU;
    let variation = COVERAGE_VARIATION * (0.6 * phase.sin() + 0.4 * slow_phase.sin());
    (f64::from(coverage_percent) / 100.0 + variation).clamp(0.02, COVERAGE_MAXIMUM) as f32
}

fn coverage_map_from_seed(seed: u32) -> Vec<u8> {
    let texel_count = CLOUD_MAP_SIZE * CLOUD_MAP_SIZE;
    let values: Vec<f32> = (0..texel_count)
        .map(|index| {
            let position = [index % CLOUD_MAP_SIZE, index / CLOUD_MAP_SIZE];
            CLOUD_OCTAVES
                .iter()
                .enumerate()
                .map(|(octave, (frequency, amplitude))| {
                    let octave_seed = seed.wrapping_add((octave as u32).wrapping_mul(0x9E37_79B9));
                    periodic_noise(position, *frequency, octave_seed) * amplitude
                })
                .sum()
        })
        .collect();
    let mut order: Vec<u32> = (0..texel_count as u32).collect();
    order.sort_by(|first, second| {
        values[*first as usize]
            .total_cmp(&values[*second as usize])
            .then(first.cmp(second))
    });
    let mut coverage = vec![0; texel_count];
    for (rank, texel) in order.into_iter().enumerate() {
        coverage[texel as usize] = (rank * 256 / texel_count) as u8;
    }
    coverage
}

fn periodic_noise(position: [usize; 2], frequency: usize, seed: u32) -> f32 {
    let scaled = position.map(|axis| axis as f32 * frequency as f32 / CLOUD_MAP_SIZE as f32);
    let cell = scaled.map(|axis| axis as usize);
    let fraction = scaled.map(|axis| {
        let amount = axis.fract();
        amount * amount * (3.0 - 2.0 * amount)
    });
    let corner = |step_x: usize, step_z: usize| {
        lattice_value(
            (cell[0] + step_x) % frequency,
            (cell[1] + step_z) % frequency,
            seed,
        )
    };
    let near_row = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * fraction[0];
    let far_row = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * fraction[0];
    near_row + (far_row - near_row) * fraction[1]
}

fn lattice_value(cell_x: usize, cell_z: usize, seed: u32) -> f32 {
    let mut value = seed
        ^ (cell_x as u32).wrapping_mul(0x8DA6_B343)
        ^ (cell_z as u32).wrapping_mul(0xD816_3841);
    value = (value ^ (value >> 16)).wrapping_mul(0x45D9_F3B3);
    value = (value ^ (value >> 16)).wrapping_mul(0x45D9_F3B3);
    ((value ^ (value >> 16)) & 0xFFFF) as f32 / 65535.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voxel_clouds_map_is_repeatable_and_uniform() {
        let first = coverage_map_from_seed(1337);
        assert_eq!(first, coverage_map_from_seed(1337));
        assert_ne!(first, coverage_map_from_seed(1338));
        let samples: Vec<u8> = first.iter().step_by(8191).copied().collect();
        assert_eq!(samples, [16, 186, 223, 50, 144, 133, 196, 169, 36]);
        for coverage in [64usize, 128, 192] {
            let covered = first.iter().filter(|value| **value as usize >= coverage).count();
            assert_eq!(covered, CLOUD_MAP_SIZE * CLOUD_MAP_SIZE * (256 - coverage) / 256);
        }
    }

    #[test]
    fn voxel_clouds_map_repeats_without_a_seam() {
        let map = coverage_map_from_seed(7);
        let largest_step = |pairs: &mut dyn Iterator<Item = (u8, u8)>| {
            pairs.map(|(first, second)| first.abs_diff(second)).max().unwrap_or(0)
        };
        let row = |z: usize, x: usize| map[z * CLOUD_MAP_SIZE + x];
        let seam = largest_step(
            &mut (0..CLOUD_MAP_SIZE).map(|z| (row(z, CLOUD_MAP_SIZE - 1), row(z, 0))),
        );
        let inside = largest_step(&mut (0..CLOUD_MAP_SIZE).flat_map(|z| {
            let map_row = &map[z * CLOUD_MAP_SIZE..(z + 1) * CLOUD_MAP_SIZE];
            map_row.windows(2).map(|pair| (pair[0], pair[1])).collect::<Vec<_>>()
        }));
        assert!(seam <= inside);
    }

    #[test]
    fn voxel_clouds_drift_follows_the_world_clock() {
        let config = Config::default();
        let clock = WorldClock::default();
        let state = |tick| cloud_layer_state(&config, &clock, tick, 1337);
        let first = state(0);
        assert_eq!(first, state(0));
        let second = state(600);
        let started = clock.total_ticks(0) as f64 / WORLD_CLOCK_TICKS_PER_SECOND as f64;
        let velocity = cloud_drift(1337, started + 5.0).velocity;
        let blocks_per_second = f64::from(config.cloud_speed) / SECONDS_PER_MINUTE;
        for axis in 0..2 {
            let expected = velocity[axis] * blocks_per_second * 10.0;
            let moved = f64::from(first.motion[axis] - second.motion[axis]);
            assert!((moved - expected).abs() < 0.02, "{moved} {expected}");
        }
        assert_eq!(coverage_at(0, 3.2), 0.0);
        assert!(coverage_at(90, 0.2) <= COVERAGE_MAXIMUM as f32);
    }
}
