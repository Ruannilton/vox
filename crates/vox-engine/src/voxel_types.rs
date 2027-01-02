use bytemuck::{Pod, Zeroable};

pub use vox_vpack::{
    BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, BiomeStructureEntry, BlockDefinition,
    CoarseStampJob, HeavyTemplate, LightEmitterDefinition, MeshTemplate, PhysicsDefinition,
    SparseTemplateDescriptor, StampChunkJob, StructureDefinition, StructurePaletteEntry,
    StructureParam, TemplateMeshlet, TextureMipChain, TextureMipLevelInfo, VmeshHeader, VpackData,
    VpackEcsWasmModule, VpackModInfo, VpackWasmModule, VpackWorldgenConfig, VpackWorldgenModule, WorldgenProbeGlobals,
};

pub const CHUNK_SIZE: i32 = 32;
pub const CHUNK_VOXEL_COUNT: usize = 32 * 32 * 32;

pub const BRICKS_PER_CHUNK: usize = 1024;
pub const VOXELS_PER_BRICK: usize = 32;

pub const COARSE_WORDS_PER_CHUNK: usize = 2;
pub const SUBDIVISION_WORDS_PER_CHUNK: usize = 64;
pub const HEAVY_BRICK_WORDS_PER_CHUNK: usize = 32;

pub const SUBDIVISION_WORD_BASE: usize = BRICKS_PER_CHUNK + COARSE_WORDS_PER_CHUNK;
pub const SOLID_WORD_BASE: usize = SUBDIVISION_WORD_BASE + SUBDIVISION_WORDS_PER_CHUNK;
pub const OPAQUE_WORD_BASE: usize = SOLID_WORD_BASE + BRICKS_PER_CHUNK;
pub const HEAVY_BRICK_WORD_BASE: usize = OPAQUE_WORD_BASE + BRICKS_PER_CHUNK;
pub const OCCUPANCY_WORDS_PER_CHUNK: usize = 3 * BRICKS_PER_CHUNK
    + COARSE_WORDS_PER_CHUNK
    + SUBDIVISION_WORDS_PER_CHUNK
    + HEAVY_BRICK_WORDS_PER_CHUNK;

pub const MATERIAL_PLANE_COUNT_MAXIMUM: usize = 8;
pub const MATERIAL_WORDS_PER_CHUNK: usize = MATERIAL_PLANE_COUNT_MAXIMUM * BRICKS_PER_CHUNK;
pub const PALETTE_SIZE_MAXIMUM: usize = 256;

pub const CHUNK_FLAG_EMPTY: u32 = 1;
pub const CHUNK_FLAG_PALETTE_OVERFLOW: u32 = 2;

pub const MESH_VERTEX_MAXIMUM: usize = 256;
pub const MESH_TRIANGLE_MAXIMUM: usize = 192;

pub const MAX_TEMPLATE_VERTICES: usize = 32;
pub const MAX_TEMPLATE_TRIANGLES: usize = 24;
pub const TEMPLATE_FLAG_HAS_FLUSH_FACES: u32 = 1;
pub const TEMPLATE_FLAG_HEAVY: u32 = 2;
pub const TEMPLATE_FLAG_FULL_CUBE: u32 = 4;
pub const TEMPLATE_FLAG_VMESH: u32 = 8;
pub const TEMPLATE_FLAG_SPARSE_PRESENT: u32 = 16;
pub const CULL_FACE_NEVER: u32 = 7;
pub const CULL_MASK_NEVER_BIT: u32 = 0x40;

pub const HEAVY_MESHLET_MAX_VERTICES: usize = 64;
pub const HEAVY_MESHLET_MAX_TRIANGLES: usize = 126;
pub const HEAVY_QUEUE_CAPACITY: usize = 131072;

pub const BLOCK_DEFINITION_FLAG_TRANSPARENT: u32 = 1;
pub const BLOCK_DEFINITION_FLAG_NON_SOLID: u32 = 2;
pub const BLOCK_DEFINITION_FLAG_CAST_SHADOWS: u32 = 4;
pub const BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER: u32 = 1 << 3;
pub const BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL: u32 = 1 << 4;
pub const BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES: u32 = 1 << 5;
pub const BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK: u32 = 1 << 6;
pub const BLOCK_DEFINITION_FLAG_TRANSLUCENT: u32 = 1 << 7;
// bit 8 = HAS_ECS_ENTITY | bit 9 = SUBVOXEL
pub const BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY: u32 = 1 << 8;
pub const BLOCK_DEFINITION_FLAG_SUBVOXEL: u32 = 1 << 9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubvoxelCollisionMode {
    #[default]
    None,
    BoundingBox,
    TightAabb,
    Exact,
}
pub use vox_vpack::{
    BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME, BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER,
    BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT, BlockBehaviorDefinition,
};

pub use vox_gpu_support::{DESCRIPTOR_SET_BINDING_COUNT, PUSH_CONSTANTS_SIZE};

pub const FRAME_PUSH_DESCRIPTOR_BINDING_COUNT: usize = 18;
pub const FRAME_PUSH_BINDING_DEPTH: u32 = 0;
pub const FRAME_PUSH_BINDING_GUIDE_NORMAL_BLOCK: u32 = 1;
pub const FRAME_PUSH_BINDING_ALBEDO_ROUGHNESS: u32 = 2;
pub const FRAME_PUSH_BINDING_RADIANCE: u32 = 3;
pub const FRAME_PUSH_BINDING_HISTORY_A: u32 = 4;
pub const FRAME_PUSH_BINDING_HISTORY_B: u32 = 5;
pub const FRAME_PUSH_BINDING_FILTERED_OUT: u32 = 6;
pub const FRAME_PUSH_BINDING_DIRECT_RADIANCE: u32 = 7;
pub const FRAME_PUSH_BINDING_DIRECT_FILTERED: u32 = 8;
pub const FRAME_PUSH_BINDING_HIZ_PYRAMID: u32 = 9;
pub const FRAME_PUSH_BINDING_RT_GLOBALS: u32 = 10;
pub const FRAME_PUSH_BINDING_HIZ_GLOBALS: u32 = 11;
pub const FRAME_PUSH_BINDING_PREV_DEPTH: u32 = 12;
pub const FRAME_PUSH_BINDING_PREV_GUIDE_NORMAL_BLOCK: u32 = 13;
pub const FRAME_PUSH_BINDING_OIT_ACCUM: u32 = 14;
pub const FRAME_PUSH_BINDING_OIT_REVEAL: u32 = 15;
pub const FRAME_PUSH_BINDING_CLOUD_IMAGE: u32 = 16;
pub const FRAME_PUSH_BINDING_CLOUD_OUTPUT: u32 = 17;

pub const CHUNK_EMITTER_MASK_WORDS_PER_SLOT: usize = 33;
pub const ENTITY_LIGHT_GRID_DIM_X: u32 = 64;
pub const ENTITY_LIGHT_GRID_DIM_Y: u32 = 32;
pub const ENTITY_LIGHT_GRID_DIM_Z: u32 = 64;
pub const ENTITY_LIGHT_GRID_CELL_SIZE: i32 = 8;
pub const ENTITY_LIGHT_GRID_CELL_COUNT: usize = 64 * 32 * 64;
pub const MAX_ENTITY_LIGHT_GRID_INDICES: usize = 1048576;
pub const LIGHT_ID_TABLE_CAPACITY: usize = 65536;
pub const MAX_DYNAMIC_ENTITY_LIGHTS: usize = 1024;
pub const LIGHT_STATE_WORDS_PER_FRAME: usize = 16;

pub const NEIGHBOR_SLOT_INVALID: u32 = u32::MAX;
pub const GRID_SLOT_INVALID: u32 = 0xFFFF;
pub const SLOT_INDEX_INVALID: u32 = u32::MAX;

pub const WORK_QUEUE_STATE_WORDS: usize = 8;
pub const WORK_QUEUE_APPEND_COUNT_WORD: usize = 0;
pub const WORK_QUEUE_OVERFLOW_WORD: usize = 1;
pub const WORK_QUEUE_INDIRECT_X_WORD: usize = 2;

pub(crate) const GEOMETRY_LIST_DISPATCH_WORD: usize = 3;
pub(crate) const GEOMETRY_LIST_DRAW_COUNT_WORD: usize = 6;
pub(crate) const GEOMETRY_LIST_STATE_WORDS: usize = WORK_QUEUE_STATE_WORDS;
pub(crate) const GEOMETRY_LIST_PHASES: usize = 2;
pub(crate) const GEOMETRY_LIST_DRAW_MAXIMUM: usize = 256;
pub(crate) const GEOMETRY_LIST_COMMAND_WORDS: usize = 5;
pub(crate) const GEOMETRY_LIST_QUADS_PER_DRAW: usize = 16_384;
pub(crate) const TERRAIN_FACE_CAPACITY: usize = 4_194_304;
pub(crate) const COARSE_FACE_CAPACITY: usize = 1_048_576;
pub(crate) const HEAVY_TRIANGLE_CAPACITY: usize = 2_097_152;
pub(crate) const MOB_TRIANGLE_CAPACITY: usize = 2_097_152;
pub(crate) const FLUID_FACE_CAPACITY: usize = 524_288;
pub(crate) const MACRO_WATER_QUAD_CAPACITY: usize = 327_680;
pub(crate) const RIVER_FALL_QUAD_CAPACITY: usize = 327_680;
pub(crate) const SUBVOXEL_DRAW_WORD: usize = 16;
pub(crate) const PARTICLE_DRAW_WORD: usize = 4;
pub(crate) const FLUID_DROPLET_DRAW_WORD: usize = 8;

pub const NEIGHBOR_OFFSETS: [ChunkCoordinate; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

pub const MAX_EDITS_PER_FLUSH: usize = 4096;
pub const MAX_EDIT_JOBS_PER_FLUSH: usize = 256;
pub const MAX_EDITS_PER_CHUNK_PER_FLUSH: usize = 1024;

pub const EDIT_RESULT_APPLIED: u32 = 0;
pub const EDIT_RESULT_NOOP: u32 = 1;
pub const EDIT_RESULT_REJECTED_PALETTE_FULL: u32 = 2;
pub const EDIT_RESULT_REJECTED_OVERFLOW: u32 = 3;
pub const EDIT_RESULT_CODE_MASK: u32 = 0xFFFF;
pub const EDIT_RESULT_FLAG_CHUNK_EMPTY: u32 = 1 << 16;
pub const CHUNK_GEN_FLAG_CLEAR_EMPTY: u32 = 1;
pub const COARSE_SOURCE_EMPTY_SLOT: u32 = 0xFFFF_FFFE;
pub const COARSE_SOURCE_EDITED_WORLDGEN: u32 = 0xFFFF_FFFD;

pub const LIGHT_GRID_DIM_X: i32 = 64;
pub const LIGHT_GRID_DIM_Y: i32 = 16;
pub const LIGHT_GRID_DIM_Z: i32 = 64;
pub const LIGHT_GRID_CELL_COUNT: usize = 64 * 16 * 64;
pub const MAX_LIGHT_JOBS_PER_FLUSH: usize = 1024;
pub const LIGHT_PROPAGATION_PASSES: usize = 15;

pub const LIGHT_SUN_DIRECTION: [f32; 4] = [0.5016, 0.8025, 0.3010, 0.0];
pub const LIGHT_SUN_COLOR: [f32; 4] = [1.0, 0.98, 0.92, 0.0];
pub const LIGHT_SKY_ZENITH: [f32; 4] = [0.35, 0.5, 0.8, 0.0];
pub const LIGHT_SKY_HORIZON: [f32; 4] = [0.22, 0.22, 0.24, 0.0];

pub const DISTANCE_FOG_BORDER_CHUNKS: f32 = 2.0;
pub const DISTANCE_FOG_START_FRACTION: f32 = 0.65;

pub const COARSE_GRID_SIZE: usize = 8;
pub const COARSE_CELL_COUNT: usize = 512;
pub const COARSE_OCCUPANCY_WORDS_PER_SLOT: usize = 16;
pub const COARSE_VOXEL_SCALE: usize = 4;
pub(crate) const COARSE_CUTOUT_MIN_VOXELS: u32 = 6;
// palavra do stamp coarse: bits 0..8 = celula | bit 9 = so escreve em celula vazia | bits 16..31 = bloco
pub(crate) const COARSE_STAMP_ONLY_EMPTY_BIT: u32 = 1 << 9;
pub const COARSE_REGION_SIZE: usize = 2;
pub const COARSE_REGIONS_PER_CHUNK: usize = 64;
pub const COARSE_WORK_QUEUE_STATE_WORDS: usize = 8;
pub const COARSE_CHUNKS_PER_BATCH: usize = 64;
pub const COARSE_BATCHES_IN_FLIGHT: usize = 4;
pub const COARSE_SURFACE_BAND_Y: i32 = 4;
pub const MAX_COARSE_STAMP_CELLS_PER_BATCH: usize = COARSE_CHUNKS_PER_BATCH * COARSE_CELL_COUNT;
pub const COARSE_EDIT_MASK_WORDS_PER_JOB: usize = CHUNK_VOXEL_COUNT / 32;
pub const COARSE_EDIT_MASK_WORD_BASE: usize =
    COARSE_BATCHES_IN_FLIGHT * MAX_COARSE_STAMP_CELLS_PER_BATCH;
pub const COARSE_STAMP_BUFFER_WORDS: usize = COARSE_EDIT_MASK_WORD_BASE
    + COARSE_BATCHES_IN_FLIGHT * COARSE_CHUNKS_PER_BATCH * COARSE_EDIT_MASK_WORDS_PER_JOB;

pub const HIZ_REJECTED_STATE_WORDS: usize = 8;
pub const HIZ_P2_INDIRECT_X_WORD: usize = 5;

pub type ChunkCoordinate = [i32; 3];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct CoarseChunkHeader {
    pub flags: u32,
    pub occupied_count: u32,
    pub revision: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct VisibleCoarseChunk {
    pub chunk_world_origin: [i32; 3],
    pub storage_slot_index: u32,
    pub neighbor_slots: [u32; 6],
    pub transition_flags: u32,
    pub transition_param: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct CoarseGenerationJob {
    pub chunk_world_origin: [i32; 3],
    pub storage_slot_index: u32,
    pub revision: u32,
    pub generation: u32,
    pub source_full_slot: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct ChunkGenerationJob {
    pub chunk_world_origin: [i32; 3],
    pub storage_slot_index: u32,
    pub mirror_ring_slot: i32,
    pub generation_flags: u32,
    pub padding: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ChunkHeader {
    pub palette_size: u32,
    pub plane_count: u32,
    pub special_voxel_count: u32,
    pub flags: u32,
    pub palette: [u32; PALETTE_SIZE_MAXIMUM],
    pub refcount: [u32; PALETTE_SIZE_MAXIMUM],
}

impl Default for ChunkHeader {
    fn default() -> Self {
        Self::zeroed()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct VisibleChunk {
    pub chunk_world_origin: [i32; 3],
    pub storage_slot_index: u32,
    pub neighbor_slots: [u32; 6],
    pub padding: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct EditChunkJob {
    pub storage_slot_index: u32,
    pub first_edit: u32,
    pub edit_count: u32,
    pub padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct HeavyWorkItem {
    pub chunk_voxel: u32,
    pub meshlet: u32,
    pub block_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct LightJob {
    pub chunk_world_origin: [i32; 3],
    // bits 0..15 = storage_slot_index | bits 16..31 = light_slot_index (0xFFFF = invalid)
    pub packed_slots: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct LightInstance {
    pub position: [f32; 3],
    pub range: f32,
    pub color_intensity: [f32; 3],
    // bits 0..3 = light_type | bits 4..11 = flags | bits 12..31 = stable_id
    pub packed_meta: u32,
    pub param_vec: [f32; 3],
    pub param_scalar: f32,
    pub emitter_voxel: [i32; 3],
    pub packed_extra: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct LightGlobals {
    pub sun_direction: [f32; 4],
    pub sun_color: [f32; 4],
    pub sky_zenith: [f32; 4],
    pub sky_horizon: [f32; 4],
    pub grid_min_chunk: [i32; 4],
    pub grid_dim_chunks: [i32; 4],
    pub params: [f32; 4],
    pub counts: [u32; 4],
    pub entity_grid_origin_cell: [i32; 4],
    pub entity_grid_dims: [u32; 4],
    pub viewport_and_frame: [u32; 4],
    pub distance_fog: [f32; 4],
    pub celestial_sun_direction: [f32; 4],
    pub celestial_moon_direction: [f32; 4],
    pub sky_glow_color: [f32; 4],
    pub ambient_ground: [f32; 4],
    pub atmosphere: AtmosphereGlobals,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AtmosphereGlobals {
    pub sky_tint: [f32; 4],
    pub fog_color_density: [f32; 4],
    pub fog_height_params: [f32; 4],
    pub water_tint: [f32; 4],
    pub cloud_layer: [f32; 4],
    pub cloud_motion: [f32; 4],
    pub wind_and_time: [f32; 4],
    pub biome_map_window: [i32; 4],
    pub biome_tint_address: u64,
    pub cloud_map_address: u64,
    pub particle_globals_address: u64,
    pub wind_globals_address: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct RtGlobals {
    pub previous_view_projection_matrix: [[f32; 4]; 4],
    // xy: viewport dimensions | z: frame_index | w: flags (bit 0 GI, bits 1..2 debug, bit 4 history valid)
    pub viewport_and_flags: [f32; 4],
    // x: accumulation alpha | y: secondary t_max | z: history invalid | w: max path tracing distance
    pub gi_parameters: [f32; 4],
    pub previous_camera_position: [f32; 4],
    pub albedo_mip_level: u32,
    pub mob_shadow_disc_count: u32,
    pub surface_cache_globals_address: u64,
    pub light_state_address: u64,
    pub light_instances_address: u64,
    pub dynamic_entity_lights_address: u64,
    pub light_id_table_address: u64,
    pub light_grid_headers_address: u64,
    pub light_grid_indices_address: u64,
    pub di_reservoirs_a_address: u64,
    pub di_reservoirs_b_address: u64,
    pub inv_view_projection_matrix: [[f32; 4]; 4],
    pub prev_inv_view_projection_matrix: [[f32; 4]; 4],
    pub wf_ray_queue_address: u64,
    pub wf_hit_queue_address: u64,
    pub wf_shadow_queue_address: u64,
    pub wf_counters_address: u64,
    pub gi_reservoirs_a_address: u64,
    pub gi_reservoirs_b_address: u64,
    pub gi_reservoirs_temp_address: u64,
    pub mob_shadow_discs_address: u64,
    pub fluid_globals_address: u64,
    pub sky_exposure_address: u64,
    pub subvoxel_globals_address: u64,
    pub di_tile_activity_address: u64,
}

pub const DIRECT_TILE_SIZE: u32 = 8;

pub const WF_COUNTERS_BYTES: u64 = 64;
pub const WF_RAY_DISPATCH_OFFSET: u64 = 16;
pub const WF_HIT_DISPATCH_OFFSET: u64 = 32;
pub const WF_SHADOW_DISPATCH_OFFSET: u64 = 48;

pub const SC_COUNTERS_BYTES: u64 = 128;
pub const SC_ACTIVE_DISPATCH_OFFSET: u64 = 32;
pub const SC_RAY_DISPATCH_OFFSET: u64 = 48;
pub const SC_HIT_DISPATCH_OFFSET: u64 = 64;
pub const SC_SHADOW_DISPATCH_OFFSET: u64 = 80;

pub const SURFACE_CACHE_BUCKET_COUNT: usize = 32_768;
pub const SURFACE_CACHE_BUCKET_WAYS: usize = 8;
pub const SURFACE_CACHE_HASH_CAPACITY: usize = SURFACE_CACHE_BUCKET_COUNT * SURFACE_CACHE_BUCKET_WAYS;
pub const SURFACE_CACHE_TILE_CAPACITY: usize = 262_144;
pub const SURFACE_CACHE_POOL_4X4_CAPACITY: usize = 65_536;
pub const SURFACE_CACHE_POOL_1X1_CAPACITY: usize = 196_608;
pub const SURFACE_CACHE_LUXELS_PER_4X4: usize = 16;
pub const SURFACE_CACHE_MAX_DIRTY_SPHERES: usize = 32;
pub const SURFACE_CACHE_TILE_INVALID: u32 = u32::MAX;
pub const SURFACE_CACHE_COUNTERS_WORDS: usize = 32;

pub const SUBVOXEL_HASH_CAPACITY: usize = 65_536;
pub const SUBVOXEL_HASH_EMPTY_SLOT: u32 = u32::MAX;
pub const SUBVOXEL_MAX_UPLOADS_PER_FRAME: usize = 64;
pub const SUBVOXEL_INDIRECT_COMMAND_WORDS: usize = 28;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct SubvoxelRenderInstance {
    pub world_voxel: [i32; 3],
    pub block_id: u32,
    pub shape_slot: u32,
    // bits 0..23 = min/max bounds | bit 24 = has_opaque | bit 25 = has_translucent
    pub packed_bounds_and_flags: u32,
    // bits 0..1 = rotation_yaw | bits 2..3 = collision_mode
    pub rotation_and_meta: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct SubvoxelHashEntry {
    pub world_voxel: [i32; 3],
    // 0xFFFF_FFFF = vazio | bits 0..23 = shape_slot | bits 24..25 = rotation_yaw
    pub slot_and_rot: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SubvoxelGlobals {
    pub shape_slots_address: u64,
    pub instances_address: u64,
    pub opaque_outside_items_address: u64,
    pub opaque_inside_items_address: u64,
    pub translucent_items_address: u64,
    pub indirect_cmds_address: u64,
    pub hash_table_address: u64,
    pub instance_count: u32,
    pub max_instances: u32,
    pub hash_mask: u32,
    pub render_distance_sq: f32,
    pub flags: u32,
    pub padding: [u32; 5],
}

const _: () = assert!(std::mem::size_of::<SubvoxelRenderInstance>() == 32);
const _: () = assert!(std::mem::align_of::<SubvoxelRenderInstance>() == 4);
const _: () = assert!(std::mem::size_of::<SubvoxelHashEntry>() == 16);
const _: () = assert!(std::mem::align_of::<SubvoxelHashEntry>() == 4);
const _: () = assert!(std::mem::size_of::<SubvoxelGlobals>() == 96);
const _: () = assert!(std::mem::align_of::<SubvoxelGlobals>() == 8);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct WfRayItem {
    pub origin_x: f32,
    pub origin_y: f32,
    pub origin_z: f32,
    pub oct_dir: u32,
    pub pixel_and_flags: u32,
    pub throughput_rgb9e5: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct WfHitItem {
    pub hit_x: f32,
    pub hit_y: f32,
    pub hit_z: f32,
    pub t: f32,
    pub normal_block: u32,
    pub pixel_and_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct WfShadowRayItem {
    pub origin_x: f32,
    pub origin_y: f32,
    pub origin_z: f32,
    pub oct_dir: u32,
    pub t_max: f32,
    pub radiance_rgb9e5: u32,
    pub pixel_and_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct WfQueueCounters {
    pub words: [u32; 16],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct GiReservoir {
    pub hit_x: f32,
    pub hit_y: f32,
    pub hit_z: f32,
    pub hit_normal_flags: u32,
    pub radiance_rgb9e5: u32,
    pub weight_and_meta: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct SurfaceCacheHashEntry {
    pub key_lo: u32,
    pub key_hi: u32,
    pub tile_index: u32,
    pub last_used_frame: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct SurfaceCacheTileHeader {
    pub voxel_x: i32,
    pub voxel_y: i32,
    pub voxel_z: i32,
    // bits 0..3 = face_id | bit 3 = lod_1x1 | bit 4 = non_cubic | bit 5 = offscreen | bits 6..14 = dirty_boost | bits 14..32 = block_id
    pub meta: u32,
    pub last_used_frame: u32,
    // bits 0..20 = pool_slot | bits 20..32 = priority
    pub pool_slot_and_priority: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct SurfaceCacheLuxel {
    pub radiance_rgb9e5: u32,
    // bits 0..16 = luma_variance_u16 | bits 16..24 = sample_count_m | bits 24..32 = age_and_flags
    pub stats_meta: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct SurfaceCacheDirtySphere {
    pub center_and_radius: [f32; 4],
    pub max_m_and_flags: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct SurfaceCacheGlobals {
    pub hash_table_address: u64,
    pub tile_headers_address: u64,
    pub luxel_pool_4x4_address: u64,
    pub filtered_4x4_address: u64,
    pub luxel_pool_1x1_address: u64,
    pub filtered_1x1_address: u64,
    pub freelist_4x4_address: u64,
    pub freelist_1x1_address: u64,
    pub active_tiles_address: u64,
    pub counters_address: u64,
    pub ray_target_address: u64,
    pub ray_radiance_address: u64,
    pub params_0: [u32; 4],
    pub params_1: [f32; 4],
    pub dirty_spheres: [SurfaceCacheDirtySphere; SURFACE_CACHE_MAX_DIRTY_SPHERES],
}

impl Default for SurfaceCacheGlobals {
    fn default() -> Self {
        Self::zeroed()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct HiZGlobals {
    pub prev_view_projection: [[f32; 4]; 4],
    pub hiz_dims: [u32; 4],
    pub full_dims: [u32; 4],
    pub rejected_full_chunks_address: u64,
    pub rejected_full_bricks_address: u64,
    pub rejected_coarse_chunks_address: u64,
    pub rejected_coarse_regions_address: u64,
    pub rejected_heavy_chunks_address: u64,
    pub rejected_heavy_items_address: u64,
    pub padding_0: u64,
    pub padding_1: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct HiZPushConstants {
    pub source_width: u32,
    pub source_height: u32,
    pub destination_width: u32,
    pub destination_height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct TargetHighlightUbo {
    pub target_voxel: [i32; 3],
    pub target_valid: u32,
}

pub const MOB_MESHLET_MAX_VERTICES: usize = 64;
pub const MOB_MESHLET_MAX_TRIANGLES: usize = 126;
pub const MOB_MULTI_BONE_ID: u32 = 255;
pub const MAX_MOB_BONES_PER_ARCHETYPE: usize = 255;
pub const MAX_STOPMOTION_SLOTS: usize = 8;
pub const MAX_MOB_VISIBLE_MESHLETS: usize = 16384;
pub const MAX_MOB_POSE_BONES: usize = 16384;
pub const MAX_MOB_PROXY_INSTANCES: usize = 1024;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct BoneTransform {
    pub rotation: [f32; 4],
    pub translation: [f32; 3],
    pub scale: f32,
}

pub const MOB_TEXTURE_INDEX_NONE: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobVertex {
    pub position: [f32; 3],
    pub bone_id: u32,
    pub normal: [f32; 3],
    pub color_rgba: u32,
    pub uv: [f32; 2],
    pub texture_index: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobTextureDesc {
    pub width: u32,
    pub height: u32,
    pub pixel_offset: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobMeshletHeader {
    pub vertex_offset: u32,
    pub triangle_offset: u32,
    pub vertex_count: u16,
    pub triangle_count: u16,
    pub single_bone_id: u32,
    pub bounds_center: [f32; 3],
    pub bounds_radius: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobPartFrameDesc {
    pub first_meshlet: u32,
    pub meshlet_count: u32,
    pub bone_id: u32,
    pub flags: u32,
    pub bounds_center: [f32; 3],
    pub bounds_radius: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobArchetypeGpu {
    pub rigid_meshlet_offset: u32,
    pub rigid_meshlet_count: u32,
    pub stopmotion_slot_offset: u32,
    pub stopmotion_slot_count: u32,
    pub bone_count: u32,
    pub flags: u32,
    pub reserved: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobRenderInstance {
    pub pose_offset: u32,
    pub archetype_id: u32,
    pub packed_frames: [u32; 2],
    pub world_bounds_center: [f32; 3],
    pub world_bounds_radius: f32,
    pub tint_rgba: u32,
    pub shadow_radius: f32,
    pub ground_y: f32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobVisibleMeshletItem {
    pub instance_index: u32,
    pub meshlet_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobShadowDisc {
    pub center_world: [f32; 3],
    pub radius: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobGpuTable {
    pub vertices_address: u64,
    pub triangles_address: u64,
    pub meshlets_address: u64,
    pub part_frames_address: u64,
    pub archetypes_address: u64,
    pub texture_descs_address: u64,
    pub texture_pixels_address: u64,
    pub reserved: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobPushConstants {
    pub view_projection_matrix: [[f32; 4]; 4],
    pub atlas_table_address: u64,
    pub poses_address: u64,
    pub instances_address: u64,
    pub visible_items_address: u64,
    pub indirect_cmd_address: u64,
    pub instance_count: u32,
    pub max_visible_items: u32,
    pub geometry_address: u64,
}

impl MobPushConstants {
    pub(crate) const GEOMETRY_ADDRESS_OFFSET: u32 =
        std::mem::offset_of!(MobPushConstants, geometry_address) as u32;
}

const _: () = assert!(std::mem::size_of::<BoneTransform>() == 32);
const _: () = assert!(std::mem::size_of::<MobVertex>() == 48);
const _: () = assert!(std::mem::size_of::<MobTextureDesc>() == 16);
const _: () = assert!(std::mem::size_of::<MobMeshletHeader>() == 32);
const _: () = assert!(std::mem::size_of::<MobPartFrameDesc>() == 32);
const _: () = assert!(std::mem::size_of::<MobArchetypeGpu>() == 32);
const _: () = assert!(std::mem::size_of::<MobRenderInstance>() == 48);
const _: () = assert!(std::mem::size_of::<MobVisibleMeshletItem>() == 8);
const _: () = assert!(std::mem::size_of::<MobShadowDisc>() == 16);
const _: () = assert!(std::mem::size_of::<MobGpuTable>() == 64);
const _: () = assert!(std::mem::size_of::<MobPushConstants>() == 120);

pub const FLUID_GPU_CELL_SIZE_BYTES: usize = 4;
pub const FLUID_WORK_QUEUE_STATE_WORDS: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MacroWaterChunkDesc {
    pub chunk_world_origin: [i32; 3],
    pub water_surface_y: f32,
    pub fluid_id: u32,
    pub body_id: u32,
    pub mask_flags: u32,
    pub reserved: u32,
    pub neighbor_slots: [u32; 6],
    pub padding: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct FluidMicroParticle {
    pub position: [f32; 3],
    pub ttl: f32,
    pub velocity: [f32; 3],
    pub packed_color_size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct FluidGlobals {
    pub fluid_definitions_address: u64,
    pub fluid_occupancy_pool_address: u64,
    pub fluid_cell_pool_address: u64,
    pub fluid_chunk_slots_address: u64,
    pub fluid_work_queue_address: u64,
    pub macro_water_chunks_address: u64,
    pub micro_particles_address: u64,
    pub micro_particle_state_address: u64,
    pub coarse_fluid_occupancy_pool_address: u64,
    pub coarse_fluid_id_pool_address: u64,
    pub coarse_fluid_work_queue_address: u64,
    pub settled_surfaces_address: u64,
    pub camera_fluid_state: [f32; 4],
    pub counts: [u32; 4],
    pub reserved: [u32; 4],
    pub river_falls_address: u64,
    pub river_fall_block_count: u32,
    pub river_fall_reach: f32,
}

const _: () = assert!(std::mem::size_of::<MacroWaterChunkDesc>() == 64);
const _: () = assert!(std::mem::size_of::<FluidMicroParticle>() == 32);
const _: () = assert!(std::mem::size_of::<FluidGlobals>() == 160);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobProxyInstance {
    pub center_world: [f32; 3],
    pub yaw_radians: f32,
    pub half_extents: [f32; 3],
    pub body_color_rgba: u32,
    pub heading_color_rgba: u32,
    pub flags: u32,
    pub reserved: [u32; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MobProxyPushConstants {
    pub view_projection_matrix: [[f32; 4]; 4],
    pub instances_address: u64,
    pub instance_count: u32,
    pub padding: u32,
}

const _: () = assert!(std::mem::size_of::<MobProxyInstance>() == 64);
const _: () = assert!(std::mem::size_of::<MobProxyPushConstants>() == 80);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct VoxelPushConstants {
    pub view_projection_matrix: [[f32; 4]; 4],
    pub camera_position: [f32; 3],
    pub visible_chunk_offset: u32,
    pub batch_job_offset: u32,
    pub edit_job_offset: u32,
    pub visible_chunk_capacity: u32,
    pub stamp_job_count: u32,
    pub geometry_address: u64,
}

impl VoxelPushConstants {
    pub(crate) const GEOMETRY_ADDRESS_OFFSET: u32 =
        std::mem::offset_of!(VoxelPushConstants, geometry_address) as u32;

    pub(crate) fn with_geometry_address(mut self, address: u64) -> Self {
        self.geometry_address = address;
        self
    }
}

// bits 0..15 = voxel_index (x|z<<5|y<<10) | bits 16..32 = block_id
pub const fn pack_voxel_edit(voxel_index: u32, block_id: u32) -> u32 {
    (voxel_index & 0x7FFF) | (block_id << 16)
}

// bits 0..8 = v0 | bits 8..16 = v1 | bits 16..24 = v2 | bits 24..27 = cull_face
pub const fn pack_template_triangle(
    vertex_0: u32,
    vertex_1: u32,
    vertex_2: u32,
    cull_face: u32,
) -> u32 {
    (vertex_0 & 0xFF)
        | ((vertex_1 & 0xFF) << 8)
        | ((vertex_2 & 0xFF) << 16)
        | ((cull_face & 7) << 24)
}

pub fn compute_worst_case_tris(packed_triangles: &[u32]) -> u32 {
    let mut never_culled_count: u32 = 0;
    let mut face_count = [0u32; 6];
    for &triangle in packed_triangles {
        let face = (triangle >> 24) & 7;
        if face == CULL_FACE_NEVER {
            never_culled_count += 1;
        } else if (face as usize) < 6 {
            face_count[face as usize] += 1;
        }
    }
    never_culled_count
        + face_count[0].max(face_count[1])
        + face_count[2].max(face_count[3])
        + face_count[4].max(face_count[5])
}

pub fn validate_template(vertices: &[[f32; 3]], packed_triangles: &[u32]) -> bool {
    if vertices.len() > MAX_TEMPLATE_VERTICES {
        return false;
    }
    if compute_worst_case_tris(packed_triangles) as usize > MAX_TEMPLATE_TRIANGLES {
        return false;
    }
    for vertex in vertices {
        if vertex[0] < 0.0
            || vertex[0] > 1.0
            || vertex[1] < 0.0
            || vertex[1] > 1.0
            || vertex[2] < 0.0
            || vertex[2] > 1.0
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use vox_config::GEOMETRY_LIST_BYTES;

    use super::*;

    #[test]
    fn geometry_list_budget_matches_the_opaque_lists() {
        let terrain = TERRAIN_FACE_CAPACITY * size_of::<[u32; 2]>();
        let distant_terrain = COARSE_FACE_CAPACITY * size_of::<u32>();
        let models = HEAVY_TRIANGLE_CAPACITY * size_of::<u32>();
        assert_eq!(
            GEOMETRY_LIST_BYTES,
            (terrain + distant_terrain + models) as u64
        );
    }

    #[test]
    fn test_gpu_struct_abi_layouts() {
        assert_eq!(OPAQUE_WORD_BASE, 2114);
        assert_eq!(OCCUPANCY_WORDS_PER_CHUNK, 3170);
        assert_eq!(size_of::<ChunkGenerationJob>(), 32);
        assert_eq!(size_of::<ChunkHeader>(), 2064);
        assert_eq!(size_of::<BlockDefinition>(), 80);
        assert_eq!(offset_of!(BlockDefinition, albedo_faces), 12);
        assert_eq!(offset_of!(BlockDefinition, emitter_def_index), 40);
        assert_eq!(offset_of!(BlockDefinition, emission_color), 48);
        assert_eq!(offset_of!(BlockDefinition, volume_absorption), 68);
        assert_eq!(size_of::<LightEmitterDefinition>(), 80);
        assert_eq!(size_of::<LightInstance>(), 64);
        assert_eq!(size_of::<MeshTemplate>(), 32);
        assert_eq!(size_of::<VisibleChunk>(), 48);
        assert_eq!(size_of::<EditChunkJob>(), 16);
        assert_eq!(DESCRIPTOR_SET_BINDING_COUNT, 53);
        assert_eq!(size_of::<BiomeDefinition>(), 80);
        assert_eq!(size_of::<WorldgenProbeGlobals>(), 32);
        assert!(size_of::<VoxelPushConstants>() <= 128);
        assert_eq!(size_of::<VoxelPushConstants>(), PUSH_CONSTANTS_SIZE as usize);
        assert_eq!(size_of::<StampChunkJob>(), 16);
        assert_eq!(size_of::<CoarseStampJob>(), 16);
        assert_eq!(size_of::<StructureDefinition>(), 64);
        assert_eq!(size_of::<BiomeStructureEntry>(), 16);
        assert_eq!(size_of::<VmeshHeader>(), 32);
        assert_eq!(size_of::<SparseTemplateDescriptor>(), 32);
        assert_eq!(size_of::<CoarseChunkHeader>(), 16);
        assert_eq!(size_of::<VisibleCoarseChunk>(), 48);
        assert_eq!(size_of::<CoarseGenerationJob>(), 32);
        assert_eq!(size_of::<HeavyTemplate>(), 16);
        assert_eq!(size_of::<TemplateMeshlet>(), 48);
        assert_eq!(size_of::<HeavyWorkItem>(), 12);
        assert_eq!(size_of::<LightJob>(), 16);
        assert_eq!(size_of::<LightGlobals>(), 416);
        assert_eq!(size_of::<AtmosphereGlobals>(), 160);
        assert_eq!(offset_of!(LightGlobals, celestial_sun_direction), 192);
        assert_eq!(offset_of!(LightGlobals, ambient_ground), 240);
        assert_eq!(offset_of!(LightGlobals, atmosphere), 256);
        assert_eq!(size_of::<RtGlobals>(), 416);
        assert_eq!(offset_of!(RtGlobals, sky_exposure_address), 392);
        assert_eq!(offset_of!(RtGlobals, subvoxel_globals_address), 400);
        assert_eq!(offset_of!(RtGlobals, albedo_mip_level), 112);
        assert_eq!(offset_of!(RtGlobals, surface_cache_globals_address), 120);
        assert_eq!(offset_of!(RtGlobals, light_state_address), 128);
        assert_eq!(offset_of!(RtGlobals, inv_view_projection_matrix), 192);
        assert_eq!(offset_of!(RtGlobals, prev_inv_view_projection_matrix), 256);
        assert_eq!(offset_of!(RtGlobals, wf_ray_queue_address), 320);
        assert_eq!(offset_of!(RtGlobals, gi_reservoirs_a_address), 352);
        assert_eq!(size_of::<WfRayItem>(), 24);
        assert_eq!(size_of::<WfHitItem>(), 24);
        assert_eq!(size_of::<WfShadowRayItem>(), 28);
        assert_eq!(size_of::<WfQueueCounters>(), 64);
        assert_eq!(size_of::<GiReservoir>(), 24);
        assert_eq!(size_of::<SurfaceCacheHashEntry>(), 16);
        assert_eq!(size_of::<SurfaceCacheTileHeader>(), 24);
        assert_eq!(size_of::<SurfaceCacheLuxel>(), 8);
        assert_eq!(size_of::<SurfaceCacheDirtySphere>(), 32);
        assert_eq!(size_of::<SurfaceCacheGlobals>(), 1152);
        assert_eq!(offset_of!(SurfaceCacheGlobals, dirty_spheres), 128);
        assert_eq!(size_of::<HiZGlobals>(), 160);
        assert_eq!(offset_of!(HiZGlobals, hiz_dims), 64);
        assert_eq!(offset_of!(HiZGlobals, full_dims), 80);
        assert_eq!(offset_of!(HiZGlobals, rejected_full_chunks_address), 96);
        assert_eq!(size_of::<HiZPushConstants>(), 16);
        assert_eq!(size_of::<TargetHighlightUbo>(), 16);
    }
}
