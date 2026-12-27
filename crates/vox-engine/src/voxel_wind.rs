use std::sync::Arc;

use ash::vk;
use bytemuck::{Pod, Zeroable};

use crate::voxel_biome_map::copy_with_shader_barriers;
use crate::vulkan::{GpuBuffer, GpuContext};
use crate::wind::{ActiveWindSource, MAX_WIND_SOURCES, WindSampler, residual_rotation};
use crate::wind_field::{WIND_CELL_COUNT, WindField};

const FIELD_SLOTS: usize = 2;
const FIELD_BYTES: vk::DeviceSize = vox_config::WIND_FIELD_BYTES;
const GLOBALS_BYTES: vk::DeviceSize = size_of::<WindGlobals>() as vk::DeviceSize;
const GLOBALS_ALIGNMENT: vk::DeviceSize = 256;
const _: () = assert!((WIND_CELL_COUNT * size_of::<[i8; 4]>()) as u64 == FIELD_BYTES);
const _: () = assert!(size_of::<WindFieldGlobals>() == 32);
const _: () = assert!(size_of::<ActiveWindSource>() == 48);
const _: () = assert!(size_of::<WindGlobals>() == 112 + MAX_WIND_SOURCES * 48);

pub(crate) struct VoxelWind {
    globals: GpuBuffer,
    cells: GpuBuffer,
    staging: GpuBuffer,
    uploaded: [Option<Arc<WindField>>; FIELD_SLOTS],
}

pub(crate) struct WindFrameInput<'a> {
    pub(crate) gpu: &'a GpuContext,
    pub(crate) command_buffer: vk::CommandBuffer,
    pub(crate) frame_slot: u32,
    pub(crate) sampler: &'a WindSampler,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct WindFieldGlobals {
    origin: [i32; 3],
    padding: u32,
    rotation: [f32; 2],
    cells_address: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct WindGlobals {
    velocity: [f32; 2],
    gustiness: f32,
    field_blend: f32,
    gust_offset: [f32; 2],
    altitude_range: [f32; 2],
    source_count_and_padding: [u32; 4],
    fields: [WindFieldGlobals; FIELD_SLOTS],
    sources: [ActiveWindSource; MAX_WIND_SOURCES],
}

impl VoxelWind {
    pub(crate) fn create(
        gpu: &GpuContext,
        frames_in_flight: u32,
    ) -> ash::prelude::VkResult<Self> {
        let frames = vk::DeviceSize::from(frames_in_flight);
        let shader_storage =
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        let mut globals =
            GpuBuffer::create_host_sequential(gpu, frames * globals_stride(), shader_storage)?;
        let mut cells = match GpuBuffer::create(
            gpu,
            FIELD_SLOTS as vk::DeviceSize * FIELD_BYTES,
            shader_storage | vk::BufferUsageFlags::TRANSFER_DST,
        ) {
            Ok(cells) => cells,
            Err(error) => {
                globals.destroy(gpu);
                return Err(error);
            }
        };
        let staging = match GpuBuffer::create_host_sequential(
            gpu,
            frames * FIELD_BYTES,
            vk::BufferUsageFlags::TRANSFER_SRC,
        ) {
            Ok(staging) => staging,
            Err(error) => {
                globals.destroy(gpu);
                cells.destroy(gpu);
                return Err(error);
            }
        };
        #[cfg(debug_assertions)]
        crate::debug::journal::vram_capture::name_buffer(&cells, "wind_field", None);
        Ok(Self {
            globals,
            cells,
            staging,
            uploaded: [None, None],
        })
    }

    pub(crate) fn reset(&mut self) {
        self.uploaded = [None, None];
    }

    pub(crate) fn destroy(&mut self, gpu: &GpuContext) {
        self.reset();
        self.staging.destroy(gpu);
        self.cells.destroy(gpu);
        self.globals.destroy(gpu);
    }

    pub(crate) fn prepare_frame(&mut self, input: WindFrameInput<'_>) -> vk::DeviceAddress {
        let _zone = vox_tracy::zone_span("wind_upload");
        self.upload_newest_field(&input);
        let sampler = input.sampler;
        let mut globals = WindGlobals {
            velocity: sampler.velocity.to_array(),
            gustiness: sampler.gustiness,
            field_blend: sampler.fields.blend,
            gust_offset: sampler.gust_offset.map(|axis| axis as f32),
            altitude_range: sampler.altitude_range,
            source_count_and_padding: [sampler.sources.len() as u32, 0, 0, 0],
            fields: [
                self.field_globals(&input, sampler.fields.current.as_ref()),
                self.field_globals(&input, sampler.fields.previous.as_ref()),
            ],
            sources: [ActiveWindSource::default(); MAX_WIND_SOURCES],
        };
        for (slot, source) in globals.sources.iter_mut().zip(sampler.sources.iter()) {
            *slot = *source;
        }
        let offset = vk::DeviceSize::from(input.frame_slot) * globals_stride();
        write_bytes(&self.globals, offset, bytemuck::bytes_of(&globals));
        if let Err(error) = self.globals.flush_allocation(input.gpu) {
            tracing::warn!("Falha ao enviar os dados do vento: {}", error);
            return 0;
        }
        self.globals.device_address(input.gpu) + offset
    }

    fn upload_newest_field(&mut self, input: &WindFrameInput<'_>) {
        let fields = &input.sampler.fields;
        let Some(field) = fields
            .current
            .as_ref()
            .filter(|field| self.slot_of(field).is_none())
        else {
            return;
        };
        let kept = fields.previous.as_ref().and_then(|field| self.slot_of(field));
        let slot = if kept == Some(0) { 1 } else { 0 };
        let source_offset = vk::DeviceSize::from(input.frame_slot) * FIELD_BYTES;
        write_bytes(
            &self.staging,
            source_offset,
            bytemuck::cast_slice(&field.cells),
        );
        if let Err(error) = self.staging.flush_allocation(input.gpu) {
            tracing::warn!("Falha ao enviar o campo de vento: {}", error);
            return;
        }
        let region = vk::BufferCopy::default()
            .src_offset(source_offset)
            .dst_offset(slot as vk::DeviceSize * FIELD_BYTES)
            .size(FIELD_BYTES);
        copy_with_shader_barriers(
            input.gpu,
            input.command_buffer,
            self.staging.handle,
            self.cells.handle,
            &[region],
        );
        self.uploaded[slot] = Some(Arc::clone(field));
    }

    fn field_globals(
        &self,
        input: &WindFrameInput<'_>,
        field: Option<&Arc<WindField>>,
    ) -> WindFieldGlobals {
        let Some((field, slot)) = field.and_then(|field| Some((field, self.slot_of(field)?)))
        else {
            return WindFieldGlobals::default();
        };
        WindFieldGlobals {
            origin: field.origin.to_array(),
            padding: 0,
            rotation: residual_rotation(field, input.sampler.velocity),
            cells_address: self.cells.device_address(input.gpu)
                + slot as vk::DeviceSize * FIELD_BYTES,
        }
    }

    fn slot_of(&self, field: &Arc<WindField>) -> Option<usize> {
        self.uploaded
            .iter()
            .position(|known| known.as_ref().is_some_and(|known| Arc::ptr_eq(known, field)))
    }
}

const fn globals_stride() -> vk::DeviceSize {
    GLOBALS_BYTES.next_multiple_of(GLOBALS_ALIGNMENT)
}

fn write_bytes(buffer: &GpuBuffer, offset: vk::DeviceSize, bytes: &[u8]) {
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            buffer.mapped_ptr.add(offset as usize),
            bytes.len(),
        );
    }
}
