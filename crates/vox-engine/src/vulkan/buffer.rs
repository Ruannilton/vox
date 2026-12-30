use std::ptr;

use ash::vk;
use vk_mem::Alloc;
use vox_tracy::VramCategory;

use crate::vulkan::context::GpuContext;

const DEFAULT_MEMORY_PRIORITY: f32 = 0.5;

pub struct GpuBuffer {
    pub handle: vk::Buffer,
    pub allocation: Option<vk_mem::Allocation>,
    pub size: vk::DeviceSize,
    pub mapped_ptr: *mut u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MemoryResidency {
    Standard,
    Screen,
}

pub struct GpuImage {
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub allocation: Option<vk_mem::Allocation>,
    pub format: vk::Format,
    pub extent: vk::Extent3D,
    pub mip_levels: u32,
    pub array_layers: u32,
}

impl Default for GpuBuffer {
    fn default() -> Self {
        Self {
            handle: vk::Buffer::null(),
            allocation: None,
            size: 0,
            mapped_ptr: ptr::null_mut(),
        }
    }
}

impl Default for GpuImage {
    fn default() -> Self {
        Self {
            image: vk::Image::null(),
            view: vk::ImageView::null(),
            allocation: None,
            format: vk::Format::UNDEFINED,
            extent: vk::Extent3D::default(),
            mip_levels: 0,
            array_layers: 0,
        }
    }
}

impl GpuBuffer {
    #[track_caller]
    pub fn create(
        context: &GpuContext,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
    ) -> ash::prelude::VkResult<Self> {
        create_buffer_internal(
            context,
            size,
            usage,
            vk_mem::AllocationCreateFlags::empty(),
            MemoryResidency::Standard,
        )
    }

    #[track_caller]
    pub(crate) fn create_screen(
        context: &GpuContext,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
    ) -> ash::prelude::VkResult<Self> {
        create_buffer_internal(
            context,
            size,
            usage,
            vk_mem::AllocationCreateFlags::empty(),
            MemoryResidency::Screen,
        )
    }

    #[track_caller]
    pub fn create_host_sequential(
        context: &GpuContext,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
    ) -> ash::prelude::VkResult<Self> {
        create_buffer_internal(
            context,
            size,
            usage,
            vk_mem::AllocationCreateFlags::HOST_ACCESS_SEQUENTIAL_WRITE
                | vk_mem::AllocationCreateFlags::MAPPED,
            MemoryResidency::Standard,
        )
    }

    #[track_caller]
    pub fn create_host_random(
        context: &GpuContext,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
    ) -> ash::prelude::VkResult<Self> {
        create_buffer_internal(
            context,
            size,
            usage,
            vk_mem::AllocationCreateFlags::HOST_ACCESS_RANDOM
                | vk_mem::AllocationCreateFlags::MAPPED,
            MemoryResidency::Standard,
        )
    }

    pub fn invalidate_allocation(&self, context: &GpuContext) -> ash::prelude::VkResult<()> {
        let Some(allocation) = self.allocation.as_ref() else {
            return Ok(());
        };
        let allocator_guard = context.allocator.lock();
        if let Some(allocator) = allocator_guard.as_ref() {
            allocator.invalidate_allocation(allocation, 0, self.size)?;
        }
        Ok(())
    }

    pub(crate) fn non_coherent_range(
        &self,
        context: &GpuContext,
    ) -> Option<vk::MappedMemoryRange<'static>> {
        let allocator_guard = context.allocator.lock();
        let info = allocator_guard
            .as_ref()?
            .get_allocation_info(self.allocation.as_ref()?);
        let memory_properties = unsafe {
            context
                .instance
                .get_physical_device_memory_properties(context.physical_device)
        };
        if memory_properties.memory_types[info.memory_type as usize]
            .property_flags
            .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
        {
            return None;
        }
        let atom_size = unsafe {
            context
                .instance
                .get_physical_device_properties(context.physical_device)
        }
        .limits
        .non_coherent_atom_size
        .max(1);
        let offset = (info.offset / atom_size) * atom_size;
        Some(
            vk::MappedMemoryRange::default()
                .memory(info.device_memory)
                .offset(offset)
                .size((info.offset + info.size - offset).div_ceil(atom_size) * atom_size),
        )
    }

    pub fn flush_allocation(&self, context: &GpuContext) -> ash::prelude::VkResult<()> {
        let Some(allocation) = self.allocation.as_ref() else {
            return Ok(());
        };
        let allocator_guard = context.allocator.lock();
        if let Some(allocator) = allocator_guard.as_ref() {
            allocator.flush_allocation(allocation, 0, self.size)?;
        }
        Ok(())
    }

    pub fn destroy(&mut self, context: &GpuContext) {
        #[cfg(debug_assertions)]
        crate::debug::journal::vram_capture::untrack_buffer(self.handle);
        if let Some(mut allocation) = self.allocation.take() {
            vox_tracy::vram_free(allocation_tracking_key(&allocation));
            let allocator_guard = context.allocator.lock();
            if let Some(allocator) = allocator_guard.as_ref() {
                unsafe { allocator.destroy_buffer(self.handle, &mut allocation) };
            }
        }
        self.handle = vk::Buffer::null();
        self.size = 0;
        self.mapped_ptr = ptr::null_mut();
    }

    pub fn device_address(&self, context: &GpuContext) -> vk::DeviceAddress {
        if self.handle == vk::Buffer::null() || !context.device_buffer_device_address_supported {
            return 0;
        }
        let address_info = vk::BufferDeviceAddressInfo::default().buffer(self.handle);
        // SAFETY: `self.handle` e um buffer valido com suporte a BDA ativo no dispositivo.
        unsafe { context.device.get_buffer_device_address(&address_info) }
    }

    pub fn write_bytes(&self, offset: usize, data: &[u8]) -> bool {
        if self.mapped_ptr.is_null() {
            return false;
        }
        let Some(end) = offset.checked_add(data.len()) else {
            return false;
        };
        if end as vk::DeviceSize > self.size {
            return false;
        }
        // SAFETY: `mapped_ptr` e valido para `self.size` bytes e `offset..end` esta dentro dos limites.
        unsafe {
            ptr::copy_nonoverlapping(data.as_ptr(), self.mapped_ptr.add(offset), data.len());
        }
        true
    }

    pub fn write_pod<T: bytemuck::Pod>(&self, offset: usize, value: &T) -> bool {
        self.write_bytes(offset, bytemuck::bytes_of(value))
    }

    pub fn zero_bytes(&self, offset: usize, len: usize) -> bool {
        if self.mapped_ptr.is_null() {
            return false;
        }
        let Some(end) = offset.checked_add(len) else {
            return false;
        };
        if end as vk::DeviceSize > self.size {
            return false;
        }
        // SAFETY: `mapped_ptr` e valido para `self.size` bytes e `offset..end` esta dentro dos limites.
        unsafe {
            ptr::write_bytes(self.mapped_ptr.add(offset), 0, len);
        }
        true
    }
}

impl GpuImage {
    #[track_caller]
    pub(crate) fn create_screen_2d(
        context: &GpuContext,
        width: u32,
        height: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
    ) -> ash::prelude::VkResult<Self> {
        create_image_internal(
            context,
            width,
            height,
            1,
            1,
            format,
            usage,
            aspect,
            vk::ImageViewType::TYPE_2D,
            MemoryResidency::Screen,
        )
    }

    #[track_caller]
    pub(crate) fn create_screen_2d_mips(
        context: &GpuContext,
        width: u32,
        height: u32,
        mip_levels: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
    ) -> ash::prelude::VkResult<Self> {
        create_image_internal(
            context,
            width,
            height,
            1,
            mip_levels,
            format,
            usage,
            aspect,
            vk::ImageViewType::TYPE_2D,
            MemoryResidency::Screen,
        )
    }

    #[track_caller]
    pub fn create_2d_array(
        context: &GpuContext,
        width: u32,
        height: u32,
        layers: u32,
        mip_levels: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
    ) -> ash::prelude::VkResult<Self> {
        create_image_internal(
            context,
            width,
            height,
            layers,
            mip_levels,
            format,
            usage,
            aspect,
            vk::ImageViewType::TYPE_2D_ARRAY,
            MemoryResidency::Standard,
        )
    }

    pub fn destroy(&mut self, context: &GpuContext) {
        if self.view != vk::ImageView::null() {
            unsafe { context.device.destroy_image_view(self.view, None) };
            self.view = vk::ImageView::null();
        }
        if let Some(mut allocation) = self.allocation.take() {
            vox_tracy::vram_free(allocation_tracking_key(&allocation));
            let allocator_guard = context.allocator.lock();
            if let Some(allocator) = allocator_guard.as_ref() {
                unsafe { allocator.destroy_image(self.image, &mut allocation) };
            }
        }
        self.image = vk::Image::null();
        self.format = vk::Format::UNDEFINED;
        self.extent = vk::Extent3D::default();
        self.mip_levels = 0;
        self.array_layers = 0;
    }
}

pub fn upload_bytes_to_device_buffer(
    context: &GpuContext,
    command_buffer: vk::CommandBuffer,
    source_bytes: &[u8],
    destination_buffer: vk::Buffer,
) -> ash::prelude::VkResult<()> {
    upload_bytes_to_device_buffer_with_queue(
        context,
        command_buffer,
        source_bytes,
        destination_buffer,
        false,
    )
}

pub fn upload_bytes_to_device_buffer_graphics(
    context: &GpuContext,
    command_buffer: vk::CommandBuffer,
    source_bytes: &[u8],
    destination_buffer: vk::Buffer,
) -> ash::prelude::VkResult<()> {
    upload_bytes_to_device_buffer_with_queue(
        context,
        command_buffer,
        source_bytes,
        destination_buffer,
        true,
    )
}

pub fn fill_buffer_zero(
    context: &GpuContext,
    command_buffer: vk::CommandBuffer,
    destination_buffer: vk::Buffer,
    size: vk::DeviceSize,
) -> ash::prelude::VkResult<()> {
    if size == 0 {
        return Ok(());
    }
    submit_one_time_compute(context, command_buffer, |device, cmd| {
        unsafe { device.cmd_fill_buffer(cmd, destination_buffer, 0, size, 0) };
    })
}

pub fn submit_one_time_graphics<F>(
    context: &GpuContext,
    command_buffer: vk::CommandBuffer,
    record: F,
) -> ash::prelude::VkResult<()>
where
    F: FnOnce(&ash::Device, vk::CommandBuffer),
{
    submit_one_time_on_queue(context, command_buffer, true, record)
}

pub fn submit_one_time_compute<F>(
    context: &GpuContext,
    command_buffer: vk::CommandBuffer,
    record: F,
) -> ash::prelude::VkResult<()>
where
    F: FnOnce(&ash::Device, vk::CommandBuffer),
{
    submit_one_time_on_queue(context, command_buffer, false, record)
}

fn submit_one_time_on_queue<F>(
    context: &GpuContext,
    command_buffer: vk::CommandBuffer,
    use_graphics_queue: bool,
    record: F,
) -> ash::prelude::VkResult<()>
where
    F: FnOnce(&ash::Device, vk::CommandBuffer),
{
    // SAFETY: O chamador garante que `command_buffer` pertence ao pool da fila selecionada e nao esta em uso.
    unsafe {
        context
            .device
            .reset_command_buffer(command_buffer, vk::CommandBufferResetFlags::empty())?;
        let begin_info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        context
            .device
            .begin_command_buffer(command_buffer, &begin_info)?;
    }
    record(&context.device, command_buffer);
    // SAFETY: `command_buffer` foi iniciado acima e ainda esta em gravacao.
    unsafe {
        context.device.end_command_buffer(command_buffer)?;
    }
    let command_info = [vk::CommandBufferSubmitInfo::default().command_buffer(command_buffer)];
    let submit_info = [vk::SubmitInfo2::default().command_buffer_infos(&command_info)];
    if use_graphics_queue {
        context
            .queues
            .submit_graphics(&context.device, &submit_info, vk::Fence::null())?;
    } else {
        context
            .queues
            .submit_compute(&context.device, &submit_info, vk::Fence::null())?;
    }
    context.wait_idle()
}

fn upload_bytes_to_device_buffer_with_queue(
    context: &GpuContext,
    command_buffer: vk::CommandBuffer,
    source_bytes: &[u8],
    destination_buffer: vk::Buffer,
    use_graphics_queue: bool,
) -> ash::prelude::VkResult<()> {
    if source_bytes.is_empty() {
        return Ok(());
    }
    let byte_size = source_bytes.len() as vk::DeviceSize;
    let mut staging =
        GpuBuffer::create_host_sequential(context, byte_size, vk::BufferUsageFlags::TRANSFER_SRC)?;
    unsafe {
        ptr::copy_nonoverlapping(
            source_bytes.as_ptr(),
            staging.mapped_ptr,
            source_bytes.len(),
        );
    }
    let copy_result = if use_graphics_queue {
        submit_one_time_graphics(context, command_buffer, |device, cmd| {
            let region = vk::BufferCopy::default().size(byte_size);
            unsafe { device.cmd_copy_buffer(cmd, staging.handle, destination_buffer, &[region]) };
        })
    } else {
        submit_one_time_compute(context, command_buffer, |device, cmd| {
            let region = vk::BufferCopy::default().size(byte_size);
            unsafe { device.cmd_copy_buffer(cmd, staging.handle, destination_buffer, &[region]) };
        })
    };
    staging.destroy(context);
    copy_result
}

#[track_caller]
fn create_buffer_internal(
    context: &GpuContext,
    size: vk::DeviceSize,
    usage: vk::BufferUsageFlags,
    allocation_flags: vk_mem::AllocationCreateFlags,
    residency: MemoryResidency,
) -> ash::prelude::VkResult<GpuBuffer> {
    let caller = std::panic::Location::caller();
    let category = infer_vram_category(caller.file(), usage, allocation_flags);
    let mut resolved_usage = usage;
    if context.device_buffer_device_address_supported
        && resolved_usage.contains(vk::BufferUsageFlags::STORAGE_BUFFER)
    {
        resolved_usage |= vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
    }
    #[cfg(debug_assertions)]
    if residency == MemoryResidency::Standard {
        resolved_usage |= crate::debug::journal::vram_capture::capture_usage(usage);
    }

    let families = [
        context.queues.graphics.family_index,
        context.queues.compute.family_index,
    ];
    let mut buffer_info = vk::BufferCreateInfo::default()
        .size(size)
        .usage(resolved_usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    if families[0] != families[1] {
        buffer_info = buffer_info
            .sharing_mode(vk::SharingMode::CONCURRENT)
            .queue_family_indices(&families);
    }

    let (residency_flags, priority) = resolve_residency(context, residency);
    let allocation_create_info = vk_mem::AllocationCreateInfo {
        usage: vk_mem::MemoryUsage::Auto,
        flags: allocation_flags | residency_flags,
        priority,
        ..Default::default()
    };

    let allocator_guard = context.allocator.lock();
    let allocator = allocator_guard
        .as_ref()
        .expect("allocator Vulkan nao inicializado");
    let (handle, allocation) =
        unsafe { allocator.create_buffer(&buffer_info, &allocation_create_info)? };
    let allocation_info = allocator.get_allocation_info(&allocation);
    vox_tracy::vram_alloc_categorized(
        allocation_tracking_key(&allocation),
        allocation_info.size as usize,
        category,
    );
    drop(allocator_guard);
    let object_name = format!("{}:{}:{}", category.name(), file_stem_name(caller.file()), caller.line());
    context.set_object_name(handle, &object_name);
    #[cfg(debug_assertions)]
    if residency == MemoryResidency::Standard {
        crate::debug::journal::vram_capture::track_buffer(
            handle,
            size,
            usage,
            caller,
        );
    }

    Ok(GpuBuffer {
        handle,
        allocation: Some(allocation),
        size,
        mapped_ptr: allocation_info.mapped_data as *mut u8,
    })
}

#[track_caller]
#[allow(clippy::too_many_arguments)]
fn create_image_internal(
    context: &GpuContext,
    width: u32,
    height: u32,
    layers: u32,
    mip_levels: u32,
    format: vk::Format,
    usage: vk::ImageUsageFlags,
    aspect: vk::ImageAspectFlags,
    view_type: vk::ImageViewType,
    residency: MemoryResidency,
) -> ash::prelude::VkResult<GpuImage> {
    let caller = std::panic::Location::caller();
    let inferred_category = infer_vram_category(
        caller.file(),
        vk::BufferUsageFlags::empty(),
        vk_mem::AllocationCreateFlags::empty(),
    );
    let category = if view_type == vk::ImageViewType::TYPE_2D_ARRAY
        && matches!(inferred_category, VramCategory::ChunksFull | VramCategory::Other)
    {
        VramCategory::Textures
    } else {
        inferred_category
    };
    let families = [
        context.queues.graphics.family_index,
        context.queues.compute.family_index,
    ];
    let extent = vk::Extent3D {
        width: width.max(1),
        height: height.max(1),
        depth: 1,
    };
    let mut image_info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(format)
        .extent(extent)
        .mip_levels(mip_levels.max(1))
        .array_layers(layers.max(1))
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    if families[0] != families[1] {
        image_info = image_info
            .sharing_mode(vk::SharingMode::CONCURRENT)
            .queue_family_indices(&families);
    }

    let (flags, priority) = resolve_residency(context, residency);
    let allocation_create_info = vk_mem::AllocationCreateInfo {
        usage: vk_mem::MemoryUsage::Auto,
        flags,
        priority,
        ..Default::default()
    };

    let (image, allocation) = {
        let allocator_guard = context.allocator.lock();
        let allocator = allocator_guard
            .as_ref()
            .expect("allocator Vulkan nao inicializado");
        let (image, allocation) =
            unsafe { allocator.create_image(&image_info, &allocation_create_info)? };
        let allocation_info = allocator.get_allocation_info(&allocation);
        vox_tracy::vram_alloc_categorized(
            allocation_tracking_key(&allocation),
            allocation_info.size as usize,
            category,
        );
        (image, allocation)
    };
    let object_name = format!("{}:{}:{}", category.name(), file_stem_name(caller.file()), caller.line());
    context.set_object_name(image, &object_name);

    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(view_type)
        .format(format)
        .subresource_range(
            vk::ImageSubresourceRange::default()
                .aspect_mask(aspect)
                .base_mip_level(0)
                .level_count(mip_levels.max(1))
                .base_array_layer(0)
                .layer_count(layers.max(1)),
        );
    let view = unsafe { context.device.create_image_view(&view_info, None)? };

    Ok(GpuImage {
        image,
        view,
        allocation: Some(allocation),
        format,
        extent,
        mip_levels: mip_levels.max(1),
        array_layers: layers.max(1),
    })
}

fn resolve_residency(
    context: &GpuContext,
    residency: MemoryResidency,
) -> (vk_mem::AllocationCreateFlags, f32) {
    match (residency, context.screen_memory_priority()) {
        (MemoryResidency::Screen, Some(priority)) => {
            (vk_mem::AllocationCreateFlags::DEDICATED_MEMORY, priority)
        }
        _ => (
            vk_mem::AllocationCreateFlags::empty(),
            DEFAULT_MEMORY_PRIORITY,
        ),
    }
}

fn infer_vram_category(
    caller_file: &str,
    usage: vk::BufferUsageFlags,
    allocation_flags: vk_mem::AllocationCreateFlags,
) -> VramCategory {
    let lower = caller_file.to_ascii_lowercase();
    if lower.contains("subvoxel") {
        VramCategory::Subvoxels
    } else if lower.contains("fluid") {
        VramCategory::Fluids
    } else if lower.contains("voxel_rt") || lower.contains("surface_cache") {
        VramCategory::RayTracing
    } else if lower.contains("light") {
        VramCategory::Lighting
    } else if lower.contains("voxel_lod") || lower.contains("coarse") {
        VramCategory::ChunksCoarseLod
    } else if lower.contains("atmosphere")
        || lower.contains("cloud")
        || lower.contains("sky")
        || lower.contains("particle")
        || lower.contains("wind")
    {
        VramCategory::Atmosphere
    } else if lower.contains("texture")
        || lower.contains("assets")
        || lower.contains("render_graph_bridge")
        || lower.contains("voxel_hiz")
    {
        VramCategory::Textures
    } else if allocation_flags.contains(vk_mem::AllocationCreateFlags::HOST_ACCESS_SEQUENTIAL_WRITE)
        && usage.contains(vk::BufferUsageFlags::TRANSFER_SRC)
        && !usage.contains(vk::BufferUsageFlags::STORAGE_BUFFER)
    {
        VramCategory::Staging
    } else if lower.contains("voxel_gpu")
        || lower.contains("chunk")
        || lower.contains("vegetation")
        || lower.contains("biome_map")
        || lower.contains("underground")
    {
        VramCategory::ChunksFull
    } else {
        VramCategory::Other
    }
}

fn file_stem_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn allocation_tracking_key(allocation: &vk_mem::Allocation) -> usize {
    let raw_ptr: *const vk_mem::Allocation = allocation;
    unsafe { *(raw_ptr as *const usize) }
}
