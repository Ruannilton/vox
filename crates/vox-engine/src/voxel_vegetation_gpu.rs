use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Instant;

use ash::vk;
use bytemuck::{Pod, Zeroable};
use tracing::{error, info, warn};
use vox_vpack::vegetation::{VEGETATION_TILE_COLUMNS, VegetationColumn, VegetationRules};

use crate::voxel_types::VoxelPushConstants;
use crate::vulkan::{GpuBuffer, GpuContext, create_timeline_semaphore};

pub(crate) const VEGETATION_TILES_PER_BATCH: usize = 64;
pub(crate) const VEGETATION_BATCHES_IN_FLIGHT: usize = 3;
const RESULT_WORDS_PER_COLUMN: usize = 3;
const RESULT_WORDS_PER_BATCH: usize =
    VEGETATION_TILES_PER_BATCH * VEGETATION_TILE_COLUMNS * RESULT_WORDS_PER_COLUMN;
const TABLE_ALIGNMENT: usize = 16;

type SharedPipeline = Arc<OnceLock<Option<vk::Pipeline>>>;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub(crate) struct VegetationGlobals {
    request_address: u64,
    result_address: u64,
    rules_address: u64,
    biome_ranges_address: u64,
    biome_members_address: u64,
    soil_address: u64,
    tile_count: u32,
    flags: u32,
    padding: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<VegetationGlobals>() == 64);

pub struct VegetationGpu {
    pub(crate) globals: GpuBuffer,
    pipeline: SharedPipeline,
    pipeline_thread: Option<thread::JoinHandle<()>>,
    requests: GpuBuffer,
    results: GpuBuffer,
    tables: GpuBuffer,
    command_pool: vk::CommandPool,
    command_buffers: Vec<vk::CommandBuffer>,
    timeline: vk::Semaphore,
    template: VegetationGlobals,
}

struct SubmittedVegetationBatch {
    timeline_value: u64,
    ring_index: usize,
    tiles: Vec<[i32; 2]>,
}

pub(crate) struct VegetationDispatcher {
    gpu: Arc<GpuContext>,
    descriptor_set: vk::DescriptorSet,
    pipeline: SharedPipeline,
    command_buffers: Vec<vk::CommandBuffer>,
    timeline: vk::Semaphore,
    template: VegetationGlobals,
    globals: *mut VegetationGlobals,
    requests: *mut [i32; 2],
    results: *const u32,
    results_range: Option<vk::MappedMemoryRange<'static>>,
    submitted: VecDeque<SubmittedVegetationBatch>,
    submitted_count: u64,
}

unsafe impl Send for VegetationDispatcher {}

impl VegetationGpu {
    pub(crate) fn create(
        gpu: &GpuContext,
        rules: &VegetationRules,
    ) -> ash::prelude::VkResult<Self> {
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let addressable = storage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let ring_count = VEGETATION_BATCHES_IN_FLIGHT as u64;
        let globals = GpuBuffer::create_host_sequential(
            gpu,
            ring_count * size_of::<VegetationGlobals>() as u64,
            storage,
        )?;
        let requests = GpuBuffer::create_host_sequential(
            gpu,
            ring_count * (VEGETATION_TILES_PER_BATCH * size_of::<[i32; 2]>()) as u64,
            addressable,
        )?;
        let results = GpuBuffer::create_host_random(
            gpu,
            ring_count * (RESULT_WORDS_PER_BATCH * size_of::<u32>()) as u64,
            addressable,
        )?;

        let (table_bytes, [rules_offset, ranges_offset, members_offset, soil_offset]) =
            encode_tables(rules);
        let tables = GpuBuffer::create_host_sequential(gpu, table_bytes.len() as u64, addressable)?;
        unsafe {
            std::ptr::copy_nonoverlapping(
                table_bytes.as_ptr(),
                tables.mapped_ptr,
                table_bytes.len(),
            );
        }
        tables.flush_allocation(gpu)?;

        let pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(gpu.queues.compute.family_index)
            .flags(
                vk::CommandPoolCreateFlags::TRANSIENT
                    | vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER,
            );
        let command_pool = unsafe { gpu.device.create_command_pool(&pool_info, None)? };
        let allocate_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(VEGETATION_BATCHES_IN_FLIGHT as u32);
        let command_buffers = unsafe { gpu.device.allocate_command_buffers(&allocate_info)? };

        let tables_address = device_address(gpu, &tables);
        let template = VegetationGlobals {
            request_address: device_address(gpu, &requests),
            result_address: device_address(gpu, &results),
            rules_address: tables_address + rules_offset,
            biome_ranges_address: tables_address + ranges_offset,
            biome_members_address: tables_address + members_offset,
            soil_address: tables_address + soil_offset,
            tile_count: 0,
            flags: rules
                .species
                .iter()
                .fold(0, |flags, species| flags | species.site.flags),
            padding: [0; 2],
        };
        Ok(Self {
            globals,
            pipeline: SharedPipeline::default(),
            pipeline_thread: None,
            requests,
            results,
            tables,
            command_pool,
            command_buffers,
            timeline: create_timeline_semaphore(&gpu.device, 0)?,
            template,
        })
    }

    pub(crate) fn compile_pipeline(
        &mut self,
        gpu: &GpuContext,
        shader_module: vk::ShaderModule,
        cache_path: PathBuf,
    ) {
        let device = gpu.device.clone();
        let layout = gpu.compute_pipeline_layout;
        let shared_pipeline = Arc::clone(&self.pipeline);
        let spawned = thread::Builder::new()
            .name("vegetation_pipeline".to_owned())
            .spawn(move || {
                let _zone = vox_tracy::zone_span("vegetation_pipeline_create");
                let start = Instant::now();
                let pipeline = create_cached_pipeline(&device, layout, shader_module, &cache_path);
                match &pipeline {
                    Ok(_) => info!(
                        "pipeline de vegetacao criado em {:.1} ms",
                        start.elapsed().as_secs_f64() * 1000.0
                    ),
                    Err(create_error) => {
                        error!("falha ao criar o pipeline de vegetacao: {create_error}");
                    }
                }
                let _ = shared_pipeline.set(pipeline.ok());
            });
        match spawned {
            Ok(pipeline_thread) => self.pipeline_thread = Some(pipeline_thread),
            Err(spawn_error) => {
                error!("falha ao iniciar a thread do pipeline de vegetacao: {spawn_error}");
                let _ = self.pipeline.set(None);
            }
        }
    }

    pub(crate) fn wait_pipeline(&mut self) {
        if let Some(pipeline_thread) = self.pipeline_thread.take() {
            let _ = pipeline_thread.join();
        }
    }

    pub(crate) fn destroy(&mut self, gpu: &GpuContext) {
        self.wait_pipeline();
        let pipeline = self.pipeline.get().copied().flatten().unwrap_or_default();
        self.pipeline = SharedPipeline::default();
        unsafe {
            gpu.device.destroy_pipeline(pipeline, None);
            gpu.device.destroy_semaphore(self.timeline, None);
            gpu.device.destroy_command_pool(self.command_pool, None);
        }
        self.timeline = vk::Semaphore::null();
        self.command_pool = vk::CommandPool::null();
        self.command_buffers.clear();
        self.tables.destroy(gpu);
        self.results.destroy(gpu);
        self.requests.destroy(gpu);
        self.globals.destroy(gpu);
    }
}

impl VegetationDispatcher {
    pub(crate) fn new(
        gpu: &Arc<GpuContext>,
        vegetation: &VegetationGpu,
        descriptor_set: vk::DescriptorSet,
    ) -> Self {
        Self {
            gpu: Arc::clone(gpu),
            descriptor_set,
            pipeline: Arc::clone(&vegetation.pipeline),
            command_buffers: vegetation.command_buffers.clone(),
            timeline: vegetation.timeline,
            template: vegetation.template,
            globals: vegetation.globals.mapped_ptr.cast(),
            requests: vegetation.requests.mapped_ptr.cast(),
            results: vegetation.results.mapped_ptr.cast_const().cast(),
            results_range: vegetation.results.non_coherent_range(gpu),
            submitted: VecDeque::new(),
            submitted_count: 0,
        }
    }

    pub(crate) fn can_submit(&self) -> bool {
        self.compiled_pipeline().is_some() && self.submitted.len() < VEGETATION_BATCHES_IN_FLIGHT
    }

    pub(crate) fn compiled_pipeline(&self) -> Option<vk::Pipeline> {
        self.pipeline.get().copied().flatten()
    }

    pub(crate) fn is_compiling(&self) -> bool {
        self.pipeline.get().is_none()
    }

    pub(crate) fn has_in_flight(&self) -> bool {
        !self.submitted.is_empty()
    }

    pub(crate) fn has_ready_batch(&self) -> bool {
        self.submitted
            .front()
            .is_some_and(|batch| batch.timeline_value <= self.completed_value())
    }

    pub(crate) fn submit(&mut self, tiles: Vec<[i32; 2]>) -> ash::prelude::VkResult<()> {
        let _zone = vox_tracy::zone_span("vegetation_submit");
        assert!(!tiles.is_empty() && tiles.len() <= VEGETATION_TILES_PER_BATCH);
        assert!(self.can_submit());
        let pipeline = self.compiled_pipeline().unwrap_or_default();
        let ring_index = (self.submitted_count % VEGETATION_BATCHES_IN_FLIGHT as u64) as usize;
        let first_request = ring_index * VEGETATION_TILES_PER_BATCH;
        let request_bytes = (first_request * size_of::<[i32; 2]>()) as u64;
        let result_bytes = (ring_index * RESULT_WORDS_PER_BATCH * size_of::<u32>()) as u64;
        unsafe {
            std::ptr::copy_nonoverlapping(
                tiles.as_ptr(),
                self.requests.add(first_request),
                tiles.len(),
            );
            *self.globals.add(ring_index) = VegetationGlobals {
                request_address: self.template.request_address + request_bytes,
                result_address: self.template.result_address + result_bytes,
                tile_count: tiles.len() as u32,
                ..self.template
            };
        }
        let command_buffer = self.command_buffers[ring_index];
        self.record(
            command_buffer,
            pipeline,
            ring_index as u32,
            tiles.len() as u32,
        )?;

        let timeline_value = self.submitted_count + 1;
        let command_infos = [vk::CommandBufferSubmitInfo::default().command_buffer(command_buffer)];
        let signal_infos = [vk::SemaphoreSubmitInfo::default()
            .semaphore(self.timeline)
            .value(timeline_value)
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
        let submit_infos = [vk::SubmitInfo2::default()
            .command_buffer_infos(&command_infos)
            .signal_semaphore_infos(&signal_infos)];
        self.gpu
            .queues
            .submit_compute(&self.gpu.device, &submit_infos, vk::Fence::null())?;
        self.submitted_count = timeline_value;
        self.submitted.push_back(SubmittedVegetationBatch {
            timeline_value,
            ring_index,
            tiles,
        });
        Ok(())
    }

    pub(crate) fn collect(&mut self, mut on_tile: impl FnMut([i32; 2], Box<[VegetationColumn]>)) {
        if self.submitted.is_empty() {
            return;
        }
        let completed_value = self.completed_value();
        while let Some(batch) = self
            .submitted
            .pop_front_if(|batch| batch.timeline_value <= completed_value)
        {
            let _zone = vox_tracy::zone_span("vegetation_collect");
            if let Some(range) = self.results_range {
                let _ = unsafe { self.gpu.device.invalidate_mapped_memory_ranges(&[range]) };
            }
            let words = unsafe {
                std::slice::from_raw_parts(
                    self.results.add(batch.ring_index * RESULT_WORDS_PER_BATCH),
                    RESULT_WORDS_PER_BATCH,
                )
            };
            let tile_words = words.chunks_exact(VEGETATION_TILE_COLUMNS * RESULT_WORDS_PER_COLUMN);
            for (&tile, tile_words) in batch.tiles.iter().zip(tile_words) {
                on_tile(tile, decode_columns(tile_words));
            }
        }
    }

    pub(crate) fn wait_all_in_flight(&self) {
        if self.submitted.is_empty() {
            return;
        }
        let semaphores = [self.timeline];
        let values = [self.submitted_count];
        let wait_info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let _ = unsafe { self.gpu.device.wait_semaphores(&wait_info, u64::MAX) };
    }

    fn completed_value(&self) -> u64 {
        unsafe {
            self.gpu
                .device
                .get_semaphore_counter_value(self.timeline)
                .unwrap_or(0)
        }
    }

    fn record(
        &self,
        command_buffer: vk::CommandBuffer,
        pipeline: vk::Pipeline,
        ring_index: u32,
        tile_count: u32,
    ) -> ash::prelude::VkResult<()> {
        let device = &self.gpu.device;
        let push_constants = VoxelPushConstants {
            batch_job_offset: ring_index,
            ..Default::default()
        };
        let host_barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        let dependency_info = vk::DependencyInfo::default().memory_barriers(&host_barrier);
        unsafe {
            device.reset_command_buffer(command_buffer, vk::CommandBufferResetFlags::empty())?;
            let begin_info = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            device.begin_command_buffer(command_buffer, &begin_info)?;
            device.cmd_bind_descriptor_sets(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                self.gpu.compute_pipeline_layout,
                0,
                &[self.descriptor_set],
                &[0, 0],
            );
            device.cmd_push_constants(
                command_buffer,
                self.gpu.compute_pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&push_constants),
            );
            device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline);
            device.cmd_dispatch(command_buffer, tile_count, 1, 1);
            device.cmd_pipeline_barrier2(command_buffer, &dependency_info);
            device.end_command_buffer(command_buffer)
        }
    }
}

pub(crate) fn create_vegetation_gpu(
    gpu: &GpuContext,
    rules: &VegetationRules,
) -> ash::prelude::VkResult<Option<VegetationGpu>> {
    if rules.is_empty() {
        return Ok(None);
    }
    VegetationGpu::create(gpu, rules).map(Some)
}

fn create_cached_pipeline(
    device: &ash::Device,
    layout: vk::PipelineLayout,
    shader_module: vk::ShaderModule,
    cache_path: &Path,
) -> ash::prelude::VkResult<vk::Pipeline> {
    let stored_data = fs::read(cache_path).unwrap_or_default();
    let cache_info = vk::PipelineCacheCreateInfo::default().initial_data(&stored_data);
    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::COMPUTE)
        .module(shader_module)
        .name(c"vegetation_candidates");
    let create_info = vk::ComputePipelineCreateInfo::default()
        .stage(stage)
        .layout(layout);
    unsafe {
        let cache = device.create_pipeline_cache(&cache_info, None)?;
        let created = device
            .create_compute_pipelines(cache, &[create_info], None)
            .map(|pipelines| pipelines[0])
            .map_err(|(_, create_error)| create_error);
        if created.is_ok()
            && let Ok(data) = device.get_pipeline_cache_data(cache)
            && data != stored_data
        {
            let temporary_path = cache_path.with_extension("pipeline.tmp");
            let saved = fs::write(&temporary_path, &data)
                .and_then(|()| fs::rename(&temporary_path, cache_path));
            if let Err(save_error) = saved {
                warn!("cache do pipeline de vegetacao nao gravado: {save_error}");
            }
        }
        device.destroy_pipeline_cache(cache, None);
        created
    }
}

fn device_address(gpu: &GpuContext, buffer: &GpuBuffer) -> u64 {
    let info = vk::BufferDeviceAddressInfo::default().buffer(buffer.handle);
    unsafe { gpu.device.get_buffer_device_address(&info) }
}

fn encode_tables(rules: &VegetationRules) -> (Vec<u8>, [u64; 4]) {
    let mut first_member = 0u32;
    let biome_ranges: Vec<[u32; 2]> = rules
        .biome_species
        .iter()
        .map(|members| {
            let range = [first_member, members.len() as u32];
            first_member += members.len() as u32;
            range
        })
        .collect();
    let biome_members: Vec<u32> = rules
        .biome_species
        .iter()
        .flatten()
        .map(|&species_index| u32::from(species_index))
        .collect();
    let site_rules: Vec<_> = rules.species.iter().map(|species| species.site).collect();
    let mut table_bytes = Vec::new();
    let offsets = [
        bytemuck::cast_slice(&site_rules),
        bytemuck::cast_slice(&biome_ranges),
        bytemuck::cast_slice(&biome_members),
        bytemuck::cast_slice(&rules.soil_blocks),
    ]
    .map(|table: &[u8]| {
        let offset = table_bytes.len() as u64;
        table_bytes.extend_from_slice(table);
        table_bytes.resize((table_bytes.len() + 1).next_multiple_of(TABLE_ALIGNMENT), 0);
        offset
    });
    (table_bytes, offsets)
}

fn decode_columns(words: &[u32]) -> Box<[VegetationColumn]> {
    words
        .chunks_exact(RESULT_WORDS_PER_COLUMN)
        .map(|column| VegetationColumn {
            height: column[0] as u16,
            biome_index: (column[0] >> 16) as u16,
            candidates: u64::from(column[1]) | (u64::from(column[2]) << 32),
        })
        .collect()
}
