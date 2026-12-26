use std::mem::size_of;
use std::path::Path;

use ash::vk;

use crate::config::Config;
use crate::voxel_gpu_pipelines::{create_compute_pipeline, load_shader_module};
use crate::voxel_types::{
    ENTITY_LIGHT_GRID_CELL_COUNT, LIGHT_ID_TABLE_CAPACITY, LIGHT_STATE_WORDS_PER_FRAME,
    LightInstance, MAX_DYNAMIC_ENTITY_LIGHTS, MAX_ENTITY_LIGHT_GRID_INDICES,
};
use crate::vulkan::{GpuBuffer, GpuContext, submit_one_time_graphics};

const DI_CAMERA_CUT_DISTANCE_SQUARED: f32 = 16.0 * 16.0;
const DIRECT_RESERVOIR_BYTES: u64 = 16;

pub struct EntityLightFrameBuffers {
    pub instances: GpuBuffer,
    pub id_table: GpuBuffer,
    pub grid_headers: GpuBuffer,
    pub grid_indices: GpuBuffer,
}

pub struct VoxelEntityLight {
    pub shader_module: vk::ShaderModule,
    pub collect_dynamic_pipeline: vk::Pipeline,
    pub collect_chunks_pipeline: vk::Pipeline,
    pub grid_count_pipeline: vk::Pipeline,
    pub grid_allocate_pipeline: vk::Pipeline,
    pub grid_scatter_pipeline: vk::Pipeline,
    pub direct_initial_temporal_pipeline: vk::Pipeline,
    pub direct_spatial_pipeline: vk::Pipeline,
    pub direct_atrous_pipelines: [vk::Pipeline; 3],
    pub light_state: GpuBuffer,
    pub light_state_readback: GpuBuffer,
    pub dynamic_entity_lights: GpuBuffer,
    pub di_reservoirs_a: Option<GpuBuffer>,
    pub di_reservoirs_b: Option<GpuBuffer>,
    pub frame_buffers: Vec<EntityLightFrameBuffers>,
    submitted_counts: Vec<u32>,
    pub previous_camera_position: [f32; 3],
    pub history_valid: bool,
    pub history_index: u32,
    pub frames_recorded: u64,
}

impl EntityLightFrameBuffers {
    fn create(gpu: &GpuContext, config: &Config) -> ash::prelude::VkResult<Self> {
        let instances = GpuBuffer::create(
            gpu,
            (config.max_light_instances as u64) * (size_of::<LightInstance>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let id_table = GpuBuffer::create(
            gpu,
            (LIGHT_ID_TABLE_CAPACITY as u64) * 2 * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let grid_headers = GpuBuffer::create(
            gpu,
            (ENTITY_LIGHT_GRID_CELL_COUNT as u64) * 2 * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
        )?;
        let grid_indices = GpuBuffer::create(
            gpu,
            (MAX_ENTITY_LIGHT_GRID_INDICES as u64) * (size_of::<u32>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        let buffers = Self {
            instances,
            id_table,
            grid_headers,
            grid_indices,
        };
        #[cfg(debug_assertions)]
        crate::debug::journal::vram_capture::name_buffers!(
            buffers;
            instances,
            id_table,
            grid_headers,
            grid_indices,
        );
        Ok(buffers)
    }

    fn destroy(&mut self, gpu: &GpuContext) {
        self.grid_indices.destroy(gpu);
        self.grid_headers.destroy(gpu);
        self.id_table.destroy(gpu);
        self.instances.destroy(gpu);
    }
}

impl VoxelEntityLight {
    pub fn create(
        gpu: &GpuContext,
        config: &Config,
        shader_dir: &Path,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<Self> {
        let shader_module = load_shader_module(&gpu.device, &shader_dir.join("entity_light.spv"))?;
        let collect_dynamic_pipeline =
            create_compute_pipeline(gpu, shader_module, c"light_collect_dynamic")?;
        let collect_chunks_pipeline =
            create_compute_pipeline(gpu, shader_module, c"light_collect_chunks")?;
        let grid_count_pipeline = create_compute_pipeline(gpu, shader_module, c"light_grid_count")?;
        let grid_allocate_pipeline =
            create_compute_pipeline(gpu, shader_module, c"light_grid_allocate")?;
        let grid_scatter_pipeline =
            create_compute_pipeline(gpu, shader_module, c"light_grid_scatter")?;
        let direct_initial_temporal_pipeline =
            create_compute_pipeline(gpu, shader_module, c"light_direct_initial_temporal")?;
        let direct_spatial_pipeline =
            create_compute_pipeline(gpu, shader_module, c"light_direct_spatial")?;
        let direct_atrous_pipelines = [
            create_compute_pipeline(gpu, shader_module, c"light_direct_atrous_1")?,
            create_compute_pipeline(gpu, shader_module, c"light_direct_atrous_2")?,
            create_compute_pipeline(gpu, shader_module, c"light_direct_atrous_3")?,
        ];

        let state_bytes = (config.frames_in_flight as u64)
            * (LIGHT_STATE_WORDS_PER_FRAME as u64)
            * (size_of::<u32>() as u64);
        let light_state = GpuBuffer::create(
            gpu,
            state_bytes,
            vk::BufferUsageFlags::STORAGE_BUFFER
                | vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        let light_state_readback =
            GpuBuffer::create_host_random(gpu, state_bytes, vk::BufferUsageFlags::TRANSFER_DST)?;
        let dynamic_entity_lights = GpuBuffer::create_host_sequential(
            gpu,
            (config.frames_in_flight as u64)
                * (MAX_DYNAMIC_ENTITY_LIGHTS as u64)
                * (size_of::<LightInstance>() as u64),
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;

        let (di_reservoirs_a, di_reservoirs_b) = if config.render_features.direct_restir_active() {
            let (a, b) = create_reservoir_buffers(gpu, one_time_cmd, extent)?;
            (Some(a), Some(b))
        } else {
            (None, None)
        };

        let mut frame_buffers = Vec::new();
        if config.render_features.needs_light_grid() {
            frame_buffers.reserve(config.frames_in_flight as usize);
            for _ in 0..config.frames_in_flight {
                frame_buffers.push(EntityLightFrameBuffers::create(gpu, config)?);
            }
        }

        Ok(Self {
            shader_module,
            collect_dynamic_pipeline,
            collect_chunks_pipeline,
            grid_count_pipeline,
            grid_allocate_pipeline,
            grid_scatter_pipeline,
            direct_initial_temporal_pipeline,
            direct_spatial_pipeline,
            direct_atrous_pipelines,
            light_state,
            light_state_readback,
            dynamic_entity_lights,
            di_reservoirs_a,
            di_reservoirs_b,
            frame_buffers,
            submitted_counts: vec![0; config.frames_in_flight as usize],
            previous_camera_position: [0.0; 3],
            history_valid: false,
            history_index: 0,
            frames_recorded: 0,
        })
    }

    pub fn ensure_buffers(
        &mut self,
        gpu: &GpuContext,
        config: &Config,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<()> {
        let want_grid = config.render_features.needs_light_grid();
        let has_grid = !self.frame_buffers.is_empty();
        if want_grid && !has_grid {
            self.frame_buffers.reserve(config.frames_in_flight as usize);
            for _ in 0..config.frames_in_flight {
                self.frame_buffers
                    .push(EntityLightFrameBuffers::create(gpu, config)?);
            }
            self.history_valid = false;
        } else if !want_grid && has_grid {
            for frame in &mut self.frame_buffers {
                frame.destroy(gpu);
            }
            self.frame_buffers.clear();
            self.history_valid = false;
        }

        let want_di = config.render_features.direct_restir_active();
        let has_di = self.di_reservoirs_a.is_some() && self.di_reservoirs_b.is_some();
        if want_di && !has_di {
            let (a, b) = create_reservoir_buffers(gpu, one_time_cmd, extent)?;
            self.di_reservoirs_a = Some(a);
            self.di_reservoirs_b = Some(b);
            self.history_valid = false;
        } else if !want_di && has_di {
            if let Some(mut b) = self.di_reservoirs_b.take() {
                b.destroy(gpu);
            }
            if let Some(mut a) = self.di_reservoirs_a.take() {
                a.destroy(gpu);
            }
            self.history_valid = false;
        }
        Ok(())
    }

    pub fn recreate_screen_buffers(
        &mut self,
        gpu: &GpuContext,
        one_time_cmd: vk::CommandBuffer,
        extent: vk::Extent2D,
    ) -> ash::prelude::VkResult<()> {
        if self.di_reservoirs_a.is_none() || self.di_reservoirs_b.is_none() {
            self.history_valid = false;
            return Ok(());
        }
        if let Some(mut b) = self.di_reservoirs_b.take() {
            b.destroy(gpu);
        }
        if let Some(mut a) = self.di_reservoirs_a.take() {
            a.destroy(gpu);
        }
        let (a, b) = create_reservoir_buffers(gpu, one_time_cmd, extent)?;
        self.di_reservoirs_a = Some(a);
        self.di_reservoirs_b = Some(b);
        self.history_valid = false;
        Ok(())
    }

    pub fn begin_frame(&mut self, frame_slot: u32, camera_position: [f32; 3]) {
        self.submitted_counts[frame_slot as usize] = 0;
        if self.history_valid {
            let dx = camera_position[0] - self.previous_camera_position[0];
            let dy = camera_position[1] - self.previous_camera_position[1];
            let dz = camera_position[2] - self.previous_camera_position[2];
            if dx * dx + dy * dy + dz * dz > DI_CAMERA_CUT_DISTANCE_SQUARED {
                self.history_valid = false;
            }
        }
    }

    pub fn submit_entity(&mut self, frame_slot: u32, instance: LightInstance) {
        let slot = frame_slot as usize;
        let current_count = self.submitted_counts[slot] as usize;
        if current_count >= MAX_DYNAMIC_ENTITY_LIGHTS {
            return;
        }
        let base_offset = slot * MAX_DYNAMIC_ENTITY_LIGHTS;
        unsafe {
            let dst = (self.dynamic_entity_lights.mapped_ptr as *mut LightInstance)
                .add(base_offset + current_count);
            *dst = instance;
        }
        self.submitted_counts[slot] += 1;
    }

    pub fn submitted_entity_count(&self, frame_slot: u32) -> u32 {
        self.submitted_counts[frame_slot as usize]
    }

    pub fn invalidate(&mut self) {
        self.history_valid = false;
    }

    pub fn light_addresses(&self, gpu: &GpuContext, frame_slot: u32) -> [u64; 8] {
        let (instances_addr, id_table_addr, grid_headers_addr, grid_indices_addr) =
            if let Some(frame) = self.frame_buffers.get(frame_slot as usize) {
                (
                    frame.instances.device_address(gpu),
                    frame.id_table.device_address(gpu),
                    frame.grid_headers.device_address(gpu),
                    frame.grid_indices.device_address(gpu),
                )
            } else {
                (0, 0, 0, 0)
            };
        [
            self.light_state.device_address(gpu),
            instances_addr,
            self.dynamic_entity_lights.device_address(gpu),
            id_table_addr,
            grid_headers_addr,
            grid_indices_addr,
            self.di_reservoirs_a
                .as_ref()
                .map_or(0, |buffer| buffer.device_address(gpu)),
            self.di_reservoirs_b
                .as_ref()
                .map_or(0, |buffer| buffer.device_address(gpu)),
        ]
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        for frame in &mut self.frame_buffers {
            frame.destroy(gpu);
        }
        self.frame_buffers.clear();
        if let Some(mut b) = self.di_reservoirs_b.take() {
            b.destroy(gpu);
        }
        if let Some(mut a) = self.di_reservoirs_a.take() {
            a.destroy(gpu);
        }
        self.dynamic_entity_lights.destroy(gpu);
        self.light_state_readback.destroy(gpu);
        self.light_state.destroy(gpu);
        unsafe {
            for pipeline in &mut self.direct_atrous_pipelines {
                if *pipeline != vk::Pipeline::null() {
                    gpu.device.destroy_pipeline(*pipeline, None);
                    *pipeline = vk::Pipeline::null();
                }
            }
            for pipeline in [
                &mut self.direct_spatial_pipeline,
                &mut self.direct_initial_temporal_pipeline,
                &mut self.grid_scatter_pipeline,
                &mut self.grid_allocate_pipeline,
                &mut self.grid_count_pipeline,
                &mut self.collect_chunks_pipeline,
                &mut self.collect_dynamic_pipeline,
            ] {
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

fn create_reservoir_buffers(
    gpu: &GpuContext,
    one_time_cmd: vk::CommandBuffer,
    extent: vk::Extent2D,
) -> ash::prelude::VkResult<(GpuBuffer, GpuBuffer)> {
    let pixel_count = (extent.width.max(1) as u64) * (extent.height.max(1) as u64);
    let byte_size = pixel_count * DIRECT_RESERVOIR_BYTES;
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
    let reservoirs_a = GpuBuffer::create_screen(gpu, byte_size, usage)?;
    let reservoirs_b = GpuBuffer::create_screen(gpu, byte_size, usage)?;
    submit_one_time_graphics(gpu, one_time_cmd, |device, cmd| unsafe {
        device.cmd_fill_buffer(cmd, reservoirs_a.handle, 0, byte_size, 0);
        device.cmd_fill_buffer(cmd, reservoirs_b.handle, 0, byte_size, 0);
    })?;
    Ok((reservoirs_a, reservoirs_b))
}
