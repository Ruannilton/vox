use std::mem::size_of;
use std::path::Path;

use ash::vk;

use crate::config::Config;
use crate::voxel_gpu_pipelines::{create_compute_pipeline, load_shader_module};
use crate::voxel_types::{
    SURFACE_CACHE_HASH_CAPACITY, SURFACE_CACHE_LUXELS_PER_4X4, SURFACE_CACHE_MAX_DIRTY_SPHERES,
    SURFACE_CACHE_POOL_1X1_CAPACITY, SURFACE_CACHE_POOL_4X4_CAPACITY, SURFACE_CACHE_TILE_CAPACITY,
    SurfaceCacheDirtySphere, SurfaceCacheGlobals, SurfaceCacheHashEntry, SurfaceCacheLuxel,
    SurfaceCacheTileHeader,
};
use crate::vulkan::{GpuBuffer, GpuContext, submit_one_time_graphics};

const SURFACE_CACHE_FLAG_GLOBAL_RESET: u32 = 1 << 0;
const PLAYER_LIGHT_RADIUS: f32 = 14.0;
const PLAYER_LIGHT_MAX_SAMPLES: u32 = 4;
const PLAYER_LIGHT_DIRTY_BOOST: u32 = 48;
const PLAYER_LIGHT_MOVE_DISTANCE: f32 = 0.5;
const SURFACE_CACHE_OFFSCREEN_ALLOC_LIMIT: u32 = 4096;
const SURFACE_CACHE_NEAR_DISTANCE_METERS: f32 = 24.0;
const SURFACE_CACHE_MAX_RADIANCE: f32 = 16.0;
const SURFACE_CACHE_MAX_ALBEDO: f32 = 0.85;
const SURFACE_CACHE_MAX_HISTORY_STATIC: f32 = 64.0;
const SURFACE_CACHE_MAX_HISTORY_FAST: f32 = 4.0;
const SURFACE_CACHE_EPOCH_DELTA_THRESHOLD: f32 = 0.12;
const SURFACE_CACHE_JUMP_DELTA_THRESHOLD: f32 = 0.35;

pub struct SurfaceCacheBuffers {
    pub hash_table: GpuBuffer,
    pub tile_headers: GpuBuffer,
    pub luxel_pool_4x4: GpuBuffer,
    pub filtered_4x4: GpuBuffer,
    pub luxel_pool_1x1: GpuBuffer,
    pub filtered_1x1: GpuBuffer,
    pub freelist_4x4: GpuBuffer,
    pub freelist_1x1: GpuBuffer,
    pub globals_ubo: GpuBuffer,
    pub globals_stride: vk::DeviceSize,
}

pub struct VoxelSurfaceCache {
    pub shader_module: vk::ShaderModule,
    pub mark_visible_pipeline: vk::Pipeline,
    pub build_schedule_pipeline: vk::Pipeline,
    pub wf_raygen_pipeline: vk::Pipeline,
    pub wf_finalize_ray_pipeline: vk::Pipeline,
    pub wf_intersect_pipeline: vk::Pipeline,
    pub wf_finalize_hit_pipeline: vk::Pipeline,
    pub wf_hit_shade_pipeline: vk::Pipeline,
    pub wf_finalize_shadow_pipeline: vk::Pipeline,
    pub wf_shadow_traverse_pipeline: vk::Pipeline,
    pub luxel_integrate_pipeline: vk::Pipeline,
    pub denoise_coplanar_pipeline: vk::Pipeline,
    pub buffers: Option<SurfaceCacheBuffers>,
    dirty_spheres: Vec<SurfaceCacheDirtySphere>,
    pending_global_reset: bool,
    player_light_anchor: Option<[f32; 3]>,
    frame_counter: u32,
    previous_sky_state: Option<crate::world_clock::SkyState>,
    lighting_epoch: u8,
    accumulated_sky_delta: f32,
    sky_change_rate: f32,
    reset_for_sky_jump: bool,
}

impl SurfaceCacheBuffers {
    pub fn total_pool_bytes() -> u64 {
        let hash_bytes = (SURFACE_CACHE_HASH_CAPACITY as u64) * (size_of::<SurfaceCacheHashEntry>() as u64);
        let header_bytes = (SURFACE_CACHE_TILE_CAPACITY as u64) * (size_of::<SurfaceCacheTileHeader>() as u64);
        let pool_4x4_bytes = (SURFACE_CACHE_POOL_4X4_CAPACITY as u64)
            * (SURFACE_CACHE_LUXELS_PER_4X4 as u64)
            * (size_of::<SurfaceCacheLuxel>() as u64);
        let filtered_4x4_bytes = (SURFACE_CACHE_POOL_4X4_CAPACITY as u64)
            * (SURFACE_CACHE_LUXELS_PER_4X4 as u64)
            * (size_of::<u32>() as u64);
        let pool_1x1_bytes = (SURFACE_CACHE_POOL_1X1_CAPACITY as u64) * (size_of::<SurfaceCacheLuxel>() as u64);
        let filtered_1x1_bytes = (SURFACE_CACHE_POOL_1X1_CAPACITY as u64) * (size_of::<u32>() as u64);
        let freelist_4x4_bytes = ((SURFACE_CACHE_POOL_4X4_CAPACITY + 2) as u64) * (size_of::<u32>() as u64);
        let freelist_1x1_bytes = ((SURFACE_CACHE_POOL_1X1_CAPACITY + 2) as u64) * (size_of::<u32>() as u64);
        hash_bytes
            + header_bytes
            + pool_4x4_bytes
            + filtered_4x4_bytes
            + pool_1x1_bytes
            + filtered_1x1_bytes
            + freelist_4x4_bytes
            + freelist_1x1_bytes
    }

    fn create(
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        frames_in_flight: u32,
    ) -> ash::prelude::VkResult<Self> {
        let storage_usage = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS
            | vk::BufferUsageFlags::TRANSFER_DST;
        let hash_bytes = (SURFACE_CACHE_HASH_CAPACITY as u64) * (size_of::<SurfaceCacheHashEntry>() as u64);
        let header_bytes = (SURFACE_CACHE_TILE_CAPACITY as u64) * (size_of::<SurfaceCacheTileHeader>() as u64);
        let pool_4x4_bytes = (SURFACE_CACHE_POOL_4X4_CAPACITY as u64)
            * (SURFACE_CACHE_LUXELS_PER_4X4 as u64)
            * (size_of::<SurfaceCacheLuxel>() as u64);
        let filtered_4x4_bytes = (SURFACE_CACHE_POOL_4X4_CAPACITY as u64)
            * (SURFACE_CACHE_LUXELS_PER_4X4 as u64)
            * (size_of::<u32>() as u64);
        let pool_1x1_bytes = (SURFACE_CACHE_POOL_1X1_CAPACITY as u64) * (size_of::<SurfaceCacheLuxel>() as u64);
        let filtered_1x1_bytes = (SURFACE_CACHE_POOL_1X1_CAPACITY as u64) * (size_of::<u32>() as u64);
        let freelist_4x4_bytes = ((SURFACE_CACHE_POOL_4X4_CAPACITY + 2) as u64) * (size_of::<u32>() as u64);
        let freelist_1x1_bytes = ((SURFACE_CACHE_POOL_1X1_CAPACITY + 2) as u64) * (size_of::<u32>() as u64);

        let hash_table = GpuBuffer::create(gpu, hash_bytes, storage_usage)?;
        let tile_headers = GpuBuffer::create(gpu, header_bytes, storage_usage)?;
        let luxel_pool_4x4 = GpuBuffer::create(gpu, pool_4x4_bytes, storage_usage)?;
        let filtered_4x4 = GpuBuffer::create(gpu, filtered_4x4_bytes, storage_usage)?;
        let luxel_pool_1x1 = GpuBuffer::create(gpu, pool_1x1_bytes, storage_usage)?;
        let filtered_1x1 = GpuBuffer::create(gpu, filtered_1x1_bytes, storage_usage)?;
        let freelist_4x4 = GpuBuffer::create(gpu, freelist_4x4_bytes, storage_usage)?;
        let freelist_1x1 = GpuBuffer::create(gpu, freelist_1x1_bytes, storage_usage)?;

        let align = gpu.min_uniform_buffer_offset_alignment.max(16);
        let globals_stride = align_up(size_of::<SurfaceCacheGlobals>() as u64, align);
        let globals_bytes = globals_stride * (frames_in_flight.max(1) as u64);
        let globals_usage = vk::BufferUsageFlags::UNIFORM_BUFFER
            | vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let globals_ubo = GpuBuffer::create_host_sequential(gpu, globals_bytes, globals_usage)?;

        submit_one_time_graphics(gpu, one_time_cmd, |device, cmd| unsafe {
            device.cmd_fill_buffer(cmd, hash_table.handle, 0, hash_bytes, 0);
            device.cmd_fill_buffer(cmd, tile_headers.handle, 0, header_bytes, 0);
            device.cmd_fill_buffer(cmd, luxel_pool_4x4.handle, 0, pool_4x4_bytes, 0);
            device.cmd_fill_buffer(cmd, filtered_4x4.handle, 0, filtered_4x4_bytes, 0);
            device.cmd_fill_buffer(cmd, luxel_pool_1x1.handle, 0, pool_1x1_bytes, 0);
            device.cmd_fill_buffer(cmd, filtered_1x1.handle, 0, filtered_1x1_bytes, 0);
            device.cmd_fill_buffer(cmd, freelist_4x4.handle, 0, freelist_4x4_bytes, 0);
            device.cmd_fill_buffer(cmd, freelist_1x1.handle, 0, freelist_1x1_bytes, 0);
        })?;

        let buffers = Self {
            hash_table,
            tile_headers,
            luxel_pool_4x4,
            filtered_4x4,
            luxel_pool_1x1,
            filtered_1x1,
            freelist_4x4,
            freelist_1x1,
            globals_ubo,
            globals_stride,
        };
        #[cfg(debug_assertions)]
        crate::debug::journal::vram_capture::name_buffers!(
            buffers;
            hash_table,
            tile_headers,
            luxel_pool_4x4,
            filtered_4x4,
            luxel_pool_1x1,
            filtered_1x1,
            freelist_4x4,
            freelist_1x1,
            globals_ubo,
        );
        Ok(buffers)
    }

    fn destroy(&mut self, gpu: &GpuContext) {
        self.globals_ubo.destroy(gpu);
        self.freelist_1x1.destroy(gpu);
        self.freelist_4x4.destroy(gpu);
        self.filtered_1x1.destroy(gpu);
        self.luxel_pool_1x1.destroy(gpu);
        self.filtered_4x4.destroy(gpu);
        self.luxel_pool_4x4.destroy(gpu);
        self.tile_headers.destroy(gpu);
        self.hash_table.destroy(gpu);
    }
}

impl VoxelSurfaceCache {
    pub fn create(
        gpu: &GpuContext,
        shader_dir: &Path,
        one_time_cmd: vk::CommandBuffer,
        frames_in_flight: u32,
        allocate_buffers: bool,
    ) -> ash::prelude::VkResult<Self> {
        let shader_path = shader_dir.join("surface_cache.spv");
        let (
            shader_module,
            mark_visible_pipeline,
            build_schedule_pipeline,
            wf_raygen_pipeline,
            wf_finalize_ray_pipeline,
            wf_intersect_pipeline,
            wf_finalize_hit_pipeline,
            wf_hit_shade_pipeline,
            wf_finalize_shadow_pipeline,
            wf_shadow_traverse_pipeline,
            luxel_integrate_pipeline,
            denoise_coplanar_pipeline,
        ) = if shader_path.exists() {
            let module = load_shader_module(&gpu.device, &shader_path)?;
            (
                module,
                create_compute_pipeline(gpu, module, c"sc_mark_visible")?,
                create_compute_pipeline(gpu, module, c"sc_build_schedule")?,
                create_compute_pipeline(gpu, module, c"sc_wf_raygen")?,
                create_compute_pipeline(gpu, module, c"sc_wf_finalize_ray")?,
                create_compute_pipeline(gpu, module, c"sc_wf_intersect")?,
                create_compute_pipeline(gpu, module, c"sc_wf_finalize_hit")?,
                create_compute_pipeline(gpu, module, c"sc_wf_hit_shade")?,
                create_compute_pipeline(gpu, module, c"sc_wf_finalize_shadow")?,
                create_compute_pipeline(gpu, module, c"sc_wf_shadow_traverse")?,
                create_compute_pipeline(gpu, module, c"sc_luxel_integrate")?,
                create_compute_pipeline(gpu, module, c"sc_denoise_coplanar")?,
            )
        } else {
            (
                vk::ShaderModule::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
                vk::Pipeline::null(),
            )
        };

        let buffers = if allocate_buffers {
            Some(SurfaceCacheBuffers::create(gpu, one_time_cmd, frames_in_flight)?)
        } else {
            None
        };

        Ok(Self {
            shader_module,
            mark_visible_pipeline,
            build_schedule_pipeline,
            wf_raygen_pipeline,
            wf_finalize_ray_pipeline,
            wf_intersect_pipeline,
            wf_finalize_hit_pipeline,
            wf_hit_shade_pipeline,
            wf_finalize_shadow_pipeline,
            wf_shadow_traverse_pipeline,
            luxel_integrate_pipeline,
            denoise_coplanar_pipeline,
            buffers,
            dirty_spheres: Vec::with_capacity(SURFACE_CACHE_MAX_DIRTY_SPHERES),
            pending_global_reset: false,
            player_light_anchor: None,
            frame_counter: 0,
            previous_sky_state: None,
            lighting_epoch: 0,
            accumulated_sky_delta: 0.0,
            sky_change_rate: 0.0,
            reset_for_sky_jump: false,
        })
    }

    pub fn ensure_buffers(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        frames_in_flight: u32,
        enabled: bool,
    ) -> ash::prelude::VkResult<()> {
        let currently_allocated = self.buffers.is_some();
        if enabled && !currently_allocated {
            self.buffers = Some(SurfaceCacheBuffers::create(gpu, one_time_cmd, frames_in_flight)?);
            self.pending_global_reset = true;
        } else if !enabled && currently_allocated {
            if let Some(mut buffers) = self.buffers.take() {
                buffers.destroy(gpu);
            }
            self.dirty_spheres.clear();
            self.pending_global_reset = false;
        }
        Ok(())
    }

    pub fn push_dirty_sphere(&mut self, center: [f32; 3], radius: f32, max_m: u32, dirty_boost: u32) {
        if self.dirty_spheres.len() >= SURFACE_CACHE_MAX_DIRTY_SPHERES {
            return;
        }
        self.dirty_spheres.push(SurfaceCacheDirtySphere {
            center_and_radius: [center[0], center[1], center[2], radius.max(0.5)],
            max_m_and_flags: [max_m.min(255), dirty_boost.min(255), 0, 0],
        });
    }

    pub(crate) fn track_player_light(&mut self, position: Option<[f32; 3]>) {
        if !player_light_changed(self.player_light_anchor, position) {
            return;
        }
        for center in [self.player_light_anchor, position].into_iter().flatten() {
            self.push_dirty_sphere(
                center,
                PLAYER_LIGHT_RADIUS,
                PLAYER_LIGHT_MAX_SAMPLES,
                PLAYER_LIGHT_DIRTY_BOOST,
            );
        }
        self.player_light_anchor = position;
    }

    pub fn request_global_reset(&mut self) {
        self.pending_global_reset = true;
    }

    pub fn update_sky_state(&mut self, sky_state: crate::world_clock::SkyState) -> f32 {
        self.reset_for_sky_jump = false;
        let frame_delta = if let Some(previous) = self.previous_sky_state {
            let color_delta = vec3_distance(sky_state.primary_light_color, previous.primary_light_color)
                + vec3_distance(sky_state.sky_zenith, previous.sky_zenith)
                + vec3_distance(sky_state.sky_horizon, previous.sky_horizon);
            let light_magnitude = vec3_length(sky_state.primary_light_color)
                .max(vec3_length(previous.primary_light_color));
            let direction_delta = vec3_distance(
                sky_state.primary_light_direction,
                previous.primary_light_direction,
            ) * light_magnitude;
            color_delta + direction_delta
        } else {
            0.0
        };
        self.previous_sky_state = Some(sky_state);
        self.sky_change_rate = (frame_delta * 20.0)
            .max(self.sky_change_rate * 0.92)
            .clamp(0.0, 1.0);
        if frame_delta >= SURFACE_CACHE_JUMP_DELTA_THRESHOLD {
            self.lighting_epoch = self.lighting_epoch.wrapping_add(1);
            self.accumulated_sky_delta = 0.0;
            self.pending_global_reset = true;
            self.reset_for_sky_jump = true;
        } else {
            self.accumulated_sky_delta += frame_delta;
            if self.accumulated_sky_delta >= SURFACE_CACHE_EPOCH_DELTA_THRESHOLD {
                self.lighting_epoch = self.lighting_epoch.wrapping_add(1);
                self.accumulated_sky_delta =
                    (self.accumulated_sky_delta - SURFACE_CACHE_EPOCH_DELTA_THRESHOLD).max(0.0);
            }
        }
        self.sky_change_rate
    }

    pub fn did_reset_for_sky_jump(&self) -> bool {
        self.reset_for_sky_jump
    }

    pub fn clear_frame_dirty_spheres(&mut self) {
        self.dirty_spheres.clear();
    }

    pub fn dirty_sphere_count(&self) -> usize {
        self.dirty_spheres.len()
    }

    pub fn update_globals(
        &mut self,
        gpu: &GpuContext,
        frame_slot: u32,
        config: &Config,
        transient_addresses: [u64; 4],
    ) -> u64 {
        let Some(buffers) = self.buffers.as_ref() else {
            return 0;
        };
        self.frame_counter = self.frame_counter.wrapping_add(1).max(1);
        let flags = if self.pending_global_reset {
            self.pending_global_reset = false;
            SURFACE_CACHE_FLAG_GLOBAL_RESET
        } else {
            0
        };
        let dirty_count = self.dirty_spheres.len().min(SURFACE_CACHE_MAX_DIRTY_SPHERES);
        let mut spheres = [SurfaceCacheDirtySphere::default(); SURFACE_CACHE_MAX_DIRTY_SPHERES];
        for (index, sphere) in self.dirty_spheres.iter().take(dirty_count).enumerate() {
            spheres[index] = *sphere;
        }
        let globals = SurfaceCacheGlobals {
            hash_table_address: buffers.hash_table.device_address(gpu),
            tile_headers_address: buffers.tile_headers.device_address(gpu),
            luxel_pool_4x4_address: buffers.luxel_pool_4x4.device_address(gpu),
            filtered_4x4_address: buffers.filtered_4x4.device_address(gpu),
            luxel_pool_1x1_address: buffers.luxel_pool_1x1.device_address(gpu),
            filtered_1x1_address: buffers.filtered_1x1.device_address(gpu),
            freelist_4x4_address: buffers.freelist_4x4.device_address(gpu),
            freelist_1x1_address: buffers.freelist_1x1.device_address(gpu),
            active_tiles_address: transient_addresses[0],
            counters_address: transient_addresses[1],
            ray_target_address: transient_addresses[2],
            ray_radiance_address: transient_addresses[3],
            params_0: [
                self.frame_counter,
                config.surface_cache_ray_budget,
                dirty_count as u32,
                // bits 0..8 = flags | bits 8..16 = lighting_epoch | bits 16..32 = offscreen_alloc_limit
                flags
                    | ((self.lighting_epoch as u32) << 8)
                    | (SURFACE_CACHE_OFFSCREEN_ALLOC_LIMIT << 16),
            ],
            params_1: [
                SURFACE_CACHE_NEAR_DISTANCE_METERS,
                SURFACE_CACHE_MAX_RADIANCE,
                SURFACE_CACHE_MAX_ALBEDO,
                SURFACE_CACHE_MAX_HISTORY_STATIC
                    + (SURFACE_CACHE_MAX_HISTORY_FAST - SURFACE_CACHE_MAX_HISTORY_STATIC)
                        * self.sky_change_rate,
            ],
            dirty_spheres: spheres,
        };
        let offset = (frame_slot as u64) * buffers.globals_stride;
        unsafe {
            let dst = buffers.globals_ubo.mapped_ptr.add(offset as usize) as *mut SurfaceCacheGlobals;
            *dst = globals;
        }
        buffers.globals_ubo.device_address(gpu) + offset
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        if let Some(mut buffers) = self.buffers.take() {
            buffers.destroy(gpu);
        }
        unsafe {
            let pipelines = [
                &mut self.denoise_coplanar_pipeline,
                &mut self.luxel_integrate_pipeline,
                &mut self.wf_shadow_traverse_pipeline,
                &mut self.wf_finalize_shadow_pipeline,
                &mut self.wf_hit_shade_pipeline,
                &mut self.wf_finalize_hit_pipeline,
                &mut self.wf_intersect_pipeline,
                &mut self.wf_finalize_ray_pipeline,
                &mut self.wf_raygen_pipeline,
                &mut self.build_schedule_pipeline,
                &mut self.mark_visible_pipeline,
            ];
            for pipeline in pipelines {
                if *pipeline != vk::Pipeline::null() {
                    gpu.device.destroy_pipeline(*pipeline, None);
                    *pipeline = vk::Pipeline::null();
                }
            }
            if self.shader_module != vk::ShaderModule::null() {
                gpu.device.destroy_shader_module(self.shader_module, None);
                self.shader_module = vk::ShaderModule::null();
            }
        }
    }
}

fn align_up(value: u64, alignment: u64) -> u64 {
    if alignment <= 1 {
        return value;
    }
    value.div_ceil(alignment) * alignment
}

fn vec3_length(vector: [f32; 3]) -> f32 {
    (vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]).sqrt()
}

fn vec3_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    vec3_length([a[0] - b[0], a[1] - b[1], a[2] - b[2]])
}

fn player_light_changed(anchor: Option<[f32; 3]>, position: Option<[f32; 3]>) -> bool {
    match (anchor, position) {
        (Some(previous), Some(current)) => {
            let distance_squared: f32 = previous
                .iter()
                .zip(current)
                .map(|(before, after)| (after - before).powi(2))
                .sum();
            distance_squared >= PLAYER_LIGHT_MOVE_DISTANCE * PLAYER_LIGHT_MOVE_DISTANCE
        }
        (None, None) => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SURFACE_CACHE_PERSISTENT_LIMIT_BYTES: u64 = 32 * 1024 * 1024;

    #[test]
    fn surface_cache_pool_bytes_within_budget() {
        let total = SurfaceCacheBuffers::total_pool_bytes();
        assert!(total > 0);
        assert!(total <= SURFACE_CACHE_PERSISTENT_LIMIT_BYTES);
    }

    #[test]
    fn dirty_sphere_collector_caps_and_resets() {
        let mut cache = VoxelSurfaceCache {
            shader_module: vk::ShaderModule::null(),
            mark_visible_pipeline: vk::Pipeline::null(),
            build_schedule_pipeline: vk::Pipeline::null(),
            wf_raygen_pipeline: vk::Pipeline::null(),
            wf_finalize_ray_pipeline: vk::Pipeline::null(),
            wf_intersect_pipeline: vk::Pipeline::null(),
            wf_finalize_hit_pipeline: vk::Pipeline::null(),
            wf_hit_shade_pipeline: vk::Pipeline::null(),
            wf_finalize_shadow_pipeline: vk::Pipeline::null(),
            wf_shadow_traverse_pipeline: vk::Pipeline::null(),
            luxel_integrate_pipeline: vk::Pipeline::null(),
            denoise_coplanar_pipeline: vk::Pipeline::null(),
            buffers: None,
            dirty_spheres: Vec::new(),
            pending_global_reset: false,
            player_light_anchor: None,
            frame_counter: 0,
            previous_sky_state: None,
            lighting_epoch: 0,
            accumulated_sky_delta: 0.0,
            sky_change_rate: 0.0,
            reset_for_sky_jump: false,
        };
        for i in 0..40 {
            cache.push_dirty_sphere([i as f32, 0.0, 0.0], 4.0, 4, 64);
        }
        assert_eq!(cache.dirty_sphere_count(), SURFACE_CACHE_MAX_DIRTY_SPHERES);
        cache.request_global_reset();
        assert!(cache.pending_global_reset);
        cache.clear_frame_dirty_spheres();
        assert_eq!(cache.dirty_sphere_count(), 0);
    }

    #[test]
    fn player_light_invalidates_only_when_it_moves_or_toggles() {
        let position = [10.0, 64.0, -3.0];
        assert!(!player_light_changed(None, None));
        assert!(player_light_changed(None, Some(position)));
        assert!(player_light_changed(Some(position), None));
        assert!(!player_light_changed(Some(position), Some(position)));
        assert!(!player_light_changed(Some(position), Some([10.2, 64.0, -3.2])));
        assert!(player_light_changed(Some(position), Some([10.5, 64.0, -3.0])));
    }

    #[test]
    fn surface_cache_tracks_rapid_day_to_night_sweep() {
        let mut cache = VoxelSurfaceCache {
            shader_module: vk::ShaderModule::null(),
            mark_visible_pipeline: vk::Pipeline::null(),
            build_schedule_pipeline: vk::Pipeline::null(),
            wf_raygen_pipeline: vk::Pipeline::null(),
            wf_finalize_ray_pipeline: vk::Pipeline::null(),
            wf_intersect_pipeline: vk::Pipeline::null(),
            wf_finalize_hit_pipeline: vk::Pipeline::null(),
            wf_hit_shade_pipeline: vk::Pipeline::null(),
            wf_finalize_shadow_pipeline: vk::Pipeline::null(),
            wf_shadow_traverse_pipeline: vk::Pipeline::null(),
            luxel_integrate_pipeline: vk::Pipeline::null(),
            denoise_coplanar_pipeline: vk::Pipeline::null(),
            buffers: None,
            dirty_spheres: Vec::new(),
            pending_global_reset: false,
            player_light_anchor: None,
            frame_counter: 0,
            previous_sky_state: None,
            lighting_epoch: 0,
            accumulated_sky_delta: 0.0,
            sky_change_rate: 0.0,
            reset_for_sky_jump: false,
        };
        let mut max_rate = 0.0f32;
        for frame in 0..=120u32 {
            let t = frame as f32 / 120.0;
            let day_fraction = 0.5 * (1.0 - t);
            let sky = crate::world_clock::sky_state(day_fraction, 0);
            max_rate = max_rate.max(cache.update_sky_state(sky));
        }
        assert!(max_rate > 0.2, "sky_change_rate too low: {max_rate}");
        assert!(cache.lighting_epoch >= 2, "expected multiple epoch advances, got {}", cache.lighting_epoch);
        let max_history_m = SURFACE_CACHE_MAX_HISTORY_STATIC
            + (SURFACE_CACHE_MAX_HISTORY_FAST - SURFACE_CACHE_MAX_HISTORY_STATIC)
                * cache.sky_change_rate;
        assert!(max_history_m < 50.0, "expected tightened history cap, got {max_history_m}");
    }
}
