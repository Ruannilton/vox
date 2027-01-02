use std::borrow::Cow;
use std::collections::HashMap;

use ash::vk;

pub const INVALID_RESOURCE: ResourceHandle = ResourceHandle(u32::MAX);
pub const INVALID_PASS: PassHandle = PassHandle(u32::MAX);
pub const INVALID_BLOCK: isize = -1;
pub const MAX_COLOR_ATTACHMENTS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ResourceHandle(pub u32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PassHandle(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceKind {
    Buffer,
    Image,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QueueType {
    #[default]
    Graphics,
    AsyncCompute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompileError {
    None,
    CycleDetected,
    InvalidHandle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GeometryPipelineKind {
    #[default]
    MeshShader,
    ComputeExpansion,
    ComputeTerrain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceUsage {
    ComputeRead,
    ComputeWrite,
    ComputeReadWrite,
    IndirectRead,
    GeometryRead,
    FragmentRead,
    SampledRead,
    DepthSampledRead,
    ColorAttachmentWrite,
    ColorAttachmentReadWrite,
    DepthAttachmentWrite,
    DepthAttachmentReadOnly,
    TransferSrc,
    TransferDst,
    Present,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BufferDesc {
    pub size: vk::DeviceSize,
    pub usage: vk::BufferUsageFlags,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ImageDesc {
    pub extent: vk::Extent3D,
    pub format: vk::Format,
    pub usage: vk::ImageUsageFlags,
    pub aspect: vk::ImageAspectFlags,
    pub mip_levels: u32,
    pub array_layers: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SyncState {
    pub stage: vk::PipelineStageFlags2,
    pub access: vk::AccessFlags2,
    pub layout: vk::ImageLayout,
    pub is_write: bool,
}

#[derive(Clone, Copy)]
pub struct ColorAttachmentDesc {
    pub handle: ResourceHandle,
    pub load_op: vk::AttachmentLoadOp,
    pub store_op: vk::AttachmentStoreOp,
    pub clear_value: vk::ClearValue,
    pub infer_load_op: bool,
}

impl Default for ColorAttachmentDesc {
    fn default() -> Self {
        Self {
            handle: INVALID_RESOURCE,
            load_op: vk::AttachmentLoadOp::CLEAR,
            store_op: vk::AttachmentStoreOp::STORE,
            clear_value: vk::ClearValue::default(),
            infer_load_op: false,
        }
    }
}

#[derive(Clone, Copy)]
pub struct DepthAttachmentDesc {
    pub handle: ResourceHandle,
    pub load_op: vk::AttachmentLoadOp,
    pub store_op: vk::AttachmentStoreOp,
    pub clear_value: vk::ClearValue,
    pub read_only: bool,
}

impl Default for DepthAttachmentDesc {
    fn default() -> Self {
        Self {
            handle: INVALID_RESOURCE,
            load_op: vk::AttachmentLoadOp::CLEAR,
            store_op: vk::AttachmentStoreOp::STORE,
            clear_value: vk::ClearValue::default(),
            read_only: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PhysicalResource {
    pub physical_id: u32,
    pub name: Cow<'static, str>,
    pub kind: ResourceKind,
    pub is_external: bool,
    pub buffer_desc: BufferDesc,
    pub image_desc: ImageDesc,
    pub initial_layout: vk::ImageLayout,
    pub initial_stage: vk::PipelineStageFlags2,
    pub vk_buffer: vk::Buffer,
    pub vk_image: vk::Image,
    pub vk_image_view: vk::ImageView,
    pub first_pass: isize,
    pub last_pass: isize,
    pub backing_block_index: isize,
    pub estimated_size: vk::DeviceSize,
    pub memory_type_bits: u32,
}

#[derive(Clone, Debug)]
pub struct VirtualResource {
    pub name: Cow<'static, str>,
    pub kind: ResourceKind,
    pub physical_id: u32,
    pub version: u32,
    pub is_external: bool,
    pub producer: PassHandle,
    pub ref_count: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct ResourceAccess {
    pub handle: ResourceHandle,
    pub usage: ResourceUsage,
}

impl GeometryPipelineKind {
    pub const ALL: [Self; 3] = [
        Self::MeshShader,
        Self::ComputeExpansion,
        Self::ComputeTerrain,
    ];

    pub fn geometry_shader_stage(self) -> vk::ShaderStageFlags {
        match self {
            Self::MeshShader => vk::ShaderStageFlags::MESH_EXT,
            Self::ComputeExpansion => vk::ShaderStageFlags::VERTEX,
            Self::ComputeTerrain => vk::ShaderStageFlags::MESH_EXT | vk::ShaderStageFlags::VERTEX,
        }
    }

    pub fn draw_shader_stages(self) -> vk::ShaderStageFlags {
        self.geometry_shader_stage() | vk::ShaderStageFlags::FRAGMENT
    }

    pub fn geometry_pipeline_stage(self) -> vk::PipelineStageFlags2 {
        match self {
            Self::MeshShader => vk::PipelineStageFlags2::MESH_SHADER_EXT,
            Self::ComputeExpansion => vk::PipelineStageFlags2::VERTEX_SHADER,
            Self::ComputeTerrain => {
                vk::PipelineStageFlags2::MESH_SHADER_EXT | vk::PipelineStageFlags2::VERTEX_SHADER
            }
        }
    }

    pub fn requires_mesh_shader(self) -> bool {
        self != Self::ComputeExpansion
    }

    pub fn world_read_stages(self) -> vk::PipelineStageFlags2 {
        vk::PipelineStageFlags2::COMPUTE_SHADER
            | self.geometry_pipeline_stage()
            | vk::PipelineStageFlags2::FRAGMENT_SHADER
    }
}

pub type PassCallback = Box<dyn FnOnce(&ash::Device, vk::CommandBuffer, &FrameGraph)>;

pub struct ExecutorHooks<'a> {
    pub on_pass_begin: Option<&'a mut dyn FnMut(vk::CommandBuffer, &RenderPassNode) -> u64>,
    pub on_pass_end: Option<&'a mut dyn FnMut(vk::CommandBuffer, &RenderPassNode, u64)>,
}

impl Default for ExecutorHooks<'_> {
    fn default() -> Self {
        Self {
            on_pass_begin: None,
            on_pass_end: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrossQueueDependency {
    pub source_queue: QueueType,
    pub destination_queue: QueueType,
    pub source_pass: PassHandle,
    pub destination_pass: PassHandle,
    pub physical_id: u32,
}

pub struct RenderPassNode {
    pub name: Cow<'static, str>,
    pub queue: QueueType,
    pub telemetry_tag: u32,
    pub is_graphics: bool,
    pub render_extent: vk::Extent2D,
    pub color_attachments: [ColorAttachmentDesc; MAX_COLOR_ATTACHMENTS],
    pub color_attachment_count: u32,
    pub has_depth_attachment: bool,
    pub depth_attachment: DepthAttachmentDesc,
    pub reads: Vec<ResourceAccess>,
    pub writes: Vec<ResourceAccess>,
    pub execute: Option<PassCallback>,
    pub culled: bool,
    pub has_side_effects: bool,
    pub buffer_barriers: Vec<vk::BufferMemoryBarrier2<'static>>,
    pub image_barriers: Vec<vk::ImageMemoryBarrier2<'static>>,
    pub aliased_image_transitions: u32,
}

pub type MemoryAllocCallback = fn(usize, u64);
pub type MemoryFreeCallback = fn(usize);

pub struct AliasedMemoryBlock {
    pub allocation: Option<vk_mem::Allocation>,
    pub kind: ResourceKind,
    pub is_depth: bool,
    pub offset: vk::DeviceSize,
    pub alignment: vk::DeviceSize,
    pub size: vk::DeviceSize,
    pub memory_type_bits: u32,
    pub occupied_ranges: Vec<[isize; 2]>,
    pub last_frame_stage: vk::PipelineStageFlags2,
    pub last_frame_access: vk::AccessFlags2,
    pub last_frame_owner_name: Cow<'static, str>,
    pub last_frame_layout: vk::ImageLayout,
}

impl AliasedMemoryBlock {
    pub fn new_cpu_block(
        kind: ResourceKind,
        is_depth: bool,
        size: vk::DeviceSize,
        alignment: vk::DeviceSize,
        memory_type_bits: u32,
    ) -> Self {
        Self {
            allocation: None,
            kind,
            is_depth,
            offset: 0,
            alignment,
            size,
            memory_type_bits,
            occupied_ranges: Vec::new(),
            last_frame_stage: vk::PipelineStageFlags2::empty(),
            last_frame_access: vk::AccessFlags2::empty(),
            last_frame_owner_name: Cow::Borrowed(""),
            last_frame_layout: vk::ImageLayout::UNDEFINED,
        }
    }
}

pub struct CachedTransientResource {
    pub key_hash: u64,
    pub kind: ResourceKind,
    pub block_index: usize,
    pub vk_buffer: vk::Buffer,
    pub vk_image: vk::Image,
    pub vk_image_view: vk::ImageView,
    pub size: vk::DeviceSize,
}

#[derive(Clone, Copy)]
pub struct TransientPoolConfig {
    pub graphics_family: u32,
    pub compute_family: u32,
    pub has_async_compute: bool,
    pub enable_buffer_device_address: bool,
    pub memory_priority: Option<f32>,
    pub on_vram_alloc: Option<MemoryAllocCallback>,
    pub on_vram_free: Option<MemoryFreeCallback>,
}

pub struct TransientResourcePool {
    pub config: TransientPoolConfig,
    pub memory_blocks: Vec<AliasedMemoryBlock>,
    pub cached_resources: HashMap<u64, CachedTransientResource>,
    pub cached_extent: vk::Extent2D,
    pub unaliased_bytes: u64,
    pub aliased_bytes: u64,
    pub generation: u64,
    pub initialized: bool,
    pub scratch_active_entries: Vec<(usize, vk::DeviceSize)>,
    pub scratch_uncached_entries: Vec<(usize, u64, [isize; 2])>,
}

#[derive(Clone, Debug)]
pub struct TransientResourceEntry {
    pub name: String,
    pub kind: ResourceKind,
    pub size_bytes: u64,
    pub first_pass: usize,
    pub last_pass: usize,
    pub first_pass_name: String,
    pub last_pass_name: String,
    pub backing_block_index: isize,
}

#[derive(Clone, Debug, Default)]
pub struct TransientMemoryReport {
    pub total_logical_bytes: u64,
    pub total_allocated_bytes: u64,
    pub aliased_saved_bytes: u64,
    pub block_count: usize,
    pub peak_pass_index: Option<usize>,
    pub peak_pass_name: String,
    pub peak_live_bytes: u64,
    pub resources: Vec<TransientResourceEntry>,
}

pub struct FrameGraph {
    pub geometry_pipeline: GeometryPipelineKind,
    pub has_async_compute: bool,
    pub physical_resources: Vec<PhysicalResource>,
    pub virtual_resources: Vec<VirtualResource>,
    pub passes: Vec<RenderPassNode>,
    pub execution_order: Vec<PassHandle>,
    pub graphics_order: Vec<PassHandle>,
    pub async_compute_order: Vec<PassHandle>,
    pub cross_queue_dependencies: Vec<CrossQueueDependency>,
    pub inter_frame_async_wait_required: bool,
    pub backbuffer_target: ResourceHandle,
    pub total_barriers: u32,
    pub culled_pass_count: u32,
}
