package engine

import "core:log"

CHUNK_SIZE :: 32
CHUNK_VOXEL_COUNT :: CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE

BRICKS_PER_CHUNK :: 1024
VOXELS_PER_BRICK :: 32

COARSE_WORDS_PER_CHUNK :: 2
SUBDIVISION_WORDS_PER_CHUNK :: 64
HEAVY_BRICK_WORDS_PER_CHUNK :: 32

SUBDIVISION_WORD_BASE :: BRICKS_PER_CHUNK + COARSE_WORDS_PER_CHUNK
SOLID_WORD_BASE :: SUBDIVISION_WORD_BASE + SUBDIVISION_WORDS_PER_CHUNK
OPAQUE_WORD_BASE :: SOLID_WORD_BASE + BRICKS_PER_CHUNK
HEAVY_BRICK_WORD_BASE :: OPAQUE_WORD_BASE + BRICKS_PER_CHUNK
OCCUPANCY_WORDS_PER_CHUNK :: 3 * BRICKS_PER_CHUNK + COARSE_WORDS_PER_CHUNK + SUBDIVISION_WORDS_PER_CHUNK + HEAVY_BRICK_WORDS_PER_CHUNK

MATERIAL_PLANE_COUNT_MAXIMUM :: 8
MATERIAL_WORDS_PER_CHUNK :: MATERIAL_PLANE_COUNT_MAXIMUM * BRICKS_PER_CHUNK
PALETTE_SIZE_MAXIMUM :: 256
SPECIAL_RECORDS_PER_CHUNK :: 256

CHUNK_FLAG_EMPTY :: 1
CHUNK_FLAG_PALETTE_OVERFLOW :: 2

MESH_VERTEX_MAXIMUM :: 256
MESH_TRIANGLE_MAXIMUM :: 192

MAX_TEMPLATE_VERTICES :: 32
MAX_TEMPLATE_TRIANGLES :: 24
TEMPLATE_FLAG_HAS_FLUSH_FACES :: 1
TEMPLATE_FLAG_HEAVY           :: 2
TEMPLATE_FLAG_FULL_CUBE       :: 4
TEMPLATE_FLAG_VMESH           :: 8
TEMPLATE_FLAG_SPARSE_PRESENT  :: 16
CULL_FACE_NEVER :: 7
CULL_MASK_NEVER_BIT           :: 0x40

HEAVY_MESHLET_MAX_VERTICES  :: 64
HEAVY_MESHLET_MAX_TRIANGLES :: 126
HEAVY_QUEUE_CAPACITY        :: 131072

VMESH_MAGIC   :: "VMSH"
VMESH_VERSION :: 3

SPARSE_GRID_SIZE     :: 32
SPARSE_BITMASK_WORDS :: 1024
SPARSE_PALETTE_MAX   :: 256
SPARSE_CELL_COUNT    :: 32768

BLOCK_DEFINITION_FLAG_TRANSPARENT :: 1
BLOCK_DEFINITION_FLAG_NON_SOLID :: 2
BLOCK_DEFINITION_FLAG_CAST_SHADOWS :: 4

LIGHT_EMITTER_CAPACITY            :: 256
CHUNK_EMITTER_MASK_WORDS_PER_SLOT :: 33
LIGHT_TYPE_POINT                  :: 0
LIGHT_TYPE_SPOT                   :: 1
LIGHT_TYPE_DIRECTIONAL            :: 2
LIGHT_TYPE_AURA                   :: 3
LIGHT_FLAG_CAST_SHADOWS           :: u32(1) << 4
LIGHT_FLAG_LOCAL_ROTATION         :: u32(1) << 5
LIGHT_FLAG_FLICKER                :: u32(1) << 6
LIGHT_FLAG_AURA_BOX               :: u32(1) << 7
ENTITY_LIGHT_GRID_DIM_X           :: 64
ENTITY_LIGHT_GRID_DIM_Y           :: 32
ENTITY_LIGHT_GRID_DIM_Z           :: 64
ENTITY_LIGHT_GRID_CELL_SIZE       :: 8
ENTITY_LIGHT_GRID_CELL_COUNT      :: ENTITY_LIGHT_GRID_DIM_X * ENTITY_LIGHT_GRID_DIM_Y * ENTITY_LIGHT_GRID_DIM_Z
MAX_ENTITY_LIGHT_GRID_INDICES     :: 1048576
MAX_LIGHTS_PER_GRID_CELL          :: 256
LIGHT_ID_TABLE_CAPACITY           :: 65536
MAX_DYNAMIC_ENTITY_LIGHTS         :: 1024
LIGHT_STATE_WORDS_PER_FRAME       :: 16
ENTITY_LIGHT_GLOBAL_FLAG_ENABLED            :: u32(1) << 0
ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR      :: u32(1) << 1
ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT :: u32(1) << 2
ENTITY_LIGHT_GLOBAL_FLAG_DI_HISTORY_VALID   :: u32(1) << 3
ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG       :: u32(1) << 4

NEIGHBOR_SLOT_INVALID :: max(u32)
GRID_SLOT_INVALID :: 0xFFFF
WORK_QUEUE_STATE_WORDS :: 8
WORK_QUEUE_APPEND_COUNT_WORD :: 0
WORK_QUEUE_OVERFLOW_WORD :: 1
WORK_QUEUE_INDIRECT_X_WORD :: 2

NEIGHBOR_OFFSETS :: [6]ChunkCoordinate{{1, 0, 0}, {-1, 0, 0}, {0, 1, 0}, {0, -1, 0}, {0, 0, 1}, {0, 0, -1}}
SLOT_INDEX_INVALID :: max(u32)

ALBEDO_PALETTE_LAYERS :: 256
ALBEDO_PALETTE_LAYER_SIZE :: 16
NO_TEMPLATE_UV_OFFSET :: 0xFFFFFFFF

EDIT_FLUSH_INTERVAL_MS :: 100.0
MAX_EDITS_PER_FLUSH :: 4096
MAX_EDIT_JOBS_PER_FLUSH :: 256
MAX_EDITS_PER_CHUNK_PER_FLUSH :: 1024

EDIT_RESULT_APPLIED :: 0
EDIT_RESULT_NOOP :: 1
EDIT_RESULT_REJECTED_PALETTE_FULL :: 2
EDIT_RESULT_REJECTED_OVERFLOW :: 3

LIGHT_GRID_DIM_X :: 64
LIGHT_GRID_DIM_Y :: 16
LIGHT_GRID_DIM_Z :: 64
LIGHT_GRID_CELL_COUNT :: LIGHT_GRID_DIM_X * LIGHT_GRID_DIM_Y * LIGHT_GRID_DIM_Z
MAX_LIGHT_JOBS_PER_FLUSH :: 1024
LIGHT_PROPAGATION_PASSES :: 15

// VS-27 (ADR-LOD1): LOD coarse 8³ — índice x-contíguo x|z<<3|y<<6.
COARSE_GRID_SIZE                :: 8
COARSE_CELL_COUNT               :: 512
COARSE_OCCUPANCY_WORDS_PER_SLOT :: 16
COARSE_VOXEL_SCALE              :: 4
COARSE_REGION_SIZE              :: 2
COARSE_REGIONS_PER_CHUNK        :: 64
COARSE_WORK_QUEUE_STATE_WORDS   :: 8
COARSE_CHUNKS_PER_BATCH         :: 64
COARSE_BATCHES_IN_FLIGHT        :: 4
COARSE_SURFACE_BAND_Y           :: 4

CoarseChunkHeader :: struct {
	flags:          u32,
	occupied_count: u32,
	revision:       u32,
	reserved:       u32,
}

VisibleCoarseChunk :: struct {
	chunk_world_origin: [3]i32,
	storage_slot_index: u32,
	neighbor_slots:     [6]u32,
	transition_flags:   u32,
	transition_param:   u32,
}

CoarseGenerationJob :: struct {
	chunk_world_origin: [3]i32,
	storage_slot_index: u32,
	revision:           u32,
	generation:         u32,
	source_full_slot:   u32,
	reserved:           u32,
}

ChunkCoordinate :: [3]i32

ChunkGenerationJob :: struct {
	chunk_world_origin: [3]i32,
	storage_slot_index: u32,
	mirror_ring_slot:   i32,
	padding:            [3]u32,
}

ChunkHeader :: struct {
	palette_size:        u32,
	plane_count:         u32,
	special_voxel_count: u32,
	flags:               u32,
	palette:             [PALETTE_SIZE_MAXIMUM]u32,
	refcount:            [PALETTE_SIZE_MAXIMUM]u32,
}

SpecialVoxelRecord :: struct {
	voxel_index:           u32,
	shape_and_orientation: u32,
	block_identifier:      u32,
}

BlockDefinition :: struct {
	mesh_template_index: u32,
	pbr_texture_index:   u32,
	flags:               u32,
	albedo_faces:        [6]u32,
	rotation:            u32,
	emitter_def_index:   u32,
	padding_3:           u32,
	emission_color:      [3]f32,
	base_roughness:      f32,
	base_metallic:       f32,
	padding_4:           u32,
	padding_5:           u32,
	padding_6:           u32,
}

LightEmitterDefinition :: struct {
	color:          [3]f32,
	intensity:      f32,
	local_offset:   [3]f32,
	range:          f32,
	direction:      [3]f32,
	type_and_flags: u32, // bits 0..3 = light_type | bits 4..15 = flags
	shape_params:   [4]f32,
	anim_params:    [4]f32,
}

LightInstance :: struct {
	position:        [3]f32,
	range:           f32,
	color_intensity: [3]f32,
	packed_meta:     u32, // bits 0..3 = light_type | bits 4..11 = flags | bits 12..31 = stable_id
	param_vec:       [3]f32,
	param_scalar:    f32,
	emitter_voxel:   [3]i32,
	packed_extra:    u32,
}

MeshTemplate :: struct {
	vertex_offset:   u32,
	vertex_count:    u32,
	triangle_offset: u32,
	triangle_count:  u32,
	worst_case_tris: u32,
	flags:           u32,
	uv_offset:       u32,
	heavy_index:     u32,
}

VisibleChunk :: struct {
	chunk_world_origin: [3]i32,
	storage_slot_index: u32,
	neighbor_slots:     [6]u32,
	padding:            [2]u32,
}

EditChunkJob :: struct {
	storage_slot_index: u32,
	first_edit:         u32,
	edit_count:         u32,
	padding:            u32,
}

VmeshHeader :: struct #packed {
	magic:          [4]u8,
	version:        u32,
	lod_count:      u32,
	meshlet_count:  u32,
	vertex_count:   u32,
	triangle_count: u32,
	flags:          u32,
	reserved:       u32,
}

SparseVoxelHeader :: struct #packed {
	grid_dimension: u32,
	source_size_x:  u32,
	source_size_y:  u32,
	source_size_z:  u32,
	palette_count:  u32,
	occupied_count: u32,
	reserved_0:     u32,
	reserved_1:     u32,
}

SparseTemplateDescriptor :: struct {
	bitmask_word_offset: u32,
	palette_offset:      u32,
	color_offset:        u32,
	palette_count:       u32,
	source_size_x:       u32,
	source_size_y:       u32,
	source_size_z:       u32,
	reserved:            u32,
}

HeavyTemplate :: struct {
	meshlet_base:  u32,
	meshlet_count: u32,
	lod_info:      u32,
	lod_error:     f32,
}

TemplateMeshlet :: struct {
	vertex_offset:   u32,
	vertex_count:    u32,
	triangle_offset: u32,
	triangle_count:  u32,
	uv_offset:       u32,
	cull_mask:       u32,
	center:          [3]f32,
	radius:          f32,
	cone_axis_s8:    u32,
	cone_cutoff:     f32,
}

HeavyWorkItem :: struct {
	chunk_voxel: u32,
	meshlet:     u32,
	block_id:    u32,
}

LightJob :: struct {
	chunk_world_origin: [3]i32,
	// bits 0..15 = storage_slot_index | bits 16..31 = light_slot_index (0xFFFF = inválido)
	packed_slots:       u32,
}

LightGlobals :: struct {
	sun_direction:           [4]f32,
	sun_color:               [4]f32,
	sky_zenith:              [4]f32,
	sky_horizon:             [4]f32,
	grid_min_chunk:          [4]i32,
	grid_dim_chunks:         [4]i32,
	params:                  [4]f32,
	counts:                  [4]u32,
	entity_grid_origin_cell: [4]i32,
	entity_grid_dims:        [4]u32,
	viewport_and_frame:      [4]u32,
}

RtGlobals :: struct {
	previous_view_projection_matrix: matrix[4, 4]f32,
	// xy: dimensões da viewport; z: frame_index; w: flags (bit 0 GI, bits 1..2 debug, bit 4 histórico válido)
	viewport_and_flags:              [4]f32,
	// x: alpha de acumulação; y: t_max secundário; z: histórico inválido; w: distância máxima de path tracing (u; 0 = desativado)
	gi_parameters:                   [4]f32,
	previous_camera_position:        [4]f32,
	albedo_mip_level:                u32,
	padding_0:                       u32,
	padding_1:                       u32,
	padding_2:                       u32,
	light_state_address:             u64,
	light_instances_address:         u64,
	dynamic_entity_lights_address:   u64,
	light_id_table_address:          u64,
	light_grid_headers_address:      u64,
	light_grid_indices_address:      u64,
	di_reservoirs_a_address:         u64,
	di_reservoirs_b_address:         u64,
}

MirrorPageState :: enum u8 {
	PENDING_READBACK,
	MATERIALIZED,
}

VoxelSample :: struct {
	block_id: u16,
	solid:    bool,
}

MirrorChunkPage :: struct {
	coord:        ChunkCoordinate,
	edit_seq:     u32,
	state:        MirrorPageState,
	ring_slot:    i32,
	pending:      [dynamic]VoxelEditRequest,
	applied_log:  [dynamic]VoxelEditRequest,
	rejected_log: [dynamic]VoxelEditRequest,
	solid:        [CHUNK_VOXEL_COUNT / 32]u32,
	ids:          [CHUNK_VOXEL_COUNT]u16,
	heights:      [CHUNK_SIZE * CHUNK_SIZE]u16,
}

MirrorRingEntry :: struct {
	used:       bool,
	coord:      ChunkCoordinate,
	generation: u32,
}

VoxelPushConstants :: struct {
	view_projection_matrix: matrix[4, 4]f32,
	camera_position:        [3]f32,
	visible_chunk_offset:   u32,
	batch_job_offset:       u32,
	edit_job_offset:        u32,
	visible_chunk_capacity: u32,
}

#assert(size_of(MirrorChunkPage) == 71824)
#assert(size_of(ChunkGenerationJob) == 32)
#assert(size_of(ChunkHeader) == 2064)
#assert(size_of(BlockDefinition) == 80)
#assert(offset_of(BlockDefinition, albedo_faces) == 12)
#assert(offset_of(BlockDefinition, emitter_def_index) == 40)
#assert(offset_of(BlockDefinition, emission_color) == 48)
#assert(size_of(LightEmitterDefinition) == 80)
#assert(size_of(LightInstance) == 64)
#assert(size_of(MeshTemplate) == 32)
#assert(size_of(VisibleChunk) == 48)
#assert(size_of(EditChunkJob) == 16)
#assert(size_of(VoxelPushConstants) == 92)
#assert(OPAQUE_WORD_BASE == 2114)
#assert(OCCUPANCY_WORDS_PER_CHUNK == 3170)
#assert(size_of(VmeshHeader) == 32)
#assert(size_of(SparseVoxelHeader) == 32)
#assert(size_of(SparseTemplateDescriptor) == 32)
#assert(size_of(CoarseChunkHeader) == 16)
#assert(size_of(VisibleCoarseChunk) == 48)
#assert(size_of(CoarseGenerationJob) == 32)
#assert(size_of(HeavyTemplate) == 16)
#assert(size_of(TemplateMeshlet) == 48)
#assert(size_of(HeavyWorkItem) == 12)
#assert(size_of(LightJob) == 16)
#assert(size_of(LightGlobals) == 176)
#assert(size_of(RtGlobals) == 192)
#assert(offset_of(RtGlobals, albedo_mip_level) == 112)
#assert(offset_of(RtGlobals, light_state_address) == 128)

// Packed em u32: bits [0..15) voxel_index (layout denso x|z<<5|y<<10) | bits [16..32) block_id
pack_voxel_edit :: proc "contextless" (voxel_index: u32, block_id: u32) -> u32 {
	return (voxel_index & 0x7FFF) | (block_id << 16)
}

// Packed em u32: bits [0..8) v0 | bits [8..16) v1 | bits [16..24) v2 | bits [24..27) cull_face
pack_template_triangle :: proc "contextless" (v0: u32, v1: u32, v2: u32, cull_face: u32) -> u32 {
	return (v0 & 0xFF) | ((v1 & 0xFF) << 8) | ((v2 & 0xFF) << 16) | ((cull_face & 7) << 24)
}

compute_worst_case_tris :: proc(packed_triangles: []u32) -> u32 {
	never_culled_count: u32
	face_count: [6]u32
	for triangle in packed_triangles {
		face := (triangle >> 24) & 7
		if face == CULL_FACE_NEVER {
			never_culled_count += 1
		} else {
			face_count[face] += 1
		}
	}
	return never_culled_count +
		max(face_count[0], face_count[1]) +
		max(face_count[2], face_count[3]) +
		max(face_count[4], face_count[5])
}

validate_template :: proc(vertices: [][3]f32, packed_triangles: []u32) -> bool {
	if len(vertices) > MAX_TEMPLATE_VERTICES do return false
	if compute_worst_case_tris(packed_triangles) > MAX_TEMPLATE_TRIANGLES do return false
	for vertex in vertices {
		if vertex.x < 0 || vertex.x > 1 || vertex.y < 0 || vertex.y > 1 || vertex.z < 0 || vertex.z > 1 do return false
	}
	return true
}

validate_template_uvs :: proc(template_index: int, uvs: [][2]f32) -> bool {
	for uv_coordinate, vertex_index in uvs {
		if uv_coordinate.x < 0 || uv_coordinate.x > 1 || uv_coordinate.y < 0 || uv_coordinate.y > 1 {
			log.errorf(
				"template {}: UV do vértice {} fora de [0,1]²: ({}, {})",
				template_index, vertex_index, uv_coordinate.x, uv_coordinate.y,
			)
			return false
		}
	}
	return true
}
