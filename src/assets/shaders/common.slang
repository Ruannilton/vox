static const int  CHUNK_SIZE        = 32;
static const uint CHUNK_VOXEL_COUNT = 32 * 32 * 32;

static const int3 BRICK_SIZE            = int3(4, 2, 4);
static const uint VOXELS_PER_BRICK      = 32;
static const int3 BRICKS_PER_CHUNK_AXIS = int3(8, 16, 8);
static const uint BRICKS_PER_CHUNK      = 1024;

static const int3 BRICKS_PER_COARSE_CELL = int3(2, 4, 2);
static const uint COARSE_CELLS_PER_CHUNK = 64;
static const uint COARSE_WORDS_PER_CHUNK = 2;
static const uint SUBDIVISION_WORDS_PER_CHUNK = 64;
// Layout do pool de ocupação (por chunk):
//   [0..1024)    = 1 word de ocupação por brick
//   [1024..1026) = 64 bits de coarse cells
//   [1026..1090) = 2 bits de subdivisão por brick
//   [1090..2114) = 1 word de solidez por brick
//   [2114..3138) = 1 word de opacidade por brick
//   [3138..3170) = 1 bit por brick: candidato a interseção de raio
//                  (heavy, ou template leve VMESH && !FULL_CUBE && triangle_count > 0)
static const uint HEAVY_BRICK_WORDS_PER_CHUNK = 32;
static const uint HEAVY_BRICK_WORD_BASE       = OPAQUE_WORD_BASE + BRICKS_PER_CHUNK;
static const uint OCCUPANCY_WORDS_PER_CHUNK   = 3 * BRICKS_PER_CHUNK + COARSE_WORDS_PER_CHUNK
                                              + SUBDIVISION_WORDS_PER_CHUNK + HEAVY_BRICK_WORDS_PER_CHUNK;
static const uint SUBDIVISION_WORD_BASE     = BRICKS_PER_CHUNK + COARSE_WORDS_PER_CHUNK;
static const uint SOLID_WORD_BASE           = SUBDIVISION_WORD_BASE + SUBDIVISION_WORDS_PER_CHUNK;
static const uint OPAQUE_WORD_BASE          = SOLID_WORD_BASE + BRICKS_PER_CHUNK;

static const uint MATERIAL_PLANE_COUNT_MAXIMUM = 8;
static const uint MATERIAL_WORDS_PER_CHUNK     = MATERIAL_PLANE_COUNT_MAXIMUM * BRICKS_PER_CHUNK;
static const uint PALETTE_SIZE_MAXIMUM         = 256;
static const uint BLOCK_PRESENCE_WORDS         = 2048;
static const uint PACK_THREADS                 = 128;
static const uint PRESENCE_WORDS_PER_THREAD    = BLOCK_PRESENCE_WORDS / PACK_THREADS;
static const uint SPECIAL_RECORDS_PER_CHUNK    = 256;

static const uint CHUNK_FLAG_EMPTY            = 1;
static const uint CHUNK_FLAG_PALETTE_OVERFLOW = 2;

// Grade coarse 8³ x-contígua: x|z<<3|y<<6
static const int  COARSE_GRID_SIZE               = 8;
static const uint COARSE_CELL_COUNT              = 512;
static const uint COARSE_OCCUPANCY_WORDS_PER_SLOT = 16;
static const uint COARSE_VOXEL_SCALE             = 4;
static const int  COARSE_REGION_SIZE             = 2;
static const uint COARSE_REGIONS_PER_CHUNK       = 64;
static const uint COARSE_WORK_QUEUE_STATE_WORDS  = 8;
// Item coarse (u32): bits 0..15 = visible_index | bits 16..21 = região 2³ (0..63)
//                    | bits 22..23 = flags de transição | bits 24..31 = 0
static const uint COARSE_ITEM_VISIBLE_MASK  = 0xFFFFu;
static const uint COARSE_ITEM_REGION_SHIFT  = 16u;
static const uint COARSE_ITEM_REGION_MASK   = 0x3Fu;
static const uint COARSE_ITEM_TRANSITION_SHIFT = 22u;
static const uint COARSE_ITEM_TRANSITION_MASK  = 0x3u;

static const uint MESH_VERTEX_MAXIMUM   = 256;
static const uint MESH_TRIANGLE_MAXIMUM = 192;

static const uint MAX_TEMPLATE_VERTICES  = 32;
static const uint MAX_TEMPLATE_TRIANGLES = 24;
static const uint TEMPLATE_FLAG_HAS_FLUSH_FACES = 1;
static const uint TEMPLATE_FLAG_HEAVY           = 2;
static const uint TEMPLATE_FLAG_FULL_CUBE       = 4;
static const uint TEMPLATE_FLAG_VMESH           = 8;
static const uint TEMPLATE_FLAG_SPARSE_PRESENT  = 16;
static const uint CULL_FACE_NEVER = 7;
static const uint CULL_MASK_NEVER_BIT           = 0x40u; // bits 0..5 = faces; bit 6 = nunca cull

// Grade sparse 32³ por template — bitmask 1.024 words, paleta 256 RGBA8,
// índices de cor u8 por célula; índice linear x-contíguo x + 32*(z + 32*y).
static const uint SPARSE_GRID_SIZE      = 32;
static const uint SPARSE_BITMASK_WORDS  = 1024;
static const uint SPARSE_PALETTE_MAX    = 256;
static const uint SPARSE_CELL_COUNT     = 32768;

static const uint HEAVY_MESHLET_MAX_VERTICES  = 64;
static const uint HEAVY_MESHLET_MAX_TRIANGLES = 126;
static const uint HEAVY_QUEUE_CAPACITY        = 131072;
static const uint HEAVY_DISPATCH_STRIDE_X     = 32768;

static const uint BLOCK_DEFINITION_FLAG_TRANSPARENT = 1;

static const uint BLOCK_DEFINITION_FLAG_NON_SOLID = 2;
static const uint BLOCK_DEFINITION_FLAG_CAST_SHADOWS = 4;
static const uint NO_TEMPLATE_UV_OFFSET = 0xFFFFFFFFu;

static const uint LIGHT_EMITTER_CAPACITY               = 256;
static const uint CHUNK_EMITTER_MASK_WORDS_PER_SLOT    = 33;
static const uint LIGHT_TYPE_POINT                     = 0;
static const uint LIGHT_TYPE_SPOT                      = 1;
static const uint LIGHT_TYPE_DIRECTIONAL               = 2;
static const uint LIGHT_TYPE_AURA                      = 3;
static const uint LIGHT_FLAG_CAST_SHADOWS              = 1u << 4u;
static const uint LIGHT_FLAG_LOCAL_ROTATION            = 1u << 5u;
static const uint LIGHT_FLAG_FLICKER                   = 1u << 6u;
static const uint LIGHT_FLAG_AURA_BOX                  = 1u << 7u;
static const int  ENTITY_LIGHT_GRID_DIM_X              = 64;
static const int  ENTITY_LIGHT_GRID_DIM_Y              = 32;
static const int  ENTITY_LIGHT_GRID_DIM_Z              = 64;
static const int  ENTITY_LIGHT_GRID_CELL_SIZE          = 8;
static const uint ENTITY_LIGHT_GRID_CELL_COUNT         = 131072;
static const uint MAX_ENTITY_LIGHT_GRID_INDICES        = 1048576;
static const uint MAX_LIGHTS_PER_GRID_CELL             = 256;
static const uint LIGHT_ID_TABLE_CAPACITY              = 65536;
static const uint MAX_DYNAMIC_ENTITY_LIGHTS            = 1024;
static const uint LIGHT_STATE_WORDS_PER_FRAME          = 16;
static const uint ENTITY_LIGHT_GLOBAL_FLAG_ENABLED           = 1u << 0u;
static const uint ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR     = 1u << 1u;
static const uint ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT = 1u << 2u;
static const uint ENTITY_LIGHT_GLOBAL_FLAG_DI_HISTORY_VALID  = 1u << 3u;
static const uint ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG      = 1u << 4u;

static const uint NEIGHBOR_SLOT_INVALID       = 0xFFFFFFFFu;
static const uint GRID_SLOT_INVALID           = 0xFFFFu;


static const uint WORK_QUEUE_STATE_WORDS       = 8;
static const uint WORK_QUEUE_APPEND_COUNT_WORD = 0;
static const uint WORK_QUEUE_OVERFLOW_WORD     = 1;
static const uint WORK_QUEUE_INDIRECT_X_WORD   = 2;

static const uint MAX_EDITS_PER_FLUSH            = 4096;
static const uint MAX_EDIT_JOBS_PER_FLUSH        = 256;
static const uint MAX_EDITS_PER_CHUNK_PER_FLUSH  = 1024;

static const uint EDIT_HASH_CAPACITY = 512;
static const uint EDIT_HASH_EMPTY     = 0xFFFFFFFFu;
static const uint EDIT_HASH_TOMBSTONE = 0xFFFFFFFEu;
static const uint EDIT_REFCLAIMED     = 0x80000000u;
static const uint EDIT_SLOT_NOOP     = 0xFFFFFFFFu;
static const uint EDIT_SLOT_REJECTED = 0xFFFFFFFEu;
static const uint EDIT_COUNTED_FLAG  = 0x80000000u; // bit alto: refcount já saiu contado da Fase 1
static const uint EDIT_RESULT_APPLIED               = 0;
static const uint EDIT_RESULT_NOOP                  = 1;
static const uint EDIT_RESULT_REJECTED_PALETTE_FULL = 2;
static const uint EDIT_RESULT_REJECTED_OVERFLOW     = 3;

static const uint HIZ_MAX_MIP_LEVELS = 16u;
static const uint HIZ_REJECTED_STATE_WORDS = 8u;
static const uint HIZ_FLAG_VALID = 1u;
static const uint HIZ_FLAG_USE_MINMAX_SAMPLER = 2u;
static const uint HIZ_REJECTED_INDIRECT_X_WORD = 2u;
static const uint HIZ_P2_INDIRECT_X_WORD = 5u;

struct ChunkGenerationJob {
    int3 chunk_world_origin;
    uint storage_slot_index;
    int  mirror_ring_slot;
    uint _padding[3];
};

struct ChunkHeader {
    uint palette_size;
    uint plane_count;
    uint special_voxel_count;
    uint flags;
    uint palette[PALETTE_SIZE_MAXIMUM];
    uint refcount[PALETTE_SIZE_MAXIMUM];
};

struct SpecialVoxelRecord {
    uint voxel_index;
    uint shape_and_orientation;
    uint block_identifier;
}

struct SparseVoxelHeader {
    uint grid_dimension;
    uint source_size_x;
    uint source_size_y;
    uint source_size_z;
    uint palette_count;
    uint occupied_count;
    uint reserved_0;
    uint reserved_1;
}

struct SparseTemplateDescriptor {
    uint bitmask_word_offset;
    uint palette_offset;
    uint color_offset;   // em bytes no pool de índices (4 índices u8 por word)
    uint palette_count;
    uint source_size_x;
    uint source_size_y;
    uint source_size_z;
    uint reserved;
};

struct BlockDefinition {
    uint   mesh_template_index;
    uint   pbr_texture_index;
    uint   flags;
    uint   albedo_faces[6];
    uint   rotation;
    uint   emitter_def_index;
    uint   padding_3;
    float3 emission_color;
    float  base_roughness;
    float  base_metallic;
    uint   padding_4;
    uint   padding_5;
    uint   padding_6;
};

struct LightEmitterDefinition {
    float3 color;
    float  intensity;
    float3 local_offset;
    float  range;
    float3 direction;
    uint   type_and_flags; // bits 0..3 = light_type | bits 4..15 = flags
    float4 shape_params;
    float4 anim_params;
};

struct LightInstance {
    float3 position;
    float  range;
    float3 color_intensity;
    uint   packed_meta; // bits 0..3 = light_type | bits 4..11 = flags | bits 12..31 = stable_id
    float3 param_vec;
    float  param_scalar;
    int3   emitter_voxel;
    uint   packed_extra;
};

struct MeshTemplate {
    uint vertex_offset;
    uint vertex_count;
    uint triangle_offset;
    uint triangle_count;
    uint worst_case_tris;
    uint flags;
    uint uv_offset;
    uint heavy_index;
}

struct BiomeGlobals {
    float2 offset_mundial;
    uint   semente;
    uint   num_biomas;
    uint   num_camadas_total;
    float  forca_distorcao;
    float  limiar_transicao;
    float  frequencia_temperatura;
    float  frequencia_umidade;
    uint   _padding[3];
};

struct BiomeDefinition {
    float2 centro_climatico;
    float  altura_base;
    uint   bloco_superficie;
    uint   bloco_subsuperficie;
    uint   bloco_profundo;
    uint   profundidade_subsuperficie;
    uint   layer_start;
    uint   layer_count;
    uint   flags;
    uint   _padding[2];
};

struct BiomeNoiseLayer {
    float amplitude;
    float frequencia;
    uint  oitavas;
    uint  tipo;
    uint  operacao;
    uint  _padding[3];
};

struct PushConstants {
    column_major float4x4 view_projection_matrix;
    float3 camera_position;
    uint   visible_chunk_offset;
    uint   batch_job_offset;
    uint   edit_job_offset;
    uint   visible_chunk_capacity;
};

struct VisibleChunk {
    int3 chunk_world_origin;
    uint storage_slot_index;
    uint neighbor_slots[6]; // ordem: +X,-X,+Y,-Y,+Z,-Z (mesma de FACE_NORMALS)
    uint transition_flags;  // bits 0..1 = modo dither (0 inativo, 1 saindo, 2 entrando); demais = 0
    uint transition_param;
}

struct CoarseChunkHeader {
    uint flags;
    uint occupied_count;
    uint revision;
    uint reserved;
}

struct VisibleCoarseChunk {
    int3 chunk_world_origin;
    uint storage_slot_index;
    uint neighbor_slots[6]; // ordem: +X,-X,+Y,-Y,+Z,-Z; ausente = NEIGHBOR_SLOT_INVALID
    uint transition_flags;  // bits 0..1 = estado de transição (F3); demais = 0
    uint transition_param;
}

struct CoarseGenerationJob {
    int3 chunk_world_origin;
    uint storage_slot_index;
    uint revision;
    uint generation;
    uint source_full_slot;
    uint reserved;
};

struct EditChunkJob {
    uint storage_slot_index;
    uint first_edit;
    uint edit_count;
    uint _padding;
};


struct LightJob {
    int3 chunk_world_origin;
    uint packed_slots; // bits 0..15 = storage_slot_index | bits 16..31 = light_slot_index
};

struct MeshVertex {
    float4 clip_position  : SV_Position;
    float3 world_position : WORLD_POSITION;
    uint   block_id       : BLENDINDICES;
    float2 uv             : TEXCOORD0;
    uint   color          : COLOR0;
    uint   transition     : TEXCOORD1; // bits 0..1 = modo (0/1 sai/2 entra) | bits 8..15 = peso 0..255
};

struct HeavyTemplate {
    uint  meshlet_base;
    uint  meshlet_count;
    uint  lod_info;       // lo16 = índice do LOD, hi16 = total de LODs
    float lod_error;
};

struct TemplateMeshlet {
    uint  vertex_offset;
    uint  vertex_count;
    uint  triangle_offset;
    uint  triangle_count;
    uint  uv_offset;
    uint  cull_mask;      // bits 0..5 = faces; bit 6 = nunca cull
    float center_x;
    float center_y;
    float center_z;
    float radius;
    uint  cone_axis_s8;
    float cone_cutoff;
};

struct HeavyWorkItem {
    uint chunk_voxel;     // visible_index (16 bits) | dense_index (15 bits) << 16
    uint meshlet;
    uint block_id;
};

struct HiZGlobals {
    column_major float4x4 prev_view_projection;
    uint4    hiz_dims;
    uint4    full_dims;
    uint64_t rejected_full_chunks_address;
    uint64_t rejected_full_bricks_address;
    uint64_t rejected_coarse_chunks_address;
    uint64_t rejected_coarse_regions_address;
    uint64_t rejected_heavy_chunks_address;
    uint64_t rejected_heavy_items_address;
    uint64_t padding_0;
    uint64_t padding_1;
};

struct RtGlobals {
    column_major float4x4 previous_view_projection_matrix;
    // xyzw = width, height, frame_index, flags
    // flags (máscara de bits): bit 0 = GI ativa; bits 1..2 = debug_view (0 normal, 1 direto, 2 indireto); bit 4 = histórico válido
    float4   viewport_and_flags;
    // x: alpha de acumulação (0.05); y: t_max secundário (64 u); z: histórico inválido (1 = reset); w: distância máxima de path tracing (u; 0 = desativado)
    float4   gi_parameters;
    float4   previous_camera_position;
    uint     albedo_mip_level;
    uint     padding_0;
    uint     padding_1;
    uint     padding_2;
    uint64_t light_state_address;
    uint64_t light_instances_address;
    uint64_t dynamic_entity_lights_address;
    uint64_t light_id_table_address;
    uint64_t light_grid_headers_address;
    uint64_t light_grid_indices_address;
    uint64_t di_reservoirs_a_address;
    uint64_t di_reservoirs_b_address;
};


[[vk::push_constant]] PushConstants push_constants;


[[vk::binding(0, 0)]] RWStructuredBuffer<uint>               temporary_dense_chunks;
[[vk::binding(1, 0)]] StructuredBuffer<ChunkGenerationJob>   generation_jobs;
[[vk::binding(2, 0)]] RWStructuredBuffer<uint>               occupancy_pool;
[[vk::binding(3, 0)]] RWStructuredBuffer<uint>               material_plane_pool;
[[vk::binding(4, 0)]] RWStructuredBuffer<ChunkHeader>        chunk_headers;
[[vk::binding(5, 0)]] RWStructuredBuffer<SpecialVoxelRecord> special_voxel_records;
[[vk::binding(6, 0)]] StructuredBuffer<VisibleChunk>         visible_chunks;
[[vk::binding(7, 0)]] StructuredBuffer<BlockDefinition>      global_block_registry;
[[vk::binding(8, 0)]] Sampler2DArray                         block_albedo_textures;
[[vk::binding(9, 0)]] Sampler2DArray                         block_pbr_textures;
[[vk::binding(10, 0)]] StructuredBuffer<MeshTemplate>        mesh_templates;
[[vk::binding(11, 0)]] StructuredBuffer<float4>              template_vertices;
[[vk::binding(12, 0)]] StructuredBuffer<uint>                template_triangles;
[[vk::binding(13, 0)]] StructuredBuffer<EditChunkJob>        edit_jobs;
[[vk::binding(14, 0)]] StructuredBuffer<uint>                voxel_edits;
[[vk::binding(15, 0)]] RWStructuredBuffer<uint>              edit_results;
[[vk::binding(16, 0)]] RWStructuredBuffer<uint16_t>          mirror_export_ring;
[[vk::binding(17, 0)]] RWStructuredBuffer<uint>                work_queue;
[[vk::binding(18, 0)]] RWStructuredBuffer<uint>                chunk_result_flags;
[[vk::binding(19, 0)]] StructuredBuffer<float2>                template_uvs;
[[vk::binding(20, 0)]] RWStructuredBuffer<uint16_t>          mirror_heightmap_ring;


struct TargetHighlight {
    int3  target_voxel;
    uint  target_valid;
}
[[vk::binding(21, 0)]] ConstantBuffer<TargetHighlight>       target_highlight;
[[vk::binding(22, 0)]] StructuredBuffer<BiomeDefinition>    biome_definitions;
[[vk::binding(23, 0)]] StructuredBuffer<BiomeNoiseLayer>    biome_noise_layers;
[[vk::binding(24, 0)]] StructuredBuffer<BiomeGlobals>      biome_globals;

struct LightGlobals {
    float4 sun_direction;
    float4 sun_color;
    float4 sky_zenith;
    float4 sky_horizon;
    int4   grid_min_chunk;
    int4   grid_dim_chunks;
    float4 params;
    uint4  counts;
    int4   entity_grid_origin_cell;
    uint4  entity_grid_dims;
    uint4  viewport_and_frame;
};
[[vk::binding(25, 0)]] ConstantBuffer<LightGlobals>  light_globals;
// bits 0..15 = storage_slot_index | bits 16..31 = light_slot_index (0xFFFF = inválido)
[[vk::binding(26, 0)]] StructuredBuffer<uint>        chunk_grid;
// Volume RGB de block light: uint16 por voxel, 4 bits por canal.
[[vk::binding(27, 0)]] RWStructuredBuffer<uint16_t> light_pool;
[[vk::binding(28, 0)]] StructuredBuffer<LightJob>    light_jobs;

[[vk::binding(29, 0)]] StructuredBuffer<HeavyTemplate>   heavy_templates;
[[vk::binding(30, 0)]] StructuredBuffer<TemplateMeshlet> template_meshlets;
[[vk::binding(31, 0)]] RWStructuredBuffer<uint>          heavy_queue_state;
[[vk::binding(32, 0)]] RWStructuredBuffer<HeavyWorkItem> heavy_queue_items;
[[vk::binding(33, 0)]] StructuredBuffer<uint>            template_colors;

[[vk::binding(34, 0)]] StructuredBuffer<CoarseGenerationJob> coarse_generation_jobs;
[[vk::binding(35, 0)]] RWStructuredBuffer<uint>              coarse_occupancy_pool;
[[vk::binding(36, 0)]] RWStructuredBuffer<uint16_t>          coarse_material_pool;
[[vk::binding(37, 0)]] RWStructuredBuffer<CoarseChunkHeader> coarse_chunk_headers;
[[vk::binding(38, 0)]] StructuredBuffer<VisibleCoarseChunk>  coarse_visible_chunks;
[[vk::binding(39, 0)]] RWStructuredBuffer<uint>              coarse_work_queue;
[[vk::binding(40, 0)]] StructuredBuffer<LightEmitterDefinition> light_emitter_definitions;
[[vk::binding(41, 0)]] RWStructuredBuffer<uint>              chunk_emitter_masks;

// sparse_color_indices: 4 índices u8 por word (byte baixo = menor índice linear).
[[vk::binding(42, 0)]] StructuredBuffer<SparseTemplateDescriptor> sparse_template_descriptors;
[[vk::binding(43, 0)]] StructuredBuffer<uint>                     sparse_bitmasks;
[[vk::binding(44, 0)]] StructuredBuffer<uint>                     sparse_palettes;
[[vk::binding(45, 0)]] StructuredBuffer<uint>                     sparse_color_indices;

[[vk::binding(0, 1)]] RWTexture2D<float4>         gbuffer0_image;
[[vk::binding(1, 1)]] RWTexture2D<float4>         gbuffer1_image;
[[vk::binding(2, 1)]] RWTexture2D<float4>         gbuffer2_image;
[[vk::binding(3, 1)]] RWTexture2D<float4>         radiance_image;
[[vk::binding(4, 1)]] RWTexture2D<float4>         history_a_image;
[[vk::binding(5, 1)]] RWTexture2D<float4>         history_b_image;
[[vk::binding(6, 1)]] RWTexture2D<float4>         filtered_output_image;
[[vk::binding(7, 1)]] RWTexture2D<float4>         direct_radiance_image;
[[vk::binding(8, 1)]] RWTexture2D<float4>         direct_filtered_image;
[[vk::binding(9, 1)]] Sampler2D                   hiz_pyramid_sampled;
[[vk::binding(10, 1)]] ConstantBuffer<RtGlobals>  rt_globals;
[[vk::binding(11, 1)]] ConstantBuffer<HiZGlobals> hiz_globals;

uint* hiz_rejected_full_chunks_ptr()    { return (uint*)hiz_globals.rejected_full_chunks_address; }
uint* hiz_rejected_full_bricks_ptr()    { return (uint*)hiz_globals.rejected_full_bricks_address; }
uint* hiz_rejected_coarse_chunks_ptr()  { return (uint*)hiz_globals.rejected_coarse_chunks_address; }
uint* hiz_rejected_coarse_regions_ptr() { return (uint*)hiz_globals.rejected_coarse_regions_address; }
uint* hiz_rejected_heavy_chunks_ptr()   { return (uint*)hiz_globals.rejected_heavy_chunks_address; }
uint* hiz_rejected_heavy_items_ptr()    { return (uint*)hiz_globals.rejected_heavy_items_address; }

uint*          entity_light_state_ptr()        { return (uint*)rt_globals.light_state_address; }
LightInstance* entity_light_instances_ptr()    { return (LightInstance*)rt_globals.light_instances_address; }
LightInstance* entity_dynamic_lights_ptr()     { return (LightInstance*)rt_globals.dynamic_entity_lights_address; }
uint2*         entity_light_id_table_ptr()     { return (uint2*)rt_globals.light_id_table_address; }
uint2*         entity_light_grid_headers_ptr() { return (uint2*)rt_globals.light_grid_headers_address; }
uint*          entity_light_grid_indices_ptr() { return (uint*)rt_globals.light_grid_indices_address; }
uint4*         entity_di_reservoirs_a_ptr()    { return (uint4*)rt_globals.di_reservoirs_a_address; }
uint4*         entity_di_reservoirs_b_ptr()    { return (uint4*)rt_globals.di_reservoirs_b_address; }

uint work_queue_base_words() {
    return (push_constants.visible_chunk_offset / push_constants.visible_chunk_capacity) *
           (WORK_QUEUE_STATE_WORDS + push_constants.visible_chunk_capacity * BRICKS_PER_CHUNK);
}


float4[6] frustum_planes_from_vp(column_major float4x4 vp) {
    float4 r0 = vp[0];
    float4 r1 = vp[1];
    float4 r2 = vp[2];
    float4 r3 = vp[3];
    float4[6] planes;
    planes[0] = r3 + r0;
    planes[1] = r3 - r0;
    planes[2] = r3 + r1;
    planes[3] = r3 - r1;
    planes[4] = r2;
    planes[5] = r3 - r2;
    [unroll]
    for (uint i = 0; i < 6; i++) {
        planes[i] /= length(planes[i].xyz);
    }
    return planes;
}


bool aabb_outside_frustum(float3 box_min, float3 box_max, float4 planes[6]) {
    [unroll]
    for (uint i = 0; i < 6; i++) {
        float3 n = planes[i].xyz;
        float3 positive_vertex = float3(
            n.x >= 0.0 ? box_max.x : box_min.x,
            n.y >= 0.0 ? box_max.y : box_min.y,
            n.z >= 0.0 ? box_max.z : box_min.z);
        if (dot(float4(positive_vertex, 1.0), planes[i]) < 0.0) return true;
    }
    return false;
}

uint pack_work_item(uint visible_index, uint brick_index, uint part, uint subdivision) {
    // visible_index 16 bits — layout 16|10|2|2
    return (visible_index & 0xFFFFu) | ((brick_index & 1023u) << 16u) | ((part & 3u) << 26u) | ((subdivision & 3u) << 28u);
}

uint brick_index_from_coordinate(int3 coord) { return uint(coord.x) + 8u * (uint(coord.z) + 8u * uint(coord.y)); }
int3 brick_coordinate_from_index(uint index) { return int3(int(index & 7u), int(index >> 6u), int((index >> 3u) & 7u)); }
uint bit_index_from_local_coordinate(int3 coord) { return uint(coord.x) + 4u * (uint(coord.z) + 4u * uint(coord.y)); }
int3 local_coordinate_from_bit_index(uint index) { return int3(int(index & 3u), int(index >> 4u), int((index >> 2u) & 3u)); }
uint dense_index_from_coordinate(int3 coord) { return uint(coord.x) | (uint(coord.z) << 5u) | (uint(coord.y) << 10u); }
int3 coordinate_from_dense_index(uint index) { return int3(int(index & 31u), int(index >> 10u), int((index >> 5u) & 31u)); }
uint mirror_index_from_coordinate(int3 coord) { return uint(coord.y) | (uint(coord.z) << 5u) | (uint(coord.x) << 10u); }
uint coarse_cell_index_from_brick_coordinate(int3 coord) { int3 cell = coord / BRICKS_PER_COARSE_CELL; return uint(cell.x) + 4u * (uint(cell.z) + 4u * uint(cell.y)); }

static const int3 FACE_NORMALS[6] = { int3(1,0,0), int3(-1,0,0), int3(0,1,0), int3(0,-1,0), int3(0,0,1), int3(0,0,-1) };

static const uint ROTATED_FACE[24] = {
    0, 1, 2, 3, 4, 5,
    5, 4, 2, 3, 0, 1,
    1, 0, 2, 3, 5, 4,
    4, 5, 2, 3, 1, 0,
};

uint read_brick_occupancy(uint slot, int3 coord) {
    if (any(coord < 0) || any(coord >= BRICKS_PER_CHUNK_AXIS)) return 0;
    return occupancy_pool[slot * OCCUPANCY_WORDS_PER_CHUNK + brick_index_from_coordinate(coord)];
}

uint read_brick_solidity(uint slot, int3 coord) {
    if (any(coord < 0) || any(coord >= BRICKS_PER_CHUNK_AXIS)) return 0;
    return occupancy_pool[slot * OCCUPANCY_WORDS_PER_CHUNK + SOLID_WORD_BASE + brick_index_from_coordinate(coord)];
}

bool is_voxel_solid_local(uint slot, int3 coord) {
    uint solidity = read_brick_solidity(slot, coord / BRICK_SIZE);
    return ((solidity >> bit_index_from_local_coordinate(coord % BRICK_SIZE)) & 1u) != 0;
}

bool resolve_brick_slot(uint slot, int3 brick_coord, uint neighbor_slots[6], out uint out_slot, out int3 out_local) {
    out_slot = slot;
    out_local = brick_coord;
    if (all(brick_coord >= 0) && all(brick_coord < BRICKS_PER_CHUNK_AXIS)) {
        return true;
    }
    uint neighbor_slot = NEIGHBOR_SLOT_INVALID;
    int3 local = brick_coord;
    if (brick_coord.x < 0)                              { neighbor_slot = neighbor_slots[1]; local.x += BRICKS_PER_CHUNK_AXIS.x; }
    else if (brick_coord.x >= BRICKS_PER_CHUNK_AXIS.x)  { neighbor_slot = neighbor_slots[0]; local.x -= BRICKS_PER_CHUNK_AXIS.x; }
    else if (brick_coord.y < 0)                         { neighbor_slot = neighbor_slots[3]; local.y += BRICKS_PER_CHUNK_AXIS.y; }
    else if (brick_coord.y >= BRICKS_PER_CHUNK_AXIS.y)  { neighbor_slot = neighbor_slots[2]; local.y -= BRICKS_PER_CHUNK_AXIS.y; }
    else if (brick_coord.z < 0)                         { neighbor_slot = neighbor_slots[5]; local.z += BRICKS_PER_CHUNK_AXIS.z; }
    else                                                { neighbor_slot = neighbor_slots[4]; local.z -= BRICKS_PER_CHUNK_AXIS.z; }
    if (neighbor_slot == NEIGHBOR_SLOT_INVALID) return false;
    out_slot = neighbor_slot;
    out_local = local;
    return true;
}

uint read_brick_solidity_b2(uint slot, int3 brick_coord, uint neighbor_slots[6]) {
    uint out_slot;
    int3 out_local;
    if (!resolve_brick_slot(slot, brick_coord, neighbor_slots, out_slot, out_local)) return 0;
    return read_brick_solidity(out_slot, out_local);
}

bool brick_voxels_all_solid(uint slot, int3 brick_coord) {
    return read_brick_solidity(slot, brick_coord) == 0xFFFFFFFFu;
}

bool is_brick_occluded(uint slot, uint occupancy_word, int3 brick_coord, uint neighbor_slots[6]) {
    if (occupancy_word != 0xFFFFFFFFu) return false;
    if (!brick_voxels_all_solid(slot, brick_coord)) return false;
    [unroll]
    for (uint face = 0; face < 6; face++) {
        int3 neighbor_coord = brick_coord + FACE_NORMALS[face];
        uint neighbor_slot;
        int3 neighbor_local;
        if (!resolve_brick_slot(slot, neighbor_coord, neighbor_slots, neighbor_slot, neighbor_local)) return false;
        if (read_brick_solidity(neighbor_slot, neighbor_local) != 0xFFFFFFFFu) return false;
    }
    return true;
}

bool block_is_solid(uint block_id) {
    return block_id != 0u &&
        (global_block_registry[block_id].flags & BLOCK_DEFINITION_FLAG_NON_SOLID) == 0u;
}

bool is_voxel_solid(uint slot, int3 coord, uint neighbor_slots[6]) {
    uint use_slot = slot;
    int3 local = coord;
    if (!(all(coord >= 0) && all(coord < CHUNK_SIZE))) {
        uint neighbor_slot = NEIGHBOR_SLOT_INVALID;
        if (coord.x < 0)                  { neighbor_slot = neighbor_slots[1]; local.x += CHUNK_SIZE; }
        else if (coord.x >= CHUNK_SIZE)   { neighbor_slot = neighbor_slots[0]; local.x -= CHUNK_SIZE; }
        else if (coord.y < 0)             { neighbor_slot = neighbor_slots[3]; local.y += CHUNK_SIZE; }
        else if (coord.y >= CHUNK_SIZE)   { neighbor_slot = neighbor_slots[2]; local.y -= CHUNK_SIZE; }
        else if (coord.z < 0)             { neighbor_slot = neighbor_slots[5]; local.z += CHUNK_SIZE; }
        else                              { neighbor_slot = neighbor_slots[4]; local.z -= CHUNK_SIZE; }
        if (neighbor_slot == NEIGHBOR_SLOT_INVALID) return false;
        if (any(local < 0) || any(local >= CHUNK_SIZE)) return false;
        use_slot = neighbor_slot;
    }
    return is_voxel_solid_local(use_slot, local);
}

uint compute_visible_face_mask(uint slot, int3 coord, int3 chunk_world_origin, float3 camera_position, uint neighbor_slots[6]) {
    float3 voxel_min_world = float3(chunk_world_origin + coord);
    uint face_mask = 0;

    [unroll]
    for (uint face_index = 0; face_index < 6; face_index++) {
        int3 neighbor_coord = coord + FACE_NORMALS[face_index];
        if (is_voxel_solid(slot, neighbor_coord, neighbor_slots)) continue;

        uint axis_index = face_index >> 1;
        bool is_positive_face = (face_index & 1) == 0;
        float plane_position = voxel_min_world[axis_index] + (is_positive_face ? 1.0 : 0.0);
        bool camera_sees_face = is_positive_face ? (camera_position[axis_index] > plane_position) : (camera_position[axis_index] < plane_position);

        if (camera_sees_face) {
            face_mask |= 1u << face_index;
        }
    }
    return face_mask;
}

float3 rotate_vertex_yaw(float3 p, uint r) {
    switch (r & 3u) {
    case 1:  return float3(p.z, p.y, 1.0 - p.x);
    case 2:  return float3(1.0 - p.x, p.y, 1.0 - p.z);
    case 3:  return float3(1.0 - p.z, p.y, p.x);
    default: return p;
    }
}

bool triangle_survives_culling(uint packed_tri, uint rotation, uint face_mask) {
    uint cull_face = (packed_tri >> 24u) & 7u;
    if (cull_face == CULL_FACE_NEVER) return true;
    uint rotated_face = ROTATED_FACE[(rotation & 3u) * 6u + cull_face];
    return (face_mask & (1u << rotated_face)) != 0u;
}

uint read_block_identifier(uint slot, ChunkHeader header, int3 coord) {
    uint brick_idx = brick_index_from_coordinate(coord / BRICK_SIZE);
    uint bit_idx = bit_index_from_local_coordinate(coord % BRICK_SIZE);

    uint palette_index = 0;
    for (uint plane = 0; plane < header.plane_count; plane++) {
        uint plane_word = material_plane_pool[slot * MATERIAL_WORDS_PER_CHUNK + plane * BRICKS_PER_CHUNK + brick_idx];
        palette_index |= ((plane_word >> bit_idx) & 1u) << plane;
    }
    return header.palette[min(palette_index, max(header.palette_size, 1u) - 1u)];
}

uint read_palette_index_at(uint slot, uint plane_count, int3 coord) {
    uint brick_idx = brick_index_from_coordinate(coord / BRICK_SIZE);
    uint bit_idx = bit_index_from_local_coordinate(coord % BRICK_SIZE);
    uint palette_index = 0;
    for (uint plane = 0; plane < plane_count; plane++) {
        uint plane_word = material_plane_pool[slot * MATERIAL_WORDS_PER_CHUNK + plane * BRICKS_PER_CHUNK + brick_idx];
        palette_index |= ((plane_word >> bit_idx) & 1u) << plane;
    }
    return palette_index;
}

bool block_occludes_light(BlockDefinition block_def) {
    return (block_def.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) == 0u ||
        (block_def.flags & BLOCK_DEFINITION_FLAG_CAST_SHADOWS) != 0u;
}

bool block_is_opaque(uint block_id) {
    if (block_id == 0u) return false;
    BlockDefinition block_def = global_block_registry[block_id];
    return (block_def.flags & BLOCK_DEFINITION_FLAG_NON_SOLID) == 0u && block_occludes_light(block_def);
}

uint chunk_grid_packed_at(int3 chunk_coord) {
    int3 rel = chunk_coord - light_globals.grid_min_chunk.xyz;
    int3 dim = light_globals.grid_dim_chunks.xyz;
    if (any(rel < 0) || any(rel >= dim)) return NEIGHBOR_SLOT_INVALID;
    return chunk_grid[uint(rel.x) + uint(dim.x) * (uint(rel.z) + uint(dim.z) * uint(rel.y))];
}

uint chunk_slot_at(int3 chunk_coord) {
    uint slot = chunk_grid_packed_at(chunk_coord) & GRID_SLOT_INVALID;
    return slot == GRID_SLOT_INVALID ? NEIGHBOR_SLOT_INVALID : slot;
}

uint light_slot_at(int3 chunk_coord) {
    uint slot = (chunk_grid_packed_at(chunk_coord) >> 16u) & GRID_SLOT_INVALID;
    return slot == GRID_SLOT_INVALID ? NEIGHBOR_SLOT_INVALID : slot;
}

bool opaque_at_world(int3 w) {
    uint slot = chunk_slot_at(w >> 5);
    if (slot == NEIGHBOR_SLOT_INVALID) return false;
    int3 l = w & 31;
    uint word = occupancy_pool[slot * OCCUPANCY_WORDS_PER_CHUNK + OPAQUE_WORD_BASE
                               + brick_index_from_coordinate(l / BRICK_SIZE)];
    return ((word >> bit_index_from_local_coordinate(l % BRICK_SIZE)) & 1u) != 0u;
}

uint light_index(uint slot, int3 l) { return slot * CHUNK_VOXEL_COUNT + dense_index_from_coordinate(l); }
uint3 unpack_block_light(uint v)       { return uint3(v & 15u, (v >> 4u) & 15u, (v >> 8u) & 15u); }
// bits 12..15 reservados.
uint  pack_block_light(uint3 c)        { return c.x | (c.y << 4u) | (c.z << 8u); }

uint3 block_light_at_world(int3 w) {
    uint slot = light_slot_at(w >> 5);
    if (slot == NEIGHBOR_SLOT_INVALID) return uint3(0);
    return unpack_block_light(uint(light_pool[light_index(slot, w & 31)]));
}

uint read_block_identifier_fast(uint slot, int3 coord) {
    uint plane_count  = chunk_headers[slot].plane_count;
    uint palette_size = chunk_headers[slot].palette_size;
    uint idx = read_palette_index_at(slot, plane_count, coord);
    return chunk_headers[slot].palette[min(idx, max(palette_size, 1u) - 1u)];
}

bool aabb_occluded_by_hiz(float3 box_min, float3 box_max, column_major float4x4 view_projection) {
    uint2 hiz_size = hiz_globals.hiz_dims.xy;
    uint mip_count = hiz_globals.hiz_dims.z;
    if (hiz_size.x == 0u || hiz_size.y == 0u || mip_count == 0u) {
        return false;
    }

    float2 minimum_uv = float2(1.0, 1.0);
    float2 maximum_uv = float2(0.0, 0.0);
    float minimum_depth = 1.0;

    [unroll]
    for (uint corner_index = 0u; corner_index < 8u; corner_index++) {
        float3 corner_position = float3(
            (corner_index & 1u) != 0u ? box_max.x : box_min.x,
            (corner_index & 2u) != 0u ? box_max.y : box_min.y,
            (corner_index & 4u) != 0u ? box_max.z : box_min.z
        );
        float4 clip_position = mul(view_projection, float4(corner_position, 1.0));
        if (clip_position.w <= 0.0 || clip_position.z <= 0.0) {
            return false;
        }
        float3 ndc_position = clip_position.xyz / clip_position.w;
        float2 uv_coordinate = clamp(ndc_position.xy * 0.5 + 0.5, float2(0.0, 0.0), float2(1.0, 1.0));
        minimum_uv = min(minimum_uv, uv_coordinate);
        maximum_uv = max(maximum_uv, uv_coordinate);
        minimum_depth = min(minimum_depth, clamp(ndc_position.z, 0.0, 1.0));
    }

    float2 rect_size = (maximum_uv - minimum_uv) * float2(hiz_size);
    float max_dimension = max(rect_size.x, rect_size.y);

    uint mip_level = 0u;
    if (max_dimension > 1.0) {
        mip_level = min(uint(ceil(log2(max_dimension))), mip_count - 1u);
    }

    uint2 mip_size = max(uint2(1u, 1u), (hiz_size + ((1u << mip_level) - 1u)) >> mip_level);
    int2 coord_min = min(int2(floor(minimum_uv * float2(mip_size))), int2(mip_size) - 1);
    int2 coord_max = min(int2(floor(maximum_uv * float2(mip_size))), int2(mip_size) - 1);

    if ((coord_max.x - coord_min.x > 1 || coord_max.y - coord_min.y > 1) && mip_level + 1u < mip_count) {
        mip_level += 1u;
        mip_size = max(uint2(1u, 1u), (hiz_size + ((1u << mip_level) - 1u)) >> mip_level);
        coord_min = min(int2(floor(minimum_uv * float2(mip_size))), int2(mip_size) - 1);
    }

    float hiz_maximum_depth;
    if ((hiz_globals.hiz_dims.w & HIZ_FLAG_USE_MINMAX_SAMPLER) != 0u) {
        float2 uv_center = (minimum_uv + maximum_uv) * 0.5;
        hiz_maximum_depth = hiz_pyramid_sampled.SampleLevel(uv_center, float(mip_level)).r;
    } else {
        int2 coord_high = min(coord_min + int2(1, 1), int2(mip_size) - 1);
        float depth_00 = hiz_pyramid_sampled.Load(int3(coord_min, int(mip_level))).r;
        float depth_10 = hiz_pyramid_sampled.Load(int3(coord_high.x, coord_min.y, int(mip_level))).r;
        float depth_01 = hiz_pyramid_sampled.Load(int3(coord_min.x, coord_high.y, int(mip_level))).r;
        float depth_11 = hiz_pyramid_sampled.Load(int3(coord_high, int(mip_level))).r;
        hiz_maximum_depth = max(max(depth_00, depth_10), max(depth_01, depth_11));
    }

    return minimum_depth > hiz_maximum_depth;
}
