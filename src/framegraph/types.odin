package framegraph

import vma "shared:vma"
import vk "vendor:vulkan"

INVALID_RESOURCE :: Resource_Handle(max(u32))
INVALID_PASS :: Pass_Handle(max(u32))
INVALID_BLOCK :: -1
MAX_COLOR_ATTACHMENTS :: 4

Resource_Handle :: distinct u32
Pass_Handle :: distinct u32

Resource_Kind :: enum u8 {
	Buffer,
	Image,
}

Queue_Type :: enum u8 {
	Graphics,
	Async_Compute,
}

Compile_Error :: enum u8 {
	None,
	Cycle_Detected,
	Invalid_Handle,
}

Resource_Usage :: enum u8 {
	Compute_Read,
	Compute_Write,
	Compute_Read_Write,
	Indirect_Read,
	Mesh_Shader_Read,
	Fragment_Read,
	Sampled_Read,
	Depth_Sampled_Read,
	Color_Attachment_Write,
	Color_Attachment_Read_Write,
	Depth_Attachment_Write,
	Depth_Attachment_Read_Only,
	Transfer_Src,
	Transfer_Dst,
	Present,
}

Buffer_Desc :: struct {
	size:  vk.DeviceSize,
	usage: vk.BufferUsageFlags,
}

Image_Desc :: struct {
	extent:       vk.Extent3D,
	format:       vk.Format,
	usage:        vk.ImageUsageFlags,
	aspect:       vk.ImageAspectFlags,
	mip_levels:   u32,
	array_layers: u32,
}

Sync_State :: struct {
	stage:    vk.PipelineStageFlags2,
	access:   vk.AccessFlags2,
	layout:   vk.ImageLayout,
	is_write: bool,
}

Color_Attachment_Desc :: struct {
	handle:        Resource_Handle,
	load_op:       vk.AttachmentLoadOp,
	store_op:      vk.AttachmentStoreOp,
	clear_value:   vk.ClearValue,
	infer_load_op: bool,
}

Depth_Attachment_Desc :: struct {
	handle:      Resource_Handle,
	load_op:     vk.AttachmentLoadOp,
	store_op:    vk.AttachmentStoreOp,
	clear_value: vk.ClearValue,
	read_only:   bool,
}

Physical_Resource :: struct {
	physical_id:         u32,
	name:                string,
	kind:                Resource_Kind,
	is_external:         bool,
	buffer_desc:         Buffer_Desc,
	image_desc:          Image_Desc,
	initial_layout:      vk.ImageLayout,
	initial_stage:       vk.PipelineStageFlags2,
	vk_buffer:           vk.Buffer,
	vk_image:            vk.Image,
	vk_image_view:       vk.ImageView,
	first_pass:          int,
	last_pass:           int,
	backing_block_index: int,
	estimated_size:      vk.DeviceSize,
	memory_type_bits:    u32,
}

Virtual_Resource :: struct {
	name:        string,
	kind:        Resource_Kind,
	physical_id: u32,
	version:     u32,
	is_external: bool,
	producer:    Pass_Handle,
	ref_count:   u32,
}

Resource_Access :: struct {
	handle: Resource_Handle,
	usage:  Resource_Usage,
}

Pass_Callback :: #type proc(command_buffer: vk.CommandBuffer, frame_graph: ^Frame_Graph, user_data: rawptr)
Pass_Hook_Callback :: #type proc(command_buffer: vk.CommandBuffer, pass: ^Render_Pass_Node, user_data: rawptr) -> u64
Pass_Hook_End_Callback :: #type proc(command_buffer: vk.CommandBuffer, pass: ^Render_Pass_Node, token: u64, user_data: rawptr)

Executor_Hooks :: struct {
	on_pass_begin: Pass_Hook_Callback,
	on_pass_end:   Pass_Hook_End_Callback,
	user_data:     rawptr,
}

Cross_Queue_Dependency :: struct {
	source_queue:      Queue_Type,
	destination_queue: Queue_Type,
	source_pass:       Pass_Handle,
	destination_pass:  Pass_Handle,
	physical_id:       u32,
}

Render_Pass_Node :: struct {
	name:                      string,
	queue:                     Queue_Type,
	telemetry_tag:             u32,
	is_graphics:               bool,
	render_extent:             vk.Extent2D,
	color_attachments:         [MAX_COLOR_ATTACHMENTS]Color_Attachment_Desc,
	color_attachment_count:    u32,
	has_depth_attachment:      bool,
	depth_attachment:          Depth_Attachment_Desc,
	reads:                     [dynamic]Resource_Access,
	writes:                    [dynamic]Resource_Access,
	execute:                   Pass_Callback,
	user_data:                 rawptr,
	culled:                    bool,
	has_side_effects:          bool,
	buffer_barriers:           [dynamic]vk.BufferMemoryBarrier2,
	image_barriers:            [dynamic]vk.ImageMemoryBarrier2,
	aliased_image_transitions: u32,
}

Memory_Alloc_Callback :: #type proc(allocation_pointer: rawptr, memory_size: u64)
Memory_Free_Callback :: #type proc(allocation_pointer: rawptr)
Before_Invalidate_Callback :: #type proc()

Aliased_Memory_Block :: struct {
	allocation:            vma.Allocation,
	kind:                  Resource_Kind,
	is_depth:              bool,
	offset:                vk.DeviceSize,
	alignment:             vk.DeviceSize,
	size:                  vk.DeviceSize,
	memory_type_bits:      u32,
	occupied_ranges:       [dynamic][2]int,
	last_frame_stage:      vk.PipelineStageFlags2,
	last_frame_access:     vk.AccessFlags2,
	last_frame_owner_name: string,
	last_frame_layout:     vk.ImageLayout,
}

Cached_Transient_Resource :: struct {
	key_hash:      u64,
	kind:          Resource_Kind,
	block_index:   int,
	vk_buffer:     vk.Buffer,
	vk_image:      vk.Image,
	vk_image_view: vk.ImageView,
	size:          vk.DeviceSize,
}

Transient_Pool_Config :: struct {
	device:                       vk.Device,
	allocator:                    vma.Allocator,
	graphics_family:              u32,
	compute_family:               u32,
	has_async_compute:            bool,
	enable_buffer_device_address: bool,
	on_vram_alloc:                Memory_Alloc_Callback,
	on_vram_free:                 Memory_Free_Callback,
	on_before_invalidate:         Before_Invalidate_Callback,
}

Transient_Resource_Pool :: struct {
	config:           Transient_Pool_Config,
	memory_blocks:    [dynamic]Aliased_Memory_Block,
	cached_resources: map[u64]Cached_Transient_Resource,
	cached_extent:    vk.Extent2D,
	unaliased_bytes:  u64,
	aliased_bytes:    u64,
	generation:       u64,
	initialized:      bool,
}

Frame_Graph :: struct {
	has_async_compute:             bool,
	physical_resources:            [dynamic]Physical_Resource,
	virtual_resources:             [dynamic]Virtual_Resource,
	passes:                        [dynamic]Render_Pass_Node,
	execution_order:               [dynamic]Pass_Handle,
	graphics_order:                [dynamic]Pass_Handle,
	async_compute_order:           [dynamic]Pass_Handle,
	cross_queue_dependencies:      [dynamic]Cross_Queue_Dependency,
	inter_frame_async_wait_required: bool,
	backbuffer_target:             Resource_Handle,
	total_barriers:                u32,
	culled_pass_count:             u32,
	transient_pool:                ^Transient_Resource_Pool,
}
