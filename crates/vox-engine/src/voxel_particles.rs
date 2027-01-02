use std::mem::size_of;
use std::path::Path;

use ash::vk;
use bytemuck::{Pod, Zeroable};
use vox_config::ParticleMode;
use vox_vpack::particles::{ParticleCatalog, ParticleEffect};

use crate::geometry_pipeline::{
    GeometryFamily, GeometryPipelineDescription, GeometryTarget, GeometryVariant,
};
use crate::particle_emitters::{PARTICLE_SPAWNS_PER_FRAME, ParticleSpawn};
use crate::voxel_gpu_pipelines::{create_compute_pipeline, load_shader_module};
use crate::voxel_types::PARTICLE_DRAW_WORD;
use crate::vulkan::{GpuBuffer, GpuContext, upload_bytes_to_device_buffer_graphics};

pub(crate) const PARTICLE_INDIRECT_BYTES: vk::DeviceSize =
    ((PARTICLE_DRAW_WORD + 4) * size_of::<u32>()) as vk::DeviceSize;
const PARTICLE_BYTES: vk::DeviceSize = 32;
const PARTICLES_PER_UPDATE_GROUP: u32 = 64;
const AMBIENT_EMITTER_LIMIT: usize = 16;
const LOW_CAPACITY: u32 = vox_config::PARTICLE_CAPACITY / 4;
const FRAME_GLOBALS_BYTES: vk::DeviceSize = 512;
const FRAME_SLOT_BYTES: vk::DeviceSize = FRAME_GLOBALS_BYTES
    + (PARTICLE_SPAWNS_PER_FRAME * size_of::<ParticleSpawn>()) as vk::DeviceSize;
const VOLUME_HALF_EXTENT: [f32; 3] = [48.0, 24.0, 48.0];
const MAXIMUM_DELTA_SECONDS: f32 = 0.1;
// bit 0 = descarta todas as particulas
const PARTICLE_FLAG_RESET: u32 = 1 << 0;
const _: () = assert!(size_of::<ParticleGlobals>() as vk::DeviceSize <= FRAME_GLOBALS_BYTES);
const _: () = assert!(size_of::<ParticleGlobals>() == 352);
const _: () = assert!(size_of::<GpuParticleEffect>() == 80);
const _: () = assert!(
    vox_config::PARTICLE_CAPACITY as u64 * PARTICLE_BYTES == vox_config::PARTICLE_POOL_BYTES
);

pub(crate) struct VoxelParticles {
    shader_module: vk::ShaderModule,
    update_pipeline: vk::Pipeline,
    finalize_pipeline: vk::Pipeline,
    draw_pipeline: vk::Pipeline,
    effects: Vec<GpuParticleEffect>,
    frames_in_flight: u32,
    pool: Option<ParticlePool>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ParticleFrame {
    pub(crate) globals_address: vk::DeviceAddress,
    pub(crate) update_pipeline: vk::Pipeline,
    pub(crate) finalize_pipeline: vk::Pipeline,
    pub(crate) draw_pipeline: vk::Pipeline,
    pub(crate) particles: (vk::Buffer, vk::DeviceSize),
    pub(crate) visible: (vk::Buffer, vk::DeviceSize),
    pub(crate) indirect: (vk::Buffer, vk::DeviceSize),
    pub(crate) update_groups: u32,
}

struct ParticlePool {
    mode: ParticleMode,
    capacity: u32,
    particles: GpuBuffer,
    visible: GpuBuffer,
    indirect: GpuBuffer,
    effects: GpuBuffer,
    frame_data: GpuBuffer,
    event_head: u32,
    frame_counter: u32,
    reset_pending: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GpuParticleEffect {
    color_and_opacity: [f32; 4],
    velocity_and_spread: [f32; 4],
    gravity_wind_sway_growth: [f32; 4],
    size_and_lifetime: [f32; 4],
    texture_layer: u32,
    glow: f32,
    padding: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ParticleGlobals {
    particles_address: u64,
    visible_address: u64,
    indirect_address: u64,
    effects_address: u64,
    spawns_address: u64,
    reserved_address: u64,
    ambient_count: u32,
    event_count: u32,
    spawn_count: u32,
    event_head: u32,
    frame_seed: u32,
    flags: u32,
    emitter_count: u32,
    padding: u32,
    volume_half_extent: [f32; 3],
    delta_seconds: f32,
    ambient_emitters: [[f32; 4]; AMBIENT_EMITTER_LIMIT],
}

impl VoxelParticles {
    pub(crate) fn create(
        gpu: &GpuContext,
        shader_dir: &Path,
        one_time_cmd: vk::CommandBuffer,
        frames_in_flight: u32,
        catalog: &ParticleCatalog,
        mode: ParticleMode,
    ) -> ash::prelude::VkResult<Self> {
        let shader_module = load_shader_module(&gpu.device, &shader_dir.join("particles.spv"))?;
        let mut particles = Self {
            shader_module,
            update_pipeline: create_compute_pipeline(gpu, shader_module, c"update_particles")?,
            finalize_pipeline: create_compute_pipeline(gpu, shader_module, c"finalize_particles")?,
            draw_pipeline: gpu.geometry.create_pipeline(
                gpu,
                shader_dir,
                &GeometryPipelineDescription {
                    family: GeometryFamily::Particles,
                    variant: GeometryVariant::FirstPhase,
                    fragment_module: shader_module,
                    fragment_entry: c"shade_particle",
                    layout: gpu.graphics_pipeline_layout,
                    target: GeometryTarget::Translucent,
                    cull_mode: vk::CullModeFlags::NONE,
                },
            )?,
            effects: catalog.effects.iter().map(gpu_effect).collect(),
            frames_in_flight,
            pool: None,
        };
        particles.ensure_pool(gpu, one_time_cmd, mode)?;
        Ok(particles)
    }

    pub(crate) fn ensure_pool(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        mode: ParticleMode,
    ) -> ash::prelude::VkResult<()> {
        let wanted = if self.effects.is_empty() {
            ParticleMode::Off
        } else {
            mode
        };
        if self
            .pool
            .as_ref()
            .map_or(ParticleMode::Off, |pool| pool.mode)
            == wanted
        {
            return Ok(());
        }
        if let Some(mut pool) = self.pool.take() {
            pool.destroy(gpu);
        }
        if wanted != ParticleMode::Off {
            self.pool = Some(ParticlePool::create(
                gpu,
                one_time_cmd,
                self.frames_in_flight,
                &self.effects,
                wanted,
            )?);
        }
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        if let Some(pool) = self.pool.as_mut() {
            pool.reset_pending = true;
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.pool.is_some()
    }

    pub(crate) fn destroy(&mut self, gpu: &GpuContext) {
        if let Some(mut pool) = self.pool.take() {
            pool.destroy(gpu);
        }
        unsafe {
            for pipeline in [
                self.update_pipeline,
                self.finalize_pipeline,
                self.draw_pipeline,
            ] {
                gpu.device.destroy_pipeline(pipeline, None);
            }
            gpu.device.destroy_shader_module(self.shader_module, None);
        }
        self.update_pipeline = vk::Pipeline::null();
        self.finalize_pipeline = vk::Pipeline::null();
        self.draw_pipeline = vk::Pipeline::null();
        self.shader_module = vk::ShaderModule::null();
    }

    pub(crate) fn prepare_frame(
        &mut self,
        gpu: &GpuContext,
        frame_slot: u32,
        delta_seconds: f32,
        ambient_densities: &[(u32, f32)],
        spawns: &[ParticleSpawn],
    ) -> Option<ParticleFrame> {
        let pool = self.pool.as_mut()?;
        let _zone = vox_tracy::zone_span("particles_prepare");
        let slot_offset = frame_slot as vk::DeviceSize * FRAME_SLOT_BYTES;
        let globals_address = pool.frame_data.device_address(gpu) + slot_offset;
        let event_count = pool.capacity / 2;
        let spawns = &spawns[..spawns.len().min(PARTICLE_SPAWNS_PER_FRAME)];
        let (ambient_emitters, emitter_count) = cumulative_emitters(ambient_densities);
        pool.frame_counter = pool.frame_counter.wrapping_add(1);
        let globals = ParticleGlobals {
            particles_address: pool.particles.device_address(gpu),
            visible_address: pool.visible.device_address(gpu),
            indirect_address: pool.indirect.device_address(gpu),
            effects_address: pool.effects.device_address(gpu),
            spawns_address: globals_address + FRAME_GLOBALS_BYTES,
            reserved_address: 0,
            ambient_count: pool.capacity - event_count,
            event_count,
            spawn_count: spawns.len() as u32,
            event_head: pool.event_head,
            frame_seed: pool.frame_counter.wrapping_mul(0x9E37_79B9),
            flags: if pool.reset_pending {
                PARTICLE_FLAG_RESET
            } else {
                0
            },
            emitter_count,
            padding: 0,
            volume_half_extent: VOLUME_HALF_EXTENT,
            delta_seconds: delta_seconds.clamp(0.0, MAXIMUM_DELTA_SECONDS),
            ambient_emitters,
        };
        unsafe {
            let destination = pool.frame_data.mapped_ptr.add(slot_offset as usize);
            std::ptr::copy_nonoverlapping(
                bytemuck::bytes_of(&globals).as_ptr(),
                destination,
                size_of::<ParticleGlobals>(),
            );
            std::ptr::copy_nonoverlapping(
                bytemuck::cast_slice::<ParticleSpawn, u8>(spawns).as_ptr(),
                destination.add(FRAME_GLOBALS_BYTES as usize),
                std::mem::size_of_val(spawns),
            );
        }
        if let Err(error) = pool.frame_data.flush_allocation(gpu) {
            tracing::warn!("Falha ao enviar as particulas do quadro: {}", error);
            return None;
        }
        pool.event_head = (pool.event_head + spawns.len() as u32) % event_count;
        pool.reset_pending = false;
        Some(ParticleFrame {
            globals_address,
            update_pipeline: self.update_pipeline,
            finalize_pipeline: self.finalize_pipeline,
            draw_pipeline: self.draw_pipeline,
            particles: (pool.particles.handle, pool.particles.size),
            visible: (pool.visible.handle, pool.visible.size),
            indirect: (pool.indirect.handle, pool.indirect.size),
            update_groups: pool.capacity.div_ceil(PARTICLES_PER_UPDATE_GROUP),
        })
    }
}

impl ParticlePool {
    fn create(
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        frames_in_flight: u32,
        effects: &[GpuParticleEffect],
        mode: ParticleMode,
    ) -> ash::prelude::VkResult<Self> {
        let capacity = match mode {
            ParticleMode::Full => vox_config::PARTICLE_CAPACITY,
            ParticleMode::Low | ParticleMode::Off => LOW_CAPACITY,
        };
        let storage =
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let particles = GpuBuffer::create(gpu, u64::from(capacity) * PARTICLE_BYTES, storage)?;
        let visible =
            GpuBuffer::create(gpu, u64::from(capacity) * size_of::<u32>() as u64, storage)?;
        let indirect = GpuBuffer::create(
            gpu,
            PARTICLE_INDIRECT_BYTES,
            storage | vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let effect_bytes: &[u8] = bytemuck::cast_slice(effects);
        let effects_buffer = GpuBuffer::create(
            gpu,
            effect_bytes.len() as vk::DeviceSize,
            storage | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        upload_bytes_to_device_buffer_graphics(
            gpu,
            one_time_cmd,
            effect_bytes,
            effects_buffer.handle,
        )?;
        let frame_data = GpuBuffer::create_host_sequential(
            gpu,
            u64::from(frames_in_flight) * FRAME_SLOT_BYTES,
            storage,
        )?;
        #[cfg(debug_assertions)]
        {
            use crate::debug::journal::vram_capture::name_buffer;
            name_buffer(&particles, "particles", None);
            name_buffer(&visible, "particles_visible", None);
            name_buffer(&indirect, "particles_indirect", None);
            name_buffer(&effects_buffer, "particle_effects", None);
        }
        Ok(Self {
            mode,
            capacity,
            particles,
            visible,
            indirect,
            effects: effects_buffer,
            frame_data,
            event_head: 0,
            frame_counter: 0,
            reset_pending: true,
        })
    }

    fn destroy(&mut self, gpu: &GpuContext) {
        self.frame_data.destroy(gpu);
        self.effects.destroy(gpu);
        self.indirect.destroy(gpu);
        self.visible.destroy(gpu);
        self.particles.destroy(gpu);
    }
}

pub(crate) fn emission_rate_scale(mode: ParticleMode) -> f32 {
    match mode {
        ParticleMode::Off => 0.0,
        ParticleMode::Low => 0.4,
        ParticleMode::Full => 1.0,
    }
}

fn gpu_effect(effect: &ParticleEffect) -> GpuParticleEffect {
    let [red, green, blue] = effect.color;
    let [velocity_x, velocity_y, velocity_z] = effect.velocity;
    GpuParticleEffect {
        color_and_opacity: [red, green, blue, effect.opacity],
        velocity_and_spread: [velocity_x, velocity_y, velocity_z, effect.spread],
        gravity_wind_sway_growth: [effect.gravity, effect.wind, effect.sway, effect.growth],
        size_and_lifetime: [
            effect.size[0],
            effect.size[1],
            effect.lifetime[0],
            effect.lifetime[1],
        ],
        texture_layer: effect.texture_layer,
        glow: effect.glow,
        padding: [0; 2],
    }
}

fn cumulative_emitters(densities: &[(u32, f32)]) -> ([[f32; 4]; AMBIENT_EMITTER_LIMIT], u32) {
    let mut emitters = [[0.0; 4]; AMBIENT_EMITTER_LIMIT];
    let kept = &densities[..densities.len().min(AMBIENT_EMITTER_LIMIT)];
    let total: f32 = kept.iter().map(|(_, density)| density).sum();
    let normalization = if total > 1.0 { 1.0 / total } else { 1.0 };
    let mut accumulated = 0.0;
    for (slot, (effect, density)) in emitters.iter_mut().zip(kept) {
        accumulated += density * normalization;
        *slot = [accumulated, *effect as f32, 0.0, 0.0];
    }
    (emitters, kept.len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voxel_particles_accumulate_ambient_densities() {
        let (emitters, count) = cumulative_emitters(&[(4, 0.25), (7, 0.5)]);
        assert_eq!(count, 2);
        assert_eq!(emitters[0], [0.25, 4.0, 0.0, 0.0]);
        assert_eq!(emitters[1], [0.75, 7.0, 0.0, 0.0]);
        let (crowded, _) = cumulative_emitters(&[(0, 0.8), (1, 0.8)]);
        assert!((crowded[1][0] - 1.0).abs() < 1e-6);
        let (_, limited) = cumulative_emitters(&[(0, 0.01); 40]);
        assert_eq!(limited as usize, AMBIENT_EMITTER_LIMIT);
    }

    #[test]
    fn voxel_particles_low_mode_emits_less() {
        assert_eq!(emission_rate_scale(ParticleMode::Off), 0.0);
        assert!(emission_rate_scale(ParticleMode::Low) < emission_rate_scale(ParticleMode::Full));
        assert!(LOW_CAPACITY < vox_config::PARTICLE_CAPACITY);
    }
}
